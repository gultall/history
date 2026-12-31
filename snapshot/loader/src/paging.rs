use crate::efi::{self, Boot, Pages, Result};
use gultall_core::{PAGE, boot, elf};

pub const WRITE: u64 = 2;
pub const NX: u64 = 1 << 63;
const PRESENT: u64 = 1;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
const KERNEL: u64 = 0xffff_ffff_8000_0000;

pub struct Mapping {
    pub address: u64,
    pub physical: u64,
    pub bytes: u64,
    pub flags: u64,
}

pub struct Tables<'a> {
    arena: &'a Pages,
    used: usize,
}

impl<'a> Tables<'a> {
    pub fn new(arena: &'a Pages) -> Self {
        Self { arena, used: 1 }
    }

    pub fn table_budget(mappings: &[Mapping]) -> Result<usize> {
        let mut pages = 1usize;
        for mapping in mappings.iter().filter(|mapping| mapping.bytes != 0) {
            let end = mapping
                .address
                .checked_add(mapping.bytes - 1)
                .ok_or(efi::INVALID)?;
            for shift in [39, 30, 21] {
                let touched = (end >> shift) - (mapping.address >> shift) + 1;
                pages = pages.checked_add(touched as usize).ok_or(efi::RESOURCES)?;
            }
        }
        // The empty temporary aperture may need three new levels, plus the
        // adjacent control mapping's leaf table.
        pages.checked_add(4).ok_or(efi::RESOURCES)
    }

    pub fn root(&self) -> u64 {
        self.arena.address
    }

    pub fn bytes_used(&self) -> u64 {
        self.used as u64 * PAGE
    }

    fn allocate(&mut self) -> Result<u64> {
        if self.used == self.arena.pages {
            return Err(efi::RESOURCES);
        }
        let physical = self.arena.address + self.used as u64 * PAGE;
        self.used += 1;
        Ok(physical)
    }

    fn leaf_table(&mut self, address: u64) -> Result<u64> {
        let mut table = self.root();
        for shift in [39, 30, 21] {
            let slot = ((address >> shift) & 511) as usize;
            // SAFETY: the loader exclusively owns the zeroed page-table arena.
            let pointer = unsafe { (table as *mut u64).add(slot) };
            // SAFETY: this is an aligned entry of a table in the arena.
            let mut entry = unsafe { pointer.read() };
            if entry == 0 {
                entry = self.allocate()? | PRESENT | WRITE;
                // SAFETY: the root has not been activated; this table is private.
                unsafe { pointer.write(entry) };
            }
            table = entry & ADDRESS;
        }
        Ok(table)
    }

    pub fn map(&mut self, mapping: &Mapping) -> Result<()> {
        if (mapping.address | mapping.physical | mapping.bytes) & (PAGE - 1) != 0 {
            return Err(efi::INVALID);
        }
        for offset in (0..mapping.bytes).step_by(PAGE as usize) {
            let address = mapping.address.checked_add(offset).ok_or(efi::INVALID)?;
            let physical = mapping.physical.checked_add(offset).ok_or(efi::INVALID)?;
            if ((address << 16) as i64 >> 16) as u64 != address || physical & ADDRESS != physical {
                return Err(efi::INVALID);
            }
            let table = self.leaf_table(address)?;
            let slot = ((address >> 12) & 511) as usize;
            // SAFETY: the zeroed arena owns the table and the slot is in range.
            unsafe {
                let p = (table as *mut u64).add(slot);
                if p.read() != 0 {
                    return Err(efi::INVALID);
                }
                p.write(physical | mapping.flags | PRESENT);
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<()> {
        let control = self.leaf_table(boot::TEMPORARY)?;
        self.map(&Mapping {
            address: boot::TEMPORARY_CONTROL,
            physical: control,
            bytes: PAGE,
            flags: WRITE | NX,
        })?;
        // SAFETY: the initial root is private. Slot 510 is disjoint from every
        // aperture the loader populates and points to this root alone.
        unsafe {
            (self.root() as *mut u64)
                .add(boot::RECURSIVE)
                .write(self.root() | PRESENT | WRITE | NX)
        };
        Ok(())
    }
}

pub struct Kernel {
    pub allocation: Pages,
    pub entry: u64,
    pub segments: [Mapping; 4],
}

impl Kernel {
    pub fn load(firmware: &Boot, input: &[u8]) -> Result<Self> {
        let mut segments = core::array::from_fn(|_| Mapping {
            address: 0,
            physical: 0,
            bytes: 0,
            flags: 0,
        });
        let mut sources = [(0usize, 0usize); 4];
        let mut count = 0;
        let mut end = KERNEL;
        let entry = elf::scan_kernel(input, KERNEL..(!(PAGE - 1)), |segment| {
            if count == segments.len() || segment.address < end || segment.address & (PAGE - 1) != 0
            {
                return Err(elf::Error::Malformed);
            }
            let rounded = segment.end();
            segments[count] = Mapping {
                address: segment.address,
                physical: 0,
                bytes: rounded - segment.address,
                flags: (if segment.flags & 2 != 0 { WRITE } else { 0 })
                    | (if segment.flags & 1 == 0 { NX } else { 0 }),
            };
            sources[count] = (segment.offset as usize, segment.filesz as usize);
            count += 1;
            end = rounded;
            Ok(())
        })
        .map_err(|_| efi::INVALID)?;
        let allocation = firmware.allocate((end - KERNEL) as usize, None)?;
        for (mapping, &(offset, bytes)) in segments[..count].iter_mut().zip(&sources) {
            mapping.physical = allocation.address + (mapping.address - KERNEL);
            // SAFETY: ELF bounds were checked. The owned kernel allocation
            // covers each disjoint segment. Its remaining bytes stay zeroed.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    input.as_ptr().add(offset),
                    mapping.physical as *mut u8,
                    bytes,
                )
            };
        }
        Ok(Self {
            allocation,
            entry,
            segments,
        })
    }
}
