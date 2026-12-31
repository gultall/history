//! Fallible system measurements and the Resource Monitor's sampling baselines.
use crate::{
    battery::{Sample as BatterySample, State as BatteryState, Unit as BatteryUnit},
    buffer::Buffer,
    desktop::{Result, status},
    fs,
    system_report::{self as report, Report, Text, Value},
};
use core::fmt::Write;
use gultall_syscall as p;

pub(super) const HISTORY: usize = 60;
pub(super) const REFRESH_NS: u64 = 1_000_000_000;

#[derive(Clone, Copy)]
pub(super) struct History {
    pub samples: [Option<u64>; HISTORY],
    pub next: usize,
}

pub(super) struct Battery {
    pub present: bool,
    pub current: BatterySample,
    history: History,
    timestamps: [u64; HISTORY],
    previous_stamp: Option<u64>,
}

impl Default for Battery {
    fn default() -> Self {
        Self {
            present: false,
            current: BatterySample::default(),
            history: History::new(),
            timestamps: [0; HISTORY],
            previous_stamp: None,
        }
    }
}

impl Battery {
    fn sample(&mut self, now: u64) {
        let mut sample = BatterySample::default();
        if report::read_version(b"/sys/battery", 1, |key, value| {
            match (key, &value) {
                (b"present", Value::Boolean(value)) => sample.present = Some(*value),
                (b"ac_connected", Value::Boolean(value)) => sample.ac = Some(*value),
                (b"sampled_at_ns", _) => sample.stamp = value.number(),
                (b"charge_percent", _) => sample.percent = value.number().filter(|&v| v <= 100),
                (b"state", Value::Text(b"charging")) => sample.state = Some(BatteryState::Charging),
                (b"state", Value::Text(b"discharging")) => {
                    sample.state = Some(BatteryState::Discharging);
                }
                (b"state", Value::Text(b"idle")) => sample.state = Some(BatteryState::Idle),
                (b"unit", Value::Text(b"mWh")) => sample.unit = Some(BatteryUnit::Energy),
                (b"unit", Value::Text(b"mAh")) => sample.unit = Some(BatteryUnit::Charge),
                (b"remaining", _) => sample.remaining = value.number(),
                (b"last_full", _) => sample.full = value.number(),
                (b"rate", _) => sample.rate = value.number(),
                (b"voltage_mv", _) => sample.millivolts = value.number(),
                _ => {}
            }
            Ok(())
        })
        .is_err()
        {
            sample = BatterySample::default();
        }
        if sample.present == Some(false) {
            *self = Self::default();
            return;
        }
        self.present |= sample.present == Some(true);
        if !self.present {
            return;
        }
        if !sample.fresh(now) {
            sample = BatterySample::default();
        }
        self.current = sample;
        if sample.stamp.is_some() && sample.stamp == self.previous_stamp {
            return;
        }
        self.previous_stamp = sample.stamp;
        self.timestamps[self.history.next] = sample.stamp.unwrap_or(now);
        self.history.push(sample.percent);
    }

    pub fn points(&self) -> impl Iterator<Item = (u64, Option<u64>)> + '_ {
        (0..HISTORY).map(|index| {
            let index = (self.history.next + index) % HISTORY;
            (self.timestamps[index], self.history.samples[index])
        })
    }
}
impl History {
    const fn new() -> Self {
        Self {
            samples: [None; HISTORY],
            next: 0,
        }
    }
    fn push(&mut self, value: Option<u64>) {
        self.samples[self.next] = value;
        self.next = (self.next + 1) % HISTORY;
    }
}

