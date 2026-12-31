#![no_std]

//! One discovery and launch pass in the signed-in process context. Init starts
//! this worker after desktop readiness and the kernel owns session retirement.

#[path = "lib/buffer.rs"]
mod buffer;
mod desktop;
#[path = "lib/fs.rs"]
#[allow(dead_code)] // The discovery worker only uses directory operations.
mod fs;

use buffer::Buffer;
use core::fmt::{self, Write};
use desktop::{Handle, Result, entry, log, thread_with_stack};
use gultall_syscall as p;

// Native ext4 names contain up to 255 bytes. The home-relative layer uses the
// working directory pinned by login admission, including across home aliases.
const NAME_MAX: usize = 255;
const LAYERS: [&[u8]; 3] = [b"/etc/login.d", b"/data/etc/login.d", b"login.d"];

struct Action {
    bytes: [u8; NAME_MAX],
    len: usize,
    layer: usize,
}

impl Action {
    fn name(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn launch(&self, environment: &p::Environment) -> Result<()> {
        let directory = LAYERS[self.layer];
        let mut path = [0; b"/data/etc/login.d/".len() + NAME_MAX];
        path[..directory.len()].copy_from_slice(directory);
        path[directory.len()] = b'/';
        let end = directory.len() + 1 + self.len;
        path[directory.len() + 1..end].copy_from_slice(self.name());
        let path = &path[..end];
        let args = [p::Arg {
            address: path.as_ptr() as u64,
            bytes: path.len() as u64,
        }];
        let process = environment.with_spawn_args(|env| {
            let call = p::SpawnStreamsDesc {
                base: p::SpawnConsoleDesc {
                    base: p::SpawnEnvironmentDesc {
                        size: size_of::<p::SpawnStreamsDesc>() as u64,
                        version: 4,
                        flags: 0,
                        path: path.as_ptr() as u64,
                        path_bytes: path.len() as u64,
                        arguments: args.as_ptr() as u64,
                        argument_count: args.len() as u64,
                        grants: 0,
                        grant_count: 0,
                        environment: env.as_ptr() as u64,
                        environment_count: env.len() as u64,
                    },
                    foreground: 0,
                    console_rights: 0,
                    output_grant: 0,
                    input_authority: 0,
                    input_profile: 0,
                },
                stdin_handle: 0,
                stdout_handle: p::STREAM_INHERIT_IF_AVAILABLE,
                stderr_handle: p::STREAM_INHERIT_IF_AVAILABLE,
            };
            // SAFETY: descriptor and backing slices are live until return.
            // The child inherits session membership and output streams, with
            // no console handle, input lease, or explicit startup grants.
            Handle::new(unsafe { p::process_spawn(&call as *const _ as u64) })
        })?;
        drop(process);
        Ok(())
    }
}

fn scan(actions: &mut Buffer<Action>, layer: usize) -> Result<()> {
    let directory = match fs::open(LAYERS[layer], p::FS_DIRECTORY, p::FS_ENUMERATE, None) {
        Ok(directory) => directory,
        Err(-2) => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut cookie = 0;
    let mut bytes = [0; NAME_MAX];
    while let Some(entry) = fs::enumerate(&directory, cookie, &mut bytes)? {
        cookie = entry.next_cookie;
        let len = entry.name_bytes as usize;
        if matches!(&bytes[..len], b"." | b"..") {
            continue;
        }
        if len == 0 || bytes[..len].iter().any(|&byte| matches!(byte, 0 | b'/')) {
            return Err(-5);
        }
        if actions.len() == actions.capacity() {
            actions.reserve(actions.capacity().checked_mul(2).ok_or(-12)?.max(1))?;
        }
        actions.push(Action { bytes, len, layer });
    }
    Ok(())
}

struct Console;
impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        log(text.as_bytes());
        Ok(())
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let mut environment = p::Environment::new();
    // SAFETY: native entry supplies the live startup record.
    unsafe { environment.from_startup(startup) }?;
    let mut actions = Buffer::new();
    for (layer, directory) in LAYERS.iter().enumerate() {
        if let Err(error) = scan(&mut actions, layer) {
            // Without the complete precedence information a hidden default
            // could run in place of a personal entry that we failed to read.
            let _ = writeln!(
                Console,
                "login actions: scan {} ({error})",
                directory.escape_ascii()
            );
            return Err(error);
        }
    }
    actions.sort_unstable_by(|a, b| a.name().cmp(b.name()).then(b.layer.cmp(&a.layer)));
    let mut previous = None;
    for action in actions.iter() {
        let name = action.name();
        if previous == Some(name) {
            continue;
        }
        previous = Some(name);
        if let Err(error) = action.launch(&environment) {
            let _ = writeln!(
                Console,
                "login actions: launch {} ({error})",
                name.escape_ascii()
            );
        }
    }
    Ok(())
}

entry!(worker_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: native entry supplies this validated record and the main
    // continuation keeps it live until this worker returns.
    let failed = run(unsafe { &*(startup as *const p::Startup) }).is_err();
    // SAFETY: run's handles and buffers have been released.
    unsafe { p::thread_exit(u64::from(failed)) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // A guarded worker stack has room for sort scratch and diagnostic formatting.
    match thread_with_stack(worker_entry, startup as *const _ as u64, 64 * 1024) {
        Ok(thread) => {
            // SAFETY: the owned completion stays live through the join.
            unsafe { p::thread_join(thread.0) as i32 }
        }
        Err(error) => {
            let _ = writeln!(Console, "login actions: worker launch failed ({error})");
            1
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    desktop::panic_log("login actions", info)
}
