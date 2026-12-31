//! Shell entry point for the desktop's regular-file Open action.
#![no_std]

mod associations;
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/document_open_wire.rs"]
mod document_open_wire;
#[allow(dead_code)] // File browsers also use context actions and clipboard transfers.
mod file_actions;
#[allow(dead_code, unused_imports)] // Only the chooser is used by the command.
mod file_ui;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/image.rs"]
#[allow(dead_code)]
mod image;
mod launcher_descriptor;
#[path = "lib/native_error.rs"]
mod native_error;
#[allow(dead_code)] // Only GUI classification is needed here.
mod program_icon;
mod scrollbar;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use core::fmt::{self, Write};
use desktop::{
    Result, application_directory, argument, entry, grant, path_chars, status, thread_with_stack,
};
use document_open_wire as wire;
use gultall_syscall as p;

struct Report;

fn report_path(action: &str, path: &[u8], reason: &str) -> fmt::Result {
    let mut output = Report;
    write!(output, "open: {action} ")?;
    for character in path_chars(path, true) {
        output.write_char(character)?;
    }
    writeln!(output, ": {reason}")
}

impl Write for Report {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut bytes = text.as_bytes();
        while !bytes.is_empty() {
            // SAFETY: bytes is readable throughout the synchronous call.
            let count = unsafe { p::standard_io(2, bytes.as_ptr() as u64, bytes.len() as u64) };
            if count <= 0 || count as usize > bytes.len() {
                return Err(fmt::Error);
            }
            bytes = &bytes[count as usize..];
        }
        Ok(())
    }
}

/// Request a session-owned launch. The app must survive the Terminal job
/// leader's exit, and the account service verifies the submitting principal.
fn request_launch(directory: u64, id: &[u8], path: &[u8]) -> Result<()> {
    if id.len() > wire::MAX_ID {
        return Err(-36);
    }
    let service =
        desktop::open_name(directory, 0, p::SEND, wire::SERVICE).map_err(session_error)?;
    let reply = desktop::endpoint(1, 8, 0)?;
    let packet = launcher_descriptor::bytes(&[&(id.len() as u64).to_le_bytes(), id, path])?;
    let carrier = desktop::endpoint(2, packet.len(), 0)?;
    desktop::send(carrier.0, &(packet.len() as u64).to_le_bytes(), None)?;
    desktop::send(carrier.0, &packet, None)?;
    let operation = [wire::OPERATION];
    let attachments = [
        p::Attachment {
            handle: reply.0,
            rights: p::SEND,
        },
        p::Attachment {
            handle: carrier.0,
            rights: p::RECEIVE,
        },
    ];
    let send = p::SendExDesc {
        size: size_of::<p::SendExDesc>() as u64,
        version: 1,
        flags: 0,
        endpoint: service.0,
        buffer: operation.as_ptr() as u64,
        bytes: operation.len() as u64,
        attachments: attachments.as_ptr() as u64,
        count: attachments.len() as u64,
    };
    // SAFETY: the descriptor, byte and attachments are resident and immutable.
    status(unsafe { p::message_send_ex(&send as *const _ as u64) })?;
    let deadline = p::monotonic_time().saturating_add(10_000_000_000);
    let mut result = [0; 8];
    loop {
        match desktop::try_receive(reply.0, &mut result, false) {
            Ok((8, None)) => return status(i64::from_le_bytes(result)).map(drop),
            Ok(_) => return Err(-74),
            Err(-11) if p::monotonic_time() < deadline => desktop::sleep(10_000_000)?,
            Err(-11) => return Err(-110),
            Err(error) => return Err(error),
        }
    }
}

