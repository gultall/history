use crate::{
    desktop::{Handle, Result, status},
    storage::Buffer,
};
use core::{fmt, mem::MaybeUninit};
use gultall_syscall as p;

use super::{fat, source};

pub(super) const ESP: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
pub(super) const LINUX: [u8; 16] = [
    0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4,
];
pub(super) const EMPTY: p::GptEntry = p::GptEntry {
    kind: [0; 16],
    id: [0; 16],
    first: 0,
    last: 0,
    attributes: 0,
    name: [0; 36],
};
pub(super) type Table = [p::GptEntry; p::GPT_ENTRIES];

pub(super) fn ioctl(
    handle: &Handle,
    operation: u64,
    revision: u64,
    cursor: u64,
    buffer: u64,
    length: u64,
) -> Result<u64> {
    let d = p::DiskRequest {
        size: 56,
        version: 1,
        flags: 0,
        revision,
        cursor,
        buffer,
        length,
    };
    // SAFETY: the descriptor is resident; callers retain the referenced
    // buffers for the direction and extent specified by their operation.
    status(unsafe { p::disk_ioctl(handle.0, operation, &d) })
}

pub(super) fn info(handle: &Handle) -> Result<p::DiskInfo> {
    let mut result = MaybeUninit::uninit();
    if ioctl(handle, p::DISK_INFO, 0, 0, result.as_mut_ptr() as u64, 480)? != 1 {
        return Err(-5);
    }
    // SAFETY: return 1 initializes all 480 bytes of the DiskInfo record.
    Ok(unsafe { result.assume_init() })
}

pub(super) fn table(handle: &Handle, metadata: &p::DiskInfo) -> Result<Table> {
    let mut table = [EMPTY; p::GPT_ENTRIES];
    if metadata.flags & p::DISK_GPT != 0
        && ioctl(
            handle,
            p::DISK_GPT_TABLE,
            metadata.revision,
            0,
            table.as_mut_ptr() as u64,
            16384,
        )? != 1
    {
        return Err(-74);
    }
    Ok(table)
}

pub(super) struct Disk {
    pub handle: Handle,
    pub info: p::DiskInfo,
    pub bounds: p::GptBounds,
    pub table: Table,
}

impl Disk {
    pub(super) fn name(&self) -> &[u8] {
        string_bytes(&self.info.name)
    }

    pub(super) fn open_part(&self, slot: usize) -> Result<Handle> {
        use fmt::Write;
        let mut path = super::Text::<48>::new();
        write!(path, "/dev/{}p{}", string(self.name()), slot + 1).map_err(|_| -75)?;
        source::open(path.bytes(), p::FS_CONTROL | p::FS_METADATA, 0)
    }

    pub(super) fn capacity(&self, entry: &p::GptEntry) -> Result<p::FormatCapacity> {
        let blocks = entry
            .last
            .checked_sub(entry.first)
            .and_then(|n| n.checked_add(1))
            .ok_or(-22)?;
        let mut out = p::FormatCapacity {
            block_bytes: 0,
            blocks: 0,
            free_blocks: 0,
            free_inodes: 0,
        };
        if ioctl(
            &self.handle,
            p::DISK_FORMAT_CAPACITY,
            self.info.revision,
            blocks,
            &mut out as *mut _ as u64,
            32,
        )? != 1
        {
            return Err(-5);
        }
        if out.block_bytes != 4096 {
            return Err(-95);
        }
        Ok(out)
    }
}

pub(super) fn string_bytes(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len())]
}

pub(super) fn string(bytes: &[u8]) -> &str {
    core::str::from_utf8(string_bytes(bytes).trim_ascii()).unwrap_or("(unrecognized text)")
}

