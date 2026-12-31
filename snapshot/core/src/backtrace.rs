//! Bounded x86-64 frame-pointer stack walker for emergency panic diagnostics.
//! Validates alignment, stack bounds, strict forward progress, and kernel code
//! return addresses before dereferencing any frame or emitting a caller.

/// Maximum number of return addresses emitted in one emergency panic trace.
pub const MAX_FRAMES: usize = 16;

/// Validated address bounds for the active stack and kernel executable text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub stack_lo: u64,
    pub stack_hi: u64,
    pub text_start: u64,
    pub text_end: u64,
}

/// Reason the emergency frame walk terminated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    End,
    FrameLimit,
    Unaligned,
    OutOfBounds,
    NonMonotonic,
    InvalidReturn,
}

impl StopReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::End => "end",
            Self::FrameLimit => "frame-limit",
            Self::Unaligned => "rejected-unaligned",
            Self::OutOfBounds => "rejected-out-of-bounds",
            Self::NonMonotonic => "rejected-non-monotonic",
            Self::InvalidReturn => "rejected-invalid-return",
        }
    }
}

/// Outcome of a bounded emergency frame walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkResult {
    pub count: usize,
    pub stop: StopReason,
    pub last_fp: u64,
    pub rejected_addr: u64,
}

