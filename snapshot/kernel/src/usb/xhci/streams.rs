//! Linear xHCI stream arrays and polling of a bounded batch on one USB slot.
use super::*;
use crate::usb::{bot, uas};

const RINGS: usize = 1 + 3 * uas::DEPTH;
// One DMA page holds the Command ring and one ring per streamed pipe and
// tag. Each ring has 31 TD entries and a Link TRB, but only one TD per tag
// (and at most DEPTH command TDs) can be outstanding.
const RING_ENTRIES: usize = 32;
const ARRAY_BYTES: usize = 16 * uas::STREAM_CONTEXTS;
const IU_STRIDE: usize = uas::COMMAND_BYTES + uas::STATUS_BYTES;
const _: () = assert!(RINGS * RING_ENTRIES <= ENTRIES);
const _: () = assert!(uas::DEPTH * IU_STRIDE <= PAGE as usize);

struct Ring {
    cursor: usize,
    cycle: bool,
}

impl Ring {
    const fn new() -> Self {
        Self {
            cursor: 0,
            cycle: true,
        }
    }

    fn submit(&mut self, page: &Page, ring: usize, transfer: Trb) -> u64 {
        let base = ring * RING_ENTRIES;
        let start = page.device_addr() + (base * TRB_BYTES) as u64;
        let last = super::super::ownership::submit_ring(
            &mut self.cursor,
            &mut self.cycle,
            RING_ENTRIES,
            &[transfer],
            |trb| trb.control,
            |chained| Trb {
                parameter: start,
                ..link(page, chained)
            },
            |index, cycle, trb| write_trb(page, base + index, cycle, trb),
        );
        start + (last * TRB_BYTES) as u64
    }
}

pub(super) struct Resources {
    rings: Page,
    arrays: Page,
    iu: Page,
    data: [Page; uas::DEPTH],
    producer: [Ring; RINGS],
}

impl Resources {
    pub(super) fn fund(domain: &mut Domain) -> Result<Self, Error> {
        Ok(Self {
            rings: domain.page(Access::Read)?,
            arrays: domain.page(Access::ReadWrite)?,
            iu: domain.page(Access::ReadWrite)?,
            data: [
                domain.page(Access::ReadWrite)?,
                domain.page(Access::ReadWrite)?,
            ],
            producer: core::array::from_fn(|_| Ring::new()),
        })
    }

    pub(super) fn reset(&mut self) {
        // SAFETY: the caller has completed Disable Slot before reusing any
        // storage. No transfer or stream array DMA remains in flight.
        unsafe {
            self.rings.cpu_ptr::<u8>().write_bytes(0, PAGE as usize);
            self.arrays.cpu_ptr::<u8>().write_bytes(0, PAGE as usize);
        }
        self.producer = core::array::from_fn(|_| Ring::new());
    }

    fn configure_arrays(&self) {
        for pipe in 1..4 {
            for index in 0..uas::DEPTH {
                let ring = ring_index(pipe, index);
                let pointer = self.rings.device_addr() + (ring * RING_ENTRIES * TRB_BYTES) as u64;
                let offset = (pipe - 1) * ARRAY_BYTES + (index + 1) * 16;
                // SAFETY: this is a private, aligned, unconfigured context.
                // SCT=1 references a primary transfer ring and DCS=1.
                unsafe {
                    self.arrays
                        .cpu_ptr::<u8>()
                        .add(offset)
                        .cast::<u64>()
                        .write(pointer | 3)
                };
            }
        }
    }

    fn submit(&mut self, pipe: usize, index: usize, address: u64, length: usize) -> Transfer {
        let ring = ring_index(pipe, index);
        let trb = self.producer[ring].submit(
            &self.rings,
            ring,
            Trb {
                parameter: address,
                status: length as u32,
                // Normal TRB, interrupt on completion and short packet.
                control: (1 << 10) | (1 << 5) | (1 << 2),
            },
        );
        Transfer {
            trb,
            length,
            actual: None,
        }
    }
}

const fn ring_index(pipe: usize, index: usize) -> usize {
    if pipe == 0 {
        0
    } else {
        1 + (pipe - 1) * uas::DEPTH + index
    }
}

