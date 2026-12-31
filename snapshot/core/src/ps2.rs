//! Translated set-2 (set-1 wire codes) keyboard decoder. No text/layout policy.
//! Fake shift bytes in Print Screen sequences are ignored. Pause is momentary.
#[derive(Default)]
pub struct Decoder {
    extended: bool,
    pause: usize,
}
impl Decoder {
    pub const fn new() -> Self {
        Self {
            extended: false,
            pause: 0,
        }
    }
    /// One complete native key transition, or an incomplete/unsupported sequence.
    /// After transport loss, discard partial codes and invalidate the source's
    /// observed keys before feeding bytes from a new wire boundary.
    pub fn feed(&mut self, byte: u8) -> Option<(u16, bool)> {
        const PAUSE: [u8; 5] = [0x1d, 0x45, 0xe1, 0x9d, 0xc5];
        if self.pause != 0 {
            if byte != PAUSE[self.pause - 1] {
                self.pause = 0;
                return None;
            }
            self.pause += 1;
            if self.pause == 6 {
                self.pause = 0;
                return Some((119, true));
            }
            return None;
        }
        if byte == 0xe1 {
            self.extended = false;
            self.pause = 1;
            return None;
        }
        if byte == 0xe0 {
            self.extended = true;
            return None;
        }
        let extended = core::mem::replace(&mut self.extended, false);
        let code = byte & 0x7f;
        let key = if extended {
            match code {
                0x1c => 96,
                0x1d => 97,
                0x35 => 98,
                0x37 => 99,
                0x38 => 100,
                0x47 => 102,
                0x48 => 103,
                0x49 => 104,
                0x4b => 105,
                0x4d => 106,
                0x4f => 107,
                0x50 => 108,
                0x51 => 109,
                0x52 => 110,
                0x53 => 111,
                0x5b => 125,
                0x5c => 126,
                0x5d => 127,
                _ => return None,
            }
        } else {
            match code {
                1..=83 => u16::from(code),
                0x56 => 86,
                0x57 => 87,
                0x58 => 88,
                _ => return None,
            }
        };
        Some((key, byte & 0x80 == 0))
    }
    /// Native key codes this backend can produce (Linux EV_KEY numbering).
    pub fn capabilities() -> [u8; 96] {
        let mut caps = [0; 96];
        for byte in 0..=127 {
            for prefix in [false, true] {
                let mut d = Self::new();
                if prefix {
                    d.feed(0xe0);
                }
                if let Some((key, _)) = d.feed(byte) {
                    caps[key as usize / 8] |= 1 << (key % 8);
                }
            }
        }
        caps[119 / 8] |= 1 << (119 % 8);
        caps
    }
}
/// Funded IRQ-to-worker staging. This bounds latency/storage for one physical
/// transport, not input sources or readers. Loss freezes the current capture.
pub struct Capture {
    bytes: [u8; 64],
    head: usize,
    len: usize,
    aux: bool,
    failure: Option<CaptureFailure>,
}

/// The first failure ends the current capture epoch. Reasons contain no scan data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFailure {
    FifoFull,
    ControllerStatus {
        parity: bool,
        timeout: bool,
    },
    KeyboardError {
        marker: u8,
        status: u8,
        queued: usize,
    },
    PointerFraming,
    SourceReport(crate::Error),
}
/// Rate limit keyboard probes, including successful exchanges immediately
/// followed by another loss. Only a quiet second after success resets the delay.
#[derive(Default)]
pub struct KeyboardRecovery {
    recovered_at: Option<u64>,
    burst: u32,
}
impl KeyboardRecovery {
    pub fn recovered(&mut self, now: u64) {
        self.recovered_at = Some(now);
    }

