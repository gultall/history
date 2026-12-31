//! C adapter. Path and policy arguments are borrowed for the call only.
use super::{Buffer, Personal, Result, Settings, push, save_override};
use core::{
    ffi::{CStr, c_char, c_void},
    slice,
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    gultall_syscall::exit_status(1)
}

#[repr(C)]
struct Policy {
    home: *const u8,
    home_bytes: usize,
    keys: *const *const c_char,
    key_count: usize,
}

unsafe fn with_policy<T>(
    policy: Option<&Policy>,
    body: impl FnOnce(Option<Personal<'_>>) -> Result<T>,
) -> Result<T> {
    let Some(policy) = policy else {
        return body(None);
    };
    if policy.home.is_null() || (policy.keys.is_null() && policy.key_count != 0) {
        return Err(-22);
    }
    // SAFETY: the C API requires a readable counted home range and key array.
    let home = unsafe { slice::from_raw_parts(policy.home, policy.home_bytes) };
    let mut keys = Buffer::new();
    if policy.key_count != 0 {
        // SAFETY: the C caller keeps key_count entries live for this call.
        for &key in unsafe { slice::from_raw_parts(policy.keys, policy.key_count) } {
            if key.is_null() {
                return Err(-22);
            }
            // SAFETY: every entry is a live NUL-terminated C string.
            let key = unsafe { CStr::from_ptr(key) }.to_str().map_err(|_| -22)?;
            push(&mut keys, key)?;
        }
    }
    body(Some(Personal { home, keys: &keys }))
}

type Consumer = extern "C" fn(*mut c_void, *const u8, usize) -> i64;

// SAFETY: see settings.h for the C caller's pointer and callback contract.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_settings_load(
    name: *const c_char,
    policy: *const Policy,
    consumer: Option<Consumer>,
    context: *mut c_void,
) -> i64 {
    let Some(consumer) = consumer.filter(|_| !name.is_null()) else {
        return -22;
    };
    // SAFETY: name is a live C string. A non-null policy is a live descriptor.
    let (name, policy) = unsafe { (CStr::from_ptr(name), policy.as_ref()) };
    // SAFETY: the descriptor's counted ranges stay alive through the call.
    let json = unsafe {
        with_policy(policy, |personal| {
            Settings::load(name.to_bytes(), personal)?.json()
        })
    };
    match json {
        Ok(json) => consumer(context, json.as_bytes().as_ptr(), json.as_bytes().len()),
        Err(error) => error,
    }
}

// SAFETY: see settings.h for the C caller's pointer contract.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_settings_save_override(
    name: *const c_char,
    policy: *const Policy,
    key: *const c_char,
    value: *const u8,
    value_bytes: usize,
) -> i64 {
    if name.is_null() || policy.is_null() || key.is_null() || (value.is_null() && value_bytes != 0)
    {
        return -22;
    }
    // SAFETY: C strings, policy, and any supplied counted value are live.
    let (name, policy, key, value) = unsafe {
        (
            CStr::from_ptr(name),
            &*policy,
            CStr::from_ptr(key),
            (!value.is_null()).then(|| slice::from_raw_parts(value, value_bytes)),
        )
    };
    let Ok(key) = key.to_str() else {
        return -22;
    };
    // SAFETY: the descriptor's counted ranges stay alive through the call.
    match unsafe {
        with_policy(Some(policy), |personal| {
            save_override(name.to_bytes(), personal.ok_or(-22)?, key, value)
        })
    } {
        Ok(()) => 0,
        Err(error) => error,
    }
}

/// Format a Unix instant in the selected machine timezone.
/// The caller supplies non-null, disjoint writable storage for `output`
/// (`capacity` bytes) and `fallback`; neither needs to be initialized.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_timezone_format(
    utc: i64,
    output: *mut u8,
    capacity: usize,
    fallback: *mut bool,
) -> i64 {
    if output.is_null() || fallback.is_null() {
        return -22;
    }
    let zone = match super::timezone::Zone::load() {
        Ok(zone) => zone,
        Err(error) => return error,
    };
    let Some(local) = zone.at(utc) else {
        return -34;
    };
    // SAFETY: the caller supplies non-null, disjoint writable storage for
    // `output` (`capacity` bytes) and `fallback`.
    unsafe {
        super::timezone::format_to_raw(
            &local,
            zone.id.as_str(),
            zone.fallback,
            output,
            capacity,
            fallback,
        )
    }
}

/// Convert a supplied Unix instant into the system's local calendar date.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_timezone_date(utc: i64, calendar: *mut [u32; 3]) -> i64 {
    if calendar.is_null() {
        return -22;
    }
    let zone = match super::timezone::Zone::load() {
        Ok(zone) => zone,
        Err(error) => return error,
    };
    let Some(local) = zone.at(utc) else {
        return -34;
    };
    let [year, month, day, ..] = local.fields;
    // SAFETY: the C caller supplies three exclusive, resident output words.
    unsafe { calendar.write([year, month, day]) };
    0
}
