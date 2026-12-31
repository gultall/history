//! USB boot keyboard and relative mouse interfaces on the native xHCI host.
use super::xhci::{Endpoint, Port};
use crate::input::{Registration, Source};
use gultall_core::{
    Error,
    usb_hid::{Decoder, Kind, MouseLayout, MouseReport},
};

#[derive(Clone, Copy)]
pub(super) struct Interface {
    pub number: u8,
    pub kind: Kind,
    pub endpoint: Endpoint,
    pub interval: u8,
    pub report_length: u16,
}

#[derive(Clone, Copy)]
pub(super) struct Interfaces {
    pub configuration: u8,
    pub entries: [Option<Interface>; 2],
    pub mouse: Option<MouseLayout>,
}

pub(super) fn interfaces(config: &[u8], low: bool, full: bool) -> Result<Interfaces, Error> {
    // The class dispatcher already validated the configuration descriptor list.
    let mut current = None;
    let mut entries: [Option<Interface>; 2] = [None; 2];
    let mut report_length = 0;
    let mut bytes = &config[9..];
    while !bytes.is_empty() {
        let (descriptor, rest) = bytes.split_at(usize::from(bytes[0]));
        bytes = rest;
        match descriptor[1] {
            4 => {
                report_length = 0;
                current = match descriptor[3..8] {
                    [0, _, 3, 1, 1] => Some((descriptor[2], Kind::Keyboard)),
                    [0, _, 3, 1, 2] => Some((descriptor[2], Kind::Mouse)),
                    _ => None,
                };
            }
            0x21 if current.is_some() && descriptor.len() >= 6 => {
                let (descriptors, rem) = descriptor[6..].as_chunks::<3>();
                if rem.is_empty() && descriptors.len() == usize::from(descriptor[5]) {
                    report_length = descriptors
                        .iter()
                        .find_map(|&[kind, lo, hi]| {
                            (kind == 0x22).then_some(u16::from_le_bytes([lo, hi]))
                        })
                        .unwrap_or(0);
                    for interface in entries.iter_mut().flatten() {
                        if current.is_some_and(|(number, _)| number == interface.number) {
                            interface.report_length = report_length;
                        }
                    }
                }
            }
            5 if descriptor.len() >= 7 && descriptor[2] & 0x80 != 0 => {
                let Some((number, kind)) = current else {
                    continue;
                };
                let address = descriptor[2];
                let packet = u16::from_le_bytes([descriptor[4], descriptor[5]]);
                let interval = match descriptor[6] {
                    n @ 1..=255 if low || full => (u16::from(n) * 8).ilog2() as u8,
                    n @ 1..=16 => n - 1,
                    _ => return Err(Error::Invalid),
                };
                let index = usize::from(kind == Kind::Mouse);
                if address & 0x70 != 0
                    || address & 15 == 0
                    || descriptor[3] & 3 != 3
                    || usize::from(packet) < kind.minimum()
                    || packet
                        > if low {
                            8
                        } else {
                            super::xhci::HID_PACKET as u16
                        }
                    || entries[index].is_some()
                    || entries.iter().flatten().any(|entry| {
                        entry.endpoint.dci == (address & 15) * 2 + 1 || entry.number == number
                    })
                {
                    return Err(Error::Unsupported);
                }
                entries[index] = Some(Interface {
                    number,
                    kind,
                    endpoint: Endpoint {
                        dci: (address & 15) * 2 + 1,
                        packet,
                        burst: 0,
                    },
                    interval,
                    report_length,
                });
            }
            _ => {}
        }
    }
    if entries.iter().all(Option::is_none) {
        return Err(Error::Unsupported);
    }
    Ok(Interfaces {
        configuration: config[5],
        entries,
        mouse: None,
    })
}

const MAX_STAT_LOGS: u8 = 8;
const ACTIVE_GAP_LIMIT_NS: u64 = 250_000_000;

/// Bounded per-endpoint delivery, timing and decode counters (never records input contents).
struct ReportStats {
    completions: u64,
    min_len: u16,
    max_len: u16,
    last_len: u16,
    decoded_ok: u64,
    mouse_other: u64,
    malformed: u64,
    id_mismatch: u64,
    report_err: u64,
    capture_loss: u64,
    seat_overflows: u64,
    coalesced: u64,
    max_batch: u16,
    saturated: u64,
    max_gap_us: u64,
    last_active_ns: u64,
    logged: u8,
    next_milestone: u64,
    logged_ok: bool,
    logged_malformed: bool,
    logged_loss: bool,
    logged_overflow: bool,
}

impl ReportStats {
    fn new() -> Self {
        Self {
            completions: 0,
            min_len: u16::MAX,
            max_len: 0,
            last_len: 0,
            decoded_ok: 0,
            mouse_other: 0,
            malformed: 0,
            id_mismatch: 0,
            report_err: 0,
            capture_loss: 0,
            seat_overflows: 0,
            coalesced: 0,
            max_batch: 0,
            saturated: 0,
            max_gap_us: 0,
            last_active_ns: 0,
            logged: 0,
            next_milestone: 1,
            logged_ok: false,
            logged_malformed: false,
            logged_loss: false,
            logged_overflow: false,
        }
    }