    /// Returns the elapsed time since success and the delay before this probe.
    pub fn next_probe(&mut self, now: u64) -> (Option<u64>, u64) {
        let elapsed = self.recovered_at.take().map(|t| now.saturating_sub(t));
        if elapsed.is_some_and(|ns| ns >= 1_000_000_000) {
            self.burst = 0;
        }
        let delay = match self.burst {
            0 => 0,
            n => 25_000_000 << (n - 1).min(5),
        };
        self.burst = self.burst.saturating_add(1);
        (elapsed, delay)
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}
impl Capture {
    pub const fn new() -> Self {
        Self::for_port(false)
    }
    pub const fn aux() -> Self {
        Self::for_port(true)
    }
    const fn for_port(aux: bool) -> Self {
        Self {
            bytes: [0; 64],
            head: 0,
            len: 0,
            aux,
            failure: None,
        }
    }
    pub fn failure(&self) -> Option<CaptureFailure> {
        self.failure
    }
    pub fn fail(&mut self, reason: CaptureFailure) {
        self.failure.get_or_insert(reason);
    }
    /// Begin a new capture epoch after the worker has observed the failure.
    pub fn restart(&mut self) {
        self.head = 0;
        self.len = 0;
        self.failure = None;
    }
    /// Caller has already read an OBF byte. Only matching port status enters
    /// this FIFO; zero and FF are valid motion bytes on AUX.
    pub fn push(&mut self, status: u8, byte: u8) {
        if (status & 0x20 != 0) != self.aux || self.failure.is_some() {
            return;
        }
        if status & 0xc0 != 0 {
            self.fail(CaptureFailure::ControllerStatus {
                parity: status & 0x80 != 0,
                timeout: status & 0x40 != 0,
            });
            return;
        }
        if !self.aux && matches!(byte, 0 | 0xff) {
            self.fail(CaptureFailure::KeyboardError {
                marker: byte,
                status,
                queued: self.len,
            });
            return;
        }
        if self.len == self.bytes.len() {
            self.fail(CaptureFailure::FifoFull);
            return;
        }
        self.bytes[(self.head + self.len) % self.bytes.len()] = byte;
        self.len += 1;
    }
    pub fn pending(&self) -> bool {
        self.failure.is_some() || self.len != 0
    }
    pub fn pop(&mut self) -> Option<u8> {
        if self.failure.is_some() || self.len == 0 {
            return None;
        }
        let byte = self.bytes[self.head];
        self.head = (self.head + 1) % self.bytes.len();
        self.len -= 1;
        Some(byte)
    }
}

/// A complete standard three-byte PS/2 packet. Overflow makes the affected
/// movement axis unreliable but does not invalidate the button snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct PointerPacket {
    pub x: i32,
    pub y: i32,
    pub buttons: u8,
}

