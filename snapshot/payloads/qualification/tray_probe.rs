#![no_std]

#[path = "../desktop.rs"]
mod desktop;
#[path = "../desktop_geometry.rs"]
mod desktop_geometry;
#[path = "../tray_wire.rs"]
mod tray_wire;

use desktop::*;
use desktop_geometry::Title;
use gultall_syscall as p;
use tray_wire::{Client, Event, Icon, Item};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("tray-probe", info)
}

fn preflight(directory: u64) -> Result<()> {
    let rendezvous = open_name(directory, 0, p::SEND, tray_wire::NAME)?;
    let ordinary = endpoint(1, HEADER, 1)?;
    let bound = endpoint_with_flags(1, HEADER, 0, p::ENDPOINT_LOCAL_RECEIVE)?;
    let message = header(CONNECT, 0, 0);
    let ordinary_sender = p::Attachment {
        handle: ordinary.0,
        rights: p::SEND,
    };
    let exported_receiver = p::Attachment {
        handle: bound.0,
        rights: p::RECEIVE,
    };
    let legacy = p::MessageDesc {
        size: 48,
        version: 1,
        flags: 0,
        endpoint: rendezvous.0,
        buffer: message.as_ptr() as u64,
        bytes: message.len() as u64,
    };
    // SAFETY: descriptor and counted message are live through return.
    let legacy_result = unsafe { p::message_send(&legacy as *const _ as u64) };
    if send(rendezvous.0, &message, None) != Err(-13)
        || send(rendezvous.0, &message, Some(&ordinary_sender)) != Err(-13)
        || send(ordinary.0, &message, Some(&exported_receiver)) != Err(-13)
        || legacy_result != -13
        || spawn_application(
            b"/bin/fetch",
            &[],
            &[exported_receiver],
            &p::Environment::new(),
        ) != Err(-13)
    {
        return Err(-74);
    }
    log(b"M40b tray: rejected ordinary replies and RECEIVE export\n");
    Ok(())
}

fn icon(color: u32, second: bool, changed: bool) -> Result<Icon> {
    let mut icon = Icon::new([color; tray_wire::PIXELS]);
    for (action, enabled, label) in [
        (7, false, &b"Unavailable"[..]),
        (
            8,
            true,
            if second {
                &b"Peer action"[..]
            } else if changed {
                &b"Updated menu"[..]
            } else {
                &b"Update icon"[..]
            },
        ),
    ] {
        icon.add(Item {
            icon: crate::desktop::menu_icon::MenuIcon::Generic,
            action,
            enabled,
            label: Title::new(label).ok_or(-22)?,
        })?;
    }
    Ok(icon)
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    // SAFETY: the native startup record owns the counted argument storage.
    let second = unsafe { argument(startup, 1) } == Some(b"peer");
    if !second {
        preflight(directory.0)?;
    }
    let client = Client::connect(directory.0)?;
    let light = if second { 0xff25_84eb } else { 0xff28_d469 };
    client.put(&icon(light, second, false)?)?;
    let mut exit_at = u64::MAX;
    let mut heartbeat = 0;
    let mut activated = false;
    loop {
        let now = p::monotonic_time();
        if now >= exit_at {
            log(b"M40b tray: owner exiting\n");
            // Exercise kernel teardown with both native connection handles live.
            p::exit_status(0);
        }
        if now >= heartbeat {
            client.heartbeat()?;
            heartbeat = now.saturating_add(1_000_000_000);
        }
        match client.poll()? {
            Some(Event::Reply { code, .. }) => {
                status(code)?;
                log(if second {
                    b"M40b tray: peer published\n"
                } else {
                    b"M40b tray: owner published\n"
                });
            }
            Some(Event::Invoke(0)) if !second && !activated => {
                activated = true;
                log(b"M40b tray: owner activated\n");
                client.put(&icon(0xffe6_3991, false, false)?)?;
            }
            Some(Event::Invoke(0)) if !second => {
                exit_at = now.saturating_add(5_000_000_000);
                log(b"M40b tray: owner exit armed\n");
            }
            Some(Event::Invoke(8)) if second => log(b"M40b tray: peer menu invoked\n"),
            Some(Event::Invoke(8)) => {
                log(b"M40b tray: owner menu invoked\n");
                client.put(&icon(0xfff5_9e38, false, true)?)?;
            }
            Some(Event::Invoke(_)) => return Err(-74),
            None => {}
        }
        sleep(10_000_000)?;
    }
}

entry!(probe_entry, probe);
extern "C" fn probe(startup: u64) -> ! {
    // SAFETY: payload_main keeps its native startup record live while joining.
    let startup = unsafe { &*(startup as *const p::Startup) };
    match run(startup) {
        Ok(()) => p::exit_status(0),
        Err(error) => {
            log(b"M40b tray: probe failed\n");
            p::exit_status((-error).min(125) as u32)
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(probe_entry, startup as *const _ as u64, 32 * 1024) {
        Ok(worker) => i32::from(join(&worker).is_err()),
        Err(_) => 1,
    }
}
