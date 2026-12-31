//! Modern PCI virtio-fs on the QEMU coherent identity-DMA profile.
#![cfg_attr(feature = "qualification", allow(dead_code))] // Guest qualification uses the legacy root.
use crate::{
    arch, clock,
    memory::dma_page::DmaPage,
    pci::{Function, Region},
    process::TaskDeadline,
    sync::Lock,
    task,
    vfs::{FsError, FsResult, Sleeping},
    virtio_pci::{self, Pci},
};
use core::{
    ptr,
    sync::atomic::{Ordering, fence},
};
use gultall_core::Error;

pub(crate) const TAG_BYTES: usize = 36;
pub(crate) const MESSAGE_BYTES: usize = 4096;
const RESPONSE_HEADER: usize = 16;
const POLL_NS: u64 = 1_000_000;
const TIMEOUT_NS: u64 = 1_000_000_000;

struct Discovery {
    tag: Option<[u8; TAG_BYTES]>,
    match_device: Option<(Function, Pci)>,
    ambiguous: bool,
}

static DISCOVERY: Lock<Discovery> = Lock::new(Discovery {
    tag: None,
    match_device: None,
    ambiguous: false,
});

pub(crate) fn select(tag: [u8; TAG_BYTES]) {
    DISCOVERY.lock().tag = Some(tag);
}

pub(crate) fn probe(function: Function) -> Result<(), Error> {
    let Some(wanted) = DISCOVERY.lock().tag else {
        return Ok(());
    };
    let pci = virtio_pci::discover(function, 40)?;
    let generation = pci.common.r8(21);
    let actual = core::array::from_fn(|i| pci.config.r8(i as u64));
    if pci.common.r8(21) != generation {
        return Err(Error::Invalid);
    }
    if actual == wanted {
        let mut discovery = DISCOVERY.lock();
        if discovery.match_device.is_some() {
            discovery.ambiguous = true;
        } else {
            discovery.match_device = Some((function, pci));
        }
    }
    Ok(())
}

pub(crate) fn attach_selected() -> FsResult<Option<Transport>> {
    let device = {
        let mut discovery = DISCOVERY.lock();
        if discovery.ambiguous {
            return Err(FsError::Invalid);
        }
        discovery.match_device.take()
    };
    let Some((function, pci)) = device else {
        return Ok(None);
    };
    Transport::attach(function, pci)
        .map(Some)
        .map_err(|error| match error {
            Error::Exhausted => FsError::NoMemory,
            Error::Unsupported => FsError::Unsupported,
            _ => FsError::Io,
        })
}

struct Rings {
    descriptors: DmaPage,
    avail: DmaPage,
    used: DmaPage,
    depth: u16,
    next: u16,
    notify: u64,
}

impl Rings {
    fn prepare(pci: Pci, queue: u16) -> Result<Self, Error> {
        let common = pci.common;
        common.w16(22, queue);
        // The descriptor table sets the maximum capacity of our one-page rings.
        let depth = common.r16(24).min((MESSAGE_BYTES / 16) as u16);
        let notify = u64::from(common.r16(30)) * u64::from(pci.notify_multiplier);
        if depth < 4
            || !depth.is_power_of_two()
            || notify + 2 > pci.notify.len
            || !(pci.notify.base + notify).is_multiple_of(2)
        {
            return Err(Error::Unsupported);
        }
        let rings = Self {
            descriptors: DmaPage::alloc()?,
            avail: DmaPage::alloc()?,
            used: DmaPage::alloc()?,
            depth,
            next: 0,
            notify,
        };
        // SAFETY: exclusive, page-aligned ring. Set VIRTQ_AVAIL_F_NO_INTERRUPT.
        unsafe { rings.avail.ptr::<u16>().write(1) };
        Ok(rings)
    }

    fn enable(&self, common: Region, queue: u16) {
        common.w16(22, queue);
        common.w16(24, self.depth);
        common.w16(26, u16::MAX);
        virtio_pci::enable_split_queue(common, &self.descriptors, &self.avail, &self.used);
    }

