//! Owned startup inventory and validated boot-volume selectors.
use crate::ext4::Profile as DiskProfile;
use crate::memory::kernel_va;
use crate::pci::Function;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use gultall_core::{Error, PAGE};

#[path = "boot_native.rs"]
mod owned;
pub(crate) use gultall_core::boot::Extent as Entry;
#[cfg(not(feature = "qualification"))]
pub(crate) use owned::xhci_bars;
pub(crate) use owned::{bind, handoff, inventory};

static RELEASED: AtomicBool = AtomicBool::new(false);

pub fn smbios_entries() -> Option<[(u64, bool); 2]> {
    let boot = handoff();
    (boot.smbios64 != 0 || boot.smbios32 != 0)
        .then_some([(boot.smbios64, true), (boot.smbios32, false)])
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Default,
    FirmwareDesktop,
    TrackpadDiagnostics,
}

pub(crate) fn options() -> impl Iterator<Item = &'static [u8]> {
    owned::options()
        .split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
}

pub fn profile() -> Profile {
    options()
        .find_map(|option| match option {
            b"firmware-desktop" => Some(Profile::FirmwareDesktop),
            b"trackpad-diagnostics" => Some(Profile::TrackpadDiagnostics),
            _ => None,
        })
        .unwrap_or(Profile::Default)
}

/// Read a flag while the BSP still owns the retained loader command line.
pub(crate) fn flag(name: &[u8]) -> bool {
    options().any(|option| option == name)
}

/// Copy an optional, explicit virtio-fs tag before driver discovery.
pub(crate) fn host_share() -> Result<Option<[u8; crate::virtio_fs::TAG_BYTES]>, Error> {
    let mut tag = None;
    for option in options() {
        let value = match option {
            b"host-share" => return Err(Error::Invalid),
            _ => match option.strip_prefix(b"host-share=") {
                Some(value) => value,
                None => continue,
            },
        };
        let mut bytes = [0; crate::virtio_fs::TAG_BYTES];
        if tag.is_some() || value.is_empty() || value.len() > bytes.len() {
            return Err(Error::Invalid);
        }
        bytes[..value.len()].copy_from_slice(value);
        tag = Some(bytes);
    }
    Ok(tag)
}

pub enum DiskSelectionError {
    System,
    Data,
}

pub enum BootDevice {
    Pci(Function),
    #[cfg(not(feature = "qualification"))]
    Auto,
    #[cfg(not(feature = "qualification"))]
    Nvme,
    #[cfg(not(feature = "qualification"))]
    Virtio,
}

fn system_disk_value(option: &[u8]) -> Option<&[u8]> {
    match option.strip_prefix(b"system-disk")? {
        b"" => Some(b""),
        suffix => suffix.strip_prefix(b"="),
    }
}

/// An invalid system selector is fatal even if an earlier data option was
/// invalid. System boot requires a verified GPT root.
pub fn disk_selection() -> Result<Option<(BootDevice, DiskProfile)>, DiskSelectionError> {
    parse_disk_selection().map_err(|_| {
        if options().any(|word| system_disk_value(word).is_some()) {
            DiskSelectionError::System
        } else {
            DiskSelectionError::Data
        }
    })
}

fn parse_disk_selection() -> Result<Option<(BootDevice, DiskProfile)>, Error> {
    let mut selected = None;
    for option in options() {
        let (value, profile) = if let Some(value) = option.strip_prefix(b"m23-disk=") {
            (value, DiskProfile::ReadOnly)
        } else if let Some(value) = option.strip_prefix(b"m24-disk=") {
            (value, DiskProfile::Journaled)
        } else if let Some(value) = system_disk_value(option) {
            (value, DiskProfile::System)
        } else {
            continue;
        };
        if selected.is_some() {
            return Err(Error::Invalid);
        }
        #[cfg(not(feature = "qualification"))]
        if matches!(profile, DiskProfile::System) && value == b"nvme" {
            selected = Some((BootDevice::Nvme, profile));
            continue;
        }
        #[cfg(not(feature = "qualification"))]
        if matches!(profile, DiskProfile::System) && value == b"virtio" {
            selected = Some((BootDevice::Virtio, profile));
            continue;
        }
        #[cfg(not(feature = "qualification"))]
        if matches!(profile, DiskProfile::System) && value == b"auto" {
            selected = Some((BootDevice::Auto, profile));
            continue;
        }
        let function = parse_function(value)?;
        selected = Some((BootDevice::Pci(function), profile));
    }
    Ok(selected)
}

/// The separate fixture port keeps accessory-disk fault injection away from
/// the boot disk. This selector is compiled only into disposable test images.
#[cfg(feature = "disk-fixtures")]
pub(crate) fn fixture_root()
-> Result<(Function, crate::block::gpt::Guid, crate::block::gpt::Guid), Error> {
    let guid = |key| crate::block::gpt::Guid::parse(unique(key)?).ok_or(Error::Invalid);
    Ok((
        parse_function(unique(b"fixture-root")?)?,
        guid(b"system-gpt-id")?,
        guid(b"system-partuuid")?,
    ))
}

