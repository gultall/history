//! Verify the loader's paging structures independently of its mapping builder.
#[cfg(feature = "qualification")]
use super::frame_links::FrameOwner;
use super::{MASK, MMIO, NX, PAGE, USER, WRITE, read_entry, recursive, temporary};
use gultall_core::boot::{self, Handoff};

const KERNEL_BASE: u64 = 0xffff_ffff_8000_0000;
const CACHE: u64 = 0x98;

pub(super) fn validate(info: &Handoff) {
    let root = read_entry(info.root, recursive::INDEX);
    assert_eq!(
        root & (MASK | NX | USER | WRITE | 1),
        recursive::root_entry(info.root)
    );
    let mut bsp = 0;
    walk(
        info.root,
        39,
        0,
        info.root..info.root + info.table_bytes,
        &mut |va, entry| {
            check_bsp(info, va, entry);
            bsp += 1;
        },
    );
    assert_eq!(read_entry(info.ap_root, recursive::INDEX), 0);
    let mut ap = 0;
    walk(
        info.ap_root,
        39,
        0,
        info.ap_root..info.ap_root + info.ap_tables_bytes,
        &mut |va, entry| {
            assert_eq!(va, info.trampoline);
            assert_eq!(entry & (MASK | WRITE | NX | CACHE), info.trampoline);
            ap += 1;
        },
    );
    assert!(bsp > 0);
    assert_eq!(ap, 1, "AP transition root must contain only its trampoline");
    crate::klog::public!("BOOT_MAP_AUDIT BSP leaves={bsp} AP leaves={ap} managed-ram-aliases=0");
}

fn walk(
    table: u64,
    shift: u32,
    prefix: u64,
    tables: core::ops::Range<u64>,
    leaf: &mut impl FnMut(u64, u64),
) {
    assert!(tables.contains(&table), "boot table outside its arena");
    for slot in 0..512 {
        if shift == 39 && slot == recursive::INDEX && tables.start == table {
            continue;
        }
        let va = prefix | ((slot as u64) << shift);
        let entry = if shift == 12 && prefix == boot::TEMPORARY {
            temporary::boot_entry(slot)
        } else {
            read_entry(table, slot)
        };
        if entry & 1 == 0 {
            continue;
        }
        assert_eq!(entry & USER, 0, "user bit set in the boot root");
        if shift == 12 {
            leaf(va, entry);
        } else {
            assert_eq!(entry & 128, 0, "large page in boot root");
            let va = ((va << 16) as i64 >> 16) as u64;
            walk(entry & MASK, shift - 9, va, tables.clone(), leaf);
        }
    }
}

fn check_bsp(info: &Handoff, va: u64, entry: u64) {
    let physical = entry & MASK;
    let flags = entry & (NX | WRITE | CACHE);
    let fb_start = info.display.physical & !(PAGE - 1);
    let fb_bytes = if info.display.bytes == 0 {
        0
    } else {
        (info.display.physical - fb_start + info.display.bytes).next_multiple_of(PAGE)
    };
    let (expected, policy) = if (KERNEL_BASE..KERNEL_BASE + info.kernel_bytes).contains(&va) {
        assert_eq!(flags & CACHE, 0, "kernel ELF must be WB");
        assert!(
            flags & WRITE == 0 || flags & NX != 0,
            "writable kernel code"
        );
        (info.kernel_base + (va - KERNEL_BASE), flags)
    } else if (boot::RECORD_VA..boot::RECORD_VA + info.bytes).contains(&va) {
        (info.physical + (va - boot::RECORD_VA), NX)
    } else if (boot::STACK_BASE + PAGE..boot::STACK_TOP).contains(&va) {
        (info.stack_base + (va - boot::STACK_BASE - PAGE), NX | WRITE)
    } else if (boot::FRAMEBUFFER..boot::FRAMEBUFFER + fb_bytes).contains(&va) {
        (fb_start + (va - boot::FRAMEBUFFER), NX | WRITE | 0x88)
    } else if [info.transition, info.trampoline].contains(&va) {
        (va, 0)
    } else if va == MMIO {
        (crate::arch::local_apic_phys(), NX | WRITE | 0x18)
    } else if va == boot::TEMPORARY_CONTROL {
        let mut table = info.root;
        for shift in [39, 30, 21] {
            let parent = read_entry(table, ((boot::TEMPORARY >> shift) & 511) as usize);
            assert_eq!(parent & 129, 1);
            table = parent & MASK;
        }
        (table, NX | WRITE)
    } else {
        panic!("unowned BSP mapping va={va:#x} physical={physical:#x}");
    };
    assert_eq!(
        (physical, flags),
        (expected, policy),
        "boot leaf at {va:#x}"
    );
}

