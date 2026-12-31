//! Read-only, kernel-supplied reports. The open description owns its iterator
//! and pending output. Sampling never retains an owner lock across copyout.
mod cpu_samples;
pub(crate) mod platform;

use crate::{
    arch, clock,
    device::Device,
    heap::Owned,
    memory,
    sync::Lock,
    task::Task,
    vfs::{AccessContext, FsResult, Location, Namespace, Sleeping},
};
use core::{
    arch::x86_64::{__cpuid, __cpuid_count},
    fmt::{self, Write},
};

const VERSION: u8 = 2;
const SAMPLE_PERIOD_NS: u64 = cpu_samples::SAMPLE_PERIOD_NS;

#[derive(Clone, Copy)]
struct Identity {
    core: Option<u32>,
    package: Option<u32>,
    core_type: Option<u8>,
    advertised: u16,
    enabled: u16,
}
impl Identity {
    const EMPTY: Self = Self {
        core: None,
        package: None,
        core_type: None,
        advertised: 0,
        enabled: 0,
    };
}

struct CoreIds {
    ids: [u32; memory::temporary::CPU_CAPACITY],
    len: usize,
}

impl CoreIds {
    fn new() -> Self {
        Self {
            ids: [0; memory::temporary::CPU_CAPACITY],
            len: 0,
        }
    }

    /// Each online CPU contributes at most one sparse APIC-derived core ID.
    fn insert(&mut self, id: u32) -> bool {
        if self.ids[..self.len].contains(&id) {
            return false;
        }
        self.ids[self.len] = id;
        self.len += 1;
        true
    }
}

pub(crate) struct CpuObservation {
    identity: Lock<Identity>,
    samples: cpu_samples::Samples,
}
impl CpuObservation {
    pub(crate) const fn new() -> Self {
        Self {
            identity: Lock::new(Identity::EMPTY),
            samples: cpu_samples::Samples::new(),
        }
    }