impl Controller {
    pub(in crate::usb) fn configure_uas(
        &mut self,
        slot: u8,
        link: Link,
        interface: uas::Interface,
    ) -> Result<(), Error> {
        self.control_no_data(slot, [0, 9, interface.configuration, 0, 0, 0, 0, 0])?;
        let resources = self.slot(slot).uas.as_deref().ok_or(Error::Unsupported)?;
        resources.configure_arrays();
        let words = self.layout.context_words;
        let input = self.input.cpu_ptr::<u32>();
        let entries = interface.pipes.iter().map(|pipe| pipe.dci).max().unwrap();
        let add = interface
            .pipes
            .iter()
            .fold(1, |mask, pipe| mask | (1 << pipe.dci));
        // SAFETY: the preceding control transfer has completed; the private
        // input context contains one slot and at most 31 endpoint contexts.
        unsafe {
            input.write_bytes(0, PAGE as usize / 4);
            input.add(1).write_volatile(add);
            link.write_context(input.add(words), entries, None);
            for (index, endpoint) in interface.pipes.into_iter().enumerate() {
                let ep = input.add((usize::from(endpoint.dci) + 1) * words);
                let kind = if endpoint.dci & 1 == 0 { 2 } else { 6 };
                let pointer = if index == 0 {
                    resources.rings.device_addr() | 1
                } else {
                    // MaxPStreams=1 (four entries), LSA=1. Index zero and
                    // the unused stream context stay invalid.
                    ep.write_volatile((1 << 10) | (1 << 15));
                    resources.arrays.device_addr() + ((index - 1) * ARRAY_BYTES) as u64
                };
                ep.add(1).write_volatile(
                    (u32::from(endpoint.packet) << 16)
                        | (u32::from(endpoint.burst) << 8)
                        | (kind << 3)
                        | (3 << 1),
                );
                ep.add(2).write_volatile(pointer as u32);
                ep.add(3).write_volatile((pointer >> 32) as u32);
                ep.add(4).write_volatile(PAGE as u32);
            }
        }
        self.command(Trb {
            parameter: self.input.device_addr(),
            status: 0,
            control: (u32::from(slot) << 24) | (12 << 10),
        })?;
        if interface.alternate != 0 {
            self.control_no_data(
                slot,
                [1, 11, interface.alternate, 0, interface.number, 0, 0, 0],
            )?;
        }
        Ok(())
    }
}

pub(in crate::usb) struct Request<'a> {
    pub(in crate::usb) cdb: &'a [u8],
    pub(in crate::usb) data: bot::Data<'a>,
}

#[derive(Clone, Copy)]
struct Transfer {
    trb: u64,
    length: usize,
    actual: Option<usize>,
}

struct Pending {
    transfers: [Option<Transfer>; 4],
}

impl Pending {
    fn done(&self) -> bool {
        self.transfers
            .iter()
            .flatten()
            .all(|transfer| transfer.actual.is_some())
    }

    fn complete(&mut self, pipe: usize, event: Trb) -> Option<Result<(), Error>> {
        let transfer = self.transfers[pipe].as_mut()?;
        if event.parameter != transfer.trb {
            return None;
        }
        let residue = (event.status & 0x00ff_ffff) as usize;
        let valid = match event.status >> 24 {
            1 => residue == 0,
            13 => matches!(pipe, 1 | 2) && residue != 0,
            _ => false,
        };
        if !valid || transfer.actual.is_some() || residue > transfer.length {
            return Some(Err(Error::Invalid));
        }
        transfer.actual = Some(transfer.length - residue);
        Some(Ok(()))
    }
}