#[cfg(feature = "qualification")]
struct RuntimeContext<'a> {
    info: &'a Handoff,
    links: super::FrameLinks,
    kernel_root: u64,
    cpu_count: usize,
    va_first: u64,
    va_next: u64,
    boot_scratch: core::ops::Range<u64>,
    temp_pt: u64,
    fb_start: u64,
    fb_bytes: u64,
}

#[cfg(feature = "qualification")]
#[derive(Clone, Copy)]
struct EffectivePerms {
    user: u64,
    write: u64,
    nx: u64,
}

#[cfg(feature = "qualification")]
impl EffectivePerms {
    const ROOT: Self = Self {
        user: USER,
        write: WRITE,
        nx: 0,
    };

    fn descend(self, entry: u64) -> Self {
        Self {
            user: self.user & (entry & USER),
            write: self.write & (entry & WRITE),
            nx: self.nx | (entry & NX),
        }
    }

    fn leaf_flags(self, entry: u64) -> u64 {
        (self.user & (entry & USER))
            | (self.write & (entry & WRITE))
            | (self.nx | (entry & NX))
            | (entry & CACHE)
    }
}

#[cfg(feature = "qualification")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum CacheKind {
    Wb,
    Wc,
    Uc,
}

#[cfg(feature = "qualification")]
fn is_valid_cpu_va(va: u64, cpu_count: usize) -> bool {
    const CPU_BASE: u64 = 0xffff_c000_0000_0000;
    const CPU_STRIDE: u64 = 0x10_0000;
    let Some(rel) = va.checked_sub(CPU_BASE) else {
        return false;
    };
    let cpu = (rel / CPU_STRIDE) as usize;
    if cpu >= cpu_count {
        return false;
    }
    let within = rel % CPU_STRIDE;
    if within == crate::arch::CPU_OBJECT_OFFSET {
        return true;
    }
    if within < 4 * 0x1_0000 {
        let page_in_stack = (within % 0x1_0000) / PAGE;
        return (1..=4).contains(&page_in_stack);
    }
    false
}

#[cfg(feature = "qualification")]
fn is_valid_private_stack_va(va: u64) -> bool {
    let Some(rel) = va.checked_sub(super::STACK) else {
        return false;
    };
    if va >= 0x7100_0000_0000 {
        return false;
    }
    let stride = super::STACK_SPAN + PAGE;
    let page = (rel % stride) / PAGE;
    (1..=super::STACK_PAGES).contains(&page)
}