    fn submit(&self, input: &DmaPage, len: usize, output: Option<(&DmaPage, usize)>) {
        #[repr(C)]
        struct Descriptor {
            address: u64,
            len: u32,
            flags: u16,
            next: u16,
        }
        // SAFETY: no previous chain is outstanding under the transport lock.
        // Descriptors 0 to 2 and the chosen avail slot fit in their pages.
        // A separately described header leaves the data buffer page-aligned.
        unsafe {
            let desc = self.descriptors.ptr::<Descriptor>();
            desc.write(Descriptor {
                address: input.physical().value(),
                len: len as u32,
                flags: u16::from(output.is_some()),
                next: 1,
            });
            if let Some((output, body)) = output {
                let base = output.physical().value();
                desc.add(1).write(Descriptor {
                    address: base + (MESSAGE_BYTES - RESPONSE_HEADER) as u64,
                    len: RESPONSE_HEADER as u32,
                    flags: 2 | u16::from(body != 0),
                    next: 2,
                });
                if body != 0 {
                    desc.add(2).write(Descriptor {
                        address: base,
                        len: body as u32,
                        flags: 2,
                        next: 0,
                    });
                }
            }
            let avail = self.avail.ptr::<u16>();
            avail.add(2 + usize::from(self.next % self.depth)).write(0);
            fence(Ordering::Release);
            avail.add(1).write_volatile(self.next.wrapping_add(1));
        }
    }

    fn advance(&mut self) -> FsResult<Option<usize>> {
        // SAFETY: pinned coherent device-owned used ring. Acquire after observing
        // the index before reading either the entry or its message.
        unsafe {
            let idx = self.used.ptr::<u16>().add(1).read_volatile();
            match idx.wrapping_sub(self.next) {
                0 => Ok(None),
                1 => {
                    fence(Ordering::Acquire);
                    let entry = self
                        .used
                        .ptr::<u32>()
                        .add(1 + 2 * usize::from(self.next % self.depth));
                    let id = entry.read_volatile();
                    let len = entry.add(1).read_volatile() as usize;
                    self.next = idx;
                    if id != 0 || len > MESSAGE_BYTES {
                        return Err(FsError::Io);
                    }
                    Ok(Some(len))
                }
                _ => Err(FsError::Io),
            }
        }
    }
}

struct Dma {
    high: Rings,
    normal: Rings,
    input: DmaPage,
    output: DmaPage,
}

pub(crate) struct Transport {
    function: Function,
    pci: Pci,
    timer: TaskDeadline,
    // One in-flight chain for this export. The same buffers serve both queues,
    // and no task can reuse them until completion or acknowledged reset.
    dma: Sleeping<Option<Dma>>,
}

impl Transport {
    fn attach(function: Function, pci: Pci) -> Result<Self, Error> {
        let timer = TaskDeadline::new()?;
        reset(pci.common, &timer)?;
        let common = pci.common;
        common.w8(20, 3);
        let prepared = (|| {
            if common.r16(18) < 2 {
                return Err(Error::Unsupported);
            }
            crate::virtio_pci::negotiate_direct_dma(function, common, |_| Ok(0))?;
            let generation = common.r8(21);
            let request_queues =
                u32::from_le_bytes(core::array::from_fn(|i| pci.config.r8(36 + i as u64)));
            if request_queues == 0 || generation != common.r8(21) {
                return Err(Error::Invalid);
            }
            let dma = Dma {
                high: Rings::prepare(pci, 0)?,
                normal: Rings::prepare(pci, 1)?,
                input: DmaPage::alloc()?,
                output: DmaPage::alloc()?,
            };
            // No fallible operation after either queue is exposed.
            common.w16(16, u16::MAX);
            dma.high.enable(common, 0);
            dma.normal.enable(common, 1);
            function.write_word(4, function.word(4) | 0x406);
            fence(Ordering::SeqCst);
            common.w8(20, 15);
            Ok(Self {
                function,
                pci,
                timer,
                dma: Sleeping::new(Some(dma)),
            })
        })();
        if prepared.is_err() {
            common.w8(20, 0);
        }
        prepared
    }

    /// Only private kernel message bytes cross here. The exclusive sleep lock
    /// remains held until the response is copied or this session fails closed.
    /// FORGET is uninterruptible cleanup. Other calls can cancel before submit.
    pub(crate) fn exchange(
        &self,
        input: &[&[u8]],
        reply: Option<(&mut [u8; 16], &mut [u8])>,
        cleanup: bool,
    ) -> FsResult<usize> {
        let mut slot = if cleanup {
            self.dma.cleanup()
        } else {
            self.dma.lock()?
        };
        let dma = slot.as_mut().ok_or(FsError::Io)?;
        let result = self.run(dma, input, reply);
        if result.is_err() {
            self.stop(slot.take());
        }
        result
    }