/// Invoked with only a session lookup right and the two request endpoints.
/// Resolve the descriptor or program under the signed-in user's authority.
fn dispatch(startup: &p::Startup) -> Result<()> {
    let reply = grant(startup, 2, p::ENDPOINT, p::SEND)?;
    let result = (|| {
        let directory = grant(startup, 0, p::DIRECTORY, p::LOOKUP)?;
        let carrier = grant(startup, 1, p::ENDPOINT, p::RECEIVE)?;
        let mut header = [0; 8];
        if desktop::try_receive(carrier.0, &mut header, false)?.0 != header.len() {
            return Err(-22);
        }
        let length = usize::try_from(u64::from_le_bytes(header)).map_err(|_| -75)?;
        if !(10..=isize::MAX as usize).contains(&length) {
            return Err(-22);
        }
        let mapping = desktop::Mapping::new(length)?;
        // SAFETY: this private writable mapping is initialized to zero and
        // covers the counted extent. The borrow ends before the mapping drops.
        let packet = unsafe { core::slice::from_raw_parts_mut(mapping.ptr.as_ptr(), length) };
        if desktop::try_receive(carrier.0, packet, false)?.0 != length {
            return Err(-22);
        }
        let (id, path) = wire::decode(packet).ok_or(-22)?;
        if !id.is_empty() && !launcher_descriptor::valid_id(id) {
            return Err(-22);
        }
        desktop::lookup(directory.0).map_err(session_error)?;
        let mut environment = p::Environment::new();
        // SAFETY: the worker holds native startup until dispatch returns.
        unsafe { environment.from_startup(startup) }?;
        if id.is_empty() {
            return file_actions::launch_program(path, directory.0, &environment);
        }
        file_actions::check_file(path)?;
        let handler = launcher_descriptor::Descriptor::read(id)?;
        if !handler.handles_files() {
            return Err(-2);
        }
        file_actions::launch_handler(&handler, path, directory.0, &environment)
    })();
    desktop::send(
        reply.0,
        &result.map_or_else(|error| error, |()| 0).to_le_bytes(),
        None,
    )
}

fn session_error(error: i64) -> i64 {
    match error {
        -2 | -9 | -13 | -32 | -125 => -107,
        _ => error,
    }
}

fn run(startup: &p::Startup, operand: &[u8]) -> Result<bool> {
    if operand.is_empty() {
        return Err(-22);
    }
    let session = application_directory(startup)
        .and_then(|session| {
            desktop::lookup(session.0)?;
            Ok(session)
        })
        .map_err(session_error)?;
    let mut env = p::Environment::new();
    // SAFETY: native startup and its validated environment are retained by payload_main.
    unsafe { env.from_startup(startup) }?;
    let path = if operand.starts_with(b"/") {
        launcher_descriptor::bytes(&[operand])?
    } else {
        let dir = fs::current_directory()?;
        let separator = if dir.ends_with(b"/") {
            &b""[..]
        } else {
            &b"/"[..]
        };
        launcher_descriptor::bytes(&[&dir, separator, operand])?
    };
    let service_launch =
        |app: &associations::App, path: &[u8]| request_launch(session.0, &app.id, path);
    let program_launch = |path: &[u8]| request_launch(session.0, b"", path);
    let Some(chooser) =
        file_actions::open_using(&path, false, &env, service_launch, program_launch)?
    else {
        return Ok(true);
    };
    // SAFETY: startup and environment remain valid until the continuation joins.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 512 * 1024) }?;
    let watchdog = desktop_client::Watchdog::start()?;
    let mut dialog = file_ui::OpenWith::new(chooser, &env);
    let mut launched = false;
    file_ui::modal::run_root(session.0, &mut dialog, &mut font, |dialog, save| {
        let publication = dialog.chooser.open_using(save, &env, service_launch)?;
        launched = true;
        if let Err(error) = publication {
            let _ = report_path(
                "could not save default for",
                operand,
                native_error::reason(error),
            );
        }
        Ok(true)
    })?;
    if !launched {
        watchdog.check()?;
    }
    Ok(launched)
}

entry!(open_entry, open_main);

extern "C" fn open_main(raw: u64) -> ! {
    // SAFETY: payload_main joins the worker while native startup remains live.
    let startup = unsafe { &*(raw as *const p::Startup) };
    let code = if startup.grant_count == 3 {
        u64::from(dispatch(startup).is_err())
    } else {
        // SAFETY: native entry validated the arguments and payload_main checked argc.
        let operand = unsafe { argument(startup, 1) }.unwrap();
        match run(startup, operand) {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(-107) => {
                let _ = report_path("could not open", operand, "desktop session unavailable");
                1
            }
            Err(error) => {
                let _ = report_path("could not open", operand, native_error::reason(error));
                1
            }
        }
    };
    // SAFETY: run released its owned state before exiting.
    unsafe { p::thread_exit(code) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if !matches!((startup.argc, startup.grant_count), (2, 0 | 1) | (1, 3)) {
        let _ = writeln!(Report, "usage: open PATH");
        return 2;
    }
    match thread_with_stack(open_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the worker and its startup remain live through join.
        Ok(worker) => unsafe { p::thread_join(worker.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    desktop::panic_log("open", info)
}
