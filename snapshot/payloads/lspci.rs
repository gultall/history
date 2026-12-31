//! Report PCI functions from the native system inventory.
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
#[path = "lib/pci_names.rs"]
mod pci_names;
#[path = "lib/system_report.rs"]
#[allow(dead_code)]
mod system_report;

use pci_names::Database;
use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "Usage: lspci [-n | -nn | -h | --help]\n";
const HELP: &str = "List PCI functions by bus, slot and function.\n  -n   Show only numeric class and vendor:device IDs.\n  -nn  Show both names and numeric IDs.\n";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Names,
    Numeric,
    Both,
}

fn row(
    out: &mut impl Write,
    mode: Mode,
    names: Option<&Database>,
    address: &str,
    class: u64,
    vendor: u16,
    device: u16,
) -> io::Result<()> {
    let code = class >> 8;
    if mode == Mode::Numeric {
        return writeln!(out, "{address} {code:04x}: {vendor:04x}:{device:04x}");
    }
    let (_, label) = pci_names::classify(class, vendor, device);
    write!(out, "{address} {label}")?;
    if mode == Mode::Both {
        write!(out, " [{code:04x}]")?;
    }
    out.write_all(b": ")?;
    let (maker, model) = names
        .map(|db| db.lookup(vendor, device))
        .unwrap_or_default();
    if let Some(maker) = maker {
        write!(out, "{maker} ")?;
    }
    if let Some(model) = model {
        out.write_all(model.as_bytes())?;
    } else if mode == Mode::Names {
        write!(out, "{vendor:04x}:{device:04x}")?;
    }
    if mode == Mode::Both {
        if model.is_some() {
            out.write_all(b" ")?;
        }
        write!(out, "[{vendor:04x}:{device:04x}]")?;
    }
    writeln!(out)
}

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    let mut args = env::args_os().skip(1);
    let mode = match (args.next().as_deref(), args.next()) {
        (None, None) => Mode::Names,
        (Some(arg), None) if arg == "-n" => Mode::Numeric,
        (Some(arg), None) if arg == "-nn" => Mode::Both,
        (Some(arg), None) if arg == "-h" || arg == "--help" => {
            let help = write!(out, "{USAGE}{HELP}");
            return match help.and_then(|_| out.flush()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        _ => {
            let _ = io::stderr().write_all(USAGE.as_bytes());
            return ExitCode::from(2);
        }
    };
    let names = if mode == Mode::Numeric {
        None
    } else {
        Database::load().ok()
    };
    let scan = pci_names::enumerate(|address, class, vendor, device| {
        row(
            &mut out,
            mode,
            names.as_ref(),
            address,
            class,
            vendor,
            device,
        )
        .map_err(|_| -5)
    });
    if let Err(error) = scan.and_then(|_| out.flush().map_err(|_| -5)) {
        let _ = writeln!(
            io::stderr(),
            "lspci: cannot list /sys/pci: {}",
            native_error::reason(error)
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
#[test]
fn names_numeric_and_combined_preserve_ids_when_the_database_is_missing() {
    let db = Database::fixture();
    let line = |mode, names| {
        let mut output = Vec::new();
        row(
            &mut output,
            mode,
            names,
            "00:02.0",
            0x030000,
            0x8086,
            0x56b0,
        )
        .unwrap();
        String::from_utf8(output).unwrap()
    };
    assert_eq!(line(Mode::Numeric, Some(&db)), "00:02.0 0300: 8086:56b0\n");
    assert_eq!(
        line(Mode::Names, None),
        "00:02.0 Display controller: 8086:56b0\n"
    );
    assert_eq!(
        line(Mode::Both, None),
        "00:02.0 Display controller [0300]: [8086:56b0]\n"
    );
    assert_eq!(
        line(Mode::Both, Some(&db)),
        "00:02.0 Display controller [0300]: Intel Corporation DG2 [Arc Pro A30M] [8086:56b0]\n"
    );
}