    /// Capture CPU-local architectural state once, before the online release.
    pub(crate) fn initialize(&self, apic: u32, bsp: bool) {
        let basic = __cpuid(0).eax;
        let extended = __cpuid(0x80000000).eax;
        let features = __cpuid(1);
        let ext = __cpuid(0x80000001);
        let more = if basic >= 7 {
            __cpuid_count(7, 0).ebx
        } else {
            0
        };
        let mut identity = Identity::EMPTY;
        let flags = [
            ext.edx & (1 << 20) != 0,
            ext.edx & (1 << 11) != 0,
            features.edx & (1 << 24) != 0,
            features.edx & (1 << 25) != 0,
            features.edx & (1 << 26) != 0,
            features.ecx & 1 != 0,
            features.ecx & (1 << 9) != 0,
            features.ecx & (1 << 19) != 0,
            features.ecx & (1 << 20) != 0,
            features.ecx & (1 << 28) != 0,
            more & (1 << 5) != 0,
            more & (1 << 16) != 0,
        ];
        for (index, present) in flags.into_iter().enumerate() {
            if present {
                identity.advertised |= 1 << index;
            }
        }
        // The scheduler saves FXSAVE state. cpu_main enables NX, SYSCALL
        // and OSFXSR while explicitly disabling OSXSAVE on every online CPU.
        identity.enabled = identity.advertised & 0x1ff;
        for leaf in [0x1f, 0x0b] {
            if basic < leaf {
                continue;
            }
            let smt = __cpuid_count(leaf, 0);
            let core = __cpuid_count(leaf, 1);
            let shift = |value: u32| value & 31;
            if smt.ebx & 0xffff == 0
                || core.ebx & 0xffff == 0
                || (smt.ecx >> 8) & 255 != 1
                || (core.ecx >> 8) & 255 != 2
                || smt.edx != apic
                || core.edx != apic
                || shift(core.eax) < shift(smt.eax)
            {
                continue;
            }
            let mut package_shift = shift(core.eax);
            for level in 2..32 {
                let next = __cpuid_count(leaf, level);
                if next.ebx & 0xffff == 0 || (next.ecx >> 8) & 255 == 0 {
                    break;
                }
                package_shift = package_shift.max(shift(next.eax));
            }
            let thread_bits = shift(smt.eax);
            identity.core = Some((apic >> thread_bits) << thread_bits);
            identity.package = Some((apic >> package_shift) << package_shift);
            break;
        }
        if basic >= 0x1a {
            identity.core_type = match (__cpuid_count(0x1a, 0).eax >> 24) as u8 {
                0 => None,
                kind => Some(kind),
            };
        }
        *self.identity.lock() = identity;
        if bsp && extended >= 0x80000004 {
            let mut brand = BRAND.lock();
            for (i, leaf) in (0x80000002..=0x80000004).enumerate() {
                let v = __cpuid(leaf);
                for (j, value) in [v.eax, v.ebx, v.ecx, v.edx].into_iter().enumerate() {
                    let at = i * 16 + j * 4;
                    brand[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
        }
    }

    pub(crate) fn tick(&self, busy: bool) {
        self.samples.tick(busy);
    }

    pub(crate) fn enter_idle(&self, now: impl FnOnce() -> u64) {
        self.samples.enter_idle(now);
    }

    pub(crate) fn exit_idle(&self, now: impl FnOnce() -> u64) {
        self.samples.exit_idle(now);
    }
}

static BRAND: Lock<[u8; 48]> = Lock::new([0; 48]);

const FEATURES: &[&str] = &[
    "nx", "syscall", "fxsr", "sse", "sse2", "sse3", "ssse3", "sse4.1", "sse4.2", "avx", "avx2",
    "avx512f",
];

#[derive(Clone)]
pub(crate) enum Report {
    Memory,
    Hardware,
    Power,
    Battery,
    PowerProfile,
    #[cfg(feature = "m44c-attribution")]
    PowerAttribution,
    Uptime,
    Cpu,
    Core(u32),
    Ungrouped,
    IoMem,
    AcpiTable(&'static crate::acpi::export::Table),
    IoPorts,
    Interrupts,
    Processes,
    Usb,
    #[cfg(not(feature = "qualification"))]
    Iommu,
    Crashes,
    Pci {
        vendor_device: u32,
        class_revision: u32,
    },
    #[cfg(not(feature = "qualification"))]
    Disk(crate::block::admin::Name, crate::block::DeviceRef),
}
pub(crate) fn mount(namespace: &Namespace, root: &Location) -> FsResult<()> {
    let target = namespace.resolve(&AccessContext::Kernel, root, b"/sys")?;
    namespace.mount(
        &AccessContext::Kernel,
        &target,
        &crate::node::Instance::reports()?,
    )?;
    let base = namespace.resolve(&AccessContext::Kernel, root, b"/sys")?;
    add(namespace, &base, b"summary", Report::Memory)?;
    add(namespace, &base, b"hardware", Report::Hardware)?;
    add(namespace, &base, b"power", Report::Power)?;
    add(namespace, &base, b"battery", Report::Battery)?;
    if crate::power_profile::present() {
        add(
            namespace,
            &base,
            b"m44c-power-profile",
            Report::PowerProfile,
        )?;
    }
    #[cfg(feature = "m44c-attribution")]
    add(
        namespace,
        &base,
        b"power-attribution",
        Report::PowerAttribution,
    )?;
    add(namespace, &base, b"uptime_ns", Report::Uptime)?;
    add(namespace, &base, b"iomem", Report::IoMem)?;
    let acpi = namespace.report_directory(&base, b"acpi")?;
    for table in crate::acpi::export::tables() {
        let mut name = Text::<32>::new();
        if table
            .signature
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_')
        {
            name.write_str(core::str::from_utf8(&table.signature).unwrap())
                .unwrap();
        } else {
            let signature = u32::from_be_bytes(table.signature);
            write!(name, "TABLE-{signature:08X}").unwrap();
        }
        if table.ordinal != 0 {
            write!(name, "{}", table.ordinal).unwrap();
        }
        add(namespace, &acpi, name.as_bytes(), Report::AcpiTable(table))?;
    }
    add(namespace, &base, b"ioports", Report::IoPorts)?;
    add(namespace, &base, b"interrupts", Report::Interrupts)?;
    add(namespace, &base, b"processes", Report::Processes)?;
    add(namespace, &base, b"usb", Report::Usb)?;
    #[cfg(not(feature = "qualification"))]
    add(namespace, &base, b"iommu", Report::Iommu)?;
    add(namespace, &base, b"crashes", Report::Crashes)?;
    namespace.report_directory(&base, b"disk")?;
    let pci = namespace.report_directory(&base, b"pci")?;
    for address in crate::pci::inventory() {
        let mut name = Text::<16>::new();
        let bdf = address.function.0;
        let bus = bdf >> 16;
        let slot = (bdf >> 11) & 0x1f;
        let number = (bdf >> 8) & 7;
        if address.segment != 0 {
            write!(name, "{:04x}:", address.segment).expect("PCI segment number");
        }
        write!(name, "{bus:02x}:{slot:02x}.{number}").expect("PCI function address");
        add(
            namespace,
            &pci,
            name.as_bytes(),
            Report::Pci {
                vendor_device: address.read(0),
                class_revision: address.read(8),
            },
        )?;
    }
    let cpu = namespace.report_directory(&base, b"cpu")?;
    add(namespace, &cpu, b"summary", Report::Cpu)?;
    add(namespace, &cpu, b"ungrouped", Report::Ungrouped)?;
    let mut seen = CoreIds::new();
    let mut result = Ok(());
    arch::each_online(|c| {
        let core = c.observation.identity.lock().core;
        if result.is_ok()
            && let Some(id) = core
            && seen.insert(id)
        {
            let mut name = Text::<16>::new();
            write!(name, "core{id}").expect("APIC core identifier");
            result = add(namespace, &cpu, name.as_bytes(), Report::Core(id));
        }
    });
    result
}

#[cfg(not(feature = "qualification"))]
pub(crate) struct DiskReport {
    base: Location,
    directory: Location,
    id: crate::block::admin::Name,
}

#[cfg(not(feature = "qualification"))]
impl DiskReport {
    /// Retire `/sys/disk/<id>/stats` and `/sys/disk/<id>`. The caller
    /// serializes retirement under the removable registry lock and invokes
    /// this at most once after devfs nodes are removed.
    pub(crate) fn retire(&self, namespace: &Namespace) -> FsResult<()> {
        namespace.remove_report(&self.directory, b"stats")?;
        namespace.remove_report(&self.base, self.id.bytes())
    }
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn register_disk(
    namespace: &Namespace,
    id: crate::block::admin::Name,
    device_name: crate::block::admin::Name,
    disk: crate::block::DeviceRef,
) -> FsResult<DiskReport> {
    let base = namespace.resolve(&AccessContext::Kernel, &namespace.root()?, b"/sys/disk")?;
    let directory = namespace.report_directory(&base, id.bytes())?;
    if let Err(error) = add(
        namespace,
        &directory,
        b"stats",
        Report::Disk(device_name, disk),
    ) {
        let _ = namespace.remove_report(&base, id.bytes());
        return Err(error);
    }
    Ok(DiskReport {
        base,
        directory,
        id,
    })
}

fn add(namespace: &Namespace, directory: &Location, name: &[u8], report: Report) -> FsResult<()> {
    namespace
        .register(directory, name, Device::report(report)?)
        .map(drop)
}

#[derive(Clone, Copy)]
struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Text<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}
impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn quoted(out: &mut impl Write, mut bytes: &[u8]) -> fmt::Result {
    out.write_char('"')?;
    while !bytes.is_empty() {
        let (prefix, invalid) = match core::str::from_utf8(bytes) {
            Ok(text) => (text, 0),
            Err(error) => (
                core::str::from_utf8(&bytes[..error.valid_up_to()]).expect("validated prefix"),
                error
                    .error_len()
                    .unwrap_or(bytes.len() - error.valid_up_to()),
            ),
        };
        for ch in prefix.chars() {
            match ch {
                '"' | '\\' => {
                    out.write_char('\\')?;
                    out.write_char(ch)?;
                }
                _ if ch.is_control() => write!(out, "\\u{:04x}", u32::from(ch))?,
                _ => out.write_char(ch)?,
            }
        }
        bytes = &bytes[prefix.len()..];
        for &byte in &bytes[..invalid] {
            write!(out, "\\u{byte:04x}")?;
        }
        bytes = &bytes[invalid..];
    }
    out.write_char('"')
}

fn optional<T: fmt::Display>(out: &mut impl Write, value: Option<T>) -> fmt::Result {
    match value {
        Some(n) => write!(out, "{n}"),
        None => out.write_str("null"),
    }
}

fn bits(out: &mut impl Write, mask: u16) -> fmt::Result {
    out.write_char('[')?;
    let mut separator = "";
    for (index, name) in FEATURES.iter().enumerate() {
        if mask & (1 << index) != 0 {
            write!(out, "{separator}\"{name}\"")?;
            separator = ",";
        }
    }
    out.write_char(']')
}

fn logical(out: &mut impl Write, cpu: &arch::Cpu) -> fmt::Result {
    let sample = cpu.observation.samples.read(crate::process::now);
    let identity = *cpu.observation.identity.lock();
    write!(
        out,
        "{{\"cpu_id\":{},\"apic_id\":{},\"cpu_samples\":",
        cpu.index, cpu.apic
    )?;
    optional(out, sample.map(|(total, _)| total))?;
    out.write_str(",\"busy_samples\":")?;
    optional(out, sample.map(|(_, busy)| busy))?;
    out.write_str(",\"advertised\":")?;
    bits(out, identity.advertised)?;
    out.write_str(",\"enabled\":")?;
    bits(out, identity.enabled)?;
    out.write_char('}')
}

fn cpu_summary(out: &mut impl Write) -> fmt::Result {
    let mut online = 0;
    let mut seen = CoreIds::new();
    let mut identified = 0;
    let mut samples = Some((0u64, 0u64));
    arch::each_online(|c| {
        online += 1;
        if let Some(id) = c.observation.identity.lock().core {
            identified += 1;
            seen.insert(id);
        }
        samples = samples
            .zip(c.observation.samples.read(crate::process::now))
            .and_then(|((total, busy), (local_total, local_busy))| {
                let total = total.checked_add(local_total)?;
                (total != u64::MAX).then_some((total, busy + local_busy))
            });
    });
    write!(
        out,
        "{{\"version\":{VERSION},\"sampled_at_ns\":{},\"cpu_model\":",
        crate::process::now()
    )?;
    let brand = *BRAND.lock();
    let end = brand.iter().position(|&b| b == 0).unwrap_or(brand.len());
    let model = core::str::from_utf8(&brand[..end])
        .unwrap_or("")
        .trim_matches(' ');
    if model.is_empty() || !model.bytes().all(|c| (32..=126).contains(&c)) {
        out.write_str("null")?;
    } else {
        quoted(out, model.as_bytes())?;
    }
    write!(out, ",\"online_cpus\":{online},\"physical_cores\":")?;
    optional(out, (identified == online).then_some(seen.len))?;
    out.write_str(",\"ungrouped_cpu_ids\":[")?;
    let mut separator = "";
    let mut status = Ok(());
    arch::each_online(|cpu| {
        if status.is_ok() && cpu.observation.identity.lock().core.is_none() {
            status = write!(out, "{separator}{}", cpu.index);
            separator = ",";
        }
    });
    status?;
    out.write_str("],\"cpu_samples\":")?;
    optional(out, samples.map(|(total, _)| total))?;
    out.write_str(",\"busy_samples\":")?;
    optional(out, samples.map(|(_, busy)| busy))?;
    writeln!(out, ",\"cpu_sample_period_ns\":{SAMPLE_PERIOD_NS}}}")
}

pub struct Reader {
    report: Report,
    cursor: Sleeping<Cursor>,
}
struct Cursor {
    text: Text<1536>,
    delivered: usize,
    stage: u8,
    index: usize,
    memory: Option<crate::boot::MemoryEntries>,
    platform_range: Option<&'static platform::Range>,
    platform_loss: bool,
    process_ceiling: u64,
    last_pid: u64,
    viewer: Option<crate::process_observation::Viewer>,
}
impl Reader {
    pub(crate) fn open(report: Report) -> Result<Owned<Self>, i64> {
        let (platform_range, platform_loss) = match report {
            Report::IoMem => platform::ranges(true),
            Report::IoPorts => platform::ranges(false),
            _ => (None, false),
        };
        let mut cursor = Cursor {
            platform_range,
            platform_loss,
            text: Text::new(),
            delivered: 0,
            stage: 0,
            index: 0,
            memory: matches!(report, Report::IoMem).then(crate::boot::memory_entries),
            process_ceiling: if matches!(report, Report::Processes) {
                crate::process_observation::ceiling()
            } else {
                0
            },
            last_pid: 0,
            viewer: None,
        };
        let short = match report {
            Report::Cpu
            | Report::Hardware
            | Report::Memory
            | Report::Uptime
            | Report::Crashes
            | Report::Pci { .. } => true,
            #[cfg(not(feature = "qualification"))]
            Report::Disk(..) => true,
            _ => false,
        };
        if short {
            cursor.advance(&report).map_err(|_| -75)?;
        }
        Owned::new(Self {
            report,
            cursor: Sleeping::new(cursor),
        })
        .map_err(|_| -12)
    }

    pub(crate) fn authorize_open(&self, caller: &Task) -> Result<(), i64> {
        if matches!(self.report, Report::Processes) {
            self.cursor.lock().map_err(crate::filesystem::errno)?.viewer =
                Some(crate::process_observation::Viewer::new(caller));
        }
        Ok(())
    }

    fn authorize_read(&self, caller: &Task, cursor: &Cursor) -> Result<(), i64> {
        if matches!(self.report, Report::Processes)
            && cursor.viewer != Some(crate::process_observation::Viewer::new(caller))
        {
            return Err(-13);
        }
        Ok(())
    }

    pub(crate) fn read(&self, caller: &Task, address: u64, len: usize) -> Result<u64, i64> {
        if len == 0 {
            return Ok(0);
        }
        let mut cursor = self.cursor.lock().map_err(crate::filesystem::errno)?;
        self.authorize_read(caller, &cursor)?;
        if cursor.delivered == cursor.text.len {
            cursor.advance(&self.report).map_err(|_| -75)?;
        }
        let n = len.min(cursor.text.len - cursor.delivered);
        if n == 0 {
            return Ok(0);
        }
        #[cfg(feature = "m38a-report-tests")]
        if len == 173
            && matches!(self.report, Report::Processes)
            && caller.space.observation.name.bytes() == b"m38a_probe"
        {
            // Park after staging and before acquiring the VM guard. The test
            // controller cancels this exact PID through the normal call 57.
            let pid = caller.space.observation.pid;
            let delivered = cursor.delivered;
            let flags = arch::disable();
            crate::task::prepare_park(crate::task::current());
            crate::log!("M38A_REPORT parked pid={pid} delivered={delivered}\n");
            crate::task::park(flags);
            if caller.cancellation_requested() {
                assert_eq!(cursor.delivered, delivered);
                crate::log!("M38A_REPORT cancelled pid={pid} delivered={delivered}\n");
            }
        }
        if caller.cancellation_requested() {
            return Err(-125);
        }
        let vm = caller.space.resident().map_err(|_| -125)?;
        if caller.cancellation_requested() {
            return Err(-125);
        }
        self.authorize_read(caller, &cursor)?;
        vm.writable(address, n as u64).map_err(|_| -14)?;
        vm.write(
            address,
            &cursor.text.as_bytes()[cursor.delivered..cursor.delivered + n],
        )
        .expect("validated resident report destination");
        cursor.delivered += n;
        Ok(n as u64)
    }
}
impl Cursor {
    fn advance(&mut self, report: &Report) -> fmt::Result {
        self.text.len = 0;
        self.delivered = 0;
        let out = &mut self.text;
        if let Report::AcpiTable(table) = report {
            let chunk = table.chunk(self.index);
            let copied = out.bytes.len().min(chunk.len());
            out.bytes[..copied].copy_from_slice(&chunk[..copied]);
            out.len = copied;
            self.index += copied;
            return Ok(());
        }
        if self.stage == 0 {
            self.stage = 1;
            match report {
                Report::AcpiTable(_) => unreachable!(),
                Report::Power => {
                    self.stage = 3;
                    let power = crate::aml::power_status();
                    write!(out, "{{\"version\":{VERSION},\"charge_percent\":")?;
                    optional(out, power.charge)?;
                    out.write_str(",\"ac_connected\":")?;
                    optional(out, power.ac)?;
                    write!(out, ",\"battery_critical\":{}", power.critical)?;
                    let panel = crate::panel_backlight::snapshot();
                    out.write_str(",\"panel_brightness\":")?;
                    optional(out, panel.map(|(brightness, _)| brightness))?;
                    out.write_str(",\"lid_close_sequence\":")?;
                    optional(out, panel.map(|(_, sequence)| sequence))?;
                    return out.write_str("}\n");
                }
                Report::Battery => {
                    self.stage = 3;
                    let power = crate::aml::power_status();
                    out.write_str("{\"version\":1,\"sampled_at_ns\":")?;
                    optional(out, power.sampled_at_ns)?;
                    out.write_str(",\"ac_connected\":")?;
                    optional(out, power.ac)?;
                    out.write_str(",\"unit\":")?;
                    match power.battery_unit {
                        Some(unit) => quoted(out, unit.as_bytes())?,
                        None => out.write_str("null")?,
                    }
                    out.write_str(",\"remaining\":")?;
                    optional(out, power.battery_remaining)?;
                    out.write_str(",\"last_full\":")?;
                    optional(out, power.battery_last_full)?;
                    out.write_str(",\"present\":")?;
                    optional(out, power.battery_present)?;
                    out.write_str(",\"charge_percent\":")?;
                    optional(out, power.charge)?;
                    out.write_str(",\"state\":")?;
                    match power.battery_state {
                        Some(state) => quoted(out, state.as_bytes())?,
                        None => out.write_str("null")?,
                    }
                    out.write_str(",\"rate\":")?;
                    optional(out, power.battery_rate)?;
                    out.write_str(",\"voltage_mv\":")?;
                    optional(out, power.battery_voltage)?;
                    return out.write_str("}\n");
                }
                Report::PowerProfile => {
                    self.stage = 3;
                    return crate::power_profile::write_snapshot(out);
                }
                #[cfg(feature = "m44c-attribution")]
                Report::PowerAttribution => {
                    self.stage = 3;
                    return crate::power_attribution::write_snapshot(out);
                }
                Report::Crashes => {
                    self.stage = 3;
                    let (queued, dropped, storage_failures) = crate::crash::status();
                    return writeln!(
                        out,
                        "{{\"version\":1,\"queued\":{queued},\"dropped\":{dropped},\"storage_failures\":{storage_failures}}}"
                    );
                }
                Report::Pci {
                    vendor_device,
                    class_revision,
                } => {
                    self.stage = 3;
                    let vendor = vendor_device & 0xffff;
                    let device = vendor_device >> 16;
                    let class = class_revision >> 8;
                    return writeln!(
                        out,
                        "{{\"version\":{VERSION},\"vendor\":{vendor},\"device\":{device},\"class\":{class}}}"
                    );
                }
                Report::Uptime => {
                    self.stage = 3;
                    return writeln!(
                        out,
                        "{{\"version\":{VERSION},\"uptime_ns\":{}}}",
                        clock::monotonic_ns().expect("boot clock")
                    );
                }
                Report::Hardware => {
                    self.stage = 3;
                    let identity = crate::smbios::identity();
                    write!(out, "{{\"version\":{VERSION},\"chassis_type\":")?;
                    optional(out, identity.chassis_type)?;
                    for (key, value) in [
                        ("manufacturer", identity.manufacturer),
                        ("product_name", identity.product_name),
                        ("product_version", identity.product_version),
                        ("product_sku", identity.product_sku),
                        ("firmware_vendor", identity.firmware_vendor),
                        ("firmware_version", identity.firmware_version),
                        ("firmware_date", identity.firmware_date),
                    ] {
                        write!(out, ",\"{key}\":")?;
                        if let Some(value) = value {
                            quoted(out, value.bytes())?;
                        } else {
                            out.write_str("null")?;
                        }
                    }
                    return out.write_str("}\n");
                }
                Report::Memory => {
                    let (total, free) = memory::physical_usage();
                    self.stage = 3;
                    write!(
                        out,
                        "{{\"version\":{VERSION},\"sampled_at_ns\":{},\"memory_total_bytes\":{total},\"memory_available_bytes\":{free},\"kernel_release\":{},\"build_date\":\"{}\",\"architecture\":\"x86-64\",\"firmware_type\":",
                        crate::process::now(),
                        crate::startup::KERNEL_RELEASE_JSON,
                        crate::startup::BUILD_DATE
                    )?;
                    if let Some(firmware) = crate::boot::firmware_name() {
                        quoted(out, firmware.as_bytes())?;
                    } else {
                        out.write_str("null")?;
                    }
                    return out.write_str("}\n");
                }
                #[cfg(not(feature = "qualification"))]
                Report::Disk(name, disk) => {
                    self.stage = 3;
                    let counters = disk.statistics();
                    let g = disk.geometry();
                    let size = u64::from(g.logical_size);
                    write!(
                        out,
                        "{{\"version\":{VERSION},\"sampled_at_ns\":{},\"capacity_bytes\":",
                        crate::process::now()
                    )?;
                    optional(out, size.checked_mul(g.blocks))?;
                    write!(out, ",\"logical_block_bytes\":{size},\"device_name\":")?;
                    quoted(out, name.bytes())?;
                    for (i, label) in [
                        "read_operations",
                        "write_operations",
                        "read_bytes",
                        "write_bytes",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        write!(out, ",\"{label}\":")?;
                        optional(out, counters.map(|v| v[i]))?;
                    }
                    return out.write_str("}\n");
                }
                Report::Cpu => {
                    self.stage = 3;
                    return cpu_summary(out);
                }
                Report::Core(id) => {
                    let id = *id;
                    let mut identity = None;
                    arch::each_online(|cpu| {
                        let candidate = *cpu.observation.identity.lock();
                        if candidate.core == Some(id) && identity.is_none() {
                            identity = Some(candidate);
                        }
                    });
                    let identity = identity.unwrap_or(Identity::EMPTY);
                    write!(
                        out,
                        "{{\"version\":{VERSION},\"core_id\":{id},\"package_id\":"
                    )?;
                    optional(out, identity.package)?;
                    out.write_str(",\"core_type\":")?;
                    optional(out, identity.core_type)?;
                    return out.write_str(",\"logical_cpus\":[\n");
                }
                Report::Ungrouped => {
                    return writeln!(out, "{{\"version\":{VERSION},\"logical_cpus\":[");
                }
                Report::Processes => {
                    return writeln!(out, "{{\"version\":{VERSION},\"processes\":[");
                }
                Report::IoMem | Report::IoPorts => {
                    let status = if self.platform_loss {
                        "incomplete"
                    } else {
                        "available"
                    };
                    return writeln!(
                        out,
                        "{{\"version\":{VERSION},\"status\":\"{status}\",\"ranges\":["
                    );
                }
                Report::Usb => return writeln!(out, "{{\"version\":{VERSION},\"devices\":["),
                #[cfg(not(feature = "qualification"))]
                Report::Iommu => {
                    let (advertised, active, reason) = crate::pci::dma_status();
                    out.write_str("{\"version\":1,\"advertised\":")?;
                    match advertised {
                        Some(name) => quoted(out, name.as_bytes())?,
                        None => out.write_str("null")?,
                    }
                    out.write_str(",\"mode\":")?;
                    match active {
                        Some(name) => quoted(out, name.as_bytes())?,
                        None => out.write_str("null")?,
                    }
                    return writeln!(out, ",\"reason\":\"{reason}\",\"controllers\":[");
                }
                Report::Interrupts => return writeln!(out, "{{\"version\":{VERSION},\"routes\":["),
            }
        }
        if self.stage == 3 {
            return Ok(());
        }
        let separator = if self.stage == 2 { "," } else { "" };
        match report {
            Report::AcpiTable(_) => unreachable!(),
            #[cfg(not(feature = "qualification"))]
            Report::Iommu => {
                // PCI function identity is stable even if a domain retires.
                let next = crate::pci::native_storage_functions()
                    .find(|function| (function.0 as usize) + 1 > self.index);
                if let Some(function) = next {
                    let pci = function.0;
                    let separator = if self.stage == 1 { "" } else { "," };
                    self.stage = 2;
                    self.index = (pci as usize) + 1;
                    write!(
                        out,
                        "{separator}{{\"pci\":\"{:02x}:{:02x}.{}\",\"mode\":",
                        pci >> 16,
                        (pci >> 11) & 31,
                        (pci >> 8) & 7
                    )?;
                    match crate::pci::controller_dma_mode(function) {
                        Some(name) => quoted(out, name.as_bytes())?,
                        None => out.write_str("null")?,
                    }
                    return out.write_str("}\n");
                }
                self.stage = 3;
                return out.write_str("]}\n");
            }
            Report::Usb => {
                #[cfg(not(feature = "qualification"))]
                if let Some((index, path, device)) = crate::usb::inventory::next(self.index) {
                    self.index = index;
                    let pci = device.controller;
                    write!(
                        out,
                        "{separator}{{\"controller\":\"{:02x}:{:02x}.{}\",\"port\":{},\"path\":\"{}\",\"speed\":\"{}\",\"vendor\":{},\"product\":{},\"kind\":\"{}\",\"manufacturer\":",
                        pci >> 16,
                        (pci >> 11) & 31,
                        (pci >> 8) & 7,
                        path.root,
                        path,
                        device.speed,
                        device.vendor,
                        device.product,
                        device.kind,
                    )?;
                    for (index, name) in [device.manufacturer, device.name].into_iter().enumerate()
                    {
                        if index == 1 {
                            out.write_str(",\"name\":")?;
                        }
                        match name {
                            Some(name) => quoted(out, name.bytes())?,
                            None => out.write_str("null")?,
                        }
                    }
                    if let Some(transport) = device.transport {
                        out.write_str(",\"transport\":")?;
                        quoted(out, transport.as_bytes())?;
                    }
                    self.stage = 2;
                    return out.write_str("}\n");
                }
                self.stage = 3;
                return out.write_str("]}\n");
            }
            Report::Processes => {
                let viewer = self.viewer.ok_or(fmt::Error)?;
                if let Some(row) =
                    crate::process_observation::next(viewer, self.last_pid, self.process_ceiling)
                {
                    write!(
                        out,
                        "{separator}{{\"pid\":{},\"sampled_at_ns\":{},\"cpu_samples\":",
                        row.pid,
                        crate::process::now()
                    )?;
                    optional(out, row.samples)?;
                    write!(
                        out,
                        ",\"resident_bytes\":{},\"threads\":{},\"owner_scope\":\"{}\",\"can_terminate\":{},\"termination_context\":\"{}\",\"name\":",
                        row.resident,
                        row.threads,
                        row.owner,
                        row.can_terminate,
                        row.termination_context
                    )?;
                    let state = match row.name {
                        Some(name) if !name.bytes().is_empty() => {
                            quoted(out, name.bytes())?;
                            if name.truncated {
                                "truncated"
                            } else {
                                "available"
                            }
                        }
                        other => {
                            out.write_str("null")?;
                            if other.is_some() {
                                "unavailable"
                            } else {
                                "withheld"
                            }
                        }
                    };
                    writeln!(out, ",\"name_state\":\"{state}\"}}")?;
                    self.last_pid = row.pid;
                } else {
                    self.stage = 3;
                }
            }
            Report::IoMem | Report::IoPorts => {
                if matches!(report, Report::IoMem) {
                    if let Some(entry) = self.memory.as_mut().unwrap().next() {
                        self.stage = 2;
                        return writeln!(
                            out,
                            "{separator}{{\"start\":{},\"end\":{},\"boot_kind\":{}}}",
                            entry.base,
                            entry.base + entry.len,
                            entry.kind
                        );
                    }
                } else if let Some(&(start, end, owner)) = platform::FIXED_PORTS.get(self.index) {
                    self.stage = 2;
                    self.index += 1;
                    return writeln!(
                        out,
                        "{separator}{{\"start\":{start},\"end\":{end},\"owner\":\"{owner}\"}}"
                    );
                }
                if let Some(range) = self.platform_range {
                    writeln!(
                        out,
                        "{separator}{{\"start\":{},\"end\":{},\"owner\":\"{}\"}}",
                        range.start, range.end, range.owner
                    )?;
                    self.platform_range = range.next;
                } else {
                    self.stage = 3;
                }
            }
            Report::Interrupts => {
                if self.index < 2 {
                    self.stage = 2;
                    let (vector, owner) = [(64, "lapic-timer"), (65, "reschedule-ipi")][self.index];
                    self.index += 1;
                    return writeln!(
                        out,
                        "{separator}{{\"vector\":{vector},\"type\":\"local-apic\",\"owner\":\"{owner}\",\"target\":\"all-online\"}}"
                    );
                }
                if let Some((vector, route)) = platform::irq(self.index - 2) {
                    self.index = vector + 3;
                    let kind = if route.gsi.is_some() {
                        "io-apic"
                    } else {
                        "msi-x"
                    };
                    write!(
                        out,
                        "{separator}{{\"vector\":{vector},\"type\":\"{kind}\",\"owner\":\"{}\",\"target_apic_id\":{},\"masked\":",
                        route.owner, route.apic
                    )?;
                    optional(out, route.masked)?;
                    if let Some(gsi) = route.gsi {
                        write!(
                            out,
                            ",\"gsi\":{gsi},\"level\":{},\"active_low\":{}",
                            route.level.unwrap(),
                            route.low.unwrap()
                        )?;
                    }
                    if let Some(pci) = route.pci {
                        write!(out, ",\"pci_function\":{pci}")?;
                    }
                    out.write_str("}\n")?;
                } else {
                    self.stage = 3;
                }
            }
            Report::Core(_) | Report::Ungrouped => {
                let core = if let Report::Core(id) = report {
                    Some(*id)
                } else {
                    None
                };
                let mut next = None;
                arch::each_online(|cpu| {
                    if next.is_none()
                        && cpu.index >= self.index
                        && cpu.observation.identity.lock().core == core
                    {
                        next = Some(cpu);
                    }
                });
                if let Some(cpu) = next {
                    out.write_str(separator)?;
                    logical(out, cpu)?;
                    out.write_char('\n')?;
                    self.index = cpu.index + 1;
                } else {
                    self.stage = 3;
                }
            }
            _ => unreachable!(),
        }
        if self.stage == 3 {
            out.write_str("]}\n")
        } else {
            self.stage = 2;
            Ok(())
        }
    }
}
