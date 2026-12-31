#![no_std]

//! Mount policy for one signed-in session. A devfs notification prompts a
//! fresh scan. Keep one record per published partition inode so a safe
//! manual unmount does not cause an immediate automatic remount.

#[path = "lib/buffer.rs"]
mod buffer;
mod desktop;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;

use buffer::Buffer;
use core::fmt::{self, Write};
use core::mem::MaybeUninit;
use desktop::{Handle, Result, status};
use gultall_settings::Settings;
use gultall_syscall as p;

const NAME_MAX: usize = 255;
#[path = "lib/volume_name.rs"]
mod volume_name;
use volume_name::{LABEL_MAX, ROOT};

struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.len + value.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn log(arguments: fmt::Arguments<'_>) {
    let mut line = Text {
        bytes: [0; 1120],
        len: 0,
    };
    if line
        .write_fmt(arguments)
        .and_then(|()| line.write_char('\n'))
        .is_ok()
    {
        desktop::log(&line.bytes[..line.len]);
    }
}

fn mode() -> Result<Option<u64>> {
    let config = Settings::load(b"mountd.jsonc", None)?;
    if config.unsigned("version")? != Some(1) {
        return Err(-22);
    }
    Ok(match config.string("automount")? {
        Some(b"off") => None,
        Some(b"read-only") => Some(p::DISK_MOUNT_SESSION | p::DISK_MOUNT_READ_ONLY),
        Some(b"read-write") => Some(p::DISK_MOUNT_SESSION),
        _ => return Err(-22),
    })
}

fn generation(directory: &Handle, since: u64) -> Result<u64> {
    let mut value = 0;
    let request = p::FsDirectoryWatchDesc {
        size: size_of::<p::FsDirectoryWatchDesc>() as u64,
        version: 4,
        flags: 0,
        handle: directory.0,
        output: core::ptr::from_mut(&mut value) as u64,
        since,
    };
    // SAFETY: both descriptor and exclusive output are resident during the wait.
    status(unsafe { p::fs_stat(core::ptr::from_ref(&request) as u64) })?;
    Ok(value)
}

fn mount(name: &[u8], mode: u64) -> Result<bool> {
    if name.len() > 32 {
        return Err(-36);
    }
    let mut device = [0; 5 + NAME_MAX];
    device[..5].copy_from_slice(b"/dev/");
    device[5..5 + name.len()].copy_from_slice(name);
    let handle = fs::open(
        &device[..5 + name.len()],
        0,
        p::FS_METADATA | p::FS_CONTROL,
        None,
    )?;
    let mut info = MaybeUninit::<p::DiskInfo>::uninit();
    let request = p::DiskRequest {
        size: size_of::<p::DiskRequest>() as u64,
        version: 1,
        flags: 0,
        revision: 0,
        cursor: 0,
        buffer: info.as_mut_ptr() as u64,
        length: size_of::<p::DiskInfo>() as u64,
    };
    // SAFETY: descriptor and exclusive fixed-size result are resident.
    let read = status(unsafe { p::disk_ioctl(handle.0, p::DISK_INFO, &request) })?;
    if read != 1 {
        return Err(-5);
    }
    // SAFETY: INFO returned one initialized disk record.
    let info = unsafe { info.assume_init() };
    if info.flags & p::DISK_HOTPLUG == 0 || info.index == 0 {
        return Ok(true);
    }
    if info.flags & p::DISK_BUSY != 0 {
        // The previous login's mount may still be draining. Reconsider
        // this partition when devfs signals that retirement completed.
        return Ok(false);
    }
    let mut label = [0; LABEL_MAX];
    let label_request = p::DiskRequest {
        buffer: label.as_mut_ptr() as u64,
        length: label.len() as u64,
        ..request
    };
    // SAFETY: descriptor and exclusive label buffer remain resident.
    let label =
        match status(unsafe { p::disk_ioctl(handle.0, p::DISK_QUERY_LABEL, &label_request) }) {
            Ok(size) => label.get(..size as usize).ok_or(-5)?,
            Err(-16) => return Ok(false),
            Err(error) => return Err(error),
        };
    let usable = !matches!(label, b"" | b"." | b".." | b"host") && !label.contains(&b'/');
    let access = if mode & p::DISK_MOUNT_READ_ONLY == 0 {
        "read-write"
    } else {
        "read-only"
    };

    for attempt in 0..=usize::MAX {
        let mut path = [0; ROOT.len() + NAME_MAX];
        path[..ROOT.len()].copy_from_slice(ROOT);
        let mut end = ROOT.len();
        if usable && attempt <= 1 {
            let parts = volume_name::qualified(label, name);
            let parts = if attempt == 0 {
                &parts[..1]
            } else {
                &parts[..]
            };
            for part in parts {
                path[end..end + part.len()].copy_from_slice(part);
                end += part.len();
            }
        } else {
            path[end..end + name.len()].copy_from_slice(name);
            end += name.len();
            let numbered = if usable { attempt - 2 } else { attempt };
            if numbered != 0 {
                let mut suffix = Text {
                    bytes: [0; 24],
                    len: 0,
                };
                write!(suffix, "-{numbered}").map_err(|_| -36)?;
                let tail = path.get_mut(end..end + suffix.len).ok_or(-36)?;
                tail.copy_from_slice(&suffix.bytes[..suffix.len]);
                end += suffix.len;
            }
        }
        let mount = p::DiskRequest {
            cursor: mode,
            buffer: path.as_ptr() as u64,
            length: end as u64,
            ..request
        };
        // SAFETY: descriptor and counted mount path remain readable until return.
        match status(unsafe { p::disk_ioctl(handle.0, p::DISK_MOUNT_PATH, &mount) }) {
            Ok(_) => {
                log(format_args!(
                    "mountd: mounted {} {access}",
                    path[..end].escape_ascii()
                ));
                return Ok(true);
            }
            Err(-17) => continue,
            Err(error) => return Err(error),
        }
    }
    Err(-75)
}