    pub(crate) fn check(&self) -> FsResult<()> {
        let slot = self.dma.lock()?;
        if slot.is_some() {
            Ok(())
        } else {
            Err(FsError::Io)
        }
    }

    pub(crate) fn fail(&self) {
        self.stop(self.dma.cleanup().take());
    }

    fn run(
        &self,
        dma: &mut Dma,
        input: &[&[u8]],
        reply: Option<(&mut [u8; 16], &mut [u8])>,
    ) -> FsResult<usize> {
        let len = input.iter().map(|part| part.len()).sum::<usize>();
        assert!(len <= MESSAGE_BYTES);
        let queue = if reply.is_some() {
            &mut dma.normal
        } else {
            &mut dma.high
        };
        let index = u16::from(reply.is_some());
        let now = || clock::monotonic_ns().map_err(|_| FsError::Io);
        let end = now()?.checked_add(TIMEOUT_NS).ok_or(FsError::Io)?;
        if self.pci.common.r8(20) & 0xcf != 15 {
            return Err(FsError::Io);
        }
        // SAFETY: host access to both buffers is excluded until submit. The
        // single chain stays pinned and the validated lengths fit the pages.
        unsafe {
            let mut cursor = dma.input.ptr::<u8>();
            for part in input {
                ptr::copy_nonoverlapping(part.as_ptr(), cursor, part.len());
                cursor = cursor.add(part.len());
            }
            dma.output.ptr::<u8>().write_bytes(0, MESSAGE_BYTES);
        }
        let output = reply.as_ref().map(|(_, body)| (&dma.output, body.len()));
        assert!(output.is_none_or(|(_, body)| body <= MESSAGE_BYTES - RESPONSE_HEADER));
        queue.submit(&dma.input, len, output);
        fence(Ordering::SeqCst);
        self.pci.notify.w16(queue.notify, index);
        loop {
            if let Some(len) = queue.advance()? {
                match reply {
                    Some((head, dst))
                        if (RESPONSE_HEADER..=RESPONSE_HEADER + dst.len()).contains(&len) =>
                    {
                        // SAFETY: completion returned ownership of this bounded
                        // initialized page. The transport lock excludes reuse.
                        unsafe {
                            let source = dma.output.ptr::<u8>();
                            ptr::copy_nonoverlapping(
                                source.add(MESSAGE_BYTES - RESPONSE_HEADER),
                                head.as_mut_ptr(),
                                RESPONSE_HEADER,
                            );
                            ptr::copy_nonoverlapping(
                                source,
                                dst.as_mut_ptr(),
                                len - RESPONSE_HEADER,
                            );
                        };
                        return Ok(len - RESPONSE_HEADER);
                    }
                    None if len == 0 => return Ok(0),
                    _ => return Err(FsError::Io),
                }
            }
            let at = now()?;
            if at >= end || self.pci.common.r8(20) & 0xcf != 15 {
                return Err(FsError::Io);
            }
            sleep_until(&self.timer, at.saturating_add(POLL_NS).min(end));
        }
    }

    fn stop(&self, dma: Option<Dma>) {
        let Some(dma) = dma else { return };
        let result = reset(self.pci.common, &self.timer);
        self.function.write_word(4, self.function.word(4) & !4);
        if result.is_err() {
            // A backend that cannot acknowledge reset may still own DMA. Do
            // not recycle any of the exposed pages even with bus master off.
            core::mem::forget(dma);
        }
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        let dma = self.dma.get_mut().take();
        self.stop(dma);
    }
}

fn sleep_until(timer: &TaskDeadline, at: u64) {
    timer.wait(at, || {
        let flags = arch::disable();
        let task = task::current();
        task::prepare_io_park(task);
        if !clock::monotonic_ns().is_ok_and(|now| now < at) {
            let mut wakes = task::WakeBatch::new();
            wakes.wake(task);
            wakes.publish();
        }
        task::park(flags);
    });
}

fn reset(common: Region, timer: &TaskDeadline) -> Result<(), Error> {
    let end = clock::monotonic_ns()?
        .checked_add(TIMEOUT_NS)
        .ok_or(Error::Timeout)?;
    common.w8(20, 0);
    while common.r8(20) != 0 {
        let now = clock::monotonic_ns()?;
        if now >= end {
            return Err(Error::Timeout);
        }
        sleep_until(timer, now.saturating_add(POLL_NS).min(end));
    }
    fence(Ordering::SeqCst);
    Ok(())
}
