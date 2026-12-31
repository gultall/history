//! Bounded text staging for one hosted-console FIFO position.
//! The containing seat condition serializes all access. The placeholder's
//! sequence and timestamp belong to the logical transfer, including if canceled.

pub(super) const KIND: u16 = 0x101;
pub(super) const BEGIN: u16 = 1;
pub(super) const SCALAR: u16 = 2;
pub(super) const END: u16 = 3;
pub(super) const CANCEL: u16 = 4;
pub(crate) const CHUNK_BYTES: usize = 64;

pub(super) fn valid_scalar(scalar: char, allow_breaks: bool) -> bool {
    match scalar {
        '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}' => allow_breaks,
        other => !other.is_control(),
    }
}

pub(super) struct Paste {
    pub(super) sequence: u64,
    pub(super) total: u64,
    pub(super) accepted: u64,
    pub(super) allow_breaks: bool,
    pub(super) started: bool,
    finished: bool,
    head: usize,
    len: usize,
    scalars: [char; CHUNK_BYTES],
}

impl Paste {
    pub(super) fn new(sequence: u64, total: u64, allow_breaks: bool) -> Self {
        Self {
            sequence,
            total,
            accepted: 0,
            allow_breaks,
            started: false,
            finished: false,
            head: 0,
            len: 0,
            scalars: ['\0'; CHUNK_BYTES],
        }
    }

    pub(super) fn append(&mut self, text: &str) -> Result<bool, i64> {
        if self.finished || text.len() as u64 > self.total - self.accepted {
            return Err(-22);
        }
        if text
            .chars()
            .any(|scalar| !valid_scalar(scalar, self.allow_breaks))
        {
            return Err(-22);
        }
        if text.chars().count() > self.scalars.len() - self.len {
            return Ok(false);
        }
        for scalar in text.chars() {
            self.scalars[(self.head + self.len) % self.scalars.len()] = scalar;
            self.len += 1;
        }
        self.accepted += text.len() as u64;
        Ok(true)
    }

    pub(super) fn finish(&mut self) -> Result<(), i64> {
        if self.finished || self.accepted != self.total {
            return Err(-22);
        }
        self.finished = true;
        Ok(())
    }

    pub(super) fn front(&self) -> Option<(u16, i32)> {
        if !self.started {
            Some((BEGIN, 0))
        } else if self.len != 0 {
            Some((SCALAR, self.scalars[self.head] as i32))
        } else if self.finished {
            Some((END, 0))
        } else {
            None
        }
    }

    pub(super) fn pop(&mut self, code: u16) {
        if code == BEGIN {
            self.started = true;
        } else {
            debug_assert_eq!(code, SCALAR);
            self.scalars[self.head] = '\0';
            self.head = (self.head + 1) % self.scalars.len();
            self.len -= 1;
        }
    }
}