    fn note_batch(&mut self, count: usize, saturated: bool, now_ns: u64) {
        let count_u16 = count.min(u16::MAX as usize) as u16;
        self.max_batch = self.max_batch.max(count_u16);
        if saturated {
            self.saturated = self.saturated.saturating_add(1);
        }
        if self.last_active_ns != 0 && now_ns > self.last_active_ns {
            let gap = now_ns - self.last_active_ns;
            if gap <= ACTIVE_GAP_LIMIT_NS {
                self.max_gap_us = self.max_gap_us.max(gap / 1_000);
            }
        }
        self.last_active_ns = now_ns;
    }

    fn length_bounds(&self) -> (u16, u16) {
        if self.completions == 0 {
            (0, 0)
        } else {
            (self.min_len, self.max_len)
        }
    }

    fn should_log(&mut self) -> bool {
        if self.logged >= MAX_STAT_LOGS {
            return false;
        }
        let milestone = self.completions >= self.next_milestone;
        let first_ok = !self.logged_ok && self.decoded_ok > 0;
        let first_malformed = !self.logged_malformed && self.malformed > 0;
        let first_loss = !self.logged_loss && self.capture_loss > 0;
        let first_overflow = !self.logged_overflow && self.seat_overflows > 0;
        if !(milestone || first_ok || first_malformed || first_loss || first_overflow) {
            return false;
        }
        if milestone {
            self.next_milestone = self.next_milestone.saturating_mul(16);
        }
        self.logged_ok |= self.decoded_ok > 0;
        self.logged_malformed |= self.malformed > 0;
        self.logged_loss |= self.capture_loss > 0;
        self.logged_overflow |= self.seat_overflows > 0;
        self.logged += 1;
        true
    }
}

/// The hot-plug worker owns this registration. Drop disconnects the source
/// outside the controller gate, after the worker has stopped delivering reports.
pub(super) struct Device {
    pub port: Port,
    pub endpoint: Endpoint,
    registration: Registration,
    decoder: Decoder,
    kind: Kind,
    mouse: Option<MouseLayout>,
    published: bool,
    stats: ReportStats,
}

impl Device {
    pub fn new(
        port: Port,
        interface: Interface,
        composite: bool,
        mouse: Option<MouseLayout>,
    ) -> Result<Self, Error> {
        let mut caps = interface.kind.caps();
        if let Some(mouse) = mouse {
            caps[0x110 / 8] = mouse.buttons();
        }
        let source = match interface.kind {
            Kind::Keyboard => Source::new(caps),
            Kind::Mouse => Source::pointer(
                caps,
                if mouse.is_some() {
                    gultall_core::input::REL_AXES
                } else {
                    3
                },
            ),
        }?;
        Ok(Self {
            port,
            endpoint: interface.endpoint,
            registration: Registration::prepare_usb(
                port.path,
                if composite { interface.endpoint.dci } else { 0 },
                source,
            )?,
            decoder: Decoder::new(interface.kind),
            kind: interface.kind,
            mouse,
            published: false,
            stats: ReportStats::new(),
        })
    }

    pub fn publish(&mut self) -> Result<(), Error> {
        if !self.published {
            self.registration.publish()?;
            self.published = true;
            crate::klog::public!(
                "USB HID: attached port {} source {}",
                self.port.path,
                self.registration.source.id
            );
        }
        Ok(())
    }

    fn maybe_log_stats(&mut self) {
        if self.stats.should_log() {
            let (min_len, max_len) = self.stats.length_bounds();
            crate::klog::public!(
                "USB HID stats: path={} source={} dci={} n={} len={}..={} last={} ok={} other={} bad={} id_mis={} err={} loss={} seat_ovf={} coal={} max_b={} sat={} max_gap_us={}",
                self.port.path,
                self.registration.source.id,
                self.endpoint.dci,
                self.stats.completions,
                min_len,
                max_len,
                self.stats.last_len,
                self.stats.decoded_ok,
                self.stats.mouse_other,
                self.stats.malformed,
                self.stats.id_mismatch,
                self.stats.report_err,
                self.stats.capture_loss,
                self.stats.seat_overflows,
                self.stats.coalesced,
                self.stats.max_batch,
                self.stats.saturated,
                self.stats.max_gap_us,
            );
        }
    }

    fn deliver_report(&mut self, report: Option<gultall_core::usb_hid::Report>) {
        let Some(report) = report else {
            return;
        };
        let source = &self.registration.source;
        let boundary = source.report_boundary();
        match source.report_at_checked(report.events(), boundary) {
            Ok(overflowed) => {
                if overflowed {
                    self.stats.seat_overflows = self.stats.seat_overflows.saturating_add(1);
                }
            }
            Err(_) => {
                self.stats.report_err = self.stats.report_err.saturating_add(1);
                self.record_capture_loss();
            }
        }
    }

