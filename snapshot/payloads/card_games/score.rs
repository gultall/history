use crate::{
    desktop::{Result, status},
    fs,
};
use gultall_syscall as p;

const LEADERS: usize = 5;

pub(super) struct Scores {
    pub(super) best: [Option<u32>; LEADERS],
    largest_first: bool,
}

impl Scores {
    pub(super) fn new(largest_first: bool) -> Self {
        Self {
            best: [None; LEADERS],
            largest_first,
        }
    }

    pub(super) fn offer(&mut self, score: u32) {
        let at = self.best.iter().position(|&other| {
            other.is_none_or(|old| {
                if self.largest_first {
                    score > old
                } else {
                    score < old
                }
            })
        });
        if let Some(index) = at {
            self.best.copy_within(index..LEADERS - 1, index + 1);
            self.best[index] = Some(score);
        }
    }

    pub(super) fn load(&mut self, path: &[u8]) -> Result<()> {
        let handle = match fs::open(path, p::FS_REGULAR, p::FS_READ | p::FS_METADATA, None) {
            Ok(handle) => handle,
            Err(-2) => return Ok(()),
            Err(error) => return Err(error),
        };
        let end = usize::try_from(fs::stat(&handle)?.bytes).map_err(|_| -75)?;
        if !end.is_multiple_of(size_of::<u32>()) {
            return Err(-74);
        }
        // Read only the prefix present when opening the score list; another
        // process can append independently while these records are read.
        let mut bytes = [0; 512];
        let mut offset = 0;
        let mut used = 0;
        let mut scores = Self::new(self.largest_first);
        while offset < end {
            let limit = (end - offset).min(bytes.len() - used);
            let count = fs::read(&handle, offset, &mut bytes[used..used + limit])?;
            if count == 0 {
                return Err(-5);
            }
            offset += count;
            used += count;
            let (records, remainder) = bytes[..used].as_chunks::<4>();
            for &score in records {
                scores.offer(u32::from_le_bytes(score));
            }
            let rest = remainder.len();
            bytes.copy_within(used - rest..used, 0);
            used = rest;
        }
        debug_assert_eq!(used, 0);
        *self = scores;
        Ok(())
    }
}

pub(super) fn record(path: &[u8], score: u32) -> Result<()> {
    let handle = fs::open(path, p::FS_CREATE | p::FS_APPEND, p::FS_WRITE, None)?;
    let bytes = score.to_le_bytes();
    let d = p::FsIoDesc {
        size: size_of::<p::FsIoDesc>() as u64,
        version: 1,
        flags: 0,
        handle: handle.0,
        offset: 0,
        buffer: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    };
    // SAFETY: initialized descriptor and the four resident input bytes live through the call.
    // This single staged append cannot interleave with another game's append.
    if status(unsafe { p::fs_write(&d as *const _ as u64) })? != bytes.len() as u64 {
        return Err(-5);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn score_order_changes_per_game_and_retains_the_five_leaders() {
    let mut lower = Scores::new(false);
    let mut higher = Scores::new(true);
    for score in [3, 8, 6, 5, 1, 9, 7, 2, 4] {
        lower.offer(score);
        higher.offer(score);
    }
    assert_eq!(lower.best, [1, 2, 3, 4, 5].map(Some));
    assert_eq!(higher.best, [9, 8, 7, 6, 5].map(Some));
}