#[cfg(feature = "qualification")]
fn validate_runtime_leaf(
    ctx: &RuntimeContext<'_>,
    root: u64,
    va: u64,
    entry: u64,
    perms: EffectivePerms,
    allow_lower: bool,
) -> Result<(usize, CacheKind), &'static str> {
    let physical = entry & MASK;
    let flags = perms.leaf_flags(entry);
    let managed = ctx.links.manages(physical);
    if managed && super::ownership_tests::free(ctx.links, physical) {
        return Err("mapped free frame");
    }
    match (va >> 39) & 511 {
        384 => {
            if !is_valid_cpu_va(va, ctx.cpu_count) {
                return Err("unowned or guard page in CPU PML4[384]");
            }
            if !managed || flags != (WRITE | NX) {
                return Err("invalid backing or policy in CPU PML4[384]");
            }
            if ctx.links.owner(physical) != (FrameOwner::Cpu, 0, va) {
                return Err("CPU PML4[384] frame owner or VA mismatch");
            }
            Ok((0, CacheKind::Wb))
        }
        385 => {
            if !ctx.links.mapped_range().contains(&va) {
                return Err("unowned page in frame-metadata PML4[385]");
            }
            if !managed || flags != (WRITE | NX) {
                return Err("invalid backing or policy in frame-metadata PML4[385]");
            }
            if ctx.links.owner(physical) != (FrameOwner::FrameMetadata, 0, va) {
                return Err("frame-metadata PML4[385] frame owner or VA mismatch");
            }
            Ok((1, CacheKind::Wb))
        }
        386 => {
            if !ctx.boot_scratch.contains(&va) {
                return Err("unowned page in boot-scratch PML4[386]");
            }
            if !managed || flags != (WRITE | NX) {
                return Err("invalid backing or policy in boot-scratch PML4[386]");
            }
            if ctx.links.owner(physical) != (FrameOwner::BootScratch, 0, va) {
                return Err("boot-scratch PML4[386] frame owner or VA mismatch");
            }
            Ok((2, CacheKind::Wb))
        }
        387..418 => {
            if !(ctx.va_first..ctx.va_next).contains(&va) {
                return Err("kernel VA leaf outside active arena bounds");
            }
            if !managed || flags != (WRITE | NX) {
                return Err("invalid backing or policy in kernel VA arena");
            }
            if ctx.links.owner(physical) != (FrameOwner::KernelVa, 0, va) {
                return Err("kernel VA arena frame owner or VA mismatch");
            }
            Ok((2, CacheKind::Wb))
        }
        418 if va == boot::TEMPORARY_CONTROL => {
            if physical != ctx.temp_pt || flags != (WRITE | NX) {
                return Err("temporary control leaf mismatch");
            }
            Ok((3, CacheKind::Wb))
        }
        480..484 => {
            if managed {
                return Err("managed RAM aliased in device/resource aperture");
            }
            if va == MMIO {
                if physical != crate::arch::local_apic_phys() || flags != (WRITE | NX | 0x18) {
                    return Err("LAPIC mapping mismatch");
                }
                return Ok((4, CacheKind::Uc));
            }
            if (boot::FRAMEBUFFER..boot::FRAMEBUFFER + ctx.fb_bytes).contains(&va) {
                let expected = ctx.fb_start + (va - boot::FRAMEBUFFER);
                if physical != expected || flags != (WRITE | NX | 0x88) {
                    return Err("framebuffer physical extent or WC policy mismatch");
                }
                return Ok((4, CacheKind::Wc));
            }
            let Some((expected, kind)) = super::resource::describe(va) else {
                return Err("unregistered mapping in resource aperture");
            };
            if physical != expected {
                return Err("resource physical extent mismatch");
            }
            match kind {
                super::resource::Kind::Device => {
                    if flags != (WRITE | NX | 0x18) {
                        return Err("device MMIO policy must be RW NX UC");
                    }
                    Ok((4, CacheKind::Uc))
                }
                super::resource::Kind::Nvs => {
                    if flags != (WRITE | NX) {
                        return Err("ACPI NVS policy must be RW NX WB");
                    }
                    Ok((4, CacheKind::Wb))
                }
                super::resource::Kind::Firmware => {
                    let cache = super::firmware_page_cache(physical);
                    if flags != (NX | cache) {
                        return Err("firmware table policy mismatch");
                    }
                    Ok((
                        4,
                        if cache == 0x18 {
                            CacheKind::Uc
                        } else {
                            CacheKind::Wb
                        },
                    ))
                }
            }
        }
        511 => {
            if (KERNEL_BASE..KERNEL_BASE + ctx.info.kernel_bytes).contains(&va) {
                let expected = ctx.info.kernel_base + (va - KERNEL_BASE);
                if physical != expected {
                    return Err("kernel ELF physical extent mismatch");
                }
                if flags & (USER | CACHE) != 0 {
                    return Err("kernel ELF must be supervisor WB");
                }
                if flags & WRITE != 0 && flags & NX == 0 {
                    return Err("writable executable kernel ELF page");
                }
                return Ok((5, CacheKind::Wb));
            }
            if (boot::RECORD_VA..boot::RECORD_VA + ctx.info.bytes).contains(&va) {
                let expected = ctx.info.physical + (va - boot::RECORD_VA);
                if physical != expected || flags != NX {
                    return Err("boot record extent or RO NX WB policy mismatch");
                }
                return Ok((5, CacheKind::Wb));
            }
            Err("unowned mapping in PML4[511]")
        }
        0..256 if allow_lower => {
            if (super::STACK..0x7100_0000_0000).contains(&va) {
                if !is_valid_private_stack_va(va) {
                    return Err("guard page mapped in private kernel stack range");
                }
                if !managed || flags != (WRITE | NX) {
                    return Err("invalid private kernel stack backing or policy");
                }
                if ctx.links.owner(physical) != (FrameOwner::PrivateStack, root, va) {
                    return Err("private kernel stack frame owner or VA mismatch");
                }
                return Ok((6, CacheKind::Wb));
            }
            if flags & USER != 0 {
                if !managed || flags & CACHE != 0 {
                    return Err("invalid user page backing or cache policy");
                }
                if flags & WRITE != 0 && flags & NX == 0 {
                    return Err("writable executable user page");
                }
                let expected = if entry & super::BORROWED != 0 {
                    (FrameOwner::UserBorrowed, 0, 0)
                } else {
                    (FrameOwner::UserOwned, root, va)
                };
                if ctx.links.owner(physical) != expected {
                    return Err("user page frame owner or VA mismatch");
                }
                return Ok((7, CacheKind::Wb));
            }
            Err("unowned lower-half supervisor mapping")
        }
        _ => Err("unowned runtime mapping"),
    }
}