fn scan(directory: &Handle, mode: u64, observed: &mut Buffer<(u64, bool)>) -> Result<()> {
    for entry in observed.iter_mut() {
        entry.1 = false;
    }
    let mut cookie = 0;
    let mut name = [0; NAME_MAX];
    while let Some(entry) = fs::enumerate(directory, cookie, &mut name)? {
        cookie = entry.next_cookie;
        let name = &name[..entry.name_bytes as usize];
        if entry.kind != p::FS_DEVICE_KIND || !name.starts_with(b"usb") {
            continue;
        }
        if let Some(entry) = observed.iter_mut().find(|item| item.0 == entry.inode) {
            entry.1 = true;
            continue;
        }
        observed.reserve_additional(1)?;
        match mount(name, mode) {
            Ok(false) => continue,
            Ok(true) | Err(-2 | -16 | -17 | -19 | -22 | -25 | -95 | -116) => {}
            Err(error) => {
                log(format_args!(
                    "mountd: {} mount failed ({error})",
                    name.escape_ascii()
                ));
            }
        }
        observed.push((entry.inode, true));
    }
    let mut index = 0;
    while index < observed.len() {
        if observed[index].1 {
            index += 1;
        } else {
            observed.swap_remove(index);
        }
    }
    Ok(())
}

fn run() -> Result<()> {
    let Some(mode) = mode()? else {
        return Ok(());
    };
    let directory = fs::open(
        b"/dev",
        p::FS_DIRECTORY,
        p::FS_ENUMERATE | p::FS_METADATA,
        None,
    )?;
    let mut observed = Buffer::new();
    let mut current = generation(&directory, 0)?;
    loop {
        scan(&directory, mode, &mut observed)?;
        current = generation(&directory, current)?;
    }
}

desktop::entry!(mountd_entry, worker);

extern "C" fn worker(_: u64) -> ! {
    if let Err(error) = run() {
        log(format_args!("mountd: stopped ({error})"));
    }
    // SAFETY: the worker has released its owned handles.
    unsafe { p::thread_exit(0) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(_startup: &p::Startup) -> i32 {
    match desktop::thread_with_stack(mountd_entry, 0, 32 * 1024) {
        // SAFETY: the sole joiner retains this handle until the worker exits.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(error) => {
            log(format_args!("mountd: cannot start ({error})"));
            1
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    desktop::panic_log("mountd", info)
}
