//! Virtio 1.2 2D controlq. The adapter worker is the sole queue/DMA owner.
//! One fenced command is outstanding per adapter. Queue size bounds scatter
//! descriptor count; there is no fixed display dimension or adapter population.
use crate::{
    clock,
    graphics::{Adapter, Damage, Mode, Submission},
    heap::{Owned, Segmented},
    memory::dma_page::DmaPage,
    pci::{Function, Region},
    sync::Lock,
    virtio_pci::{self, Pci},
};
use core::sync::atomic::{Ordering, fence};
use gultall_core::Error;

const DEADLINE_NS: u64 = 500_000_000;
const PAGE: usize = 4096;
const RESPONSE_OFFSET: usize = 512;
const HEADER: usize = 24;
const SCANOUTS: usize = 16; // Virtio display-info wire format.
const DISPLAY_REPLY: usize = HEADER + SCANOUTS * 24;
const NO_DATA: u32 = 0x1100;
const DISPLAY_INFO: u32 = 0x1101;
const FORMAT_BGRX: u32 = 2;
const DISPLAY_EVENT: u32 = 1;

static PENDING: Lock<Option<Owned<Prepared>>> = Lock::new(None);
struct Prepared {
    next: Option<Owned<Self>>,
    function: Function,
    port: Option<Port>,
}

pub struct Port {
    pub pci: Pci,
    descriptors: DmaPage,
    available: DmaPage,
    used: DmaPage,
    message: DmaPage,
    queue_size: u16,
    notify_offset: u64,
    next: u16,
    fence_id: u64,
}

pub struct Image {
    pixels: Segmented,
    entries: Segmented,
    entry_count: u32,
}
impl Image {
    pub fn new(mode: Mode, queue_size: u16) -> Result<Self, i64> {
        let entry_count = u32::try_from(Segmented::segment_count(mode.bytes)).map_err(|_| -12)?;
        let entry_bytes = (entry_count as usize).checked_mul(16).ok_or(-12)?;
        // Request header and response each need one descriptor. Each remaining
        // descriptor carries a segment of the complete backing-entry array.
        if Segmented::segment_count(entry_bytes) > usize::from(queue_size - 2) {
            return Err(-12);
        }
        let pixels = Segmented::new(mode.bytes).map_err(|_| -12)?;
        let mut entries = Segmented::new(entry_bytes).map_err(|_| -12)?;
        let mut writer = entries.writer();
        let mut segments = pixels.segments();
        for i in 0..entry_count as usize {
            let (address, segment) = segments.next_with_physical().unwrap();
            let mut entry = [0; 16];
            entry[..8].copy_from_slice(&address.to_le_bytes());
            entry[8..12].copy_from_slice(&(segment.len() as u32).to_le_bytes());
            writer.write(i * 16, &entry);
        }
        Ok(Self {
            pixels,
            entries,
            entry_count,
        })
    }
    /// Transfer is fenced; this worker alone touches the DMA image between
    /// completed commands. Staging and image have identical segmented layouts.
    pub fn copy(&mut self, staging: &Segmented, damage: Option<Damage>) {
        fn copy(dst: &mut [u8], src: &[u8]) {
            dst.copy_from_slice(src);
            for pixel in dst.as_chunks_mut::<4>().0 {
                pixel[3] = 0;
            }
        }

        let mut offset = 0;
        for (dst, src) in self.pixels.segments_mut().zip(staging.segments()) {
            if let Some(damage) = damage {
                if offset >= damage.end() {
                    break;
                }
                for span in damage.spans(offset, src.len()) {
                    copy(&mut dst[span.clone()], &src[span]);
                }
                offset += src.len();
            } else {
                copy(dst, src);
            }
        }
    }
    pub fn retained_bytes(&self) -> usize {
        PAGE * (Segmented::segment_count(self.pixels.len())
            + Segmented::segment_count(self.entries.len()))
    }
}

fn ring_frame(_site: u8) -> Result<DmaPage, Error> {
    #[cfg(feature = "graphics-tests")]
    crate::graphics_tests::bootstrap_failure(_site)?;
    DmaPage::alloc()
}