#[cfg(feature = "qualification")]
fn find_owned_user_leaf(root: u64, table: u64, shift: u32, prefix: u64) -> Option<(u64, u64)> {
    let limit = if shift == 39 { 256 } else { 512 };
    for slot in 0..limit {
        let entry = read_entry(table, slot);
        if entry & (USER | 1) != USER | 1 {
            continue;
        }
        let va = prefix | ((slot as u64) << shift);
        if shift != 12 {
            if let Some(found) = find_owned_user_leaf(root, entry & MASK, shift - 9, va) {
                return Some(found);
            }
        } else if entry & super::BORROWED == 0
            && super::Space::lookup_root(root, va).ok().flatten() == Some(entry)
        {
            return Some((va, entry));
        }
    }
    None
}

#[cfg(feature = "qualification")]
fn validate_temporary_slot(
    slot: usize,
    entry: u64,
    table: u64,
    walker_cpu: usize,
) -> Result<(), &'static str> {
    if slot == walker_cpu {
        // Hardware sets the Accessed bit (0x20) when read_entry dereferences the slot;
        // Dirty (0x40) must remain clear on this read-only mapping.
        let significant = MASK | USER | WRITE | NX | CACHE | 0x40 | 1;
        if (entry & significant) != (table | NX | 1) {
            return Err("walker temporary slot did not match active table read");
        }
    } else if entry != 0 {
        return Err("non-idle temporary slot observed during quiescent walk");
    }
    Ok(())
}