pub(super) fn discover() -> Result<Buffer<Disk>> {
    let dir = source::open(b"/dev", p::FS_ENUMERATE, p::FS_DIRECTORY)?;
    let mut disks = Buffer::<Disk>::new();
    let mut cookie = 0;
    let mut path = [0; 260];
    path[..5].copy_from_slice(b"/dev/");
    loop {
        let mut out = p::FsEntry {
            inode: 0,
            kind: 0,
            name_bytes: 0,
            next_cookie: 0,
        };
        let d = p::FsEnumerateDesc {
            size: 64,
            version: 1,
            flags: 0,
            handle: dir.0,
            cookie,
            buffer: path[5..].as_mut_ptr() as u64,
            capacity: 255,
            result: &mut out as *mut _ as u64,
        };
        // SAFETY: descriptor and disjoint resident outputs live through enumeration.
        if status(unsafe { p::fs_enumerate(&d as *const _ as u64) })? == 0 {
            break;
        }
        cookie = out.next_cookie;
        if out.kind != p::FS_DEVICE_KIND || out.name_bytes > 32 {
            continue;
        }
        let name = &path[5..5 + out.name_bytes as usize];
        let path = &path[..5 + name.len()];
        let metadata = match source::open(path, p::FS_METADATA, 0).and_then(|handle| info(&handle))
        {
            Ok(metadata) => metadata,
            // Unrelated device, unplugged device, or an inaccessible node.
            Err(-2 | -13 | -19 | -25 | -95 | -116) => continue,
            Err(error) => return Err(error),
        };
        if !eligible(&metadata, name) {
            continue;
        }
        let handle = match source::open(path, p::FS_CONTROL | p::FS_METADATA, 0) {
            Ok(handle) => handle,
            Err(-2 | -13 | -19 | -116) => continue,
            Err(error) => return Err(error),
        };
        // Pin the control open used in the review and recheck the same
        // snapshot. The kernel still owns admission and revision checks.
        let info = self::info(&handle)?;
        if !eligible(&info, name)
            || (info.function, info.namespace_id, info.revision, info.guid)
                != (
                    metadata.function,
                    metadata.namespace_id,
                    metadata.revision,
                    metadata.guid,
                )
        {
            continue;
        }
        let mut bounds = p::GptBounds {
            first: 0,
            last: 0,
            entries: 0,
            alignment: 0,
        };
        if ioctl(
            &handle,
            p::DISK_GPT_BOUNDS,
            info.revision,
            0,
            &mut bounds as *mut _ as u64,
            32,
        )? != 1
            || bounds.entries != p::GPT_ENTRIES as u64
            || bounds.alignment == 0
        {
            return Err(-74);
        }
        let table = table(&handle, &info)?;
        disks.reserve(disks.len().checked_add(1).ok_or(-12)?)?;
        disks.push(Disk {
            handle,
            info,
            bounds,
            table,
        });
    }
    Ok(disks)
}

fn eligible(info: &p::DiskInfo, name: &[u8]) -> bool {
    info.index == 0
        && info.flags & (p::DISK_BUSY | p::DISK_MAP_UNAVAILABLE | p::DISK_HOTPLUG) == 0
        && string_bytes(&info.name) == name
        && info.logical_size == 512
}

#[derive(Clone, Copy)]
pub(super) struct Roles {
    pub esp: Option<usize>,
    pub root: Option<usize>,
    pub data: Option<usize>,
    pub keep: Option<usize>,
}

impl Roles {
    pub const NONE: Self = Self {
        esp: None,
        root: None,
        data: None,
        keep: None,
    };
}

pub(super) struct Draft {
    pub disk: usize,
    pub table: Table,
    pub roles: Roles,
    replace: bool,
}

impl Draft {
    pub(super) fn new(index: usize, disk: &Disk, delete: bool) -> Self {
        Self {
            disk: index,
            table: if delete {
                [EMPTY; p::GPT_ENTRIES]
            } else {
                disk.table
            },
            roles: Roles::NONE,
            replace: delete,
        }
    }

    pub(super) fn needs_replacement(&self, disk: &Disk) -> bool {
        disk.info.flags & p::DISK_GPT == 0 && !self.replace
    }