pub fn probe(function: Function) -> Result<(), Error> {
    let pci = virtio_pci::discover(function, 16)?;
    if !pci.config.base.is_multiple_of(4) {
        return Err(Error::Invalid);
    }
    function.write_word(4, (function.word(4) & !4) | 2);
    let common = pci.common;
    common.w8(20, 0);
    let deadline = clock::monotonic_ns()?
        .checked_add(DEADLINE_NS)
        .ok_or(Error::Timeout)?;
    while common.r8(20) != 0 {
        if clock::monotonic_ns()? >= deadline {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    common.w8(20, 3);
    virtio_pci::negotiate_direct_dma(function, common, |_| Ok(0))?;
    common.w16(22, 0);
    let queue_size = common.r16(24).min((PAGE / 16) as u16);
    if queue_size < 2 || !queue_size.is_power_of_two() {
        return Err(Error::Unsupported);
    }
    let notify_offset = u64::from(common.r16(30)) * u64::from(pci.notify_multiplier);
    if notify_offset + 2 > pci.notify.len {
        return Err(Error::Invalid);
    }
    let port = Port {
        pci,
        descriptors: ring_frame(1)?,
        available: ring_frame(2)?,
        used: ring_frame(3)?,
        message: ring_frame(4)?,
        queue_size,
        notify_offset,
        next: 0,
        fence_id: 0,
    };
    #[cfg(feature = "graphics-tests")]
    crate::graphics_tests::bootstrap_failure(5)?;
    let mut prepared = Owned::new(Prepared {
        next: None,
        function,
        port: Some(port),
    })?;
    let mut pending = PENDING.lock();
    prepared.next = pending.take();
    *pending = Some(prepared);
    Ok(())
}

/// Report whether at least one adapter registered successfully.
pub fn activate() -> bool {
    let mut list = PENDING.lock().take();
    let mut ordered = None;
    while let Some(mut head) = list {
        list = head.next.take();
        head.next = ordered;
        ordered = Some(head);
    }
    let mut list = ordered;
    let mut registered = false;
    while let Some(mut head) = list {
        list = head.next.take();
        let function = head.function;
        let port = head.port.take().unwrap();
        match crate::graphics::activate(function, port) {
            Ok(()) => registered = true,
            Err(error) => {
                crate::klog::public!("GRAPHICS PCI {:06x} omitted: {:?}", function.0, error)
            }
        }
    }
    registered
}

impl Port {
    pub fn queue_size(&self) -> u16 {
        self.queue_size
    }

    pub fn configure(&self) -> Result<(), Error> {
        let common = self.pci.common;
        common.w16(22, 0);
        common.w16(24, self.queue_size);
        common.w16(26, 0);
        common.w16(16, 0);
        if common.r16(26) != 0 || common.r16(16) != 0 {
            return Err(Error::Unsupported);
        }
        virtio_pci::enable_split_queue(common, &self.descriptors, &self.available, &self.used);
        Ok(())
    }

    pub fn enable(&self, function: Function, vector: usize) {
        let msix = self.pci.msix;
        for i in 0..msix.len / 16 {
            msix.w32(i * 16 + 12, 1);
        }
        let apic = crate::arch::by_index(0).apic;
        msix.w32(0, 0xfee00000 | (apic << 12));
        msix.w32(4, 0);
        msix.w32(8, vector as u32);
        let cap = self.pci.msix_cap + 2;
        function.write_word(cap, (function.word(cap) | 0x8000) & !0x4000);
        function.write_word(4, function.word(4) | 0x406);
        fence(Ordering::SeqCst);
        self.pci.common.w8(20, 15);
        crate::system_reports::platform::msix(vector, apic, function.0, "virtio-gpu");
        virtio_pci::queue_interrupt_mask(msix, vector, false);
    }

    pub fn healthy(&self) -> bool {
        self.pci.common.r8(20) & 0xcf == 15
    }

    pub fn reset(&self, function: Function, adapter: &Adapter, vector: usize) -> bool {
        virtio_pci::queue_interrupt_mask(self.pci.msix, vector, true);
        self.pci.common.w8(20, 0);
        let clear = || {
            #[cfg(feature = "graphics-tests")]
            if adapter.fixture_fault() == 2 {
                return false;
            }
            self.pci.common.r8(20) == 0
        };
        let reset = if clear() {
            true
        } else {
            adapter.wait_device(DEADLINE_NS, clear).is_ok()
        };
        // Disable bus mastering even when the device never acknowledged reset.
        function.write_word(4, function.word(4) & !4);
        reset
    }

    pub fn changed(config: Region) -> bool {
        config.r32(0) & DISPLAY_EVENT != 0
    }

    pub fn query(&mut self, adapter: &Adapter) -> Result<Option<Mode>, i64> {
        self.pci.config.w32(4, DISPLAY_EVENT);
        let count = self.pci.config.r32(8);
        if !(1..=SCANOUTS as u32).contains(&count) {
            return Err(-5);
        }
        let response = self.command(adapter, 0x100, &[], None, DISPLAY_INFO, None)?;
        for (scanout, entry) in response[HEADER..]
            .as_chunks::<24>()
            .0
            .iter()
            .take(count as usize)
            .enumerate()
        {
            if word(entry, 16) == 1
                && let Some(mode) = Mode::new(scanout as u32, word(entry, 8), word(entry, 12))
            {
                return Ok(Some(mode));
            }
        }
        Ok(None)
    }

    pub fn create(
        &mut self,
        adapter: &Adapter,
        mode: Mode,
        image: &Image,
        generation: u64,
    ) -> Result<(), i64> {
        // Resource ID 1 is local to this adapter. Reuse follows fenced retirement.
        self.command(
            adapter,
            0x101,
            &[1, FORMAT_BGRX, mode.width, mode.height],
            None,
            NO_DATA,
            Some(Submission::Acquire(generation)),
        )?;
        self.command(
            adapter,
            0x106,
            &[1, image.entry_count],
            Some(&image.entries),
            NO_DATA,
            None,
        )?;
        self.upload(adapter, mode, None, None)?;
        let [x, y, w, h] = mode.rect();
        self.simple(adapter, 0x103, &[x, y, w, h, mode.scanout, 1])
    }

    pub fn upload(
        &mut self,
        adapter: &Adapter,
        mode: Mode,
        check: Option<Submission>,
        damage: Option<Damage>,
    ) -> Result<(), i64> {
        let [x, y, w, h] = damage.map_or_else(|| mode.rect(), |d| d.rect);
        let offset = damage.map_or(0, Damage::offset) as u64;
        self.command(
            adapter,
            0x105,
            &[x, y, w, h, offset as u32, (offset >> 32) as u32, 1, 0],
            None,
            NO_DATA,
            check,
        )
        .map(|_| ())
    }

    pub fn flush(
        &mut self,
        adapter: &Adapter,
        mode: Mode,
        check: Submission,
        damage: Option<Damage>,
    ) -> Result<(), i64> {
        let [x, y, w, h] = damage.map_or_else(|| mode.rect(), |d| d.rect);
        self.command(
            adapter,
            0x104,
            &[x, y, w, h, 1, 0],
            None,
            NO_DATA,
            Some(check),
        )
        .map(|_| ())
    }

    pub fn release(&mut self, adapter: &Adapter, mode: Mode) -> Result<(), i64> {
        self.simple(adapter, 0x103, &[0, 0, 0, 0, mode.scanout, 0])?;
        self.simple(adapter, 0x107, &[1, 0])?;
        self.simple(adapter, 0x102, &[1, 0])
    }

    fn simple(&mut self, adapter: &Adapter, op: u32, args: &[u32]) -> Result<(), i64> {
        self.command(adapter, op, args, None, NO_DATA, None)
            .map(|_| ())
    }

    fn command(
        &mut self,
        adapter: &Adapter,
        op: u32,
        args: &[u32],
        entries: Option<&Segmented>,
        expected: u32,
        check: Option<Submission>,
    ) -> Result<[u8; DISPLAY_REPLY], i64> {
        if !self.healthy() {
            return Err(-19);
        }
        self.fence_id = self.fence_id.checked_add(1).ok_or(-5)?;
        let expected_len = if expected == DISPLAY_INFO {
            DISPLAY_REPLY
        } else {
            HEADER
        };
        let payload = self.message.ptr::<u8>();
        let msg_address = self.message.physical().value();
        let old = self.next;
        let new = old.wrapping_add(1);
        // SAFETY: the previous command completed with a valid fence. The single
        // owner initializes this chain, with writable response in its own range.
        // Entries remain pinned, read-only DMA until completion or proven reset.
        unsafe {
            payload.write_bytes(0, RESPONSE_OFFSET + expected_len);
            payload.cast::<u32>().write(op);
            payload.add(4).cast::<u32>().write(1);
            payload.add(8).cast::<u64>().write(self.fence_id);
            for (i, &arg) in args.iter().enumerate() {
                payload.add(HEADER + 4 * i).cast::<u32>().write(arg);
            }
            self.descriptor(0, msg_address, HEADER + 4 * args.len(), false);
            let mut index = 1;
            if let Some(entries) = entries {
                let mut segments = entries.segments();
                while let Some((address, segment)) = segments.next_with_physical() {
                    self.descriptor(index, address, segment.len(), false);
                    index += 1;
                }
            }
            self.descriptor(
                index,
                msg_address + RESPONSE_OFFSET as u64,
                expected_len,
                true,
            );
            let avail = self.available.ptr::<u16>();
            avail
                .add(2 + usize::from(old % self.queue_size))
                .write_volatile(0);
        }
        adapter.publish(check, || {
            fence(Ordering::Release);
            // SAFETY: all chain contents are funded and ready. The worker is
            // the sole producer and the queue remains pinned through DMA.
            unsafe { self.available.ptr::<u16>().add(1).write_volatile(new) };
            fence(Ordering::SeqCst);
            self.pci.notify.w16(self.notify_offset, 0);
        })?;
        #[cfg(feature = "graphics-tests")]
        if op == 0x105 {
            if matches!(check, Some(Submission::Present { .. })) {
                adapter.fixture_present_submitted();
            }
            crate::graphics_tests::pause(crate::graphics_tests::UPLOAD);
        }
        let used_index = || {
            #[cfg(feature = "graphics-tests")]
            if op == 0x105 && adapter.fixture_fault() == 2 {
                return old;
            }
            // SAFETY: device-owned used index in the pinned coherent DMA ring.
            unsafe { self.used.ptr::<u16>().add(1).read_volatile() }
        };
        adapter.wait_device(DEADLINE_NS, || used_index() != old || !self.healthy())?;
        if !self.healthy() {
            return Err(-19);
        }
        if used_index() != new {
            return Err(-5);
        }
        fence(Ordering::Acquire);
        let mut response = [0; DISPLAY_REPLY];
        // SAFETY: acquire joins the device's used publication, pinning all
        // storage; copy only bytes within the advertised response descriptor.
        unsafe {
            let elem = self
                .used
                .ptr::<u32>()
                .add(1 + 2 * usize::from(old % self.queue_size));
            let length = elem.add(1).read_volatile();
            #[cfg(feature = "graphics-tests")]
            let length = if op == 0x105 && adapter.fixture_fault() == 1 {
                0
            } else {
                length
            };
            if elem.read_volatile() != 0 || length != expected_len as u32 {
                return Err(-5);
            }
            for (i, byte) in response[..expected_len].iter_mut().enumerate() {
                *byte = payload.add(RESPONSE_OFFSET + i).read_volatile();
            }
        }
        if word(&response, 0) != expected
            || word(&response, 4) != 1
            || u64::from_le_bytes(response[8..16].try_into().unwrap()) != self.fence_id
        {
            return Err(-5);
        }
        self.next = new;
        Ok(response)
    }

    /// # Safety
    /// Sole queue owner with no outstanding device access to this descriptor.
    unsafe fn descriptor(&self, index: u16, address: u64, len: usize, response: bool) {
        assert!(index < self.queue_size);
        // SAFETY: queue size and chain construction bound the descriptor index.
        unsafe {
            let d = self.descriptors.ptr::<u64>().add(2 * usize::from(index));
            d.write(address);
            d.add(1).write(
                len as u64
                    | if response {
                        2 << 32
                    } else {
                        (1 << 32) | (u64::from(index + 1) << 48)
                    },
            );
        }
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