#[cfg(feature = "qualification")]
fn verify_validator_negatives(ctx: &RuntimeContext<'_>, process: u64, walker_cpu: usize) -> usize {
    // Pick a free managed RAM page and a live CPU stack frame for negative probes.
    let ram_page = super::FRAMES.lock().head;
    assert!(ctx.links.manages(ram_page));
    let cpu_stack_va = 0xffff_c000_0000_1000u64;
    let cpu_leaf = super::Space::lookup_root(ctx.kernel_root, cpu_stack_va)
        .unwrap()
        .unwrap();
    let cpu_frame = cpu_leaf & MASK;
    assert_eq!(
        ctx.links.owner(cpu_frame),
        (FrameOwner::Cpu, 0, cpu_stack_va)
    );
    assert_eq!(
        ctx.links.owner(process),
        (FrameOwner::PageTable, process, 0)
    );
    let root_perms = EffectivePerms::ROOT;

    // 1. Managed RAM mapped in device/resource aperture.
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            MMIO,
            ram_page | WRITE | NX | 0x18 | 1,
            root_perms,
            false
        )
        .is_err()
    );
    // 2. LAPIC mapped WB instead of UC.
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            MMIO,
            crate::arch::local_apic_phys() | WRITE | NX | 1,
            root_perms,
            false
        )
        .is_err()
    );
    // 3. Framebuffer mapped UC instead of WC.
    if ctx.fb_bytes > 0 {
        assert!(
            validate_runtime_leaf(
                ctx,
                ctx.kernel_root,
                boot::FRAMEBUFFER,
                ctx.fb_start | WRITE | NX | 0x18 | 1,
                root_perms,
                false
            )
            .is_err()
        );
    }
    // 4. Unregistered VA inside PML4[480..484] resource aperture.
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            MMIO + (3 << 39) + 0x1000_0000,
            crate::arch::local_apic_phys() | WRITE | NX | 0x18 | 1,
            root_perms,
            false
        )
        .is_err()
    );
    // 5. Writable + executable kernel ELF page.
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            KERNEL_BASE,
            ctx.info.kernel_base | WRITE | 1,
            root_perms,
            false
        )
        .is_err()
    );
    // 6. Guard page mapped inside CPU PML4[384].
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            0xffff_c000_0000_0000,
            cpu_frame | WRITE | NX | 1,
            root_perms,
            false
        )
        .is_err()
    );
    // 7. Non-zero remote CPU temporary slot during quiescent walk.
    let other_slot = if walker_cpu == 0 { 1 } else { 0 };
    assert!(
        validate_temporary_slot(other_slot, ctx.temp_pt | NX | 1, ctx.temp_pt, walker_cpu).is_err()
    );
    // 8. Walker temporary slot writable or pointing to wrong table.
    assert!(
        validate_temporary_slot(
            walker_cpu,
            ctx.temp_pt | WRITE | NX | 1,
            ctx.temp_pt,
            walker_cpu
        )
        .is_err()
    );
    // 9-13. Wrong-owner managed frame (active process PML4 page table) with valid
    // flags and counts at CPU stack, frame metadata, kernel VA, private stack, and user VAs.
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            cpu_stack_va,
            process | WRITE | NX | 1,
            root_perms,
            false
        )
        .is_err()
    );
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            ctx.links.mapped_range().start,
            process | WRITE | NX | 1,
            root_perms,
            false
        )
        .is_err()
    );
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            ctx.va_first,
            process | WRITE | NX | 1,
            root_perms,
            false
        )
        .is_err()
    );
    assert!(
        validate_runtime_leaf(
            ctx,
            process,
            super::STACK + PAGE,
            process | WRITE | NX | 1,
            root_perms,
            true
        )
        .is_err()
    );
    assert!(
        validate_runtime_leaf(
            ctx,
            process,
            PAGE,
            process | USER | WRITE | NX | 1,
            root_perms,
            true
        )
        .is_err()
    );
    // 14. Cross-owner RAM swap (live CPU frame placed at kernel VA, preserving counts and flags).
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            ctx.va_first,
            cpu_frame | WRITE | NX | 1,
            root_perms,
            false
        )
        .is_err()
    );
    // 15. Private stack bottom and top separator guard pages.
    let stack_leaf = super::Space::lookup_root(process, super::STACK + PAGE)
        .unwrap()
        .unwrap();
    let stack_frame = stack_leaf & MASK;
    assert!(
        validate_runtime_leaf(
            ctx,
            process,
            super::STACK,
            stack_frame | WRITE | NX | 1,
            root_perms,
            true
        )
        .is_err()
    );
    assert!(
        validate_runtime_leaf(
            ctx,
            process,
            super::STACK + super::STACK_SPAN,
            stack_frame | WRITE | NX | 1,
            root_perms,
            true
        )
        .is_err()
    );
    // 16. Effective permissions: non-leaf WRITE=0 strips writability from a valid CPU stack leaf.
    assert!(
        validate_runtime_leaf(
            ctx,
            ctx.kernel_root,
            cpu_stack_va,
            cpu_frame | WRITE | NX | 1,
            root_perms.descend(1),
            false
        )
        .is_err()
    );
    // 17. Effective permissions: non-leaf USER=0 strips user bit from a real user leaf.
    let (user_va, user_leaf) = find_owned_user_leaf(process, process, 39, 0).unwrap();
    assert!(validate_runtime_leaf(ctx, process, user_va, user_leaf, root_perms, true).is_ok());
    assert!(
        validate_runtime_leaf(
            ctx,
            process,
            user_va,
            user_leaf,
            root_perms.descend(WRITE | 1),
            true
        )
        .is_err()
    );
    17
}

