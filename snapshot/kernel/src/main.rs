#![no_std]
#![no_main]
mod acpi;
mod acpi_ec;
mod acpi_events;
mod aml;
mod aml_resources;
mod arch;
mod authority;
mod block;
#[cfg(feature = "block-tests")]
mod block_tests;
mod boot;
mod clock;
mod console;
mod console_job;
mod console_session;
#[cfg(feature = "console-tests")]
mod console_tests;
mod console_virtual;
mod crash;
#[cfg(feature = "qualification")]
mod demand_tests;
mod device;
#[cfg(feature = "qualification")]
mod device_tests;
mod directory_index;
#[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
mod dma;
mod executable;
#[cfg(feature = "qualification")]
mod executable_tests;
mod ext4;
mod filesystem;
#[cfg(feature = "qualification")]
mod filesystem_tests;
mod framebuffer;
mod fs_bytes;
mod fs_ref;
mod fuse;
mod futex;
mod graphics;
#[cfg(feature = "graphics-tests")]
mod graphics_tests;
mod heap;
#[cfg(feature = "qualification")]
mod heap_tests;
mod i2c_trackpad;
mod i8042;
#[cfg(feature = "m44c-io-trace")]
mod idle_io_trace;
#[cfg(feature = "init-tests")]
mod init_tests;
mod input;
mod ioapic;
mod ipc;
#[cfg(feature = "qualification")]
mod keyboard_tests;
mod klog;
#[cfg(feature = "qualification")]
mod line_tests;
mod login;
#[cfg(feature = "m23-tests")]
mod m23_tests;
#[cfg(feature = "m27-handoff-probe")]
mod m27_handoff;
#[cfg(feature = "m27-vtd-tests")]
mod m27_vtd_tests;
#[cfg(feature = "m33-tests")]
mod m33_tests;
#[cfg(feature = "m39e-mapping-tests")]
mod mapping_tests;
mod memory;
mod node;
#[cfg(not(feature = "qualification"))]
mod nvme;
#[cfg(all(feature = "m45f-nvme-tests", not(feature = "qualification")))]
mod nvme_tests;
#[cfg(feature = "m39d-paging-tests")]
mod paging_tests;
mod panel_backlight;
mod pci;
#[cfg(feature = "m42b-profile")]
mod performance;
mod platform_power;
mod pm_timer;
mod power;
#[cfg(feature = "m44c-attribution")]
mod power_attribution;
mod power_profile;
mod process;
mod process_members;
mod process_observation;
#[cfg(feature = "qualification")]
mod process_tests;
#[cfg(feature = "qualification")]
mod qualification;
mod ramfs;
mod seat;
mod serial;
mod shared;
mod smbios;
mod startup;
mod streams;
mod surface;
mod sync;
mod system_reports;
mod task;
mod threads;
#[cfg(feature = "trackpad-handoff-trace")]
mod trackpad_trace;
#[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
mod usb;
#[cfg(not(feature = "qualification"))]
mod userfs;
mod vfs;
mod vfs_revision;
#[cfg(feature = "qualification")]
mod vfs_tests;
mod virtio_blk;
mod virtio_fs;
mod virtio_gpu;
mod virtio_input;
mod virtio_pci;
#[cfg(feature = "qualification")]
mod vm_tests;
mod wall_clock;

