//! Report USB devices from the native system inventory.
#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
mod desktop;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "../core/src/jsonc.rs"]
#[allow(dead_code)]
mod jsonc;
#[path = "lib/native_error.rs"]
mod native_error;
#[path = "lib/system_report.rs"]
#[allow(dead_code)]
mod system_report;
#[path = "lib/usb_inventory.rs"]
mod usb_inventory;

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "Usage: lsusb [-h | --help]\n";

fn row(out: &mut impl Write, device: usb_inventory::Device) -> io::Result<()> {
    let maker = device
        .manufacturer
        .as_ref()
        .map_or("", |name| name.as_str().trim());
    let model = device.name.as_ref().map_or("", |name| name.as_str().trim());
    let description = if model.is_empty() {
        device.fallback()
    } else {
        model
    };
    write!(
        out,
        "USB {} port {} ({}) ID {:04x}:{:04x} ",
        device.controller.as_str(),
        device.path.as_str(),
        device.speed.as_str(),
        device.vendor,
        device.product
    )?;
    if !maker.is_empty() && !description.starts_with(maker) {
        write!(out, "{maker} ")?;
    }
    write!(out, "{description}")?;
    if let Some(transport) = device.transport {
        write!(out, " [{}]", transport.as_str())?;
    }
    writeln!(out)
}

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    let mut args = env::args_os().skip(1);
    match (args.next().as_deref(), args.next()) {
        (None, None) => {}
        (Some(arg), None) if arg == "-h" || arg == "--help" => {
            let help = writeln!(
                out,
                "{USAGE}List USB devices with their port paths and link speeds."
            );
            return match help.and_then(|_| out.flush()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        _ => {
            let _ = io::stderr().write_all(USAGE.as_bytes());
            return ExitCode::from(2);
        }
    }
    let scan = usb_inventory::enumerate(|device| row(&mut out, device).map_err(|_| -5));
    if let Err(error) = scan.and_then(|_| out.flush().map_err(|_| -5)) {
        let _ = writeln!(
            io::stderr(),
            "lsusb: cannot list /sys/usb: {}",
            native_error::reason(error)
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
