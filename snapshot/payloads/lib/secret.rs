//! Memory clearing for staging buffers that hold credentials.

pub fn erase(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: volatile stores to live, exclusively borrowed bytes.
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
}
