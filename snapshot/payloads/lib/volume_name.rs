//! Automount naming shared by the session mount service and volume displays.
pub const ROOT: &[u8] = b"/mnt/";
pub const LABEL_MAX: usize = 64;

/// When the plain label is taken, qualify it with the partition name.
pub fn qualified<'a>(label: &'a [u8], device: &'a [u8]) -> [&'a [u8]; 4] {
    [label, b" (", device, b")"]
}
