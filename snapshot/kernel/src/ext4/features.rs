//! Names for the three on-disk ext4 superblock feature masks.
use core::fmt;

const COMPAT: &[(u32, &str)] = &[
    (0x1, "dir_prealloc"),
    (0x2, "imagic_inodes"),
    (0x4, "has_journal"),
    (0x8, "ext_attr"),
    (0x10, "resize_inode"),
    (0x20, "dir_index"),
    (0x40, "lazy_bg"),
    (0x80, "exclude_inode"),
    (0x100, "exclude_bitmap"),
    (0x200, "sparse_super2"),
    (0x400, "fast_commit"),
    (0x800, "stable_inodes"),
    (0x1000, "orphan_file"),
];
const INCOMPAT: &[(u32, &str)] = &[
    (0x1, "compression"),
    (0x2, "filetype"),
    (0x4, "needs_recovery"),
    (0x8, "journal_dev"),
    (0x10, "meta_bg"),
    (0x40, "extent"),
    (0x80, "64bit"),
    (0x100, "mmp"),
    (0x200, "flex_bg"),
    (0x400, "ea_inode"),
    (0x1000, "dirdata"),
    (0x2000, "metadata_csum_seed"),
    (0x4000, "large_dir"),
    (0x8000, "inline_data"),
    (0x10000, "encrypt"),
    (0x20000, "casefold"),
];
const RO_COMPAT: &[(u32, &str)] = &[
    (0x1, "sparse_super"),
    (0x2, "large_file"),
    (0x4, "btree_dir"),
    (0x8, "huge_file"),
    (0x10, "uninit_bg"),
    (0x20, "dir_nlink"),
    (0x40, "extra_isize"),
    (0x80, "has_snapshot"),
    (0x100, "quota"),
    (0x200, "bigalloc"),
    (0x400, "metadata_csum"),
    (0x800, "replica"),
    (0x1000, "read-only"),
    (0x2000, "project"),
    (0x8000, "verity"),
    (0x10000, "orphan_present"),
];

struct Names(u32, &'static [(u32, &'static str)]);

impl fmt::Display for Names {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bits = self.0;
        if bits == 0 {
            return out.write_str("none");
        }
        let mut separator = "";
        for &(mask, name) in self.1 {
            if bits & mask != 0 {
                write!(out, "{separator}{name}")?;
                separator = ", ";
                bits &= !mask;
            }
        }
        if bits != 0 {
            write!(out, "{separator}unknown({bits:#010x})")?;
        }
        Ok(())
    }
}

pub(super) fn log_rejection(enabled: [u32; 3], required: [u32; 3], allowed: [u32; 3]) {
    for (i, (class, names)) in [
        ("compat", COMPAT),
        ("incompat", INCOMPAT),
        ("ro_compat", RO_COMPAT),
    ]
    .into_iter()
    .enumerate()
    {
        crate::klog::public!(
            "ext4: {class} enabled [{}], unsupported [{}], missing required [{}]",
            Names(enabled[i], names),
            Names(enabled[i] & !allowed[i], names),
            Names(required[i] & !enabled[i], names),
        );
    }
}