    fn record_capture_loss(&mut self) {
        self.stats.capture_loss = self.stats.capture_loss.saturating_add(1);
        self.decoder = Decoder::new(self.kind);
        let _ = self.registration.source.capture_loss();
    }

    /// Deliver a batch of raw interrupt completions drained in one worker tick.
    /// Consecutive pure-motion mouse reports (no button or wheel changes) are
    /// summed within the batch to reduce seat FIFO pressure without dropping
    /// motion or reordering button/wheel events.
    pub fn report_batch(
        &mut self,
        batch: &[([u8; super::xhci::HID_PACKET], usize)],
        saturated: bool,
        now_ns: u64,
    ) {
        if batch.is_empty() {
            return;
        }
        self.stats.note_batch(batch.len(), saturated, now_ns);
        let mut pending_motion: Option<(u8, [i32; 2])> = None;
        for (buf, len) in batch {
            let bytes = &buf[..*len];
            let len_u16 = bytes.len().min(u16::MAX as usize) as u16;
            self.stats.completions = self.stats.completions.saturating_add(1);
            self.stats.min_len = self.stats.min_len.min(len_u16);
            self.stats.max_len = self.stats.max_len.max(len_u16);
            self.stats.last_len = len_u16;

            if self.kind == Kind::Mouse {
                let decoded = match self.mouse {
                    Some(layout) => match layout.decode(bytes) {
                        MouseReport::Mouse { buttons, axes } => {
                            self.stats.decoded_ok = self.stats.decoded_ok.saturating_add(1);
                            Some((buttons, axes))
                        }
                        MouseReport::Other => {
                            self.stats.mouse_other = self.stats.mouse_other.saturating_add(1);
                            self.maybe_log_stats();
                            continue;
                        }
                        MouseReport::Malformed => {
                            self.stats.malformed = self.stats.malformed.saturating_add(1);
                            if layout.id().is_some_and(|id| bytes.first() != Some(&id)) {
                                self.stats.id_mismatch = self.stats.id_mismatch.saturating_add(1);
                            }
                            None
                        }
                    },
                    None => {
                        if bytes.len() >= self.kind.minimum() {
                            self.stats.decoded_ok = self.stats.decoded_ok.saturating_add(1);
                            Some((
                                bytes[0] & 7,
                                [i32::from(bytes[1] as i8), i32::from(bytes[2] as i8), 0],
                            ))
                        } else {
                            self.stats.malformed = self.stats.malformed.saturating_add(1);
                            None
                        }
                    }
                };
                match decoded {
                    Some((buttons, [dx, dy, wheel])) => {
                        let pure_motion = buttons == self.decoder.mouse_buttons() && wheel == 0;
                        if pure_motion {
                            if let Some((_, [sx, sy])) = &mut pending_motion {
                                *sx = sx.saturating_add(dx);
                                *sy = sy.saturating_add(dy);
                                self.stats.coalesced = self.stats.coalesced.saturating_add(1);
                            } else {
                                pending_motion = Some((buttons, [dx, dy]));
                            }
                        } else {
                            if let Some((b, [sx, sy])) = pending_motion.take() {
                                let report = self.decoder.update_mouse(b, [sx, sy, 0]);
                                self.deliver_report(report);
                            }
                            let report = self.decoder.update_mouse(buttons, [dx, dy, wheel]);
                            self.deliver_report(report);
                        }
                    }
                    None => {
                        if let Some((b, [sx, sy])) = pending_motion.take() {
                            let report = self.decoder.update_mouse(b, [sx, sy, 0]);
                            self.deliver_report(report);
                        }
                        self.record_capture_loss();
                    }
                }
                self.maybe_log_stats();
                continue;
            }

            if bytes.len() >= self.kind.minimum() {
                self.stats.decoded_ok = self.stats.decoded_ok.saturating_add(1);
                let report = self.decoder.update(bytes);
                self.deliver_report(report);
            } else {
                self.stats.malformed = self.stats.malformed.saturating_add(1);
                self.record_capture_loss();
            }
            self.maybe_log_stats();
        }
        if let Some((b, [sx, sy])) = pending_motion.take() {
            let report = self.decoder.update_mouse(b, [sx, sy, 0]);
            self.deliver_report(report);
            self.maybe_log_stats();
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if self.published {
            self.registration.retire();
            let (min_len, max_len) = self.stats.length_bounds();
            crate::klog::public!(
                "USB HID: detached port {} source {} dci={} n={} len={}..={} ok={} other={} bad={} id_mis={} err={} loss={} seat_ovf={} coal={} max_b={} sat={} max_gap_us={}",
                self.port.path,
                self.registration.source.id,
                self.endpoint.dci,
                self.stats.completions,
                min_len,
                max_len,
                self.stats.decoded_ok,
                self.stats.mouse_other,
                self.stats.malformed,
                self.stats.id_mismatch,
                self.stats.report_err,
                self.stats.capture_loss,
                self.stats.seat_overflows,
                self.stats.coalesced,
                self.stats.max_batch,
                self.stats.saturated,
                self.stats.max_gap_us,
            );
        }
    }
}
