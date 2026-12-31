#![no_std]
#![no_main]

mod config;
mod efi;
mod menu_screen;
mod paging;

use core::arch::{asm, global_asm, x86_64::__cpuid};
use core::ptr::null_mut;
use efi::{Boot, File, Graphics, Handle, LoadedImage, Pages, Result, Status, Table};
use gultall_core::{PAGE, boot};
use paging::{Mapping, NX, WRITE};

global_asm!(
    ".text",
    ".p2align 12",
    ".global transfer",
    "transfer:",
    // EFI arguments use the Microsoft x64 convention. Preserve them across MSR writes.
    "cli",
    "cld",
    "mov r12, rcx",
    "mov r13, rdx",
    "mov r14, r8",
    "mov r15, r9",
    "mov r10, cr0",
    "mov rax, r10",
    "or rax, 0x40000000",
    "and rax, -536870913",
    "mov cr0, rax",
    "wbinvd",
    "mov r11, cr4",
    "and r11, -129",
    "mov cr4, r11",
    "mov rax, cr3",
    "mov cr3, rax",
    "mov ecx, 0x277",
    "mov eax, {pat_lo}",
    "mov edx, {pat_hi}",
    "wrmsr",
    "wbinvd",
    "mov ecx, 0xc0000080",
    "rdmsr",
    "or eax, 0x800",
    "wrmsr",
    "mov cr3, r12",
    "mov cr0, r10",
    "mov rsp, r13",
    "xor rbp, rbp",
    "mov rdi, {magic}",
    "mov rsi, r15",
    "call r14",
    "ud2",
    pat_lo = const boot::PAT as u32,
    pat_hi = const (boot::PAT >> 32) as u32,
    magic = const boot::MAGIC,
);

unsafe extern "efiapi" {
    fn transfer(root: u64, stack: u64, entry: u64, record: u64) -> !;
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    for byte in b"Loader panic\r\n" {
        serial(*byte);
    }
    loop {
        // SAFETY: terminal loader failure; no caller can resume.
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}

fn serial_text(bytes: &[u8]) {
    for &byte in bytes {
        serial(byte);
    }
}

fn serial(byte: u8) {
    // SAFETY: early diagnostics use the platform's standard COM1 I/O port.
    unsafe { asm!("out dx, al", in("dx") 0x3f8u16, in("al") byte, options(nomem, nostack)) };
}

fn print(table: &Table, bytes: &[u8]) {
    for chunk in bytes.chunks(96) {
        let mut wide = [0u16; 97];
        for (index, &byte) in chunk.iter().enumerate() {
            wide[index] = byte.into();
        }
        if !table.output.is_null() {
            // SAFETY: UEFI supplies this protocol while boot services are active.
            unsafe { ((*table.output).write)(table.output, wide.as_ptr()) };
        }
    }
}

#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(image: Handle, table: *mut Table) -> Status {
    // SAFETY: UEFI invokes the entry point with a valid system table.
    let Some(table) = (unsafe { table.as_ref() }) else {
        return efi::INVALID;
    };
    match load(image, table) {
        Ok(()) => 0,
        Err(error) => {
            report_error(error);
            error
        }
    }
}

fn report_error(error: Status) {
    for byte in b"Gultall loader error: " {
        serial(*byte);
    }
    for shift in (0..usize::BITS).step_by(4).rev() {
        serial(b"0123456789abcdef"[(error >> shift) & 15]);
    }
    serial(b'\r');
    serial(b'\n');
}

