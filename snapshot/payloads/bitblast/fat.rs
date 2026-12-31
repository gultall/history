//! Read the dedicated EFI volume's FAT32 directory and configuration slot.
//! Installation changes only the prepared image's slot and boot-record offsets.
use crate::desktop::Result;

const CONFIG: &[u8; 11] = b"GULTAL~1JSO";
const LEGACY_CONFIG: &[u8; 11] = b"LIMINE~1CON";
pub(super) const CONFIG_BYTES: usize = 2048;
const EFI: &[u8; 11] = b"EFI        ";
const BOOT: &[u8; 11] = b"BOOT       ";
const DOT: &[u8; 11] = b".          ";
const DOT_DOT: &[u8; 11] = b"..         ";

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}
fn dword(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

#[derive(Clone, Copy)]
struct Entry {
    cluster: u32,
    bytes: u32,
    directory: bool,
}

struct Fat<F> {
    read: F,
    first: u64,
    fat: u64,
    fat_sectors: u64,
    sectors: u64,
    cluster_sectors: u64,
    clusters: u64,
    root: u32,
    backup: u64,
}

impl<F: FnMut(u64, &mut [u8; 512]) -> Result<()>> Fat<F> {
    fn new(mut read: F, maximum: u64) -> Result<Self> {
        let mut boot = [0; 512];
        read(0, &mut boot)?;
        let fat = u64::from(word(&boot, 14));
        let fat_sectors = u64::from(dword(&boot, 36));
        let fats = u64::from(boot[16]);
        let cluster_sectors = u64::from(boot[13]);
        let sectors = u64::from(dword(&boot, 32));
        let root = dword(&boot, 44);
        let backup = u64::from(word(&boot, 50));
        let first = fat + fat_sectors * fats;
        if &boot[510..] != b"\x55\xaa"
            || word(&boot, 11) != 512
            || word(&boot, 17) != 0
            || word(&boot, 22) != 0
            || !matches!(fats, 1 | 2)
            || fat_sectors == 0
            || !cluster_sectors.is_power_of_two()
            || first >= sectors
            || sectors > maximum
            || backup == 0
            || backup >= fat
            || word(&boot, 40) & 0x80 != 0
        {
            return Err(-74);
        }
        let clusters = (sectors - first) / cluster_sectors;
        if clusters == 0 || clusters + 2 > fat_sectors * 128 || clusters + 1 >= 0x0fff_fff0 {
            return Err(-74);
        }
        let layout = Self {
            read,
            first,
            fat,
            fat_sectors,
            sectors,
            cluster_sectors,
            clusters,
            root,
            backup,
        };
        layout.sector(root)?;
        Ok(layout)
    }

    fn sector(&self, cluster: u32) -> Result<u64> {
        let cluster = u64::from(cluster);
        if !(2..self.clusters + 2).contains(&cluster) {
            return Err(-74);
        }
        let first = self.first + (cluster - 2) * self.cluster_sectors;
        if first + self.cluster_sectors > self.sectors {
            return Err(-74);
        }
        Ok(first)
    }

    fn next(&mut self, cluster: u32) -> Result<Option<u32>> {
        let mut data = [0; 512];
        let sector = u64::from(cluster) / 128;
        if sector >= self.fat_sectors {
            return Err(-74);
        }
        (self.read)(self.fat + sector, &mut data)?;
        let next = dword(&data, cluster as usize % 128 * 4) & 0x0fff_ffff;
        if next >= 0x0fff_fff8 {
            return Ok(None);
        }
        self.sector(next)?;
        Ok(Some(next))
    }

    fn find(
        &mut self,
        mut cluster: u32,
        expected: &[u8; 11],
        allowed: &[&[u8; 11]],
    ) -> Result<Entry> {
        let mut found = None;
        let mut data = [0; 512];
        for _ in 0..self.clusters {
            let first = self.sector(cluster)?;
            for i in 0..self.cluster_sectors {
                (self.read)(first + i, &mut data)?;
                for part in data.as_chunks::<32>().0 {
                    if part[0] == 0 {
                        return found.ok_or(-2);
                    }
                    if part[0] == 0xe5 || part[11] == 15 || part[11] & 8 != 0 {
                        continue;
                    }
                    let name: &[u8; 11] = part[..11].try_into().unwrap();
                    if !allowed.contains(&name) && name != expected {
                        return Err(-95);
                    }
                    if name == expected {
                        let cluster = u32::from(word(part, 20)) << 16 | u32::from(word(part, 26));
                        let entry = Entry {
                            cluster,
                            bytes: dword(part, 28),
                            directory: part[11] & 16 != 0,
                        };
                        if found.replace(entry).is_some() {
                            return Err(-74);
                        }
                    }
                }
            }
            let Some(next) = self.next(cluster)? else {
                return found.ok_or(-2);
            };
            cluster = next;
        }
        Err(-74)
    }

    fn configuration(&mut self, allow_old: bool) -> Result<(Entry, bool)> {
        let root = [
            EFI,
            b"ACPICA  TXT",
            b"GULTALL    ",
            b"NVVARS     ",
            LEGACY_CONFIG,
        ];
        let (config, jsonc) = match self.find(self.root, CONFIG, &root) {
            Err(-2) if allow_old => (self.find(self.root, LEGACY_CONFIG, &root)?, false),
            result => (result?, true),
        };
        if config.directory {
            return Err(-74);
        }
        let efi = self.find(
            self.root,
            EFI,
            &[
                CONFIG,
                LEGACY_CONFIG,
                b"ACPICA  TXT",
                b"GULTALL    ",
                b"NVVARS     ",
            ],
        )?;
        if !efi.directory {
            return Err(-74);
        }
        let boot = self.find(efi.cluster, BOOT, &[DOT, DOT_DOT])?;
        if !boot.directory {
            return Err(-74);
        }
        let binary = self.find(boot.cluster, b"BOOTX64 EFI", &[DOT, DOT_DOT])?;
        if binary.directory || binary.bytes == 0 {
            return Err(-74);
        }
        Ok((config, jsonc))
    }
}

pub(super) fn read_config(
    read: impl FnMut(u64, &mut [u8; 512]) -> Result<()>,
    maximum: u64,
    output: &mut [u8],
) -> Result<(usize, bool)> {
    let mut fat = Fat::new(read, maximum)?;
    let (entry, jsonc) = fat.configuration(true)?;
    let total = entry.bytes as usize;
    if total == 0 || total > output.len() {
        return Err(-74);
    }
    let mut cluster = entry.cluster;
    let mut copied = 0;
    let mut scratch = [0; 512];
    while copied < total {
        let first = fat.sector(cluster)?;
        for i in 0..fat.cluster_sectors {
            (fat.read)(first + i, &mut scratch)?;
            let n = (total - copied).min(512);
            output[copied..copied + n].copy_from_slice(&scratch[..n]);
            copied += n;
            if copied == total {
                return Ok((copied, jsonc));
            }
        }
        cluster = fat.next(cluster)?.ok_or(-74)?;
    }
    Err(-74)
}

pub(super) struct Patch {
    config: [u64; CONFIG_BYTES / 512],
    backup: u64,
    hidden: [u8; 4],
    bytes: [u8; CONFIG_BYTES],
}

impl Patch {
    pub(super) fn new(
        read: impl FnMut(u64, &mut [u8; 512]) -> Result<()>,
        maximum: u64,
        first: u64,
        bytes: [u8; CONFIG_BYTES],
    ) -> Result<Self> {
        let mut fat = Fat::new(read, maximum)?;
        let (entry, _) = fat.configuration(false)?;
        if entry.bytes as usize != CONFIG_BYTES {
            return Err(-74);
        }
        let mut config = [0; CONFIG_BYTES / 512];
        let mut cluster = entry.cluster;
        let mut copied = 0;
        while copied < config.len() {
            let first = fat.sector(cluster)?;
            for offset in 0..fat.cluster_sectors {
                if copied == config.len() {
                    break;
                }
                let sector = first + offset;
                if config[..copied].contains(&sector) {
                    return Err(-74);
                }
                config[copied] = sector;
                copied += 1;
            }
            if copied < config.len() {
                cluster = fat.next(cluster)?.ok_or(-74)?;
            } else if fat.next(cluster)?.is_some() {
                return Err(-74);
            }
        }
        let hidden = u32::try_from(first).map_err(|_| -75)?.to_le_bytes();
        Ok(Self {
            config,
            backup: fat.backup,
            hidden,
            bytes,
        })
    }

    pub(super) fn apply(&self, at: u64, chunk: &mut [u8]) {
        for (i, block) in chunk.as_chunks_mut::<512>().0.iter_mut().enumerate() {
            let sector = at / 512 + i as u64;
            if let Some(index) = self.config.iter().position(|entry| *entry == sector) {
                block.copy_from_slice(&self.bytes[index * 512..(index + 1) * 512]);
            }
            if sector == 0 || sector == self.backup {
                block[28..32].copy_from_slice(&self.hidden);
            }
        }
    }
}