impl Pipe<'_> {
    pub(super) fn uas_single(
        &mut self,
        interface: uas::Interface,
        cdb: &[u8],
        data: bot::Data<'_>,
    ) -> Result<(bot::Status, Option<bot::Sense>), Error> {
        self.exchange_uas(interface, &mut [Request { cdb, data }])
    }

    pub(in crate::usb) fn uas_batch(
        &mut self,
        requests: &mut [Request<'_>],
    ) -> Result<(), bot::CommandError> {
        let super::super::class::Binding::Uas(interface) = self.binding else {
            unreachable!("streamed batch requires a UAS binding");
        };
        self.exchange_uas(interface, requests)
            .map_err(bot::CommandError::Transport)?
            .0
            .passed()
    }

    // The controller gate is held until all command, status and data TDs
    // complete. A transport error leaves its slot quarantined for the caller
    // to Disable Slot (or revoke the DMA domain) before any reuse.
    fn exchange_uas(
        &mut self,
        interface: uas::Interface,
        requests: &mut [Request<'_>],
    ) -> Result<(bot::Status, Option<bot::Sense>), Error> {
        if requests.is_empty() || requests.len() > uas::DEPTH {
            return Err(Error::Invalid);
        }
        let mut commands = [[0; uas::COMMAND_BYTES]; uas::DEPTH];
        for (index, request) in requests.iter().enumerate() {
            commands[index] = uas::command((index + 1) as u16, request.cdb)?;
            if !matches!(request.data, bot::Data::None)
                && !(1..=PAGE as usize).contains(&request.data.len())
            {
                return Err(Error::Invalid);
            }
        }
        let resources = self.host.slot_mut(self.slot).uas.as_deref_mut().unwrap();
        let mut pending: [Pending; uas::DEPTH] = core::array::from_fn(|_| Pending {
            transfers: [None; 4],
        });
        for (index, request) in requests.iter().enumerate() {
            let iu = index * IU_STRIDE;
            // SAFETY: no command from the previous batch owns this buffer.
            unsafe {
                resources
                    .iu
                    .cpu_ptr::<u8>()
                    .add(iu)
                    .copy_from_nonoverlapping(commands[index].as_ptr(), uas::COMMAND_BYTES);
            }
            let base = resources.iu.device_addr() + iu as u64;
            let data = resources.data[index].device_addr();
            let transfers = &mut pending[index].transfers;
            transfers[0] = Some(resources.submit(0, index, base, uas::COMMAND_BYTES));
            transfers[1] = Some(resources.submit(
                1,
                index,
                base + uas::COMMAND_BYTES as u64,
                uas::STATUS_BYTES,
            ));
            match &request.data {
                bot::Data::None => {}
                bot::Data::In(bytes) | bot::Data::InShort(bytes, _) => {
                    transfers[2] = Some(resources.submit(2, index, data, bytes.len()));
                }
                bot::Data::Out(bytes) => {
                    // SAFETY: this tag's data page is exclusive to this
                    // batch and the doorbell has yet to be rung.
                    unsafe {
                        resources.data[index]
                            .cpu_ptr::<u8>()
                            .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                    }
                    transfers[3] = Some(resources.submit(3, index, data, bytes.len()));
                }
            }
        }
        let pending = &mut pending[..requests.len()];
        fence(Ordering::Release);
        let layout = &self.host.layout;
        let doorbell = layout.doorbell + u64::from(self.slot) * 4;
        for (index, command) in pending.iter().enumerate() {
            for pipe in 1..4 {
                if command.transfers[pipe].is_some() {
                    layout.regs.w32(
                        doorbell,
                        ((index as u32 + 1) << 16) | u32::from(interface.pipes[pipe].dci),
                    );
                }
            }
        }
        layout.regs.w32(doorbell, u32::from(interface.pipes[0].dci));

        let mut failure = None;
        wait_until(self.timer, || {
            if !self.host.port_unchanged(self.watch)
                || self.host.layout.regs.r32(self.host.layout.op + 4) & ((1 << 12) | (1 << 2)) != 0
            {
                failure = Some(Error::Invalid);
                return true;
            }
            for _ in 0..ENTRIES {
                let Some(event) = self.host.next_event() else {
                    break;
                };
                #[cfg(not(feature = "qualification"))]
                if self.host.capture_hid(event) {
                    continue;
                }
                if (event.control >> 10) & 63 == PORT_CHANGE {
                    continue;
                }
                let pipe = interface
                    .pipes
                    .iter()
                    .position(|endpoint| (event.control >> 16) & 31 == u32::from(endpoint.dci));
                let result = if (event.control >> 10) & 63 == TRANSFER_COMPLETE
                    && event.control >> 24 == u32::from(self.slot)
                    && let Some(pipe) = pipe
                {
                    pending
                        .iter_mut()
                        .find_map(|entry| entry.complete(pipe, event))
                } else {
                    None
                };
                if let Err(error) = result.unwrap_or(Err(Error::Invalid)) {
                    failure = Some(error);
                    return true;
                }
            }
            pending.iter().all(Pending::done)
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
        let resources = self.host.slot(self.slot).uas.as_deref().unwrap();
        for (index, command) in pending.iter().enumerate() {
            let len = command.transfers[1].unwrap().actual.unwrap();
            let offset = index * IU_STRIDE + uas::COMMAND_BYTES;
            // SAFETY: all TDs in the batch completed and each reported
            // length was bounded by the original buffer size.
            let bytes = unsafe {
                core::slice::from_raw_parts(resources.iu.cpu_ptr::<u8>().add(offset), len)
            };
            let (good, sense) = uas::status(bytes, (index + 1) as u16)?;
            if !good {
                return Ok((bot::Status::Failed, bot::Sense::decode(sense)));
            }
        }
        for (index, (request, command)) in requests.iter_mut().zip(pending.iter()).enumerate() {
            let Some(transfer) = command.transfers[2] else {
                continue;
            };
            let actual = transfer.actual.unwrap();
            let dst = match &mut request.data {
                bot::Data::In(bytes) if actual == bytes.len() => &mut **bytes,
                bot::Data::InShort(bytes, size) => {
                    **size = actual;
                    &mut bytes[..actual]
                }
                _ => return Err(Error::Invalid),
            };
            // SAFETY: the completed IN TD owns this page, its actual length
            // was validated and the destination never aliases DMA memory.
            unsafe {
                resources.data[index]
                    .cpu_ptr::<u8>()
                    .copy_to_nonoverlapping(dst.as_mut_ptr(), actual);
            }
        }
        static REPORTED_OVERLAP: AtomicBool = AtomicBool::new(false);
        if requests.len() > 1 && !REPORTED_OVERLAP.swap(true, Ordering::Relaxed) {
            crate::klog::public!("USB UAS: completed two overlapping tagged commands");
        }
        Ok((bot::Status::Passed, None))
    }
}