impl PointerPacket {
    pub fn decode([header, x, y]: [u8; 3]) -> Option<Self> {
        if header & 8 == 0 {
            return None;
        }
        let delta = |byte, sign, overflow| {
            if byte == 0 || header & overflow != 0 {
                0
            } else {
                i32::from(byte) - if header & sign != 0 { 256 } else { 0 }
            }
        };
        Some(Self {
            x: delta(x, 0x10, 0x40),
            y: -delta(y, 0x20, 0x80),
            buttons: header & 7,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aux_classification_and_pointer_packets() {
        let mut aux = Capture::aux();
        aux.push(0xc1, 0xff);
        assert!(!aux.pending());
        aux.push(0x21, 0xff);
        aux.push(0x21, 0);
        assert_eq!(aux.pop(), Some(255));
        assert_eq!(aux.pop(), Some(0));
        aux.push(0xa1, 1);
        assert_eq!(
            aux.failure(),
            Some(CaptureFailure::ControllerStatus {
                parity: true,
                timeout: false,
            })
        );
        assert_eq!(PointerPacket::decode([0, 0, 0]), None);
        assert_eq!(
            PointerPacket::decode([0x1f, 0xff, 3]),
            Some(PointerPacket {
                x: -1,
                y: -3,
                buttons: 7
            })
        );
        assert_eq!(
            PointerPacket::decode([0x6a, 40, 0]),
            Some(PointerPacket {
                x: 0,
                y: 0,
                buttons: 2
            })
        );
        assert_eq!(PointerPacket::decode([0x28, 1, 254]).unwrap().y, 2);
    }
    #[test]
    fn capture_exhaustion_aux_errors_and_fifo() {
        let mut q = Capture::new();
        q.push(0xe1, 0xff); // AUX parity error is not keyboard data/loss.
        assert_eq!(q.failure(), None);
        assert_eq!(q.pop(), None);
        for _ in 0..4 {
            for b in 1..=64 {
                q.push(1, b);
            }
            for b in 1..=64 {
                assert_eq!(q.pop(), Some(b));
            }
        }
        for _ in 0..64 {
            q.push(1, 30);
        }
        q.push(1, 31);
        assert_eq!(q.failure(), Some(CaptureFailure::FifoFull));
        q.fail(CaptureFailure::SourceReport(crate::Error::Invalid));
        q.push(0xc1, 0xff);
        assert_eq!(q.failure(), Some(CaptureFailure::FifoFull));
        assert_eq!(q.pop(), None);
        q.restart();
        assert!(!q.pending());
        q.push(1, 31);
        assert_eq!(q.pop(), Some(31));
        assert_eq!(q.pop(), None);
        for (status, byte, expected) in [
            (
                0x81,
                30,
                CaptureFailure::ControllerStatus {
                    parity: true,
                    timeout: false,
                },
            ),
            (
                0x41,
                30,
                CaptureFailure::ControllerStatus {
                    parity: false,
                    timeout: true,
                },
            ),
            (
                0xc1,
                30,
                CaptureFailure::ControllerStatus {
                    parity: true,
                    timeout: true,
                },
            ),
            (
                1,
                0,
                CaptureFailure::KeyboardError {
                    marker: 0,
                    status: 1,
                    queued: 0,
                },
            ),
            (
                1,
                255,
                CaptureFailure::KeyboardError {
                    marker: 255,
                    status: 1,
                    queued: 0,
                },
            ),
        ] {
            let mut q = Capture::new();
            q.push(status, byte);
            assert_eq!(q.failure(), Some(expected));
            assert_eq!(q.pop(), None);
        }
    }
    #[test]
    fn keyboard_error_burst_preserves_first_marker_and_recovers() {
        let mut q = Capture::new();
        let mut recovery = KeyboardRecovery::default();
        let mut now = 0;
        for (index, marker) in [0, 255, 0, 255, 0, 255, 0, 255].into_iter().enumerate() {
            q.push(1, 0xe0);
            q.push(0x15, marker);
            q.push(1, !marker);
            assert_eq!(
                q.failure(),
                Some(CaptureFailure::KeyboardError {
                    marker,
                    status: 0x15,
                    queued: 1,
                })
            );
            assert_eq!(q.pop(), None);
            let (elapsed, delay) = recovery.next_probe(now);
            assert_eq!(elapsed, (index != 0).then_some(432_000_000));
            assert_eq!(
                delay,
                [0, 25, 50, 100, 200, 400, 800, 800][index] * 1_000_000
            );
            q.restart();
            now += delay;
            recovery.recovered(now);
            now += 432_000_000;
        }
        q.push(1, 30);
        assert_eq!(q.pop(), Some(30));
        assert_eq!(recovery.next_probe(now + 568_000_000).1, 0);
        // Time spent in failed exchanges does not count as quiet input.
        assert_eq!(recovery.next_probe(now + 2_000_000_000), (None, 25_000_000));
    }

    #[test]
    fn transitions_extended_printscreen_pause() {
        let mut d = Decoder::new();
        assert_eq!(d.feed(0x1e), Some((30, true)));
        assert_eq!(d.feed(0x9e), Some((30, false)));
        for (seq, key, down) in [
            (&[0xe0, 0x1d][..], 97, true),
            (&[0xe0, 0x9d][..], 97, false),
            (&[0xe0, 0x2a, 0xe0, 0x37][..], 99, true),
            (&[0xe0, 0xb7, 0xe0, 0xaa][..], 99, false),
            (&[0xe1, 0x1d, 0x45, 0xe1, 0x9d, 0xc5][..], 119, true),
        ] {
            let mut found = None;
            for &b in seq {
                if let Some(e) = d.feed(b) {
                    assert!(found.is_none());
                    found = Some(e);
                }
            }
            assert_eq!(found, Some((key, down)));
        }
        assert_eq!(d.feed(0xe0), None);
        assert_eq!(d.feed(0x2a), None); // fake shift must never stick
        assert_eq!(d.feed(0x2a), Some((42, true)));
        assert_eq!(d.feed(0xaa), Some((42, false)));
        for key in [1, 28, 30, 42, 97, 103, 119, 125] {
            assert_ne!(Decoder::capabilities()[key / 8] & (1 << (key % 8)), 0);
        }
    }
}