#[cfg(feature = "qualification")]
fn resolve_temp_pt(root: u64) -> u64 {
    let mut table = root;
    for shift in [39, 30, 21] {
        let parent = read_entry(table, ((boot::TEMPORARY >> shift) & 511) as usize);
        assert_eq!(parent & 129, 1);
        table = parent & MASK;
    }
    table
}

/// Audit both quiescent runtime roots using the physical tables. All other CPUs
/// are parked with interrupts masked. Validate every leaf's physical extent,
/// backing provenance, permissions, and WB/WC/UC cache policy against live
/// ownership and reservation records, including the temporary slot table.
#[cfg(feature = "qualification")]
pub(super) fn runtime(
    kernel: u64,
    process: u64,
    walker_cpu: usize,
    cpu_count: usize,
    resident: u64,
    detached: u64,
) -> usize {
    let info = crate::boot::handoff();
    let fb_start = info.display.physical & !(PAGE - 1);
    let fb_bytes = if info.display.bytes == 0 {
        0
    } else {
        (info.display.physical - fb_start + info.display.bytes).next_multiple_of(PAGE)
    };
    let (va_first, va_next, va_live, va_retired) = super::kernel_va::audit_bounds();
    assert_eq!(va_retired, 0, "unretired kernel VA pages during audit");
    let boot_scratch = super::boot_scratch_range();
    let temp_pt = resolve_temp_pt(kernel);
    assert_eq!(
        temp_pt,
        resolve_temp_pt(process),
        "process root does not share temporary PT"
    );
    let links = super::FRAMES.lock().links.unwrap();
    let ctx = RuntimeContext {
        info,
        links,
        kernel_root: kernel,
        cpu_count,
        va_first,
        va_next,
        boot_scratch: boot_scratch.clone(),
        temp_pt,
        fb_start,
        fb_bytes,
    };

    let negative_checks = verify_validator_negatives(&ctx, process, walker_cpu);

    // Upper-half shared PML4 entries must be bitwise identical across roots.
    for slot in 256..512 {
        if slot == recursive::INDEX {
            continue;
        }
        assert_eq!(
            read_entry(kernel, slot),
            read_entry(process, slot),
            "upper-half PML4[{slot}] diverged between kernel and process root"
        );
    }

    let mut totals = [[0u64; 8]; 2];
    let mut cache_totals = [[0u64; 3]; 2];
    let mut temp_tables_seen = [0u64; 2];
    for (idx, (root, allow_lower)) in [(kernel, false), (process, true)].into_iter().enumerate() {
        if links.manages(root) {
            assert!(
                !super::ownership_tests::free(links, root),
                "mapped free root {root:#x}"
            );
            assert_eq!(
                links.owner(root),
                (FrameOwner::PageTable, root, 0),
                "root {root:#x} not owned as PageTable"
            );
        }
        assert_eq!(
            read_entry(root, recursive::INDEX) & (MASK | NX | USER | WRITE | 1),
            recursive::root_entry(root),
        );
        runtime_walk(
            &ctx,
            root,
            root,
            39,
            0,
            EffectivePerms::ROOT,
            allow_lower,
            walker_cpu,
            &mut totals[idx],
            &mut cache_totals[idx],
            &mut temp_tables_seen[idx],
        );
    }

    assert_eq!(
        totals[1][7] + detached,
        resident,
        "present and retained user frames must equal Space residency"
    );
    assert_eq!(temp_tables_seen, [1, 1], "temporary leaf table not audited");
    assert_eq!(
        totals[0][0],
        17 * cpu_count as u64,
        "unexpected per-CPU leaf count"
    );
    assert_eq!(
        totals[0][1],
        (links.mapped_range().end - links.mapped_range().start) / PAGE,
        "unexpected frame-metadata leaf count"
    );
    assert_eq!(
        totals[0][2],
        va_live + (boot_scratch.end - boot_scratch.start) / PAGE,
        "kernel VA leaf count mismatch against live arena"
    );
    assert_eq!(totals[0][3], 1, "unexpected temporary-control leaf count");
    assert_eq!(totals[0][..6], totals[1][..6]);
    assert_eq!(totals[0][6..], [0, 0]);
    assert!(totals[1][6] > 0 && totals[1][7] > 0);
    // Process root adds only WB lower-half pages; WC and UC counts must match.
    assert_eq!(cache_totals[0][1], cache_totals[1][1]);
    assert_eq!(cache_totals[0][2], cache_totals[1][2]);
    assert_eq!(
        cache_totals[0][0] + totals[1][6] + totals[1][7],
        cache_totals[1][0]
    );

    crate::log!(
        "M44D runtime map audit PASS cpu={} allocator={} owned={} temporary-control={} resources={} image-record={} private-stacks={} user={} wb={} wc={} uc={} temp-tables=2 negative-checks={}\n",
        totals[0][0],
        totals[0][1],
        totals[0][2],
        totals[0][3],
        totals[0][4],
        totals[0][5],
        totals[1][6],
        totals[1][7],
        cache_totals[0][0],
        cache_totals[0][1],
        cache_totals[0][2],
        negative_checks,
    );
    negative_checks
}

