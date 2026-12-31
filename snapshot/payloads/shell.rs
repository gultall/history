#![cfg_attr(not(test), no_std)]

#[path = "lib/buffer.rs"]
mod buffer;
#[path = "shell/capture.rs"]
mod capture;
#[path = "shell/completion.rs"]
mod completion;
mod desktop;
#[allow(dead_code)] // Terminal owns the client half.
mod terminal_directory;
desktop::entry!(directory_entry, directory_worker);
extern "C" fn directory_worker(channel: u64) -> ! {
    terminal_directory::serve(channel, cwd)
}
#[path = "shell/directory.rs"]
mod directory;
#[path = "shell/glob.rs"]
mod glob;
#[path = "shell/history.rs"]
mod history;
#[path = "shell/input.rs"]
mod input;
#[path = "shell/language.rs"]
mod language;
#[path = "shell/pipeline.rs"]
mod pipeline;
#[path = "shell/prompt.rs"]
mod prompt;
#[path = "shell/script.rs"]
mod script;
#[path = "shell/session.rs"]
mod session;

use buffer::Buffer;
use desktop::{Handle, Result, status};
use gultall_syscall as p;

fn reserve<T>(buffer: &mut Buffer<T>, extra: usize) -> Result<()> {
    let needed = buffer.len().checked_add(extra).ok_or(-12)?;
    if needed > buffer.capacity() {
        #[cfg(test)]
        if GROWTH_BUDGET.with(|budget| match budget.get() {
            Some(0) => true,
            Some(n) => {
                budget.set(Some(n - 1));
                false
            }
            None => false,
        }) {
            return Err(-12);
        }
        buffer.reserve(needed.max(buffer.capacity().saturating_mul(2)))?;
    }
    Ok(())
}

fn push<T>(buffer: &mut Buffer<T>, item: T) -> Result<()> {
    reserve(buffer, 1)?;
    buffer.push(item);
    Ok(())
}

fn extend(buffer: &mut Buffer<u8>, bytes: &[u8]) -> Result<()> {
    reserve(buffer, bytes.len())?;
    for &byte in bytes {
        buffer.push(byte);
    }
    Ok(())
}

fn copy(bytes: &[u8]) -> Result<Buffer<u8>> {
    let mut out = Buffer::new();
    extend(&mut out, bytes)?;
    Ok(out)
}

fn write(bytes: &[u8]) -> Result<()> {
    write_to(bytes, false)
}

fn diagnose(bytes: &[u8]) -> Result<()> {
    write_to(bytes, true)
}

fn write_to(mut bytes: &[u8], diagnostic: bool) -> Result<()> {
    while !bytes.is_empty() {
        let address = bytes.as_ptr() as u64;
        let length = bytes.len() as u64;
        // SAFETY: this immutable interval stays mapped through the synchronous call.
        let count = status(unsafe {
            if diagnostic {
                p::standard_io(2, address, length)
            } else {
                p::console_write(address, length)
            }
        })? as usize;
        if count == 0 || count > bytes.len() {
            return Err(-5);
        }
        bytes = &bytes[count..];
    }
    Ok(())
}

fn digits(mut number: u64, out: &mut [u8; 20]) -> &[u8] {
    let mut at = out.len();
    loop {
        at -= 1;
        out[at] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            return &out[at..];
        }
    }
}

#[path = "lib/native_error.rs"]
mod native_error;

fn diagnostic_prefix(program: &[u8], operand: Option<&[u8]>) -> Result<()> {
    diagnose(program)?;
    diagnose(b": ")?;
    if let Some(operand) = operand {
        diagnose(operand)?;
        diagnose(b": ")?;
    }
    Ok(())
}

fn report_reason(program: &[u8], operand: Option<&[u8]>, reason: &[u8]) -> u32 {
    let _ = (|| {
        diagnostic_prefix(program, operand)?;
        diagnose(reason)?;
        diagnose(b"\n")
    })();
    1
}

fn report(program: &[u8], detail: &[u8], code: i64) -> u32 {
    let _ = (|| {
        diagnostic_prefix(program, Some(detail))?;
        diagnose(b"error ")?;
        if code < 0 {
            diagnose(b"-")?;
        }
        let magnitude = code.unsigned_abs();
        diagnose(digits(magnitude, &mut [0; 20]))?;
        diagnose(b": ")?;
        diagnose(native_error::reason(code).as_bytes())?;
        diagnose(b"\n")
    })();
    1
}

fn open(path: &[u8], flags: u64, rights: u64) -> Result<Handle> {
    let call = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights,
    };
    // SAFETY: counted immutable path and local descriptor remain live through open.
    Handle::new(unsafe { p::fs_open(&call as *const _ as u64) })
}

fn chdir(path: &[u8]) -> Result<()> {
    let call = p::FsPathDesc {
        size: 40,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    };
    // SAFETY: counted immutable path and local descriptor remain live through chdir.
    status(unsafe { p::fs_chdir(&call as *const _ as u64) }).map(|_| ())
}

