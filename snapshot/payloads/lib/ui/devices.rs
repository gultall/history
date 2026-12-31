//! Accessible mounted removable USB volumes for navigation sidebars.
//! Enumeration and label queries read kernel memory only (zero media I/O).

#[path = "../volume_name.rs"]
mod volume_name;

use crate::{
    Result,
    buffer::Buffer,
    desktop::{Handle, path_chars, status},
    fs,
};
use core::mem::MaybeUninit;
use gultall_syscall as p;
use gultall_text::Font;

/// Opaque attachment identity for a mounted removable volume.
/// Uses the kernel's devfs `(instance, inode)` for both the partition node
/// and its parent disk node so a reused `usbN` name after unplug/reconnect
/// never matches an earlier attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceKey {
    part_node: (u64, u64),
    disk_node: (u64, u64),
}

impl DeviceKey {
    pub const fn from_nodes(part_node: (u64, u64), disk_node: (u64, u64)) -> Self {
        Self {
            part_node,
            disk_node,
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test(part_node: (u64, u64), disk_node: (u64, u64)) -> Self {
        Self::from_nodes(part_node, disk_node)
    }
}

pub struct RemovableDevice {
    key: DeviceKey,
    revision: u64,
    device: Buffer<u8>,
    disk: Buffer<u8>,
    mount_path: Buffer<u8>,
    raw_label: Buffer<u8>,
    display: Buffer<u8>,
    duplicate: bool,
}

impl RemovableDevice {
    pub fn key(&self) -> DeviceKey {
        self.key
    }

    pub fn device(&self) -> &[u8] {
        &self.device
    }

    pub fn disk(&self) -> &[u8] {
        &self.disk
    }

    pub fn mount_path(&self) -> &[u8] {
        &self.mount_path
    }

    pub fn display(&self) -> &[u8] {
        &self.display
    }

    pub fn is_duplicate(&self) -> bool {
        self.duplicate
    }

    pub fn matches_path(&self, path: &[u8]) -> bool {
        path == &*self.mount_path
            || path
                .strip_prefix(&*self.mount_path)
                .is_some_and(|rest| rest.starts_with(b"/"))
    }

    /// Format the display label for `width` pixels at `px`, reserving visible
    /// space for the unique device identifier whenever labels collide, and
    /// pass the resulting bytes to `f`.
    pub fn with_fitted_display<R>(
        &self,
        font: &mut Font,
        px: u32,
        width: usize,
        f: impl FnOnce(&[u8]) -> Result<R>,
    ) -> Result<R> {
        if !self.duplicate {
            return f(&self.display);
        }
        let ellipsis = if font.covers('…') { "…" } else { ".." };
        let limit = i64::try_from(width)
            .unwrap_or(i64::MAX / 64)
            .saturating_mul(64);
        let fitted = fit_duplicate_label(&self.raw_label, &self.device, limit, ellipsis, |ch| {
            font.advance(px, ch)
                .map(|n| i64::from(n).max(0))
                .map_err(i64::from)
        })?;
        f(&fitted)
    }
}

pub struct RemovableDevices {
    items: Buffer<RemovableDevice>,
    busy_disks: Buffer<(u64, u64)>,
    unavailable_disks: Buffer<(u64, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EjectOutcome {
    /// This volume was detached and confirmed that no mounted volumes remain on the drive.
    SafeToRemove,
    /// This volume was detached, and another volume on the same drive is still mounted.
    UnmountedMoreRemaining,
    /// This volume was detached, but remaining volumes on the drive could not be confirmed.
    UnmountedStatusUnknown,
    /// The selected attachment was already removed or replaced before unmount.
    Removed,
    /// The volume has open files, active directories, or nested mounts.
    Busy,
    /// The caller lacks authority to unmount this volume.
    Denied,
    /// Another kernel error occurred during unmount.
    Failed(i64),
}

fn copy_bytes(bytes: &[u8]) -> Result<Buffer<u8>> {
    let mut out = Buffer::new();
    out.append(bytes)?;
    Ok(out)
}

fn cstr(field: &[u8]) -> &[u8] {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    &field[..end]
}

fn dev_path(name: &[u8]) -> Result<Buffer<u8>> {
    let mut path = Buffer::new();
    path.reserve(5 + name.len())?;
    path.append(b"/dev/")?;
    path.append(name)?;
    Ok(path)
}

fn measure_chars(
    chars: impl Iterator<Item = char>,
    measure: &mut impl FnMut(char) -> Result<i64>,
) -> Result<i64> {
    let mut total = 0_i64;
    for ch in chars {
        total = total.saturating_add(measure(ch)?);
    }
    Ok(total)
}

fn fit_duplicate_label(
    raw_label: &[u8],
    device: &[u8],
    limit: i64,
    ellipsis: &str,
    mut measure: impl FnMut(char) -> Result<i64>,
) -> Result<Buffer<u8>> {
    let paren_open = measure_chars(" (".chars(), &mut measure)?;
    let paren_close = measure_chars(")".chars(), &mut measure)?;
    let device_w = measure_chars(path_chars(device, true), &mut measure)?;
    let full_suffix_w = paren_open
        .saturating_add(device_w)
        .saturating_add(paren_close);
    let label_w = measure_chars(path_chars(raw_label, true), &mut measure)?;

    if label_w.saturating_add(full_suffix_w) <= limit {
        let mut out = Buffer::new();
        out.reserve(raw_label.len() + device.len() + 3)?;
        out.append(raw_label)?;
        out.append(b" (")?;
        out.append(device)?;
        out.append(b")")?;
        return Ok(out);
    }

    let ellipsis_w = measure_chars(ellipsis.chars(), &mut measure)?;
    let reserved = ellipsis_w.saturating_add(full_suffix_w);
    if reserved <= limit {
        let budget = limit - reserved;
        let mut used = 0_i64;
        let mut prefix = Buffer::new();
        let mut chars_taken = 0usize;
        let mut encoded = [0u8; 4];
        for ch in path_chars(raw_label, true) {
            let adv = measure(ch)?;
            if used.saturating_add(adv) > budget {
                break;
            }
            used = used.saturating_add(adv);
            let bytes = ch.encode_utf8(&mut encoded).as_bytes();
            prefix.reserve_additional(bytes.len())?;
            prefix.append(bytes)?;
            chars_taken += 1;
        }
        if chars_taken > 0 {
            let mut out = Buffer::new();
            out.reserve(prefix.len() + ellipsis.len() + device.len() + 3)?;
            out.append(&prefix)?;
            out.append(ellipsis.as_bytes())?;
            out.append(b" (")?;
            out.append(device)?;
            out.append(b")")?;
            return Ok(out);
        }
    }

    let bare_paren_w = measure_chars("(".chars(), &mut measure)?
        .saturating_add(device_w)
        .saturating_add(paren_close);
    if bare_paren_w <= limit {
        let mut out = Buffer::new();
        out.reserve(device.len() + 2)?;
        out.append(b"(")?;
        out.append(device)?;
        out.append(b")")?;
        return Ok(out);
    }
    copy_bytes(device)
}

fn disk_ioctl(
    handle: &Handle,
    op: u64,
    revision: u64,
    cursor: u64,
    buffer: u64,
    length: u64,
) -> Result<u64> {
    let request = p::DiskRequest {
        size: size_of::<p::DiskRequest>() as u64,
        version: 1,
        flags: 0,
        revision,
        cursor,
        buffer,
        length,
    };
    // SAFETY: request lives through the synchronous ioctl call.
    status(unsafe { p::disk_ioctl(handle.0, op, &request) })
}

fn node_identity(handle: &Handle) -> Result<(u64, u64)> {
    let meta = fs::stat(handle)?;
    Ok((meta.instance, meta.inode))
}

fn query_info(handle: &Handle) -> Result<p::DiskInfo> {
    let mut info = MaybeUninit::<p::DiskInfo>::uninit();
    let count = disk_ioctl(
        handle,
        p::DISK_INFO,
        0,
        0,
        info.as_mut_ptr() as u64,
        size_of::<p::DiskInfo>() as u64,
    )?;
    if count != 1 {
        return Err(-5);
    }
    // SAFETY: DISK_INFO returned 1 initialized DiskInfo record.
    Ok(unsafe { info.assume_init() })
}

fn query_partition(handle: &Handle, cursor: u64) -> Result<Option<p::DiskInfo>> {
    let mut part = MaybeUninit::<p::DiskInfo>::uninit();
    let count = disk_ioctl(
        handle,
        p::DISK_PARTITION,
        0,
        cursor,
        part.as_mut_ptr() as u64,
        size_of::<p::DiskInfo>() as u64,
    )?;
    if count != 1 {
        return Ok(None);
    }
    // SAFETY: DISK_PARTITION returned 1 initialized DiskInfo record.
    Ok(Some(unsafe { part.assume_init() }))
}

fn query_mount_path(part_handle: &Handle, info: &p::DiskInfo) -> Result<Option<Buffer<u8>>> {
    if (info.flags & p::DISK_LONG_MOUNT_PATH) == 0 {
        let mount = cstr(&info.mount);
        return if mount.is_empty() {
            Ok(None)
        } else {
            copy_bytes(mount).map(Some)
        };
    }
    let mut capacity = 512usize;
    loop {
        let mut buf = Buffer::new();
        buf.reserve(capacity)?;
        for _ in 0..capacity {
            buf.push(0);
        }
        match disk_ioctl(
            part_handle,
            p::DISK_QUERY_MOUNT_PATH,
            0,
            0,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
        ) {
            Ok(len) => {
                let len = (len as usize).min(buf.len());
                return copy_bytes(&buf[..len]).map(Some);
            }
            Err(-34) => {
                capacity = capacity.checked_mul(2).ok_or(-12)?;
                if capacity > 16384 {
                    return Err(-36);
                }
            }
            Err(-2 | -13 | -19) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
}

fn query_label(part_handle: &Handle) -> Result<Buffer<u8>> {
    let mut raw = [0u8; volume_name::LABEL_MAX];
    match disk_ioctl(
        part_handle,
        p::DISK_QUERY_LABEL,
        0,
        0,
        raw.as_mut_ptr() as u64,
        raw.len() as u64,
    ) {
        Ok(len) => copy_bytes(&raw[..(len as usize).min(raw.len())]),
        Err(-2 | -13 | -19 | -25 | -95) => Ok(Buffer::new()),
        Err(error) => Err(error),
    }
}

fn assign_display_labels(items: &mut [RemovableDevice]) -> Result<()> {
    for i in 0..items.len() {
        let mount_name = items[i]
            .mount_path
            .strip_prefix(volume_name::ROOT)
            .filter(|name| !name.is_empty() && !name.contains(&b'/'));
        let (duplicate, display) = if let Some(name) = mount_name {
            let duplicate = !items[i].raw_label.is_empty()
                && volume_name::qualified(&items[i].raw_label, &items[i].device)
                    .into_iter()
                    .flatten()
                    .eq(name);
            (duplicate, copy_bytes(name)?)
        } else if items[i].raw_label.is_empty() {
            (false, copy_bytes(&items[i].device)?)
        } else {
            let duplicate = items
                .iter()
                .enumerate()
                .any(|(j, other)| i != j && *other.raw_label == *items[i].raw_label);
            if duplicate {
                let mut text = Buffer::new();
                text.reserve(items[i].raw_label.len() + items[i].device.len() + 3)?;
                for part in volume_name::qualified(&items[i].raw_label, &items[i].device) {
                    text.append(part)?;
                }
                (true, text)
            } else {
                (false, copy_bytes(&items[i].raw_label)?)
            }
        };
        items[i].duplicate = duplicate;
        items[i].display = display;
    }
    Ok(())
}

/// Inspect a retained, identity-verified whole-disk handle under the kernel's
/// per-disk gate (`DISK_INFO`) to confirm whether any partition remains mounted
/// or the disk is otherwise in use. Any device loss, I/O error, or unavailable
/// partition map returns an error rather than claiming the drive is empty.
fn disk_has_mounted_volumes(disk_handle: &Handle) -> Result<bool> {
    let info = query_info(disk_handle)?;
    classify_disk_info(info.flags)
}

fn classify_disk_info(flags: u64) -> Result<bool> {
    if (flags & p::DISK_MAP_UNAVAILABLE) != 0 {
        return Err(-5);
    }
    Ok((flags & p::DISK_BUSY) != 0)
}

/// Reconcile an eject outcome against the post-eject device scan before
/// publishing UI status so a concurrent mount on the same disk or an
/// inconclusive refresh can never publish "Safe to remove drive."
pub fn reconcile_eject_outcome(
    outcome: EjectOutcome,
    key: DeviceKey,
    scanned: Result<&RemovableDevices>,
) -> EjectOutcome {
    match (outcome, scanned) {
        (EjectOutcome::SafeToRemove, Ok(devices)) if devices.has_disk_activity(key) => {
            EjectOutcome::UnmountedMoreRemaining
        }
        (EjectOutcome::SafeToRemove, Ok(devices)) if devices.has_unavailable_disk(key) => {
            EjectOutcome::UnmountedStatusUnknown
        }
        (EjectOutcome::SafeToRemove, Err(_)) => EjectOutcome::UnmountedStatusUnknown,
        (EjectOutcome::UnmountedStatusUnknown, Ok(devices)) if devices.has_disk_activity(key) => {
            EjectOutcome::UnmountedMoreRemaining
        }
        (other, _) => other,
    }
}

fn classify_eject(
    unmount_result: Result<()>,
    remaining_check: impl FnOnce() -> Result<bool>,
) -> EjectOutcome {
    match unmount_result {
        Ok(()) => match remaining_check() {
            Ok(false) => EjectOutcome::SafeToRemove,
            Ok(true) => EjectOutcome::UnmountedMoreRemaining,
            Err(_) => EjectOutcome::UnmountedStatusUnknown,
        },
        Err(-16) => EjectOutcome::Busy,
        Err(-13) => EjectOutcome::Denied,
        Err(-2 | -19) => EjectOutcome::Removed,
        Err(code) => EjectOutcome::Failed(code),
    }
}

impl RemovableDevices {
    pub fn empty() -> Self {
        Self {
            items: Buffer::new(),
            busy_disks: Buffer::new(),
            unavailable_disks: Buffer::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn from_items(items: Buffer<RemovableDevice>) -> Self {
        Self::from_items_and_state(items, &[], &[])
    }

    #[cfg(test)]
    pub(crate) fn from_items_and_busy(
        items: Buffer<RemovableDevice>,
        extra_busy: &[(u64, u64)],
    ) -> Self {
        Self::from_items_and_state(items, extra_busy, &[])
    }

    #[cfg(test)]
    pub(crate) fn from_items_and_state(
        mut items: Buffer<RemovableDevice>,
        extra_busy: &[(u64, u64)],
        extra_unavailable: &[(u64, u64)],
    ) -> Self {
        assign_display_labels(&mut items).unwrap();
        let mut busy_disks = Buffer::new();
        for item in items.iter() {
            if !busy_disks.contains(&item.key.disk_node) {
                busy_disks.reserve_additional(1).unwrap();
                busy_disks.push(item.key.disk_node);
            }
        }
        for &disk in extra_busy {
            if !busy_disks.contains(&disk) {
                busy_disks.reserve_additional(1).unwrap();
                busy_disks.push(disk);
            }
        }
        let mut unavailable_disks = Buffer::new();
        for &disk in extra_unavailable {
            if !unavailable_disks.contains(&disk) {
                unavailable_disks.reserve_additional(1).unwrap();
                unavailable_disks.push(disk);
            }
        }
        busy_disks.sort_unstable();
        unavailable_disks.sort_unstable();
        Self {
            items,
            busy_disks,
            unavailable_disks,
        }
    }

    pub fn items(&self) -> &[RemovableDevice] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn find_by_key(&self, key: DeviceKey) -> Option<&RemovableDevice> {
        self.items.iter().find(|item| item.key == key)
    }

    /// Return true if any visible mounted volume or kernel-reported in-use/busy
    /// disk state matches `key`'s parent disk attachment.
    pub fn has_disk_activity(&self, key: DeviceKey) -> bool {
        self.items
            .iter()
            .any(|item| item.key.disk_node == key.disk_node)
            || self.busy_disks.contains(&key.disk_node)
    }

    /// Return true if the parent disk attachment reported an unavailable
    /// partition map during scan.
    pub fn has_unavailable_disk(&self, key: DeviceKey) -> bool {
        self.unavailable_disks.contains(&key.disk_node)
    }

    pub fn same_as(&self, other: &Self) -> bool {
        *self.busy_disks == *other.busy_disks
            && *self.unavailable_disks == *other.unavailable_disks
            && self.items.len() == other.items.len()
            && self.items.iter().zip(other.items.iter()).all(|(a, b)| {
                a.key == b.key
                    && a.revision == b.revision
                    && *a.device == *b.device
                    && *a.disk == *b.disk
                    && *a.mount_path == *b.mount_path
                    && *a.display == *b.display
            })
    }

    pub fn active_index(&self, path: &[u8]) -> Option<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.matches_path(path))
            .max_by_key(|(_, item)| item.mount_path.len())
            .map(|(index, _)| index)
    }

    pub fn scan() -> Result<Self> {
        let dir = match fs::open(b"/dev", p::FS_DIRECTORY, p::FS_ENUMERATE, None) {
            Ok(dir) => dir,
            Err(-2 | -13) => return Ok(Self::empty()),
            Err(error) => return Err(error),
        };
        let mut items = Buffer::new();
        let mut busy_disks = Buffer::new();
        let mut unavailable_disks = Buffer::new();
        let mut cookie = 0;
        let mut name_buf = [0u8; 255];
        while let Some(entry) = fs::enumerate(&dir, cookie, &mut name_buf)? {
            cookie = entry.next_cookie;
            if entry.kind != p::FS_DEVICE_KIND {
                continue;
            }
            let dev_name = &name_buf[..entry.name_bytes as usize];
            let path = dev_path(dev_name)?;
            let handle = match fs::open(&path, 0, p::FS_METADATA, None) {
                Ok(handle) => handle,
                Err(-2 | -13 | -19) => continue,
                Err(error) => return Err(error),
            };
            let info = match query_info(&handle) {
                Ok(info) => info,
                Err(-2 | -13 | -19 | -25 | -95) => continue,
                Err(error) => return Err(error),
            };
            if info.index != 0 || (info.flags & p::DISK_HOTPLUG) == 0 {
                continue;
            }
            let disk_node = match node_identity(&handle) {
                Ok(id) => id,
                Err(-2 | -13 | -19) => continue,
                Err(error) => return Err(error),
            };
            let mut disk_busy = (info.flags & p::DISK_BUSY) != 0;
            let disk_unavailable = (info.flags & p::DISK_MAP_UNAVAILABLE) != 0;
            let disk_name = cstr(&info.name);
            let mut cursor = 0;
            loop {
                let part = match query_partition(&handle, cursor) {
                    Ok(Some(part)) => part,
                    Ok(None) | Err(-2 | -5 | -19 | -116) => break,
                    Err(error) => return Err(error),
                };
                if part.revision != info.revision {
                    break;
                }
                cursor = part.index;
                let part_name = cstr(&part.name);
                if part_name.is_empty() {
                    continue;
                }
                if part.mount[0] == 0 && (part.flags & p::DISK_LONG_MOUNT_PATH) == 0 {
                    continue;
                }
                let part_path = dev_path(part_name)?;
                let part_handle = match fs::open(&part_path, 0, p::FS_METADATA, None) {
                    Ok(handle) => handle,
                    Err(-2 | -13 | -19) => continue,
                    Err(error) => return Err(error),
                };
                let part_node = match node_identity(&part_handle) {
                    Ok(id) => id,
                    Err(-2 | -13 | -19) => continue,
                    Err(error) => return Err(error),
                };
                let Some(mount_path) = query_mount_path(&part_handle, &part)? else {
                    continue;
                };
                // Only list volumes the caller can actually traverse/enumerate.
                if fs::open(&mount_path, p::FS_DIRECTORY, p::FS_ENUMERATE, None).is_err() {
                    continue;
                }
                let raw_label = query_label(&part_handle)?;
                disk_busy = true;
                items.reserve_additional(1)?;
                items.push(RemovableDevice {
                    key: DeviceKey {
                        part_node,
                        disk_node,
                    },
                    revision: info.revision,
                    device: copy_bytes(part_name)?,
                    disk: copy_bytes(disk_name)?,
                    mount_path,
                    raw_label,
                    display: Buffer::new(),
                    duplicate: false,
                });
            }
            if disk_busy && !busy_disks.contains(&disk_node) {
                busy_disks.reserve_additional(1)?;
                busy_disks.push(disk_node);
            }
            if disk_unavailable && !unavailable_disks.contains(&disk_node) {
                unavailable_disks.reserve_additional(1)?;
                unavailable_disks.push(disk_node);
            }
        }
        items.sort_unstable_by(|a, b| a.disk.cmp(&b.disk).then_with(|| a.device.cmp(&b.device)));
        busy_disks.sort_unstable();
        unavailable_disks.sort_unstable();
        assign_display_labels(&mut items)?;
        Ok(Self {
            items,
            busy_disks,
            unavailable_disks,
        })
    }

    pub fn eject(&self, key: DeviceKey) -> Result<EjectOutcome> {
        let Some(item) = self.find_by_key(key) else {
            return Ok(EjectOutcome::Removed);
        };
        eject_device(item.key, &item.device, &item.disk)
    }
}

/// Request safe unmount for a specific attachment identified by `key`.
/// Both the parent disk handle and partition handle are verified against `key`
/// before calling `DISK_UNMOUNT`, preventing reused `usbN` names from targeting
/// a different drive or producing false safe-removal confirmation.
pub fn eject_device(key: DeviceKey, device: &[u8], disk: &[u8]) -> Result<EjectOutcome> {
    let disk_path = dev_path(disk)?;
    let disk_handle = match fs::open(&disk_path, 0, p::FS_METADATA, None) {
        Ok(handle) => handle,
        Err(-13) => return Ok(EjectOutcome::Denied),
        Err(-2 | -19) => return Ok(EjectOutcome::Removed),
        Err(error) => return Ok(EjectOutcome::Failed(error)),
    };
    match node_identity(&disk_handle) {
        Ok(id) if id == key.disk_node => {}
        Ok(_) | Err(-2 | -19) => return Ok(EjectOutcome::Removed),
        Err(-13) => return Ok(EjectOutcome::Denied),
        Err(error) => return Ok(EjectOutcome::Failed(error)),
    }

    let part_path = dev_path(device)?;
    let part_handle = match fs::open(&part_path, 0, p::FS_CONTROL | p::FS_METADATA, None) {
        Ok(handle) => handle,
        Err(-13) => return Ok(EjectOutcome::Denied),
        Err(-2 | -19) => return Ok(EjectOutcome::Removed),
        Err(error) => return Ok(EjectOutcome::Failed(error)),
    };
    match node_identity(&part_handle) {
        Ok(id) if id == key.part_node => {}
        Ok(_) | Err(-2 | -19) => return Ok(EjectOutcome::Removed),
        Err(-13) => return Ok(EjectOutcome::Denied),
        Err(error) => return Ok(EjectOutcome::Failed(error)),
    }

    let unmount = disk_ioctl(&part_handle, p::DISK_UNMOUNT, 0, 0, 0, 0).map(drop);
    Ok(classify_eject(unmount, || {
        disk_has_mounted_volumes(&disk_handle)
    }))
}

/// Draw a compact 11x11 eject symbol (upward triangle over horizontal bar).
pub fn eject_icon(
    x: usize,
    y: usize,
    color: u32,
    mut fill: impl FnMut(usize, usize, usize, usize, u32),
) {
    for row in 0..5 {
        let width = 1 + row * 2;
        fill(x + 5 - row, y + 1 + row, width, 1, color);
    }
    fill(x + 1, y + 8, 9, 2, color);
}

#[cfg(test)]
pub(crate) fn test_device(
    part_inode: u64,
    disk_inode: u64,
    dev: &[u8],
    disk: &[u8],
    mount: &[u8],
    label: &[u8],
) -> RemovableDevice {
    RemovableDevice {
        key: DeviceKey::for_test((1, part_inode), (1, disk_inode)),
        revision: 1,
        device: copy_bytes(dev).unwrap(),
        disk: copy_bytes(disk).unwrap(),
        mount_path: copy_bytes(mount).unwrap(),
        raw_label: copy_bytes(label).unwrap(),
        display: Buffer::new(),
        duplicate: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(dev: &[u8], disk: &[u8], mount: &[u8], label: &[u8]) -> RemovableDevice {
        test_device(10, 1, dev, disk, mount, label)
    }

    #[test]
    fn label_fallback_and_duplicate_disambiguation() {
        let mut list = [
            device(b"usb2p1", b"usb2", b"/mnt/usb2p1", b""),
            device(b"usb2p2", b"usb2", b"/mnt/WORK", b"WORK"),
            device(b"usb3p1", b"usb3", b"/mnt/BACKUP", b"BACKUP"),
            device(b"usb4p1", b"usb4", b"/mnt/BACKUP (usb4p1)", b"BACKUP"),
        ];
        assign_display_labels(&mut list).unwrap();
        assert_eq!(&*list[0].display, b"usb2p1");
        assert!(!list[0].is_duplicate());
        assert_eq!(&*list[1].display, b"WORK");
        assert!(!list[1].is_duplicate());
        assert_eq!(&*list[2].display, b"BACKUP");
        assert!(!list[2].is_duplicate());
        assert_eq!(&*list[3].display, b"BACKUP (usb4p1)");
        assert!(list[3].is_duplicate());
    }

    #[test]
    fn duplicate_label_fitting_preserves_unique_device_identifier() {
        // Fixed 7px per character in 26.6 fixed point (448 units/char).
        let char_w = |_: char| Ok(7 * 64);

        // Full label fits when width is generous (20 chars = 140px).
        let wide = fit_duplicate_label(b"ARCHIVE2026", b"usb2p1", 160 * 64, "…", char_w).unwrap();
        assert_eq!(&*wide, b"ARCHIVE2026 (usb2p1)");

        // Typical sidebar width (89px = 12 chars): truncates label, keeps " (usb2pN)".
        let typical = fit_duplicate_label(b"ARCHIVE2026", b"usb2p5", 89 * 64, "…", char_w).unwrap();
        assert_eq!(&*typical, "AR… (usb2p5)".as_bytes());

        // Narrow sidebar (64px = 9 chars): falls back to "(usb2p5)" rather than clipping device ID.
        let narrow = fit_duplicate_label(b"ARCHIVE2026", b"usb2p5", 64 * 64, "…", char_w).unwrap();
        assert_eq!(&*narrow, b"(usb2p5)");

        // Very narrow (45px = 6 chars): falls back to bare device ID.
        let tiny = fit_duplicate_label(b"ARCHIVE2026", b"usb2p5", 45 * 64, "…", char_w).unwrap();
        assert_eq!(&*tiny, b"usb2p5");
    }

    #[test]
    fn mount_path_matching_respects_component_boundaries() {
        let mut items = Buffer::new();
        items.reserve(2).unwrap();
        items.push(test_device(10, 1, b"usb2p1", b"usb2", b"/mnt/usb2p1", b"A"));
        items.push(test_device(
            11,
            1,
            b"usb2p10",
            b"usb2",
            b"/mnt/usb2p10",
            b"B",
        ));
        let list = RemovableDevices::from_items(items);
        assert_eq!(list.active_index(b"/mnt/usb2p1"), Some(0));
        assert_eq!(list.active_index(b"/mnt/usb2p1/docs"), Some(0));
        assert_eq!(list.active_index(b"/mnt/usb2p10"), Some(1));
        assert_eq!(list.active_index(b"/mnt/usb2p2"), None);
    }

    #[test]
    fn same_as_detects_reused_device_names_across_attachments() {
        let mut first = Buffer::new();
        first.reserve(1).unwrap();
        first.push(test_device(
            10,
            1,
            b"usb2p1",
            b"usb2",
            b"/mnt/usb2p1",
            b"USB",
        ));
        let a = RemovableDevices::from_items(first);

        let mut second = Buffer::new();
        second.reserve(1).unwrap();
        second.push(test_device(
            20,
            2,
            b"usb2p1",
            b"usb2",
            b"/mnt/usb2p1",
            b"USB",
        ));
        let b = RemovableDevices::from_items(second);

        assert!(!a.same_as(&b));
        assert!(a.find_by_key(b.items()[0].key()).is_none());
    }

    #[test]
    fn eject_classification_requires_confirmed_detach_and_complete_scan() {
        assert_eq!(
            classify_eject(Ok(()), || Ok(false)),
            EjectOutcome::SafeToRemove
        );
        assert_eq!(
            classify_eject(Ok(()), || Ok(true)),
            EjectOutcome::UnmountedMoreRemaining
        );
        // Any error during remaining-volume scan must NOT report SafeToRemove.
        for err in [-2, -5, -19, -116] {
            assert_eq!(
                classify_eject(Ok(()), || Err(err)),
                EjectOutcome::UnmountedStatusUnknown
            );
        }
        // Lost device before/during unmount must NOT report SafeToRemove.
        assert_eq!(classify_eject(Err(-2), || Ok(false)), EjectOutcome::Removed);
        assert_eq!(
            classify_eject(Err(-19), || Ok(false)),
            EjectOutcome::Removed
        );
        assert_eq!(classify_eject(Err(-16), || Ok(false)), EjectOutcome::Busy);
        assert_eq!(classify_eject(Err(-13), || Ok(false)), EjectOutcome::Denied);
        assert_eq!(
            classify_eject(Err(-5), || Ok(false)),
            EjectOutcome::Failed(-5)
        );
    }

    #[test]
    fn disk_info_classification_uses_atomic_busy_and_rejects_unavailable_map() {
        assert_eq!(classify_disk_info(p::DISK_HOTPLUG | p::DISK_GPT), Ok(false));
        assert_eq!(
            classify_disk_info(p::DISK_HOTPLUG | p::DISK_GPT | p::DISK_BUSY),
            Ok(true)
        );
        assert_eq!(
            classify_disk_info(p::DISK_HOTPLUG | p::DISK_MAP_UNAVAILABLE),
            Err(-5)
        );
        assert_eq!(
            classify_disk_info(p::DISK_HOTPLUG | p::DISK_BUSY | p::DISK_MAP_UNAVAILABLE),
            Err(-5)
        );
    }

    #[test]
    fn reconcile_eject_outcome_suppresses_stale_safe_advice_on_concurrent_mount_or_error() {
        let disk1_p1 = DeviceKey::for_test((1, 10), (1, 1));
        let disk2_p1 = DeviceKey::for_test((1, 20), (1, 2));

        // Concurrent mount of a sibling partition on the same disk (disk 1).
        let mut same_disk = Buffer::new();
        same_disk.reserve(1).unwrap();
        same_disk.push(test_device(
            11,
            1,
            b"usb2p2",
            b"usb2",
            b"/mnt/usb2p2",
            b"SIBLING",
        ));
        let same_disk = RemovableDevices::from_items(same_disk);
        assert_eq!(
            reconcile_eject_outcome(EjectOutcome::SafeToRemove, disk1_p1, Ok(&same_disk)),
            EjectOutcome::UnmountedMoreRemaining
        );
        // Safe advice for a DIFFERENT disk is preserved.
        assert_eq!(
            reconcile_eject_outcome(EjectOutcome::SafeToRemove, disk2_p1, Ok(&same_disk)),
            EjectOutcome::SafeToRemove
        );

        // Concurrent mount in another session: no visible item, but disk 1 is reported busy.
        let hidden_busy = RemovableDevices::from_items_and_busy(Buffer::new(), &[(1, 1)]);
        assert_eq!(
            reconcile_eject_outcome(EjectOutcome::SafeToRemove, disk1_p1, Ok(&hidden_busy)),
            EjectOutcome::UnmountedMoreRemaining
        );
        assert!(!RemovableDevices::empty().same_as(&hidden_busy));

        // Unavailable partition map without confirmed mounts downgrades SafeToRemove
        // to UnmountedStatusUnknown rather than claiming sibling volumes remain mounted.
        let unavailable_map = RemovableDevices::from_items_and_state(Buffer::new(), &[], &[(1, 1)]);
        assert_eq!(
            reconcile_eject_outcome(EjectOutcome::SafeToRemove, disk1_p1, Ok(&unavailable_map)),
            EjectOutcome::UnmountedStatusUnknown
        );
        assert_eq!(
            reconcile_eject_outcome(
                EjectOutcome::UnmountedStatusUnknown,
                disk1_p1,
                Ok(&unavailable_map)
            ),
            EjectOutcome::UnmountedStatusUnknown
        );
        assert!(!RemovableDevices::empty().same_as(&unavailable_map));

        // Inconclusive post-eject refresh downgrades SafeToRemove to UnmountedStatusUnknown.
        assert_eq!(
            reconcile_eject_outcome(EjectOutcome::SafeToRemove, disk1_p1, Err(-5)),
            EjectOutcome::UnmountedStatusUnknown
        );
        // Unknown status upgraded to MoreRemaining if scan sees the disk active.
        assert_eq!(
            reconcile_eject_outcome(
                EjectOutcome::UnmountedStatusUnknown,
                disk1_p1,
                Ok(&same_disk)
            ),
            EjectOutcome::UnmountedMoreRemaining
        );
    }
}