/// Walk up to `out.len()` frame records starting at `fp` on a descending stack
/// whose current stack pointer is `rsp`.
///
/// `read_frame(fp)` is invoked only after `fp` is proven 8-byte aligned,
/// within `[bounds.stack_lo, bounds.stack_hi]` with room for a 16-byte frame
/// record (`fp..fp + 16`), and strictly advancing (`fp >= rsp` initially,
/// `fp >= prev_fp + 16` thereafter). Those checks establish address bounds, not
/// Rust value initialization; callers reading live stack memory must use a
/// reader whose contract covers arbitrary bytes in a mapped extent. It returns
/// `(saved_rbp, return_address)`.
pub fn walk(
    bounds: Bounds,
    rsp: u64,
    mut fp: u64,
    out: &mut [u64],
    mut read_frame: impl FnMut(u64) -> (u64, u64),
) -> WalkResult {
    let mut min_fp = rsp.max(bounds.stack_lo);
    let mut count = 0usize;
    let mut last_fp = fp;
    loop {
        if fp == 0 {
            return WalkResult {
                count,
                stop: StopReason::End,
                last_fp,
                rejected_addr: 0,
            };
        }
        if count >= out.len() {
            return WalkResult {
                count,
                stop: StopReason::FrameLimit,
                last_fp: fp,
                rejected_addr: 0,
            };
        }
        if fp & 7 != 0 {
            return WalkResult {
                count,
                stop: StopReason::Unaligned,
                last_fp: fp,
                rejected_addr: fp,
            };
        }
        let Some(end) = fp.checked_add(16) else {
            return WalkResult {
                count,
                stop: StopReason::OutOfBounds,
                last_fp: fp,
                rejected_addr: fp,
            };
        };
        if fp < bounds.stack_lo || end > bounds.stack_hi {
            return WalkResult {
                count,
                stop: StopReason::OutOfBounds,
                last_fp: fp,
                rejected_addr: fp,
            };
        }
        if fp < min_fp {
            return WalkResult {
                count,
                stop: StopReason::NonMonotonic,
                last_fp: fp,
                rejected_addr: fp,
            };
        }
        let (next_fp, ret) = read_frame(fp);
        last_fp = fp;
        if ret == 0 {
            return WalkResult {
                count,
                stop: StopReason::End,
                last_fp,
                rejected_addr: 0,
            };
        }
        if ret < bounds.text_start || ret >= bounds.text_end {
            return WalkResult {
                count,
                stop: StopReason::InvalidReturn,
                last_fp,
                rejected_addr: ret,
            };
        }
        out[count] = ret;
        count += 1;
        min_fp = end;
        fp = next_fp;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: Bounds = Bounds {
        stack_lo: 0xffff_c000_0000_1000,
        stack_hi: 0xffff_c000_0000_5000,
        text_start: 0xffff_ffff_8000_1000,
        text_end: 0xffff_ffff_8010_0000,
    };

    #[test]
    fn walks_valid_chain_to_zero_terminator() {
        let mut stack = [0u64; 256];
        let base = BOUNDS.stack_lo;
        // Frame 0 at +0x40 -> frame 1 at +0x80 -> frame 2 at +0xc0 -> 0
        stack[0x40 / 8] = base + 0x80;
        stack[0x40 / 8 + 1] = BOUNDS.text_start + 0x100;
        stack[0x80 / 8] = base + 0xc0;
        stack[0x80 / 8 + 1] = BOUNDS.text_start + 0x200;
        stack[0xc0 / 8] = 0;
        stack[0xc0 / 8 + 1] = BOUNDS.text_start + 0x300;

        let mut out = [0u64; MAX_FRAMES];
        let res = walk(BOUNDS, base + 0x20, base + 0x40, &mut out, |fp| {
            let idx = ((fp - base) / 8) as usize;
            (stack[idx], stack[idx + 1])
        });
        assert_eq!(res.stop, StopReason::End);
        assert_eq!(res.count, 3);
        assert_eq!(
            &out[..3],
            &[
                BOUNDS.text_start + 0x100,
                BOUNDS.text_start + 0x200,
                BOUNDS.text_start + 0x300,
            ]
        );
    }

    #[test]
    fn stops_at_frame_limit_without_extra_reads() {
        let base = BOUNDS.stack_lo;
        let mut reads = 0usize;
        let mut out = [0u64; 4];
        let res = walk(BOUNDS, base, base + 0x20, &mut out, |fp| {
            reads += 1;
            (fp + 0x20, BOUNDS.text_start + 0x10 * reads as u64)
        });
        assert_eq!(res.stop, StopReason::FrameLimit);
        assert_eq!(res.count, 4);
        assert_eq!(reads, 4);
    }

    #[test]
    fn rejects_unaligned_out_of_bounds_cyclic_and_non_kernel_frames() {
        let base = BOUNDS.stack_lo;
        let mut out = [0u64; MAX_FRAMES];

        // Unaligned initial frame pointer: reader must never be called.
        let res = walk(BOUNDS, base, base + 0x24, &mut out, |_| {
            panic!("must not dereference unaligned frame");
        });
        assert_eq!(res.stop, StopReason::Unaligned);
        assert_eq!(res.count, 0);
        assert_eq!(res.rejected_addr, base + 0x24);

        // Out-of-bounds frame pointer (partially past stack_hi): must not read.
        let res = walk(BOUNDS, base, BOUNDS.stack_hi - 8, &mut out, |_| {
            panic!("must not dereference out-of-bounds frame");
        });
        assert_eq!(res.stop, StopReason::OutOfBounds);
        assert_eq!(res.count, 0);

        // Self-cycle (non-monotonic): accepts first frame, rejects second before reading it.
        let mut calls = 0usize;
        let res = walk(BOUNDS, base, base + 0x40, &mut out, |fp| {
            calls += 1;
            assert_eq!(calls, 1);
            (fp, BOUNDS.text_start + 0x42)
        });
        assert_eq!(res.stop, StopReason::NonMonotonic);
        assert_eq!(res.count, 1);
        assert_eq!(res.rejected_addr, base + 0x40);

        // Non-kernel return address: stops without recording the invalid IP.
        let res = walk(BOUNDS, base, base + 0x40, &mut out, |fp| {
            (fp + 0x20, 0x0000_0000_0040_1234)
        });
        assert_eq!(res.stop, StopReason::InvalidReturn);
        assert_eq!(res.count, 0);
        assert_eq!(res.rejected_addr, 0x0000_0000_0040_1234);
    }

    #[test]
    fn rejects_aligned_in_stack_non_frame_after_valid_frame() {
        let mut stack = [0u64; 256];
        let base = BOUNDS.stack_lo;
        // Valid frame 0 at +0x40 redirects its saved RBP to an aligned,
        // strictly advancing in-stack non-frame at +0x80 containing an
        // invalid return address.
        stack[0x40 / 8] = base + 0x80;
        stack[0x40 / 8 + 1] = BOUNDS.text_start + 0x100;
        stack[0x80 / 8] = base + 0xc0;
        stack[0x80 / 8 + 1] = 0x0000_0000_0040_1234;

        let mut reads = 0usize;
        let mut out = [0u64; MAX_FRAMES];
        let res = walk(BOUNDS, base + 0x20, base + 0x40, &mut out, |fp| {
            reads += 1;
            let idx = ((fp - base) / 8) as usize;
            (stack[idx], stack[idx + 1])
        });
        assert_eq!(reads, 2);
        assert_eq!(res.stop, StopReason::InvalidReturn);
        assert_eq!(res.count, 1);
        assert_eq!(out[0], BOUNDS.text_start + 0x100);
        assert_eq!(res.rejected_addr, 0x0000_0000_0040_1234);
    }
}