#[derive(Default)]
pub(super) struct Summary {
    pub total: Option<u64>,
    pub free: Option<u64>,
    pub model: Option<Text<48>>,
    pub architecture: Option<Text<24>>,
    pub cores: Option<u64>,
    pub online: Option<u64>,
    pub period: Option<u64>,
    counters: [Option<u64>; 2],
}
impl Summary {
    fn read() -> Self {
        let mut memory = Self::default();
        if report::read(b"/sys/summary", |key, value| {
            match key {
                b"memory_total_bytes" => memory.total = value.number(),
                b"memory_available_bytes" => memory.free = value.number(),
                b"architecture" => memory.architecture = value.text(),
                _ => {}
            }
            Ok(())
        })
        .is_err()
        {
            memory = Self::default();
        }
        let mut cpu = Self::default();
        if report::read(b"/sys/cpu/summary", |key, value| {
            match key {
                b"cpu_model" => cpu.model = value.text(),
                b"physical_cores" => cpu.cores = value.number(),
                b"online_cpus" => cpu.online = value.number(),
                b"busy_samples" => cpu.counters[0] = value.number(),
                b"cpu_samples" => cpu.counters[1] = value.number(),
                b"cpu_sample_period_ns" => cpu.period = value.number(),
                _ => {}
            }
            Ok(())
        })
        .is_err()
        {
            cpu = Self::default();
        }
        cpu.total = memory.total;
        cpu.free = memory.free;
        cpu.architecture = memory.architecture;
        cpu
    }
    pub fn used(&self) -> Option<u64> {
        self.total?.checked_sub(self.free?)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Owner {
    You,
    System,
    Other,
}
impl Owner {
    pub fn label(self) -> &'static str {
        match self {
            Self::You => "You",
            Self::System => "System",
            Self::Other => "Other user",
        }
    }
}
pub(super) struct Process {
    pub pid: u64,
    pub name: Text<128>,
    pub owner: Owner,
    pub end: bool,
    pub termination_context: TerminationContext,
    pub resident: Option<u64>,
    pub cpu: Option<u64>,
    pub threads: Option<u64>,
    samples: Option<u64>,
    stamp: Option<u64>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TerminationContext {
    Ordinary,
    Compositor,
    Init,
}

impl Process {
    pub(super) fn end_dialog(&self) -> bool {
        self.end || self.termination_context == TerminationContext::Init
    }

