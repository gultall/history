//! Opt-in desktop client for the taskbar action lifecycle demonstration.
#![no_std]

#[path = "../desktop.rs"]
mod desktop;
#[path = "../desktop_client.rs"]
mod desktop_client;

use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("task-action-probe", info)
}

#[derive(Default)]
struct Probe {
    invoked: Option<(u64, u64)>,
    closed: bool,
}

impl WindowEvents for Probe {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, id: u64, revision: u64) -> Result<()> {
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_INVOKE_ACTION if self.invoked.is_some() => return Err(-74),
            WINDOW_INVOKE_ACTION => self.invoked = Some((id, revision)),
            _ => {}
        }
        Ok(())
    }
}

/// Bypass client-side checks to exercise the live server's decoder.
fn reject(client: &Client<Probe>, ids: &[u64]) -> Result<()> {
    let mut packet = [0; HEADER + 40];
    packet[..HEADER].copy_from_slice(&header(WINDOW_SET_ACTIONS, 2, 0));
    for (i, id) in ids.iter().enumerate() {
        let start = HEADER + 10 * i;
        packet[start..start + 8].copy_from_slice(&id.to_le_bytes());
        packet[start + 8] = 1;
        packet[start + 9] = b'A' + i as u8;
    }
    if client.request_bytes(WINDOW_SET_ACTIONS, &packet[..HEADER + 10 * ids.len()]) != Err(-22) {
        return Err(-74);
    }
    Ok(())
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect(directory.0, Probe::default())?;
    client.open(b"Task action probe")?;
    client.set_task_actions(&[(7, "Schedule change"), (8, "Unused"), (9, "Third")])?;
    reject(&client, &[1, 1])?;
    reject(&client, &[1, 2, 3, 4])?;
    log(b"rejected duplicate and fourth\n");
    client.present(220, 120, |_| 0x24_8651)?;
    let mut next_ping = 0;
    let mut replace_at = None;
    loop {
        let now = p::monotonic_time();
        watchdog.check()?;
        if now >= next_ping {
            client.keepalive(now)?;
            next_ping = now + 1_000_000_000;
        }
        while client.poll_event()? {}
        if client.state.borrow().closed {
            return Err(-125);
        }
        let event = client.state.borrow_mut().invoked.take();
        match event {
            Some((7, 1)) if replace_at.is_none() => {
                replace_at = Some(now + 4_000_000_000);
                client.present(220, 120, |_| 0xc5_812b)?;
                log(b"armed\n");
            }
            Some((7, 2)) => {
                client.set_task_actions(&[])?;
                client.present(220, 120, |_| 0x62_327c)?;
                log(b"cleared\n");
                // Stop draining events. The standard menu must still respond.
                sleep(4_000_000_000)?;
                log(b"exit\n");
                p::exit_status(0);
            }
            Some(_) => return Err(-74),
            None => {}
        }
        if replace_at.is_some_and(|deadline| now >= deadline) {
            replace_at = None;
            client.set_task_actions(&[(7, "Clear list")])?;
            client.present(220, 120, |_| 0x20_85cc)?;
            log(b"replaced\n");
        }
        sleep(TICK)?;
    }
}

entry!(probe_entry, probe);
extern "C" fn probe(startup: u64) -> ! {
    // SAFETY: payload_main retains the startup record until this worker exits.
    if run(unsafe { &*(startup as *const p::Startup) }).is_err() {
        log(b"probe failed\n");
        p::exit_status(1);
    }
    thread_exit()
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(probe_entry, startup as *const _ as u64, 32 * 1024) {
        Ok(worker) => i32::from(join(&worker).is_err()),
        Err(_) => 1,
    }
}