fn cwd() -> Result<Buffer<u8>> {
    let mut out = Buffer::new();
    let mut requested = 256;
    loop {
        reserve(&mut out, requested)?;
        for _ in 0..out.capacity() {
            out.push(0);
        }
        let call = p::FsBufferDesc {
            size: 40,
            version: 1,
            flags: 0,
            buffer: out.as_mut_ptr() as u64,
            capacity: out.len() as u64,
        };
        // SAFETY: initialized exclusive output mapping and local descriptor.
        let result = unsafe { p::fs_getcwd(&call as *const _ as u64) };
        if result == -34 {
            requested = out.capacity().checked_mul(2).ok_or(-12)?;
            out.clear();
        } else {
            out.truncate_bytes(status(result)? as usize);
            return Ok(out);
        }
    }
}

/// # Safety
/// Called once by the native CRT with an immutable kernel startup record and its
/// resident argument, environment, console, and grant arrays.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // Keep the evaluator and spawn descriptors on a managed stack with
    // room for the editor, script and capture call paths.
    const SHELL_STACK: u64 = 32 * 1024;
    let worker = desktop::thread_with_stack(shell_entry, startup as *const _ as u64, SHELL_STACK);
    let result = worker.and_then(|worker| {
        // SAFETY: worker owns its arguments until completion and this handle
        // remains pinned for join. The startup mapping outlives both threads.
        status(unsafe { p::thread_join(worker.0) })
    });
    result.unwrap_or_else(|code| u64::from(report(b"shell", b"evaluator thread", code))) as i32
}

desktop::entry!(shell_entry, shell_worker);

extern "C" fn shell_worker(startup: u64) -> ! {
    // SAFETY: the original CRT entry supplies a live read-only startup mapping.
    let status = unsafe { run(&*(startup as *const p::Startup)) };
    // SAFETY: the evaluator's buffers and handles have dropped before exit.
    unsafe { p::thread_exit(status as u64) }
}

unsafe fn run(startup: &p::Startup) -> i32 {
    // SAFETY: the CRT pins the argument array, including its sentinel, and strings.
    let argv = unsafe { startup_arguments(startup) };
    match argv {
        Ok(argv) => {
            // SAFETY: pipeline decoding borrows the pinned startup environment.
            if let Some(result) = unsafe { pipeline::invocation(startup, &argv) } {
                return result.unwrap_or_else(|code| report(b"shell", b"pipeline", code)) as i32;
            }
            // SAFETY: the startup record pins all data borrowed by capture.
            if let Some(result) = unsafe { capture::invocation(startup, &argv) } {
                return result.unwrap_or_else(|code| report(b"shell", b"command substitution", code))
                    as i32;
            }
            if argv.get(1).copied() == Some(b"-c") {
                let Some(source) = argv.get(2).copied() else {
                    report_reason(b"shell", None, b"-c requires a command string");
                    return 2;
                };
                let positional = if argv.len() > 3 {
                    &argv[3..]
                } else {
                    &argv[..1]
                };
                // SAFETY: the command and positional arguments borrow the pinned startup record.
                let result = unsafe { session::Session::new(startup, positional, true) }
                    .and_then(|(mut session, _)| script::commands(source, &mut session));
                return result.unwrap_or_else(|code| report(b"shell", b"-c", code)) as i32;
            }
            let run = argv.get(1).copied() == Some(b"--run");
            if run && argv.len() < 4 {
                report_reason(
                    b"shell",
                    None,
                    b"--run requires DIRECTORY PROGRAM [ARG ...]",
                );
                return 2;
            }
            let path = argv.get(1).copied().filter(|_| !run);
            let args = if path.is_some() {
                &argv[1..]
            } else {
                &argv[..]
            };
            // SAFETY: the CRT supplies the complete startup mapping.
            let result = unsafe { session::Session::new(startup, args, path.is_some()) }.and_then(
                |(mut session, input)| {
                    if let Some(path) = path {
                        script::run(path, &mut session)
                    } else {
                        let _directory =
                            terminal_directory::Service::start(startup, chdir, directory_entry)
                                .ok();
                        if run {
                            session.run_initial(argv[2], &argv[3..])?;
                        }
                        let mut prompt = prompt::Prompt::load(session.home());
                        input::run(input.ok_or(-22)?, &mut session, &mut prompt, !run)
                    }
                },
            );
            result.unwrap_or_else(|code| {
                report(b"shell", path.unwrap_or(b"console startup or input"), code)
            }) as i32
        }
        Err(code) => report(b"shell", b"argument import", code) as i32,
    }
}

/// The CRT supplies resident argument pointers and NUL-terminated strings.
unsafe fn startup_arguments(startup: &p::Startup) -> Result<Buffer<&[u8]>> {
    let mut args = Buffer::new();
    let count = startup.argc as usize;
    if count != 0 {
        // SAFETY: nonempty validated kernel argument array.
        let pointers = unsafe {
            core::slice::from_raw_parts(startup.argv as *const *const core::ffi::c_char, count)
        };
        reserve(&mut args, count)?;
        for &pointer in pointers {
            // SAFETY: every entry is a NUL-terminated startup string.
            args.push(unsafe { core::ffi::CStr::from_ptr(pointer) }.to_bytes());
        }
    }
    Ok(args)
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    p::exit_status(1)
}

#[cfg(test)]
std::thread_local! {
    static GROWTH_BUDGET: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
}

#[cfg(test)]
fn growth_budget<T>(remaining: usize, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<usize>);
    impl Drop for Reset {
        fn drop(&mut self) {
            GROWTH_BUDGET.set(self.0);
        }
    }
    let _reset = Reset(GROWTH_BUDGET.replace(Some(remaining)));
    run()
}
