//! Local account verifier. Callers serialize KDF work and keep password bytes
//! on private storage that remains exclusively borrowed until the call returns.

unsafe extern "C" {
    fn gultall_password_hash(
        password: *mut u8,
        length: usize,
        salt: *const u8,
        out: *mut u8,
    ) -> i32;
}

pub use crate::secret::erase;

pub fn salt() -> Result<[u8; 16], i64> {
    use core::arch::x86_64::{__cpuid, _rdrand64_step};
    if __cpuid(1).ecx & (1 << 30) == 0 {
        return Err(-95);
    }
    let mut salt = [0; 16];
    for chunk in salt.as_chunks_mut::<8>().0 {
        let mut value = 0;
        // SAFETY: CPUID advertised RDRAND before execution.
        if !(0..10).any(|_| unsafe { _rdrand64_step(&mut value) } == 1) {
            return Err(-5);
        }
        *chunk = value.to_le_bytes();
    }
    Ok(salt)
}

/// Generate a random RFC 9562 version-4 identifier.
#[allow(dead_code)]
pub fn uuid() -> Result<[u8; 16], i64> {
    let mut bytes = salt()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(bytes)
}

pub fn derive(password: &mut [u8], salt: &[u8; 16]) -> Result<[u8; 32], i64> {
    let mut out = [0; 32];
    // SAFETY: counted mutable password and output are disjoint and resident
    // through return. Fixed-size salt is read-only and never retained.
    let status = unsafe {
        gultall_password_hash(
            password.as_mut_ptr(),
            password.len(),
            salt.as_ptr(),
            out.as_mut_ptr(),
        )
    };
    if status == 0 {
        Ok(out)
    } else {
        Err(i64::from(status))
    }
}

// Used by the verifier probe before init's sign-in loop is linked.
#[allow(dead_code)]
pub fn verify(password: &mut [u8], salt: &[u8; 16], expected: &[u8; 32]) -> Result<bool, i64> {
    let mut actual = derive(password, salt)?;
    let mut difference = 0;
    for (byte, expected) in actual.iter().zip(expected) {
        // SAFETY: the volatile read is from the initialized output array.
        // Every byte is read before a decision so there is no early mismatch.
        difference |= unsafe { core::ptr::read_volatile(byte) } ^ expected;
    }
    erase(&mut actual);
    Ok(difference == 0)
}