fn stop_after_exit_attempt(error: Status) -> ! {
    report_error(error);
    loop {
        // SAFETY: firmware may have partially shut down boot services.
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}

fn read_file(firmware: &Boot, root: *mut File, name: &[u8]) -> Result<(Pages, usize)> {
    let path = firmware.allocate(name.len().checked_add(1).ok_or(efi::INVALID)? * 2, None)?;
    let nameptr = path.address as *mut u16;
    for (index, &byte) in name.iter().enumerate() {
        // SAFETY: the owned UTF-16 allocation includes a trailing zero.
        unsafe { nameptr.add(index).write(byte.into()) };
    }
    let mut file = null_mut();
    // SAFETY: root is an open filesystem volume and nameptr is a valid path.
    let status = unsafe { ((*root).open)(root, &mut file, nameptr, 1, 0) };
    firmware.free(path)?;
    efi::ok(status)?;
    if file.is_null() {
        return Err(efi::INVALID);
    }
    let result = (|| {
        // SAFETY: the firmware returned this live file protocol.
        let f = unsafe { &*file };
        efi::ok((f.seek)(file, u64::MAX))?;
        let mut size = 0;
        efi::ok((f.position)(file, &mut size))?;
        let size = usize::try_from(size).map_err(|_| efi::RESOURCES)?;
        if size == 0 || size > isize::MAX as usize {
            return Err(efi::INVALID);
        }
        efi::ok((f.seek)(file, 0))?;
        let pages = firmware.allocate(size, None)?;
        let mut amount = size;
        if let Err(error) = efi::ok((f.read)(file, &mut amount, pages.address as *mut u8)) {
            firmware.free(pages)?;
            return Err(error);
        }
        if amount != size {
            firmware.free(pages)?;
            return Err(efi::INVALID);
        }
        Ok((pages, size))
    })();
    // SAFETY: file remains open until this close.
    let close = unsafe { ((*file).close)(file) };
    match (result, efi::ok(close)) {
        (Ok((pages, _)), Err(error)) => {
            firmware.free(pages)?;
            Err(error)
        }
        (result, _) => result,
    }
}

fn display(firmware: &Boot, width: u32, height: u32) -> Result<boot::Display> {
    let Ok(pointer) = firmware.locate::<Graphics>(efi::GRAPHICS) else {
        return Ok(boot::Display::default());
    };
    // SAFETY: the located GOP interface and its mode descriptor are firmware-owned.
    let graphics = unsafe { &*pointer };
    // Copy the fields needed to choose a mode before calling firmware, which
    // can update or replace its mode descriptor.
    // SAFETY: firmware returned the live GOP protocol and its mode pointer.
    let (count, current) = unsafe { graphics.mode.as_ref() }
        .map(|mode| (mode.count, mode.current))
        .ok_or(efi::INVALID)?;
    for index in 0..count {
        let mut size = 0;
        let mut info = null_mut();
        if efi::ok((graphics.query)(pointer, index, &mut size, &mut info)).is_err()
            || info.is_null()
        {
            continue;
        }
        // SAFETY: QueryMode allocated size bytes for the returned metadata.
        let preferred = size >= size_of::<efi::ModeInfo>()
            && unsafe { (*info).width == width && (*info).height == height && (*info).format < 3 };
        firmware.release_pool(info.cast())?;
        if preferred && index != current && efi::ok((graphics.set)(pointer, index)).is_ok() {
            break;
        }
    }
    current_display(graphics)
}

fn current_display(graphics: &Graphics) -> Result<boot::Display> {
    // SAFETY: the live GOP interface supplies its current mode pointer.
    let Some(mode) = (unsafe { graphics.mode.as_ref() }) else {
        return Err(efi::INVALID);
    };
    // SAFETY: firmware owns this current GOP mode descriptor.
    let Some(info) = (unsafe { mode.info.as_ref() }) else {
        return Err(efi::INVALID);
    };
    let masks = match info.format {
        0 => [0xff, 0xff00, 0xff0000, 0xff000000],
        1 => [0xff0000, 0xff00, 0xff, 0xff000000],
        2 => info.masks,
        _ => return Ok(boot::Display::default()),
    };
    let stride = u64::from(info.stride) * 4;
    let bytes = stride
        .checked_mul(u64::from(info.height))
        .ok_or(efi::INVALID)?;
    if bytes > mode.framebuffer_bytes || info.stride < info.width || mode.framebuffer == 0 {
        return Err(efi::INVALID);
    }
    Ok(boot::Display {
        physical: mode.framebuffer,
        bytes,
        width: info.width.into(),
        height: info.height.into(),
        stride,
        red: masks[0],
        green: masks[1],
        blue: masks[2],
        reserved: masks[3],
    })
}

fn boot_partition(firmware: &Boot, device: Handle) -> [u8; 16] {
    let Ok(path) = firmware.handle::<u8>(device, efi::DEVICE_PATH) else {
        return [0; 16];
    };
    // EFI device-path metadata is firmware-owned. End nodes terminate the
    // list. Bound reads by the protocol's 16-bit node length encoding.
    let mut offset = 0;
    while offset + 4 <= u16::MAX as usize {
        // SAFETY: path points to a firmware device-path node sequence.
        let prefix = unsafe { core::slice::from_raw_parts(path.add(offset), 4) };
        let length = u16::from_le_bytes([prefix[2], prefix[3]]) as usize;
        if prefix[0] == 0x7f || length < 4 || offset + length > u16::MAX as usize {
            break;
        }
        if prefix[..2] == [4, 1] && length == 42 {
            // SAFETY: the validated media hard-drive node is exactly 42 bytes.
            let node = unsafe { core::slice::from_raw_parts(path.add(offset), 42) };
            if node[40..42] == [2, 2] {
                return node[24..40].try_into().unwrap();
            }
        }
        offset += length;
    }
    [0; 16]
}

fn load(image: Handle, table: &Table) -> Result<()> {
    // SAFETY: the entry receives this boot services table from firmware.
    let firmware = unsafe { table.boot.as_ref() }.ok_or(efi::INVALID)?;
    const REQUIRED_FEATURES: u32 = (1 << 9) | (1 << 16); // APIC and PAT
    if __cpuid(1).edx & REQUIRED_FEATURES != REQUIRED_FEATURES
        || __cpuid(0x8000_0001).edx & (1 << 20) == 0
    {
        return Err(efi::UNSUPPORTED);
    }
    let cr4: u64;
    // SAFETY: UEFI x64 executes the loader in ring 0.
    unsafe { asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack)) };
    if cr4 & ((1 << 12) | (1 << 17)) != 0 {
        return Err(efi::UNSUPPORTED);
    }
    let loaded = firmware.handle::<LoadedImage>(image, efi::LOADED_IMAGE)?;
    // SAFETY: supplied by the Loaded Image protocol for this EFI application.
    let device = unsafe { (*loaded).device };
    let filesystem = firmware.handle::<efi::FileSystem>(device, efi::FILE_SYSTEM)?;
    let mut root = null_mut();
    // SAFETY: this protocol opens the boot device's filesystem root.
    efi::ok(unsafe { ((*filesystem).open_volume)(filesystem, &mut root) })?;
    if root.is_null() {
        return Err(efi::INVALID);
    }
    let (menu_pages, length) = read_file(firmware, root, b"\\gultall.jsonc")?;
    let capacity = length / 2 + 1;
    let entries = firmware.allocate(
        capacity
            .checked_mul(size_of::<config::Entry>())
            .ok_or(efi::RESOURCES)?,
        None,
    )?;
    // SAFETY: both fresh allocations are exclusive and cover the bounded slices.
    let (menu_bytes, entry_storage) = unsafe {
        let storage = entries.address as *mut config::Entry;
        for index in 0..capacity {
            storage.add(index).write(config::Entry::default());
        }
        (
            core::slice::from_raw_parts_mut(menu_pages.address as *mut u8, length),
            core::slice::from_raw_parts_mut(storage, capacity),
        )
    };
    let menu = config::Menu::parse(menu_bytes, entry_storage)?;
    let selected = menu.select(firmware, table)?;
    let (elf, bytes) = read_file(firmware, root, &menu.bytes[selected.kernel.clone()])?;
    // SAFETY: close the open volume after reading all files.
    efi::ok(unsafe { ((*root).close)(root) })?;
    let graphics = display(firmware, selected.width, selected.height)?;
    let options_offset = selected.options.start;
    let options_len = selected.options.len();
    firmware.free(entries)?;
    // SAFETY: read_file initialized this range of the owned allocation.
    let kernel = paging::Kernel::load(firmware, unsafe {
        core::slice::from_raw_parts(elf.address as *const u8, bytes)
    })?;
    firmware.free(elf)?;
    prepare(
        firmware,
        table,
        image,
        kernel,
        graphics,
        (menu_pages, options_offset, options_len),
        boot_partition(firmware, device),
    )
}

