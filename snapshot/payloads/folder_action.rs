#![no_std]

#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
mod desktop;
#[allow(dead_code)] // The same engine also supplies File Manager preferences and media policy.
mod folder_actions;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[allow(dead_code)] // The command uses only the shared counted-buffer helpers.
mod launcher_descriptor;
#[path = "lib/native_error.rs"]
mod native_error;

use core::fmt::{self, Write};
use desktop::{Handle, Result, argument, entry, path_chars, status};
use folder_actions::{Folder, Quarantine};
use gultall_syscall as p;

struct Output(u64);

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut bytes = text.as_bytes();
        while !bytes.is_empty() {
            // SAFETY: the caller's string remains resident throughout the write.
            let count =
                unsafe { p::standard_io(self.0, bytes.as_ptr() as u64, bytes.len() as u64) };
            if count <= 0 || count as usize > bytes.len() {
                return Err(fmt::Error);
            }
            bytes = &bytes[count as usize..];
        }
        Ok(())
    }
}

fn list(folder: &Folder) -> Result<()> {
    let mut output = Output(1);
    let restriction = match folder.quarantine() {
        Ok(Quarantine::Clear) => writeln!(output, "Quarantine: clear"),
        Ok(Quarantine::Marked) => writeln!(output, "Quarantine: marked (execution denied)"),
        Ok(Quarantine::Unsupported) => writeln!(output, "Quarantine: unsupported"),
        Err(error) => return Err(error),
    };
    restriction.map_err(|_| -5)?;
    for action in folder.actions() {
        for character in path_chars(action.name, true) {
            output.write_char(character).map_err(|_| -5)?;
        }
        if action.default {
            output.write_str(" (default)").map_err(|_| -5)?;
        }
        output.write_char('\n').map_err(|_| -5)?;
    }
    Ok(())
}

const USAGE: &str = "usage: folder-action list PATH\n       folder-action execute --name NAME PATH\n       folder-action execute --default PATH\n";

fn wait(child: Handle) -> Result<i32> {
    let mut result = p::WaitResult::default();
    let desc = p::WaitDesc {
        size: size_of::<p::WaitDesc>() as u64,
        version: 1,
        flags: 0,
        handles: &child.0 as *const _ as u64,
        count: 1,
        deadline_ns: 0,
        result: &mut result as *mut _ as u64,
        reserved: 0,
    };
    // SAFETY: the completion handle and disjoint resident buffers stay live
    // through return. Keep this process in the caller's job until the child ends.
    status(unsafe { p::process_wait(&desc as *const _ as u64) })?;
    Ok(match result.kind {
        p::PROCESS_EXITED | p::PROCESS_TERMINATED => result.status as u8 as i32,
        p::PROCESS_FAULTED => (128 + result.status.min(127)) as i32,
        _ => 1,
    })
}

fn run(startup: &p::Startup) -> i32 {
    // SAFETY: native entry retains the validated startup record and strings.
    let arg = |i| unsafe { argument(startup, i) };
    let (path, select) = match (startup.argc, arg(1), arg(2)) {
        (3, Some(b"list"), Some(path)) => (path, None),
        (4, Some(b"execute"), Some(b"--default")) => (arg(3).unwrap(), Some(None)),
        (5, Some(b"execute"), Some(b"--name")) => (arg(4).unwrap(), Some(arg(3))),
        _ => {
            let _ = Output(2).write_str(USAGE);
            return 2;
        }
    };
    let result = (|| {
        let folder = Folder::open(path)?;
        let Some(name) = select else {
            return list(&folder).map(|()| 0);
        };
        let action = folder
            .actions()
            .find(|action| name.map_or(action.default, |name| action.name == name))
            .ok_or(-2)?;
        let mut env = p::Environment::new();
        // SAFETY: startup and its counted environment remain valid through launch.
        unsafe { env.from_startup(startup) }?;
        wait(folder.launch(action, &env)?)
    })();
    match result {
        Ok(code) => code,
        Err(error) => {
            let description = match error {
                -2 => "folder, action or required file not found",
                -12 => "insufficient memory",
                -13 => "permission or quarantine restriction",
                -21 => "folder manifest is not a regular file",
                -22 => "invalid folder manifest",
                -27 => "folder manifest is too large",
                -116 => "folder or manifest changed; select the action again",
                _ => native_error::reason(error),
            };
            let _ = (|| {
                let mut output = Output(2);
                output.write_str("folder-action: ")?;
                for character in path_chars(path, true) {
                    output.write_char(character)?;
                }
                writeln!(output, ": {description} ({error})")
            })();
            1
        }
    }
}

entry!(folder_action_entry, worker);

extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: payload_main retains startup until this thread completes.
    let startup = unsafe { &*(startup as *const p::Startup) };
    let result = run(startup);
    // SAFETY: run has released its owned state.
    unsafe { p::thread_exit(result as u64) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match desktop::thread_with_stack(folder_action_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion handle and startup remain live throughout join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    desktop::panic_log("folder-action", info)
}