fn parse_function(value: &[u8]) -> Result<Function, Error> {
    fn hex(byte: u8) -> Result<u32, Error> {
        char::from(byte).to_digit(16).ok_or(Error::Invalid)
    }
    let &[b0, b1, b':', s0, s1, b'.', f] = value else {
        return Err(Error::Invalid);
    };
    let bus = hex(b0)? << 4 | hex(b1)?;
    let slot = hex(s0)? << 4 | hex(s1)?;
    let function = hex(f)?;
    if slot >= 32 || function >= 8 {
        return Err(Error::Invalid);
    }
    Ok(Function(bus << 16 | slot << 11 | function << 8))
}

#[cfg(not(feature = "qualification"))]
pub(crate) struct SystemVolumes {
    pub device: SystemDevice,
    pub disk: crate::block::gpt::Guid,
    pub root: crate::block::gpt::Guid,
    pub data: Result<(crate::block::gpt::Guid, DataDevice), Error>,
}

#[cfg(not(feature = "qualification"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemDevice {
    Auto,
    Fixed,
    Nvme,
    Virtio,
}

#[cfg(not(feature = "qualification"))]
pub(crate) enum DataDevice {
    Same,
    Pci(Function),
    Gpt(crate::block::gpt::Guid),
    Nvme(crate::block::gpt::Guid),
    Virtio(crate::block::gpt::Guid),
}

fn unique(key: &[u8]) -> Result<&'static [u8], Error> {
    let mut found = None;
    for word in options() {
        if let Some(suffix) = word.strip_prefix(key) {
            if let Some(value) = suffix.strip_prefix(b"=") {
                if found.replace(value).is_some() {
                    return Err(Error::Invalid);
                }
            } else if suffix.is_empty() {
                return Err(Error::Invalid);
            }
        }
    }
    found.ok_or(Error::Invalid)
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn system_volumes(device: SystemDevice) -> Result<SystemVolumes, Error> {
    use crate::block::gpt::Guid;

    let guid = |key| Guid::parse(unique(key)?).ok_or(Error::Invalid);
    let disk = guid(b"system-gpt-id")?;
    let root = guid(b"system-partuuid")?;
    let data = (|| {
        let partition = guid(b"data-partuuid")?;
        if root == partition {
            return Err(Error::Invalid);
        }
        let data_device = match (unique(b"data-disk")?, device) {
            (b"same", _) => DataDevice::Same,
            (b"gpt", SystemDevice::Auto) => {
                let data = guid(b"data-gpt-id")?;
                if data == disk {
                    return Err(Error::Invalid);
                }
                DataDevice::Gpt(data)
            }
            (b"nvme", SystemDevice::Nvme) | (b"virtio", SystemDevice::Virtio) => {
                let data = guid(b"data-gpt-id")?;
                if data == disk {
                    return Err(Error::Invalid);
                }
                if device == SystemDevice::Nvme {
                    DataDevice::Nvme(data)
                } else {
                    DataDevice::Virtio(data)
                }
            }
            (value, SystemDevice::Auto | SystemDevice::Fixed) => {
                DataDevice::Pci(parse_function(value)?)
            }
            _ => return Err(Error::Invalid),
        };
        Ok((partition, data_device))
    })();
    Ok(SystemVolumes {
        device,
        disk,
        root,
        data,
    })
}

#[cfg(feature = "m23-tests")]
pub(crate) fn m23_case() -> u64 {
    options()
        .find_map(|option| option.strip_prefix(b"m23-test="))
        .and_then(|option| core::str::from_utf8(option).ok()?.parse().ok())
        .unwrap_or(0)
}

#[cfg(feature = "panic-trace-test")]
pub(crate) fn panic_trace_case() -> &'static str {
    match options().find_map(|option| option.strip_prefix(b"panic-trace=")) {
        Some(b"limit") => "limit",
        Some(b"rejected") => "rejected",
        Some(b"aligned") => "aligned",
        _ => "chain",
    }
}

// The capacity is exactly one physical page, not a memory-map population limit.
const MAP_ENTRIES: usize =
    (PAGE as usize - 2 * core::mem::size_of::<usize>()) / core::mem::size_of::<Entry>();
#[repr(C)]
struct MapPage {
    next: *mut MapPage,
    count: usize,
    entries: [Entry; MAP_ENTRIES],
}
const _: () = assert!(core::mem::size_of::<MapPage>() <= PAGE as usize);
static MAP: AtomicPtr<MapPage> = AtomicPtr::new(core::ptr::null_mut());