#[unsafe(no_mangle)]
extern "C" fn _start(magic: u64, record: u64) -> ! {
    arch::disable();
    serial::init();
    // SAFETY: entry is the unique BSP continuation before loader consumers.
    unsafe { boot::bind(magic, record) };
    let framebuffer = framebuffer::discover();
    framebuffer::init(framebuffer.as_ref());
    crate::klog::public!(
        "OS VERSION: {}",
        core::str::from_utf8(crate::startup::version()).unwrap()
    );
    if crate::startup::LABEL.is_none() {
        crate::klog::public!(
            "VERSION ERROR: missing or invalid config/version.jsonc; see /etc/version.jsonc"
        );
    }
    crate::klog::public!("Gultall kernel boot");
    crate::klog::public!("BOOT 2: validating CPU inventory");
    arch::report_boot_cpu();
    power_profile::capture();
    #[cfg(feature = "boot-panic-test")]
    early_boot_test();
    crate::klog::public!("BOOT 3: initializing physical RAM");
    let totals = memory::init();
    startup::inventory(1, totals.usable);
    arch::validate_device_cache();
    memory::temporary::enable();
    memory::adopt_native_root(boot::handoff().root).expect("native bootstrap root incomplete");
    memory::install_frame_metadata().expect("frame metadata allocation failed");
    boot::snapshot_memory().expect("memory inventory snapshot exhausted RAM");
    memory::prepare_firmware_resources().expect("firmware resource mappings unavailable");
    crate::system_reports::platform::memory(
        arch::local_apic_phys(),
        arch::local_apic_phys() + gultall_core::PAGE,
        "local-apic",
    );
    crate::framebuffer::buffer_console();
    if boot::flag(b"boot-details") {
        crate::framebuffer::finish_splash();
    }
    crate::klog::public!("BOOT 6: kernel mappings active");
    startup::kernel(b"Kernel mappings active", 25);
    #[cfg(feature = "qualification")]
    framebuffer::finish_splash();
    memory::report(&totals);
    startup::kernel(b"Initializing devices and clock...", 33);
    crate::klog::public!("BOOT 7: validating ACPI");
    #[cfg(feature = "qualification")]
    memory::qualify_firmware_mapping();
    #[cfg(feature = "m27-handoff-probe")]
    m27_handoff::show();
    let (madt, apics) = acpi::validate();
    let cpu_count = apics.cpu_count() as u64;
    startup::inventory(cpu_count, totals.usable);
    smbios::capture();
    #[cfg(feature = "m42b-profile")]
    performance::checkpoint("acpi-complete");
    crate::clock::calibrate_tsc();
    crate::clock::report_boot_selection();
    klog::event(format_args!("Boot clock initialized"));
    #[cfg(feature = "m27-vtd-tests")]
    m27_vtd_tests::run();
    crate::wall_clock::init();
    let selection = boot::disk_selection();
    let profile = boot::profile();
    #[cfg(not(feature = "qualification"))]
    let firmware_display = profile == boot::Profile::FirmwareDesktop
        || (profile == boot::Profile::Default
            && !pci::functions().any(|f| f.read(0) == 0x1050_1af4));
    #[cfg(not(feature = "qualification"))]
    if firmware_display && !boot::flag(b"m44-no-panel") {
        panel_backlight::discover();
    }
    let trackpad_diagnostics = profile == boot::Profile::TrackpadDiagnostics;
    if trackpad_diagnostics {
        console::configure_diagnostics();
    }
    let firmware_input = !cfg!(feature = "qualification") || trackpad_diagnostics;
    if firmware_input {
        ioapic::discover_aux(madt);
    }
    let power = platform_power::discover();
    let firmware = aml::discover_boot(
        firmware_input && !boot::flag(b"no-acpi-trackpad"),
        trackpad_diagnostics,
        power.has_sleep_control(),
    );
    if let Some(trackpad) = firmware.trackpad {
        i2c_trackpad::probe(madt, trackpad_diagnostics, trackpad);
    }
    power.publish(firmware.sleep_types);
    if !boot::flag(b"m44-no-sci") {
        aml::prepare_events(madt);
    } else {
        crate::klog::public!("ACPI SCI disabled by the boot entry");
    }
    #[cfg(feature = "m23-tests")]
    crate::m23_tests::set_boot_case(boot::m23_case());
    #[cfg(feature = "panic-trace-test")]
    set_panic_trace_case(boot::panic_trace_case());
    #[cfg(not(feature = "qualification"))]
    let mut usb_search = None;
    #[cfg(not(feature = "qualification"))]
    let mut explicit_usb = None;
    match selection {
        Ok(Some((boot::BootDevice::Pci(function), profile))) => {
            crate::block::boot_disk::select(function, profile);
            #[cfg(not(feature = "qualification"))]
            if matches!(profile, crate::ext4::Profile::System) {
                let volumes = boot::system_volumes(boot::SystemDevice::Fixed)
                    .expect("invalid system GPT selection");
                if function.read(8) >> 8 == 0x0c_03_30 {
                    explicit_usb = Some(function);
                    usb_search = Some(usb::BootSearch {
                        function: Some(function),
                        identity: volumes.disk,
                    });
                }
                crate::block::boot_disk::select_volumes(volumes);
            }
        }
        #[cfg(not(feature = "qualification"))]
        Ok(Some((boot::BootDevice::Auto, _))) => {
            let volumes = boot::system_volumes(boot::SystemDevice::Auto)
                .expect("invalid automatic system GPT selection");
            usb_search = Some(usb::BootSearch {
                function: None,
                identity: volumes.disk,
            });
            crate::block::boot_disk::select_volumes(volumes);
        }
        #[cfg(not(feature = "qualification"))]
        Ok(Some((boot::BootDevice::Nvme, _))) => {
            let volumes = boot::system_volumes(boot::SystemDevice::Nvme)
                .expect("invalid NVMe system GPT selection");
            crate::block::boot_disk::select_volumes(volumes);
        }
        #[cfg(not(feature = "qualification"))]
        Ok(Some((boot::BootDevice::Virtio, _))) => {
            let volumes = boot::system_volumes(boot::SystemDevice::Virtio)
                .expect("invalid virtio system GPT selection");
            crate::block::boot_disk::select_volumes(volumes);
        }
        Ok(None) => {}
        Err(boot::DiskSelectionError::System) => panic!("invalid system-disk setting"),
        Err(boot::DiskSelectionError::Data) => {
            crate::klog::event(format_args!("ext4: invalid boot disk setting"));
        }
    }
    #[cfg(feature = "disk-fixtures")]
    {
        let (function, disk, root) = boot::fixture_root().expect("invalid fixture root selector");
        crate::block::boot_disk::select_fixture(function, disk, root);
    }
    #[cfg(not(feature = "disk-fixtures"))]
    assert!(
        crate::block::boot_disk::system_selected(),
        "system GPT root is required"
    );
    match boot::host_share() {
        Ok(Some(tag)) => virtio_fs::select(tag),
        Ok(None) => {}
        Err(_) => klog::event(format_args!("virtio-fs: invalid host-share setting")),
    }
    #[cfg(not(feature = "qualification"))]
    if crate::block::boot_disk::system_selected() {
        match pci::activate_native_storage(usb_search, cpu_count) {
            Ok(()) => (),
            Err(error) => {
                crate::klog::public!("PCI DMA: native storage activation failed: {error:?}");
                if error == gultall_core::Error::Invalid {
                    panic!(
                        "system root mount failed: invalid ownership or ambiguous boot identity"
                    );
                }
            }
        }
        if let Some(function) = explicit_usb {
            use crate::block::boot_disk::{self, BootError};
            let disk = usb::root()
                .filter(|(found, _)| found.0 == function.0)
                .map(|(_, disk)| disk)
                .ok_or(BootError::Absent);
            boot_disk::complete(function, disk);
        }
    }
    crate::pci::discover();
    crate::block::boot_disk::finish_discovery();
    #[cfg(feature = "m42b-profile")]
    performance::checkpoint("pci-enumerated");
    arch::init_idt();
    crate::klog::public!("BOOT 8: preparing processors");
    arch::prepare_cpus(&apics).expect("CPU setup failed");
    klog::event(format_args!("Starting processors"));
    startup::kernel(b"Starting processors...", 45);
    crate::klog::public!("BOOT 9: starting processors");
    arch::outb(0x21, 255);
    arch::outb(0xa1, 255);
    arch::start_cpus()
}
#[cfg(feature = "boot-panic-test")]
#[inline(never)]
fn early_boot_test() {
    panic!("intentional early-boot diagnostic test");
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_inner(v: u64) -> u64 {
    if core::hint::black_box(v) != 0 {
        panic!("intentional panic trace chain test");
    }
    0
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_middle(v: u64) -> u64 {
    core::hint::black_box(panic_trace_inner(core::hint::black_box(v) + 1)).wrapping_add(1)
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_outer(v: u64) -> u64 {
    core::hint::black_box(panic_trace_middle(core::hint::black_box(v) + 1)).wrapping_add(1)
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_recurse(depth: u32) -> u64 {
    if core::hint::black_box(depth) == 0 {
        panic!("intentional panic trace limit test");
    }
    core::hint::black_box(panic_trace_recurse(depth - 1)).wrapping_add(1)
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_rejected() -> ! {
    let fp: u64;
    // SAFETY: `panic-trace-test` intentionally corrupts its own saved frame
    // pointer immediately before panicking (abort-on-panic, never returns)
    // to exercise rejected-frame handling in the emergency panic walker.
    unsafe {
        core::arch::asm!("mov {}, rbp", out(reg) fp, options(nomem, nostack));
        *(fp as *mut u64) = 0xdead_beef_cafe_bab1;
    }
    panic!("intentional panic trace rejected-frame test")
}
#[cfg(feature = "panic-trace-test")]
#[repr(C, align(8))]
struct AlignedNonFrame {
    uninit_next: core::mem::MaybeUninit<u64>,
    bad_ret: u64,
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_aligned_inner(non_frame: *const AlignedNonFrame) -> ! {
    let fp: u64;
    // SAFETY: `panic-trace-test` intentionally redirects its own saved frame
    // link to an 8-byte aligned, higher-address in-stack non-frame in its
    // caller immediately before panicking (abort-on-panic, never returns) to
    // exercise the architecture-level stack reader on uninitialized storage
    // and invalid-return rejection.
    unsafe {
        core::arch::asm!("mov {}, rbp", out(reg) fp, options(nomem, nostack));
        *(fp as *mut u64) = non_frame as u64;
    }
    panic!("intentional panic trace aligned-invalid-link test")
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
fn panic_trace_aligned_rejected() -> ! {
    let mut non_frame = AlignedNonFrame {
        uninit_next: core::mem::MaybeUninit::uninit(),
        bad_ret: 0,
    };
    // SAFETY: `bad_ret` is a valid aligned stack field; `write_volatile`
    // ensures the non-kernel sentinel is materialized while `uninit_next`
    // remains uninitialized.
    unsafe {
        core::ptr::write_volatile(
            core::ptr::addr_of_mut!(non_frame.bad_ret),
            0x0000_0000_0040_1234,
        );
    }
    panic_trace_aligned_inner(core::hint::black_box(core::ptr::addr_of!(non_frame)))
}
#[cfg(feature = "panic-trace-test")]
static PANIC_TRACE_CASE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "panic-trace-test")]
fn set_panic_trace_case(case: &str) {
    let code = match case {
        "limit" => 1,
        "rejected" => 2,
        "aligned" => 3,
        _ => 0,
    };
    PANIC_TRACE_CASE.store(code, core::sync::atomic::Ordering::Release);
}
#[cfg(feature = "panic-trace-test")]
#[inline(never)]
pub(crate) fn panic_trace_test() {
    match PANIC_TRACE_CASE.load(core::sync::atomic::Ordering::Acquire) {
        1 => {
            let _ = core::hint::black_box(panic_trace_recurse(20));
        }
        2 => panic_trace_rejected(),
        3 => panic_trace_aligned_rejected(),
        _ => {
            let _ = core::hint::black_box(panic_trace_outer(1));
        }
    }
}
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    arch::disable();
    let ctx = arch::capture_panic_context();
    serial::emergency(format_args!("\nFATAL {}\n", info));
    arch::emit_panic_trace(&ctx);
    if !framebuffer::panic_panel(info) {
        framebuffer::emergency(format_args!(
            "\nFATAL {}\nForce restart using the power or reset button.\n",
            info
        ));
    }
    arch::exit_qemu(false);
    arch::halt()
}