fn capture_xhci_bars(firmware: &Boot) -> Result<(Pages, usize)> {
    let Ok((handles, count)) = firmware.handles(efi::PCI_IO) else {
        return Ok((firmware.allocate(0, None)?, 0));
    };
    let bytes = count
        .checked_mul(size_of::<boot::XhciBar>())
        .ok_or(efi::RESOURCES);
    let pages = bytes.and_then(|bytes| firmware.allocate(bytes, None));
    let mut used = 0;
    if let Ok(pages) = &pages {
        // SAFETY: LocateHandleBuffer supplied count handles, and the output
        // allocation has space for one naturally aligned entry per handle.
        for &handle in unsafe { core::slice::from_raw_parts(handles, count) } {
            if let Some(bar) = xhci_bar(firmware, handle) {
                // SAFETY: used cannot exceed the number of processed handles.
                unsafe { (pages.address as *mut boot::XhciBar).add(used).write(bar) };
                used += 1;
            }
        }
    }
    firmware.release_pool(handles.cast())?;
    Ok((pages?, used))
}

fn xhci_bar(firmware: &Boot, handle: Handle) -> Option<boot::XhciBar> {
    let pointer = firmware.handle::<efi::PciIo>(handle, efi::PCI_IO).ok()?;
    // SAFETY: HandleProtocol supplied a live firmware-owned PCI I/O interface.
    let pci = unsafe { &*pointer };
    let mut class = 0;
    efi::ok((pci.read_config)(pointer, 2, 8, 1, &mut class)).ok()?;
    if class >> 8 != gultall_core::pci::XHCI_CLASS {
        return None;
    }
    let (mut segment, mut bus, mut device, mut function) = (0, 0, 0, 0);
    efi::ok((pci.location)(
        pointer,
        &mut segment,
        &mut bus,
        &mut device,
        &mut function,
    ))
    .ok()?;
    if segment != 0 || bus > 255 || device > 31 || function > 7 {
        return None;
    }
    let mut resources = null_mut();
    efi::ok((pci.bar_attributes)(pointer, 0, null_mut(), &mut resources)).ok()?;
    if resources.is_null() {
        return None;
    }
    // SAFETY: GetBarAttributes returns an ACPI resource descriptor list;
    // check its first descriptor's tag and length before reading its body.
    let range = unsafe {
        if resources.read() == 0x8a && resources.add(1).cast::<u16>().read_unaligned() == 43 {
            let entry = core::slice::from_raw_parts(resources, 46);
            let field = |at| u64::from_le_bytes(entry[at..at + 8].try_into().unwrap());
            (entry[3] == 0 && field(30) == 0).then(|| (field(14), field(38)))
        } else {
            None
        }
    };
    firmware.release_pool(resources.cast()).ok()?;
    let (base, len) = range?;
    (len.is_power_of_two()
        && base != 0
        && base.is_multiple_of(len)
        && base.checked_add(len).is_some())
    .then_some(boot::XhciBar {
        requester: ((bus << 16) | (device << 11) | (function << 8)) as u64,
        base,
        len,
    })
}

