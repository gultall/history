//! Boot-lifetime PS/2 LED transport, independent of layout/lock-toggle policy.
//! One coalescing desired mask; no caller references or update allocations.
//! The caller serializes requests, replies and poll, writes returned bytes before
//! releasing that serialization, and delivers all unconsumed bytes to its decoder.
const DEADLINE_NS: u64 = 500_000_000;
const ATTEMPTS: u8 = 3;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Timeout,
    ResendLimit,
    Device(u8),
}
#[derive(Clone, Copy)]
enum Phase {
    Idle,
    Send {
        byte: u8,
        parameter: bool,
        attempts: u8,
        deadline: u64,
    },
    Wait {
        byte: u8,
        parameter: bool,
        attempts: u8,
        deadline: u64,
    },
}
pub struct Leds {
    desired: Option<u8>,
    applied: Option<u8>,
    target: u8,
    phase: Phase,
    failure: Option<Failure>,
}
impl Default for Leds {
    fn default() -> Self {
        Self::new()
    }
}
impl Leds {
    pub const fn new() -> Self {
        Self {
            desired: None,
            applied: None,
            target: 0,
            phase: Phase::Idle,
            failure: None,
        }
    }
    /// Native mask: Num bit 0, Caps bit 1. Caller validates all other bits.
    /// False means commands have been permanently disabled after a fault.
    pub fn request(&mut self, mask: u8) -> bool {
        if self.failure.is_some() {
            return false;
        }
        self.desired = Some(mask);
        true
    }
    pub fn busy(&self) -> bool {
        self.failure.is_none()
            && (!matches!(self.phase, Phase::Idle) || self.desired != self.applied)
    }
    /// Last fully ACKed native mask, for transport diagnostics only.
    pub fn applied(&self) -> Option<u8> {
        self.applied
    }
    /// A keyboard wire reset discards transport state but preserves the seat's
    /// requested lamps, which the normal worker reapplies after recovery.
    pub fn restart(&mut self) {
        let desired = self.desired;
        *self = Self::new();
        self.desired = desired;
    }
    pub fn failure(&self) -> Option<Failure> {
        self.failure
    }
    fn send(&mut self, byte: u8, parameter: bool, attempts: u8, now: u64) {
        self.phase = Phase::Send {
            byte,
            parameter,
            attempts,
            deadline: now.saturating_add(DEADLINE_NS),
        };
    }
    fn fail(&mut self, reason: Failure) {
        self.failure = Some(reason);
        self.phase = Phase::Idle;
    }
    /// Call only after draining captured input. Never spins on controller busy.
    /// Each byte, including a resend, has a 500ms send/ACK deadline. Ambiguous
    /// timeout disables further commands until reboot; late replies are filtered.
    pub fn poll(&mut self, now: u64, writable: bool) -> Option<u8> {
        if !self.busy() {
            return None;
        }
        if matches!(self.phase, Phase::Idle) {
            self.target = self.desired.unwrap();
            self.send(0xed, false, 0, now);
        }
        match self.phase {
            Phase::Send { deadline, .. } | Phase::Wait { deadline, .. } if now >= deadline => {
                self.fail(Failure::Timeout);
                None
            }
            Phase::Send {
                byte,
                parameter,
                attempts,
                deadline,
            } if writable => {
                self.phase = Phase::Wait {
                    byte,
                    parameter,
                    attempts: attempts + 1,
                    deadline,
                };
                Some(byte)
            }
            _ => None,
        }
    }
    /// ACK/RESEND are always transport bytes, even if late or unsolicited.
    /// Scan bytes may interleave at any boundary, including after E0/E1 prefixes.
    pub fn reply(&mut self, byte: u8, now: u64) -> bool {
        let control = matches!(byte, 0xfa | 0xfe | 0xfc | 0xfd);
        if let Phase::Wait {
            byte: sent,
            parameter,
            attempts,
            deadline,
        } = self.phase
        {
            if now >= deadline {
                self.fail(Failure::Timeout);
            } else {
                match byte {
                    0xfa if parameter => {
                        self.applied = Some(self.target);
                        self.phase = Phase::Idle;
                    }
                    0xfa => self.send((self.target & 3) << 1, true, 0, now),
                    0xfe if attempts < ATTEMPTS => self.send(sent, parameter, attempts, now),
                    0xfe => self.fail(Failure::ResendLimit),
                    0 | 0xff | 0xfc | 0xfd => self.fail(Failure::Device(byte)),
                    _ => {}
                }
            }
        }
        control || matches!(byte, 0 | 0xff)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks_coalescing_and_interleaved_scan() {
        let mut l = Leds::new();
        assert!(!l.busy());
        assert!(l.request(1));
        assert_eq!(l.poll(0, true), Some(0xed));
        assert!(l.request(2)); // this transaction still completes Num, then Caps
        assert!(!l.reply(0xe0, 1));
        assert!(l.reply(0xfa, 2));
        assert!(!l.reply(0x1d, 3));
        assert_eq!(l.poll(4, true), Some(2));
        assert!(l.reply(0xfa, 5));
        assert_eq!(l.poll(6, true), Some(0xed));
        assert!(l.reply(0xfa, 7));
        assert_eq!(l.poll(8, true), Some(4));
        assert!(l.reply(0xfa, 9));
        assert!(!l.busy());
        assert!(l.request(2));
        assert_eq!(l.poll(10, true), None);
        for mask in [0, 3] {
            assert!(l.request(mask));
            assert_eq!(l.poll(11, true), Some(0xed));
            assert!(l.reply(0xfa, 12));
            assert_eq!(l.poll(13, true), Some(mask << 1));
            assert!(l.reply(0xfa, 14));
        }
    }
    #[test]
    fn resend_each_byte_and_limit() {
        let mut l = Leds::new();
        l.request(3);
        assert_eq!(l.poll(0, true), Some(0xed));
        l.reply(0xfe, 1);
        assert_eq!(l.poll(2, true), Some(0xed));
        l.reply(0xfa, 3);
        assert_eq!(l.poll(4, true), Some(6));
        for n in [5, 7] {
            l.reply(0xfe, n);
            assert_eq!(l.poll(n + 1, true), Some(6));
        }
        l.reply(0xfe, 9);
        assert_eq!(l.failure(), Some(Failure::ResendLimit));
        assert!(!l.request(0));
        assert!(!l.busy());
    }
    #[test]
    fn timeout_busy_ack_late_reply_and_input_survive() {
        for writable in [false, true] {
            let mut l = Leds::new();
            l.request(0);
            assert_eq!(
                l.poll(0, writable),
                if writable { Some(0xed) } else { None }
            );
            assert_eq!(l.poll(DEADLINE_NS, true), None);
            assert_eq!(l.failure(), Some(Failure::Timeout));
            assert!(l.reply(0xfa, DEADLINE_NS + 1));
            assert!(!l.reply(0x1e, DEADLINE_NS + 2));
            assert!(!l.request(3));
        }
        let mut l = Leds::new();
        l.request(0);
        l.poll(0, true);
        l.reply(0xfa, DEADLINE_NS);
        assert_eq!(l.failure(), Some(Failure::Timeout));
        assert_eq!(l.poll(DEADLINE_NS + 1, true), None);
    }
    #[test]
    fn parameter_ack_deadline_and_command_resend_limit() {
        let mut l = Leds::new();
        l.request(1);
        l.request(3); // superseded before a transaction starts
        assert_eq!(l.poll(0, true), Some(0xed));
        l.reply(0xfa, 1);
        assert_eq!(l.poll(2, true), Some(6));
        assert_eq!(l.poll(DEADLINE_NS + 1, true), None);
        assert_eq!(l.failure(), Some(Failure::Timeout));
        assert!(l.reply(0xfa, DEADLINE_NS + 2));
        assert_eq!(l.applied(), None);
        let mut l = Leds::new();
        l.request(0);
        for n in 0..3 {
            assert_eq!(l.poll(n * 2, true), Some(0xed));
            assert!(l.reply(0xfe, n * 2 + 1));
        }
        assert_eq!(l.failure(), Some(Failure::ResendLimit));
    }
    #[test]
    fn errors_and_decoder_prefix_preservation() {
        for byte in [0, 0xff, 0xfc, 0xfd] {
            let mut l = Leds::new();
            l.request(0);
            l.poll(0, true);
            assert!(l.reply(byte, 1));
            assert_eq!(l.failure(), Some(Failure::Device(byte)));
            assert!(!l.reply(0x1e, 2));
        }
        let mut l = Leds::new();
        l.request(0);
        l.poll(0, true);
        let mut d = crate::ps2::Decoder::new();
        let mut keys = [None; 2];
        let mut count = 0;
        for byte in [0xe0, 0xfa, 0x1d, 0xe0, 0xfe, 0x9d] {
            if !l.reply(byte, 1)
                && let Some(key) = d.feed(byte)
            {
                keys[count] = Some(key);
                count += 1;
            }
        }
        assert_eq!(keys, [Some((97, true)), Some((97, false))]);
    }
}
