//! A single worker owns reset and revalidation. Request owners retain their
//! result independently of queue reuse. Recovery never replays a descriptor.
use super::*;

impl Disk {
    /// Only the worker issues this command, while activation or recovery
    /// keeps admission closed. A timed-out probe remains pinned by the queue
    /// until a reset acknowledges DMA quiescence.
    pub(super) fn identify(&self, timer: &TaskDeadline) -> Result<Option<[u8; 20]>, Error> {
        let request = match self.request(Operation::GetId, 0, 20) {
            Ok(request) => request,
            Err(BlockError::Exhausted) => return Ok(None),
            Err(_) => return Err(Error::Invalid),
        };
        let now = clock::monotonic_ns()?;
        let end = now.saturating_add(CONFIG_TIMEOUT);
        {
            let mut state = self.state.lock();
            let Some(slot) = state.active[..usize::from(self.depth) / 3]
                .iter()
                .position(Option::is_none)
            else {
                return Ok(None);
            };
            state.submit(self.depth, slot, &request, now);
        }
        self.pci.notify.w16(self.notify, 0);
        loop {
            let mut wakes = WakeBatch::new();
            let flags = arch::disable();
            let mut state = self.state.lock();
            let completion = state.complete_or_timeout(self.depth, clock::monotonic_ns);
            let other = match &completion {
                Ok(Some(done)) if !core::ptr::eq(&*done.request, &*request) => {
                    let waiter = done.request.waiter.load(Ordering::Relaxed);
                    if !waiter.is_null() {
                        wakes.wake(waiter);
                    }
                    state.admit_waiters(self.depth, &mut wakes);
                    true
                }
                _ => false,
            };
            drop(state);
            wakes.publish();
            arch::restore(flags);
            if let Some(done) = completion? {
                if other {
                    continue;
                }
                if done.request.result.load(Ordering::Acquire) != 1 {
                    return Ok(None);
                }
                let data = request.data[0].as_ref().unwrap();
                data.sync_cpu();
                let id: [u8; 20] = core::array::from_fn(|i| data.read(i));
                return Ok(id
                    .iter()
                    .any(|&byte| !matches!(byte, 0 | b' '))
                    .then_some(id));
            }
            timer.park_until(end.min(clock::monotonic_ns()?.saturating_add(1_000_000)));
        }
    }

    pub(super) fn recover(
        &self,
        timer: &TaskDeadline,
        identity: Option<[u8; 20]>,
    ) -> Result<(), Error> {
        let (operation, started, avail, used, outstanding) = {
            let state = self.state.lock();
            let active = state
                .active
                .iter()
                .flatten()
                .min_by_key(|a| a.expires)
                .ok_or(Error::Invalid)?;
            (
                active.request.operation,
                active.started,
                state.avail,
                state.used,
                state.outstanding,
            )
        };
        let elapsed = clock::monotonic_ns()?.saturating_sub(started);
        let function = self.dma.function;
        crate::klog::public!(
            "BLOCK PCI {:06x} timeout {operation:?} elapsed_ms={} avail={avail} used={used} outstanding={outstanding}",
            function.0,
            elapsed / 1_000_000,
        );
        let identity = identity.ok_or(Error::Unsupported)?;
        if !self.reset(timer) {
            return Err(Error::Timeout);
        }
        crate::klog::public!("BLOCK PCI {:06x} reset acknowledged", self.dma.function.0);
        // Submitted requests failed with unknown device effects. Waiting
        // callers without a published descriptor can proceed after reopening.
        for slot in 0..usize::from(self.depth) / 3 {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut state = self.state.lock();
            let active = state.active[slot].take();
            if let Some(active) = &active {
                active.request.result.store(-1, Ordering::Release);
                let waiter = active.request.waiter.load(Ordering::Relaxed);
                if !waiter.is_null() {
                    wakes.wake(waiter);
                }
            }
            drop(state);
            wakes.publish();
            arch::restore(flags);
        }
        let (_, features) = negotiate(function, &self.pci).inspect_err(|error| {
            crate::klog::public!(
                "BLOCK PCI {:06x} recovery negotiation: {error:?}",
                function.0
            );
        })?;
        let common = self.pci.common;
        common.w16(22, 0);
        if features != self.features
            || common.r16(24) < self.depth
            || u64::from(common.r16(30)) * u64::from(self.pci.notify_multiplier) != self.notify
        {
            return Err(Error::Invalid);
        }
        self.configure_queue()?;
        let expected = {
            let mut state = self.state.lock();
            state.avail = 0;
            state.used = 0;
            state.outstanding = 0;
            state.dirty = false;
            let rings = state.rings.as_ref().unwrap();
            // No EVENT_IDX was negotiated. The driver and device indices
            // restart at zero, and entries become visible only on publication.
            rings.avail.write(0, 0u32);
            rings.used.write(0, 0u32);
            rings.configure(common);
            state.config
        };
        function.write_word(4, function.word(4) | 0x406);
        fence(Ordering::SeqCst);
        common.w8(20, 15);
        if self.identify(timer).inspect_err(|error| {
            crate::klog::public!(
                "BLOCK PCI {:06x} recovery identity probe: {error:?}",
                function.0
            );
        })? != Some(identity)
        {
            crate::klog::public!("BLOCK PCI {:06x} recovery identity mismatch", function.0);
            return Err(Error::Invalid);
        }
        if configuration(&self.pci, self.features, config_deadline()?)? != expected
            || common.r8(20) & 0xcf != 15
        {
            crate::klog::public!(
                "BLOCK PCI {:06x} recovery configuration changed or device unready",
                function.0
            );
            return Err(Error::Invalid);
        }
        self.mask_interrupts(false);
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut state = self.state.lock();
        state.recovering = false;
        state.checking = false;
        state.admit_waiters(self.depth, &mut wakes);
        drop(state);
        wakes.publish();
        arch::restore(flags);
        Ok(())
    }
}