    fn parse(line: &mut [u8]) -> Result<Self> {
        let mut row = Self {
            pid: 0,
            name: Text::new(),
            owner: Owner::Other,
            end: false,
            termination_context: TerminationContext::Ordinary,
            resident: None,
            cpu: None,
            threads: None,
            samples: None,
            stamp: None,
        };
        report::fields(line, |key, value| {
            match key {
                b"pid" => row.pid = value.number().ok_or(-22)?,
                b"name" => {
                    if let Some(name) = value.text() {
                        row.name = name;
                    }
                }
                b"owner_scope" => {
                    row.owner = match value {
                        Value::Text(b"self") => Owner::You,
                        Value::Text(b"system") => Owner::System,
                        _ => Owner::Other,
                    };
                }
                b"can_terminate" => row.end = matches!(value, Value::Boolean(true)),
                b"termination_context" => {
                    row.termination_context = match value {
                        Value::Text(b"compositor") => TerminationContext::Compositor,
                        Value::Text(b"init") => TerminationContext::Init,
                        _ => TerminationContext::Ordinary,
                    };
                }
                b"resident_bytes" => row.resident = value.number(),
                b"cpu_samples" => row.samples = value.number(),
                b"sampled_at_ns" => row.stamp = value.number(),
                b"threads" => row.threads = value.number(),
                b"name_state" if row.name.as_str().is_empty() => {
                    let name = if matches!(value, Value::Text(b"withheld")) {
                        "Name withheld"
                    } else {
                        "Unavailable"
                    };
                    row.name.write_str(name).map_err(|_| -75)?;
                }
                _ => {}
            }
            Ok(())
        })?;
        if row.pid == 0 {
            return Err(-22);
        }
        Ok(row)
    }
}

struct ProcessScan {
    source: Report,
    rows: Buffer<Process>,
    period: Option<u64>,
}

#[derive(Clone, Copy, Default)]
struct DiskSample {
    stamp: Option<u64>,
    bytes: [Option<u64>; 2],
    operations: [Option<u64>; 2],
    capacity: Option<u64>,
}
#[derive(Clone, Copy)]
pub(super) struct Disk {
    pub name: Text<32>,
    pub label: Text<32>,
    pub read: History,
    pub write: History,
    pub rates: [Option<u64>; 2],
    pub iops: [Option<u64>; 2],
    sample: DiskSample,
}
impl Disk {
    fn new(name: Text<32>) -> Self {
        Self {
            name,
            label: name,
            read: History::new(),
            write: History::new(),
            rates: [None; 2],
            iops: [None; 2],
            sample: DiskSample::default(),
        }
    }
    fn refresh(&mut self) {
        let mut path = Text::<80>::new();
        assert!(write!(path, "/sys/disk/{}/stats", self.name.as_str()).is_ok());
        let mut next = DiskSample::default();
        let mut label = None;
        if report::read(path.as_str().as_bytes(), |key, value| {
            match key {
                b"sampled_at_ns" => next.stamp = value.number(),
                b"capacity_bytes" => next.capacity = value.number(),
                b"device_name" => label = value.text::<32>(),
                b"read_bytes" => next.bytes[0] = value.number(),
                b"write_bytes" => next.bytes[1] = value.number(),
                b"read_operations" => next.operations[0] = value.number(),
                b"write_operations" => next.operations[1] = value.number(),
                _ => {}
            }
            Ok(())
        })
        .is_err()
        {
            next = DiskSample::default();
        } else if let Some(label) = label {
            self.label = label;
        }
        let elapsed = delta(next.stamp, self.sample.stamp);
        self.rates = core::array::from_fn(|i| {
            ratio(
                delta(next.bytes[i], self.sample.bytes[i]),
                elapsed,
                REFRESH_NS,
            )
        });
        self.iops = core::array::from_fn(|i| {
            ratio(
                delta(next.operations[i], self.sample.operations[i]),
                elapsed,
                REFRESH_NS,
            )
        });
        self.read.push(self.rates[0]);
        self.write.push(self.rates[1]);
        self.sample = next;
    }
    pub fn totals(&self) -> [Option<u64>; 2] {
        self.sample.bytes
    }
    pub fn capacity(&self) -> Option<u64> {
        self.sample.capacity
    }
}

#[derive(Clone, Copy)]
pub(super) struct FileSystem {
    pub mount: &'static str,
    device: [u8; 32],
    pub total: u64,
    pub free: u64,
}
impl FileSystem {
    fn read(mount: &'static str) -> Option<Self> {
        let handle = fs::open(mount.as_bytes(), p::FS_DIRECTORY, p::FS_METADATA, None).ok()?;
        let mut output = p::StorageInfo {
            mount_id: 0,
            backend: 0,
            allocated_bytes: 0,
            total_bytes: 0,
            free_bytes: 0,
            path_bytes: 0,
            volume: [0; 32],
            device: [0; 32],
        };
        let mut path = [0u8; 16];
        let desc = p::StorageDesc {
            size: size_of::<p::StorageDesc>() as u64,
            version: 1,
            flags: p::STORAGE_MOUNT,
            handle: handle.0,
            result: &mut output as *mut _ as u64,
            mount_path: path.as_mut_ptr() as u64,
            capacity: path.len() as u64,
        };
        // SAFETY: descriptor, record and path output are resident and disjoint.
        status(unsafe { p::storage(&desc as *const _ as u64) }).ok()?;
        (output.backend == p::STORAGE_EXT4
            && output.path_bytes == mount.len() as u64
            && &path[..mount.len()] == mount.as_bytes()
            && output.free_bytes <= output.total_bytes)
            .then_some(Self {
                mount,
                device: output.device,
                total: output.total_bytes,
                free: output.free_bytes,
            })
    }
    pub(super) fn matches(self, disk: &Disk) -> bool {
        let name = self.device.split(|&b| b == 0).next().unwrap_or(&[]);
        name.strip_prefix(b"/dev/").unwrap_or(name) == disk.label.as_str().as_bytes()
    }
}

pub(super) struct Model {
    pub cpu: History,
    pub memory: History,
    pub battery: Battery,
    pub summary: Summary,
    pub processes: Buffer<Process>,
    pub disks: Buffer<Disk>,
    pub volumes: [Option<FileSystem>; 2],
    pub process_error: bool,
    pub disk_error: bool,
    pub process_ready: bool,
    scan: Option<ProcessScan>,
    pub uptime: u64,
}
impl Model {
    pub fn new() -> Self {
        Self {
            cpu: History::new(),
            memory: History::new(),
            battery: Battery::default(),
            summary: Summary::default(),
            processes: Buffer::new(),
            disks: Buffer::new(),
            volumes: [None; 2],
            process_error: false,
            disk_error: false,
            process_ready: false,
            scan: None,
            uptime: 0,
        }
    }
    pub fn sample(&mut self, now: u64) {
        self.uptime = now;
        self.battery.sample(now);
        let next = Summary::read();
        self.cpu.push(
            ratio(
                delta(next.counters[0], self.summary.counters[0]),
                delta(next.counters[1], self.summary.counters[1]),
                100,
            )
            .filter(|&v| v <= 100),
        );
        self.memory.push(next.used());
        self.summary = next;
        self.disk_error = self.update_disks().is_err();
        if self.disk_error {
            for disk in self.disks.iter_mut() {
                disk.rates = [None; 2];
                disk.iops = [None; 2];
                disk.read.push(None);
                disk.write.push(None);
                disk.sample = DiskSample::default();
            }
        }
        if self.scan.is_none() {
            match Report::processes() {
                Ok(source) => {
                    self.scan = Some(ProcessScan {
                        source,
                        rows: Buffer::new(),
                        period: self.summary.period,
                    })
                }
                Err(_) => self.process_error = true,
            }
        }
    }
    fn update_disks(&mut self) -> Result<()> {
        let dir = fs::open(b"/sys/disk", p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
        let mut disks = Buffer::new();
        let mut name = [0u8; 256];
        let mut cursor = 0;
        while let Some(entry) = fs::enumerate(&dir, cursor, &mut name)? {
            cursor = entry.next_cookie;
            if entry.kind != p::FS_DIRECTORY_KIND {
                continue;
            }
            if matches!(&name[..entry.name_bytes as usize], b"." | b"..") {
                continue;
            }
            let text = Text::from_bytes(&name[..entry.name_bytes as usize]).ok_or(-22)?;
            let mut disk = self
                .disks
                .iter()
                .find(|d| d.name.as_str() == text.as_str())
                .copied()
                .unwrap_or_else(|| Disk::new(text));
            disk.refresh();
            disks.reserve_additional(1)?;
            disks.push(disk);
        }
        self.disks = disks;
        Ok(())
    }
    pub fn sample_volumes(&mut self) {
        self.volumes = [FileSystem::read("/"), FileSystem::read("/data")];
    }
    pub fn advance_processes(&mut self) -> bool {
        let Some(mut scan) = self.scan.take() else {
            return false;
        };
        match self.advance(&mut scan) {
            Ok(true) => {
                self.processes = scan.rows;
                self.process_error = false;
                self.process_ready = true;
                true
            }
            Ok(false) => {
                self.scan = Some(scan);
                false
            }
            Err(_) => {
                self.process_error = true;
                true
            }
        }
    }
    fn advance(&self, scan: &mut ProcessScan) -> Result<bool> {
        let mut line = [0u8; 768];
        for _ in 0..64 {
            let Some(len) = scan.source.next(&mut line)? else {
                return Ok(true);
            };
            let mut current = Process::parse(&mut line[..len])?;
            if scan.rows.last().is_some_and(|last| last.pid >= current.pid) {
                return Err(-22);
            }
            if let Ok(i) = self.processes.binary_search_by_key(&current.pid, |p| p.pid) {
                let earlier = &self.processes[i];
                current.cpu = ratio(
                    delta(current.samples, earlier.samples),
                    delta(current.stamp, earlier.stamp),
                    scan.period
                        .and_then(|period| period.checked_mul(100))
                        .unwrap_or(0),
                )
                .filter(|_| scan.period.is_some());
            }
            scan.rows.reserve_additional(1)?;
            scan.rows.push(current);
        }
        Ok(false)
    }
}

fn delta(now: Option<u64>, old: Option<u64>) -> Option<u64> {
    now?.checked_sub(old?)
}
fn ratio(n: Option<u64>, d: Option<u64>, scale: u64) -> Option<u64> {
    let duration = d?;
    if duration == 0 {
        return None;
    }
    u64::try_from(u128::from(n?) * u128::from(scale) / u128::from(duration)).ok()
}
