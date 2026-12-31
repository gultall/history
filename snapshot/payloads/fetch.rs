#![no_std]

#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
mod desktop;
mod fetch_art;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/hardware_identity.rs"]
mod hardware_identity;
#[path = "../core/src/jsonc.rs"]
#[allow(dead_code)]
mod jsonc;
#[path = "lib/system_report.rs"]
#[allow(dead_code)]
mod system_report;

use core::fmt::{self, Write};
use desktop::{Handle, Result, entry, status};
use gultall_syscall as p;
use system_report::{Text, Value};

struct Output;
impl Write for Output {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let mut value = value.as_bytes();
        while !value.is_empty() {
            // SAFETY: retained literal or owned string bytes remain readable.
            let sent = unsafe { p::standard_io(1, value.as_ptr() as u64, value.len() as u64) };
            if sent <= 0 || sent as usize > value.len() {
                return Err(fmt::Error);
            }
            value = &value[sent as usize..];
        }
        Ok(())
    }
}

fn release() -> Result<Text<40>> {
    let file = fs::open(b"/etc/version.jsonc", p::FS_REGULAR, p::FS_READ, None)?;
    let mut bytes = [0; 256];
    let mut len = 0;
    loop {
        if len == bytes.len() {
            return Err(-75);
        }
        let count = fs::read(&file, len, &mut bytes[len..])?;
        if count == 0 {
            break;
        }
        len += count;
    }
    let (mut version, mut label) = (None, None);
    system_report::fields(&mut bytes[..len], |key, value| {
        match (key, value) {
            (b"version", Value::Number(1)) if version.is_none() => version = Some(1),
            (b"label", Value::Text(value))
                if label.is_none()
                    && !value.is_empty()
                    && value.iter().all(|b| (32..=126).contains(b)) =>
            {
                label = Some(Text::from_bytes(value).ok_or(-22)?)
            }
            _ => return Err(-22),
        }
        Ok(())
    })?;
    version.and(label).ok_or(-22)
}

fn terminal_geometry() -> Option<(usize, usize)> {
    let terminal = Handle::new(p::console_open_job_terminal()).ok()?;
    let descriptor = p::ConsoleDesc {
        size: size_of::<p::ConsoleDesc>() as u64,
        version: 1,
        operation: 3,
        handle: terminal.0,
        argument: 0,
        rights: 0,
        reserved: [0; 2],
    };
    // SAFETY: fixed resident descriptor and a live console handle.
    status(unsafe { p::console_session(&descriptor) }).ok()?;
    // SAFETY: integer-only console selectors.
    let (features, columns, rows) = unsafe {
        (
            p::console_control(3),
            p::console_control(1),
            p::console_control(2),
        )
    };
    (features == p::CONSOLE_FEATURE_ANSI as i64 && columns >= 24 && rows > 0)
        .then_some((columns as usize, rows as usize))
}

type ArtLine = &'static [(&'static str, &'static str)];
const SNOW: &str = "\x1b[1;97m";
const ICE: &str = "\x1b[1;96m";
const RIDGE: &str = "\x1b[94m";
const PINE: &str = "\x1b[1;92m";
const FOREST: &str = "\x1b[32m";
const RESET: &str = "\x1b[0m";