// Private construction owns every linked page; failure rolls back before publication.
struct MapOwner(*mut MapPage);
impl Drop for MapOwner {
    fn drop(&mut self) {
        while !self.0.is_null() {
            // SAFETY: unexposed snapshot pages are exclusively owned by this builder.
            unsafe {
                let p = self.0;
                self.0 = (*p).next;
                drop(kernel_va::Page::from_raw(p as u64));
            }
        }
    }
}
/// BSP-only, after usable RAM initialization and before releasing any loader RAM.
/// Retains only value copies; allocation failure leaves no published partial map.
fn build_memory(entries: impl Iterator<Item = Entry>) -> Result<MapOwner, Error> {
    let mut owner = MapOwner(core::ptr::null_mut());
    let mut tail: *mut MapPage = core::ptr::null_mut();
    for entry in entries {
        // SAFETY: private zeroed pages are valid MapPages. No reference escapes
        // construction; release publication makes their contents immutable.
        unsafe {
            if tail.is_null() || (*tail).count == MAP_ENTRIES {
                let frame = kernel_va::Page::alloc()?;
                let p = frame.ptr::<MapPage>();
                if tail.is_null() {
                    owner.0 = p;
                } else {
                    (*tail).next = p;
                }
                frame.into_raw();
                tail = p;
            }
            (*tail).entries[(*tail).count] = entry;
            (*tail).count += 1;
        }
    }
    Ok(owner)
}
pub fn snapshot_memory() -> Result<(), Error> {
    assert!(MAP.load(Ordering::Relaxed).is_null());
    #[cfg(feature = "qualification")]
    {
        // Reuse one leaf table during rollback measurements.
        drop(kernel_va::Page::alloc()?);
        kernel_va::drain();
        let before = crate::memory::free_count();
        let mut sites = 0;
        loop {
            crate::memory::fail_after(sites);
            let result = build_memory(inventory().iter().copied());
            crate::memory::fail_after(u64::MAX);
            let success = result.is_ok();
            drop(result);
            kernel_va::drain();
            assert_eq!(
                crate::memory::free_count(),
                before,
                "boot snapshot rollback leak"
            );
            if success {
                break;
            }
            sites += 1;
        }
        for site in 0..=3 {
            crate::memory::fail_after(site);
            let result = build_memory((0..(2 * MAP_ENTRIES + 1)).map(|i| Entry {
                base: i as u64 * PAGE,
                len: PAGE,
                kind: 0,
            }));
            crate::memory::fail_after(u64::MAX);
            if site == 3 {
                let owner = result.expect("three-page snapshot");
                let mut p = owner.0;
                let mut count = 0;
                // SAFETY: builder exclusively owns the private synthetic pages.
                unsafe {
                    while !p.is_null() {
                        let page = &*p;
                        for entry in &page.entries[..page.count] {
                            assert_eq!(entry.base, count * PAGE);
                            count += 1;
                        }
                        p = (*p).next;
                    }
                }
                assert_eq!(count, 2 * MAP_ENTRIES as u64 + 1);
            } else {
                assert!(matches!(result, Err(Error::Exhausted)));
            }
            kernel_va::drain();
            assert_eq!(
                crate::memory::free_count(),
                before,
                "multi-page snapshot leak"
            );
        }
        crate::log!(
            "TEST boot-snapshot PASS rollback-sites={} multipage-sites=3\n",
            sites
        );
    }
    let owner = build_memory(inventory().iter().copied())?;
    MAP.store(owner.0, Ordering::Release);
    core::mem::forget(owner); // Kernel-owned immutable inventory persists.
    Ok(())
}

pub struct MemoryEntries {
    page: *const MapPage,
    index: usize,
}
impl Iterator for MemoryEntries {
    type Item = &'static Entry;
    fn next(&mut self) -> Option<Self::Item> {
        if self.page.is_null() {
            return None;
        }
        // SAFETY: published snapshot pages are immutable and permanently owned.
        unsafe {
            let page = &*self.page;
            let entry = &page.entries[self.index];
            self.index += 1;
            if self.index == page.count {
                self.page = page.next;
                self.index = 0;
            }
            Some(entry)
        }
    }
}
/// Kernel-owned inventory, available after snapshot_memory.
pub fn memory_entries() -> MemoryEntries {
    let page = MAP.load(Ordering::Acquire);
    assert!(!page.is_null(), "memory inventory not copied");
    MemoryEntries { page, index: 0 }
}

/// BSP-only after acquire-observing every CPU's post-pivot online acknowledgement.
/// No CPU may retain loader pointers, stacks, roots or descriptors beyond that ack.
pub fn finish_handoff() {
    assert!(
        !RELEASED.swap(true, Ordering::AcqRel),
        "duplicate loader handoff"
    );
}

/// The firmware interface reported by the loader, copied before handoff.
pub(crate) fn firmware_name() -> Option<&'static str> {
    Some("UEFI (64-bit)")
}

/// ACPI root reference supplied in the immutable kernel-owned boot record.
pub fn rsdp() -> u64 {
    handoff().rsdp
}

#[cfg(feature = "qualification")]
pub fn handoff_finished() -> bool {
    RELEASED.load(Ordering::Acquire)
}