fn prepare(
    firmware: &Boot,
    table: &Table,
    image: Handle,
    kernel: paging::Kernel,
    display: boot::Display,
    menu: (Pages, usize, usize),
    partition: [u8; 16],
) -> Result<()> {
    let (apic_lo, apic_hi): (u32, u32);
    // SAFETY: UEFI runs at ring 0 and load confirmed the APIC via CPUID.
    unsafe {
        asm!("rdmsr", in("ecx") boot::APIC_BASE_MSR, out("eax") apic_lo, out("edx") apic_hi,
            options(nomem, nostack, preserves_flags));
    }
    let apic = ((u64::from(apic_hi) << 32) | u64::from(apic_lo)) & boot::APIC_BASE_ADDRESS;
    if apic == 0 || gultall_core::PhysAddr::new(apic).is_err() {
        return Err(efi::UNSUPPORTED);
    }
    let (menu_pages, selected_options, options_len) = menu;
    let (pci_pages, xhci_bar_count) = capture_xhci_bars(firmware)?;
    let stack = firmware.allocate((boot::STACK_PAGES * PAGE) as usize, None)?;
    let trampoline = firmware.allocate(PAGE as usize, Some(0xfffff))?;
    let transition = (transfer as *const () as u64) & !(PAGE - 1);
    let ap_arena = firmware.allocate(4 * PAGE as usize, Some(u32::MAX.into()))?;
    let mut ap_tables = paging::Tables::new(&ap_arena);
    ap_tables.map(&Mapping {
        address: trampoline.address,
        physical: trampoline.address,
        bytes: PAGE,
        flags: 0,
    })?;
    let (status, sizing) = firmware.get_map(null_mut(), 0);
    if status != efi::SMALL || sizing.stride < size_of::<efi::MemoryDescriptor>() {
        return Err(efi::INVALID);
    }
    // Only the map buffer, record and paging arena are allocated after this
    // query. Allow for every allocation splitting a conventional descriptor.
    let raw = firmware.allocate(
        sizing
            .bytes
            .checked_add(8 * sizing.stride)
            .ok_or(efi::RESOURCES)?,
        None,
    )?;
    let capacity = raw.bytes() / sizing.stride + 16;
    let options_offset = size_of::<boot::Handoff>();
    let xhci_offset = (options_offset + options_len).next_multiple_of(align_of::<boot::XhciBar>());
    let xhci_bytes = xhci_bar_count * size_of::<boot::XhciBar>();
    let memory_offset = (xhci_offset + xhci_bytes).next_multiple_of(align_of::<boot::Extent>());
    let extent_bytes = capacity
        .checked_mul(size_of::<boot::Extent>())
        .ok_or(efi::RESOURCES)?;
    let record = firmware.allocate(
        memory_offset
            .checked_add(2 * extent_bytes)
            .ok_or(efi::RESOURCES)?,
        None,
    )?;
    let fb = display.physical & !(PAGE - 1);
    let fb_bytes = if display.bytes == 0 {
        0
    } else {
        (display.physical - fb + display.bytes)
            .checked_next_multiple_of(PAGE)
            .ok_or(efi::INVALID)?
    };
    let extra = [
        Mapping {
            address: boot::RECORD_VA,
            physical: record.address,
            bytes: record.bytes() as u64,
            flags: NX,
        },
        Mapping {
            address: boot::STACK_BASE + PAGE,
            physical: stack.address,
            bytes: stack.bytes() as u64,
            flags: WRITE | NX,
        },
        Mapping {
            address: transition,
            physical: transition,
            bytes: PAGE,
            flags: 0,
        },
        Mapping {
            address: trampoline.address,
            physical: trampoline.address,
            bytes: PAGE,
            flags: 0,
        },
        Mapping {
            address: boot::FRAMEBUFFER,
            physical: fb,
            bytes: fb_bytes,
            flags: WRITE | NX | 0x88,
        },
        Mapping {
            address: boot::LOCAL_APIC,
            physical: apic,
            bytes: PAGE,
            flags: WRITE | NX | 0x18,
        },
    ];
    let budget =
        paging::Tables::table_budget(&kernel.segments)? + paging::Tables::table_budget(&extra)?;
    let arena = firmware.allocate(budget * PAGE as usize, Some(u32::MAX.into()))?;
    let mut tables = paging::Tables::new(&arena);
    for map in kernel
        .segments
        .iter()
        .chain(&extra)
        .filter(|map| map.bytes != 0)
    {
        tables.map(map)?;
    }
    tables.finish()?;
    let unused = arena.bytes() as u64 - tables.bytes_used();
    if unused != 0 {
        firmware.free(Pages {
            address: arena.address + tables.bytes_used(),
            pages: (unused / PAGE) as usize,
        })?;
    }
    if table.count > isize::MAX as usize / size_of::<efi::ConfigTable>() {
        return Err(efi::INVALID);
    }
    // SAFETY: the system table owns this many configuration entries.
    let configs = unsafe { core::slice::from_raw_parts(table.config, table.count) };
    let address = |guid| {
        configs
            .iter()
            .find(|entry| entry.guid == guid)
            .map_or(0, |entry| entry.address)
    };
    let mut info = boot::Handoff {
        magic: boot::MAGIC,
        version: boot::VERSION,
        bytes: record.bytes() as u64,
        physical: record.address,
        root: tables.root(),
        kernel_base: kernel.allocation.address,
        kernel_bytes: kernel.allocation.bytes() as u64,
        stack_base: stack.address,
        table_base: arena.address,
        table_bytes: tables.bytes_used(),
        transition,
        trampoline: trampoline.address,
        ap_root: ap_tables.root(),
        ap_tables_bytes: ap_tables.bytes_used(),
        rsdp: address(efi::ACPI),
        smbios32: address(efi::SMBIOS),
        smbios64: address(efi::SMBIOS3),
        extents: memory_offset as u64,
        extent_count: 0,
        options: options_offset as u64,
        options_len: options_len as u64,
        boot_partition: partition,
        display,
        xhci_bars: xhci_offset as u64,
        xhci_bar_count: xhci_bar_count as u64,
    };
    if info.rsdp == 0 {
        return Err(efi::UNSUPPORTED);
    }
    // SAFETY: record has room for the exact option bytes, before both extent areas.
    unsafe {
        core::ptr::copy_nonoverlapping(
            (menu_pages.address as *const u8).add(selected_options),
            (record.address as *mut u8).add(options_offset),
            options_len,
        );
        core::ptr::copy_nonoverlapping(
            pci_pages.address as *const u8,
            (record.address as *mut u8).add(xhci_offset),
            xhci_bytes,
        );
    };
    firmware.free(pci_pages)?;
    firmware.free(menu_pages)?;
    let mut overrides = [
        boot::Extent {
            base: kernel.allocation.address,
            len: kernel.allocation.bytes() as u64,
            kind: 6,
        },
        boot::Extent {
            base: record.address,
            len: record.bytes() as u64,
            kind: 6,
        },
        boot::Extent {
            base: arena.address,
            len: tables.bytes_used(),
            kind: 6,
        },
        boot::Extent {
            base: transition,
            len: PAGE,
            kind: 8,
        },
        boot::Extent {
            base: trampoline.address,
            len: PAGE,
            kind: 8,
        },
        boot::Extent {
            base: ap_arena.address,
            len: ap_tables.bytes_used(),
            kind: 8,
        },
        boot::Extent {
            base: stack.address,
            len: stack.bytes() as u64,
            kind: 8,
        },
        boot::Extent {
            base: raw.address,
            len: raw.bytes() as u64,
            kind: 8,
        },
        boot::Extent {
            base: fb,
            len: fb_bytes,
            kind: 7,
        },
    ];
    overrides.sort_unstable_by_key(|extent| extent.base);
    let mut last = 0;
    for extent in overrides.iter().filter(|extent| extent.len != 0) {
        if extent.base < last {
            return Err(efi::INVALID);
        }
        last = extent.base.checked_add(extent.len).ok_or(efi::INVALID)?;
    }
    for attempt in 0..4 {
        let (status, memory) = firmware.get_map(raw.address as *mut u8, raw.bytes());
        match efi::ok(status)
            .and_then(|()| inventory(&raw, &memory, &record, memory_offset, capacity, &overrides))
        {
            Ok(count) => info.extent_count = count as u64,
            Err(error) if attempt == 0 => return Err(error),
            Err(error) => stop_after_exit_attempt(error),
        }
        // SAFETY: the whole versioned header lies at the beginning of the owned record.
        unsafe { (record.address as *mut boot::Handoff).write(info) };
        match firmware.exit(image, memory.key) {
            Ok(()) => {
                // SAFETY: the loader owns and initialized this root, transition
                // instruction page, guard-bounded stack and versioned record.
                unsafe { transfer(info.root, boot::STACK_TOP, kernel.entry, boot::RECORD_VA) };
            }
            Err(efi::INVALID) => {}
            Err(error) => stop_after_exit_attempt(error),
        }
    }
    stop_after_exit_attempt(efi::INVALID)
}