#[cfg(feature = "qualification")]
#[allow(clippy::too_many_arguments)]
fn runtime_walk(
    ctx: &RuntimeContext<'_>,
    root: u64,
    table: u64,
    shift: u32,
    prefix: u64,
    perms: EffectivePerms,
    allow_lower: bool,
    walker_cpu: usize,
    counts: &mut [u64; 8],
    cache_counts: &mut [u64; 3],
    temp_tables_seen: &mut u64,
) {
    if shift == 12 && prefix == boot::TEMPORARY {
        assert_eq!(table, ctx.temp_pt, "temporary leaf table physical mismatch");
        assert_eq!(perms.user, 0, "temporary leaf table path grants USER");
        for slot in 0..512 {
            let entry = read_entry(table, slot);
            if let Err(reason) = validate_temporary_slot(slot, entry, table, walker_cpu) {
                panic!("temporary slot {slot} audit failed: {reason} (entry={entry:#x})");
            }
        }
        *temp_tables_seen += 1;
        return;
    }
    for slot in 0..512 {
        if shift == 39 && slot == recursive::INDEX {
            continue;
        }
        let entry = read_entry(table, slot);
        if entry & 1 == 0 {
            continue;
        }
        let address = prefix | ((slot as u64) << shift);
        let address = ((address << 16) as i64 >> 16) as u64;
        let target = entry & MASK;
        if ctx.links.manages(target) {
            assert!(
                !super::ownership_tests::free(ctx.links, target),
                "mapped free frame {target:#x}"
            );
        }
        if shift > 12 {
            assert_eq!(entry & 128, 0, "unexpected large runtime mapping");
            if ctx.links.manages(target) {
                let expected_root = if address < 0x8000_0000_0000 {
                    root
                } else {
                    ctx.kernel_root
                };
                assert_eq!(
                    ctx.links.owner(target),
                    (FrameOwner::PageTable, expected_root, 0),
                    "non-leaf table {target:#x} at va={address:#x} has wrong owner"
                );
            } else {
                let boot_tables = ctx.info.root..ctx.info.root + ctx.info.table_bytes;
                assert!(
                    boot_tables.contains(&target),
                    "unmanaged non-leaf table {target:#x} outside loader arena"
                );
            }
            runtime_walk(
                ctx,
                root,
                target,
                shift - 9,
                address,
                perms.descend(entry),
                allow_lower,
                walker_cpu,
                counts,
                cache_counts,
                temp_tables_seen,
            );
            continue;
        }
        match validate_runtime_leaf(ctx, root, address, entry, perms, allow_lower) {
            Ok((owner, cache)) => {
                counts[owner] += 1;
                let bucket = match cache {
                    CacheKind::Wb => 0,
                    CacheKind::Wc => 1,
                    CacheKind::Uc => 2,
                };
                cache_counts[bucket] += 1;
            }
            Err(reason) => {
                panic!("runtime map audit failed at va={address:#x} entry={entry:#x}: {reason}")
            }
        }
    }
}