const ART: &[ArtLine] = &[
    &[(SNOW, r"                 /\")],
    &[(SNOW, r"                /# \")],
    &[(SNOW, r"               /### \"), (ICE, r"        /\")],
    &[
        (ICE, r"       /\    _"),
        (SNOW, r"/##/\  \"),
        (RIDGE, r"      /  \"),
    ],
    &[
        (ICE, r"      /##\  /"),
        (SNOW, r"##_/. \"),
        (ICE, r"  \_/\_/"),
        (RIDGE, r" /\ \"),
    ],
    &[
        (RIDGE, r"  /\_/"),
        (ICE, r"##  \/##/  \"),
        (RIDGE, r"    _/   _/  \ \"),
    ],
    &[
        (PINE, r"  /\"),
        (RIDGE, r" /#_  /#_/     \_ / \__/     \"),
        (PINE, r"  /\"),
    ],
    &[
        (PINE, r" /**\"),
        (RIDGE, r"  \/_/         V "),
        (FOREST, r"   /\"),
        (PINE, r"      /**\"),
    ],
    &[
        (PINE, r"/****\"),
        (FOREST, r"   /\"),
        (PINE, r"     /\"),
        (FOREST, r"    /**\"),
        (PINE, r"    /****\"),
    ],
    &[(FOREST, r"__||____/**\____/**\___/****\____||__")],
    &[],
    &[(ICE, r"     __          ___")],
    &[(ICE, r"    / _  | | |    |   /\  |   |")],
    &[(ICE, r"    \__| |_| |__  |  /--\ |__ |__")],
];

const COMPACT_ART: &[ArtLine] = &[
    &[(SNOW, r"              /\"), (ICE, r"     /\")],
    &[
        (RIDGE, r"    /\_  /\  "),
        (SNOW, r"/##\"),
        (ICE, r"_  /  \_/\"),
    ],
    &[
        (PINE, r"  /\  /\"),
        (RIDGE, r"/___/    \_V_____ \_\    "),
        (PINE, r"/\  /\"),
    ],
    &[
        (FOREST, r"_/**\/**\_  "),
        (ICE, "G U L T A L L"),
        (FOREST, r"  _/**\/**\_"),
    ],
];
const LABELS: [&str; 10] = [
    "OS:",
    "Kernel:",
    "Uptime:",
    "CPU:",
    "CPUs:",
    "Arch:",
    "Memory:",
    "Available:",
    "Model:",
    "Firmware:",
];

const CREST: &[ArtLine] = &[&[
    (PINE, r" /\_"),
    (RIDGE, r"_/\"),
    (SNOW, r"/#\"),
    (RIDGE, r"_/\_"),
    (PINE, r"/^\"),
    (ICE, " G U L T A L L "),
    (PINE, r"/^\"),
]];

fn values() -> [Text<112>; LABELS.len()] {
    let (mut cpu, mut cores, mut online, mut total, mut free) = (None, None, None, None, None);
    let (mut kernel, mut date, mut arch): (Option<Text<32>>, Option<Text<32>>, Option<Text<32>>) =
        (None, None, None);
    if system_report::read(b"/sys/cpu/summary", |key, value| {
        match key {
            b"cpu_model" => cpu = value.text::<48>(),
            b"physical_cores" => cores = value.number(),
            b"online_cpus" => online = value.number(),
            _ => {}
        }
        Ok(())
    })
    .is_err()
    {
        (cpu, cores, online) = (None, None, None);
    }
    if system_report::read(b"/sys/summary", |key, value| {
        match key {
            b"memory_total_bytes" => total = value.number(),
            b"memory_available_bytes" => free = value.number(),
            b"kernel_release" => kernel = value.text(),
            b"build_date" => date = value.text(),
            b"architecture" => arch = value.text(),
            _ => {}
        }
        Ok(())
    })
    .is_err()
    {
        (total, free, kernel, date, arch) = (None, None, None, None, None);
    }
    let mut fields = [Text::new(); LABELS.len()];
    if let Ok(label) = release() {
        let _ = write!(fields[0], "Gultall {}", label.as_str());
        if let Some(date) = date {
            let _ = write!(fields[0], " ({})", date.as_str());
        }
    }
    if let Some(kernel) = kernel {
        let _ = fields[1].write_str(kernel.as_str());
    }
    let _ = system_report::duration(&mut fields[2], p::monotonic_time());
    if let Some(cpu) = cpu {
        let _ = fields[3].write_str(cpu.as_str());
    }
    if let Some(n) = online {
        let _ = write!(fields[4], "{n} online");
        if let Some(cores) = cores {
            let _ = write!(fields[4], " ({cores} cores)");
        }
    }
    if let Some(arch) = arch {
        let _ = fields[5].write_str(arch.as_str());
    }
    if let Some((total, free)) = total.zip(free).filter(|&(total, free)| free <= total) {
        let used = total - free;
        let _ = system_report::bytes(&mut fields[6], used);
        let _ = fields[6].write_str(" used / ");
        let _ = system_report::bytes(&mut fields[6], total);
        if total != 0 {
            let _ = write!(
                fields[6],
                " ({}%)",
                u128::from(used) * 100 / u128::from(total)
            );
        }
        let _ = system_report::bytes(&mut fields[7], free);
    }
    let hardware = hardware_identity::Identity::read();
    if let Some(model) = hardware.model() {
        let _ = fields[8].write_str(model);
    }
    if let Some(version) = hardware.firmware_version {
        let _ = fields[9].write_str(version.as_str());
    }
    for field in &mut fields {
        if field.as_str().is_empty() {
            let _ = field.write_str("Unavailable");
        }
    }
    fields
}

fn art_width(art: &[ArtLine]) -> usize {
    art.iter()
        .map(|line| line.iter().map(|(_, span)| span.chars().count()).sum())
        .max()
        .unwrap_or(0)
}

fn print_art(output: &mut Output, line: ArtLine) -> core::result::Result<usize, fmt::Error> {
    let mut width = 0;
    for (color, span) in line {
        write!(output, "{color}{span}")?;
        width += span.chars().count();
    }
    output.write_str(RESET)?;
    Ok(width)
}

fn print_field(output: &mut Output, label: &str, field: &str, ansi: bool) -> fmt::Result {
    if ansi {
        writeln!(output, "\x1b[1;96m{label:<10}{RESET} {field}")
    } else {
        writeln!(output, "{label} {field}")
    }
}

fn wrapped_fields(
    fields: &[Text<112>; LABELS.len()],
    columns: usize,
    mut line: impl FnMut(&str, &str) -> fmt::Result,
) -> fmt::Result {
    for (mut label, field) in LABELS.into_iter().zip(fields) {
        let mut remaining = field.as_str();
        while !remaining.is_empty() {
            let room = columns - if label.is_empty() { 2 } else { label.len() + 1 };
            let limit = remaining
                .char_indices()
                .nth(room)
                .map_or(remaining.len(), |(offset, _)| offset);
            let end = if limit == remaining.len() || remaining.as_bytes()[limit] == b' ' {
                limit
            } else {
                remaining[..limit]
                    .rfind(' ')
                    .filter(|&n| n > 0)
                    .unwrap_or(limit)
            };
            line(label, &remaining[..end])?;
            remaining = remaining[end..].trim_start_matches(' ');
            label = "";
        }
    }
    Ok(())
}

fn compact_picture(
    output: &mut Output,
    columns: usize,
    fields: &[Text<112>; LABELS.len()],
) -> fmt::Result {
    let art = fetch_art::SMALL;
    let width = art_width(art);
    let available = columns - width - 3;
    let mut total = 0usize;
    wrapped_fields(fields, available, |_, _| {
        total += 1;
        Ok(())
    })?;
    // Align with the last rows so the complete picture stays visible when
    // earlier summary lines move to scrollback in a short terminal.
    let first = total.saturating_sub(art.len());
    let mut row = 0usize;
    wrapped_fields(fields, available, |label, value| {
        let used = match row.checked_sub(first).and_then(|i| art.get(i)) {
            Some(line) => print_art(output, line)?,
            None => 0,
        };
        write!(
            output,
            "{:padding$} \x1b[90m|{RESET} ",
            "",
            padding = width - used
        )?;
        if label.is_empty() {
            writeln!(output, "  {value}")?;
        } else {
            writeln!(output, "\x1b[1;96m{label}{RESET} {value}")?;
        }
        row += 1;
        Ok(())
    })
}

fn print_report(geometry: Option<(usize, usize)>, braille: bool) -> fmt::Result {
    let fields = values();
    let mut output = Output;
    let (full, stacked) = if braille {
        (fetch_art::FULL, fetch_art::STACKED)
    } else {
        (ART, COMPACT_ART)
    };
    let logo_width = art_width(full);
    let field_width = fields
        .iter()
        .map(|field| field.as_str().len())
        .max()
        .unwrap_or(0);
    if geometry.is_some_and(|(columns, rows)| {
        columns >= logo_width + 3 + 11 + field_width && rows >= full.len() + 2
    }) {
        let first = (full.len() - LABELS.len() - 1) / 2;
        for (row, line) in full.iter().enumerate() {
            let used = print_art(&mut output, line)?;
            if !(first..=first + LABELS.len()).contains(&row) {
                writeln!(output)?;
                continue;
            }
            write!(
                output,
                "{:padding$} \x1b[90m|{RESET} ",
                "",
                padding = logo_width - used
            )?;
            let index = row - first;
            if let Some(field) = fields.get(index) {
                print_field(&mut output, LABELS[index], field.as_str(), true)?;
            } else {
                for color in [44, 104, 106, 102, 103, 101, 41, 105, 47] {
                    write!(output, "\x1b[{color}m  ")?;
                }
                writeln!(output, "{RESET}")?;
            }
        }
        return Ok(());
    }
    if let Some((columns, rows)) = geometry {
        if braille
            && rows >= fetch_art::SMALL.len() + 2
            && columns >= art_width(fetch_art::SMALL) + 16
            && !(columns >= art_width(stacked) && rows >= stacked.len() + LABELS.len() + 2)
        {
            return compact_picture(&mut output, columns, &fields);
        }
        for art in [full, stacked, COMPACT_ART, CREST] {
            // Leave room for the shell's blank line and next prompt.
            if columns >= art_width(art) && rows >= art.len() + LABELS.len() + 2 {
                for line in art {
                    print_art(&mut output, line)?;
                    writeln!(output)?;
                }
                break;
            }
        }
    }
    for (label, field) in LABELS.iter().zip(fields) {
        print_field(&mut output, label, field.as_str(), geometry.is_some())?;
    }
    Ok(())
}

entry!(fetch_entry, fetch_worker);
extern "C" fn fetch_worker(startup: u64) -> ! {
    // SAFETY: the entry continuation retains the startup mapping until join.
    let startup = unsafe { &*(startup as *const p::Startup) };
    let mut environment = p::Environment::new();
    // SAFETY: the startup environment is a kernel-provided immutable mapping.
    let braille = unsafe { environment.from_startup(startup) }.is_ok()
        && environment.get(b"GULTALL_TERMINAL_BRAILLE") == Ok(Some(b"1"));
    let failed = print_report(terminal_geometry(), braille).is_err();
    // SAFETY: this worker owns no temporary output handles after printing.
    unsafe { p::thread_exit(u64::from(failed)) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 {
        return 2;
    }
    match desktop::thread_with_stack(fetch_entry, startup as *const _ as u64, 64 * 1024) {
        // SAFETY: the join handle remains live until the worker retires.
        Ok(handle) => unsafe { p::thread_join(handle.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    desktop::panic_log("fetch", info)
}