fn inventory(
    raw: &Pages,
    memory: &efi::MemoryMap,
    record: &Pages,
    offset: usize,
    capacity: usize,
    overrides: &[boot::Extent],
) -> Result<usize> {
    if memory.version != 1
        || memory.stride < size_of::<efi::MemoryDescriptor>()
        || !memory.bytes.is_multiple_of(memory.stride)
        || memory.bytes > raw.bytes()
    {
        return Err(efi::INVALID);
    }
    let count = memory.bytes / memory.stride;
    if count
        .checked_add(2 * overrides.len())
        .is_none_or(|needed| needed > capacity)
    {
        return Err(efi::SMALL);
    }
    // SAFETY: the two disjoint extent arrays fit in the allocated record.
    let (output, scratch) = unsafe {
        let output = (record.address as *mut u8)
            .add(offset)
            .cast::<boot::Extent>();
        (
            core::slice::from_raw_parts_mut(output, capacity),
            core::slice::from_raw_parts_mut(output.add(capacity), count),
        )
    };
    for (index, extent) in scratch.iter_mut().enumerate() {
        // SAFETY: the validated stride and descriptor count bound this read.
        let descriptor = unsafe {
            ((raw.address as *const u8).add(index * memory.stride) as *const efi::MemoryDescriptor)
                .read_unaligned()
        };
        let kind = match descriptor.kind {
            3 | 4 | 7 => 0,
            8 => 4,
            9 => 2,
            10 => 3,
            _ => 1,
        };
        *extent = boot::Extent {
            base: descriptor.base,
            len: descriptor.pages.checked_mul(PAGE).ok_or(efi::INVALID)?,
            kind,
        };
    }
    scratch.sort_unstable_by_key(|extent| extent.base);
    let mut used = 0;
    let mut last = 0;
    let mut covered = 0;
    let mut overlays = overrides
        .iter()
        .copied()
        .filter(|extent| extent.len != 0)
        .peekable();
    for &extent in scratch.iter() {
        let end = extent.base.checked_add(extent.len).ok_or(efi::INVALID)?;
        if extent.len == 0 || extent.base < last {
            return Err(efi::INVALID);
        }
        last = end;
        let mut cursor = extent.base.max(covered);
        while overlays.peek().is_some_and(|overlay| overlay.base < end) {
            let overlay = overlays.next().unwrap();
            if cursor < overlay.base {
                output[used] = boot::Extent {
                    base: cursor,
                    len: overlay.base - cursor,
                    ..extent
                };
                used += 1;
            }
            output[used] = overlay;
            used += 1;
            covered = overlay.base + overlay.len;
            cursor = cursor.max(covered);
        }
        if cursor < end {
            output[used] = boot::Extent {
                base: cursor,
                len: end - cursor,
                ..extent
            };
            used += 1;
        }
    }
    for overlay in overlays {
        output[used] = overlay;
        used += 1;
    }
    Ok(used)
}