    pub(super) fn add(
        &mut self,
        disk: &Disk,
        kind: [u8; 16],
        bytes: u64,
        label: &str,
    ) -> Result<usize> {
        let blocks = bytes.div_ceil(512);
        if blocks == 0 {
            return Err(-22);
        }
        let slot = self
            .table
            .iter()
            .position(|e| e.kind == [0; 16])
            .ok_or(-28)?;
        let mut first = disk
            .bounds
            .first
            .checked_next_multiple_of(disk.bounds.alignment)
            .ok_or(-75)?;
        let last = loop {
            let last = first
                .checked_add(blocks - 1)
                .filter(|&l| l <= disk.bounds.last)
                .ok_or(-28)?;
            let overlapping = self
                .table
                .iter()
                .filter(|e| e.kind != [0; 16] && e.first <= last && first <= e.last)
                .min_by_key(|e| e.first);
            match overlapping {
                Some(entry) => {
                    first = entry
                        .last
                        .checked_add(1)
                        .and_then(|n| n.checked_next_multiple_of(disk.bounds.alignment))
                        .ok_or(-75)?
                }
                None => break last,
            }
        };
        let mut name = [0; 36];
        for (dest, char) in name.iter_mut().zip(label.encode_utf16()) {
            *dest = char;
        }
        self.table[slot] = p::GptEntry {
            kind,
            first,
            last,
            name,
            ..EMPTY
        };
        Ok(slot)
    }

    pub(super) fn edit(&self, disk: &Disk) -> u64 {
        if disk.info.flags & p::DISK_GPT == 0 {
            p::INSTALL_INITIALIZE_GPT
        } else if disk.table != self.table {
            p::INSTALL_EDIT_GPT
        } else {
            p::INSTALL_CURRENT_GPT
        }
    }

    pub(super) fn descriptor(&self, disk: &Disk) -> Result<p::InstallPlan> {
        if self.needs_replacement(disk) {
            return Err(-22);
        }
        let edit = self.edit(disk);
        let slot = |index: Option<usize>| index.map_or(0, |n| n as u64 + 1);
        Ok(p::InstallPlan {
            size: 72,
            version: 1,
            flags: 0,
            edit,
            table: if edit == 0 {
                0
            } else {
                self.table.as_ptr() as u64
            },
            esp: slot(self.roles.esp),
            root: slot(self.roles.root),
            fresh_data: slot(self.roles.data),
            retained_data: slot(self.roles.keep),
        })
    }

    pub(super) fn reserve(&self, disk: &Disk) -> Result<()> {
        let plan = self.descriptor(disk)?;
        ioctl(
            &disk.handle,
            p::DISK_INSTALL_RESERVE,
            disk.info.revision,
            0,
            &plan as *const _ as u64,
            72,
        )
        .map(drop)
    }
}

pub(super) struct Guid(pub [u8; 16]);
impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g, h, i, j, k, l, m, n, o, p, q] = self.0;
        write!(
            f,
            "{d:02x}{c:02x}{b:02x}{a:02x}-{g:02x}{e:02x}-{i:02x}{h:02x}-{j:02x}{k:02x}-{l:02x}{m:02x}{n:02x}{o:02x}{p:02x}{q:02x}"
        )
    }
}

pub(super) struct Function(pub u64);
impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:02x}:{:02x}.{}",
            self.0 >> 16,
            (self.0 >> 11) & 31,
            (self.0 >> 8) & 7
        )
    }
}

pub(super) fn read_previous(disk: &Disk, index: usize, config: &mut [u8]) -> Result<(usize, bool)> {
    let part = disk.open_part(index)?;
    fat::read_config(
        |lba, output| {
            if ioctl(
                &part,
                p::DISK_INSTALL_ESP_READ,
                disk.info.revision,
                lba,
                output.as_mut_ptr() as u64,
                512,
            )? != 512
            {
                return Err(-5);
            }
            Ok(())
        },
        disk.table[index].last - disk.table[index].first + 1,
        config,
    )
}
