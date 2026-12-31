#!/usr/bin/env python3
"""Observe shared UI frames, SMP eviction, and refaults after ext4 replacement."""

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
import subprocess
import time

from disk_layout import create_image
from check_framebuffer import read_ppm
from m36_launcher import launcher
from m36i_graphics import paint_origin
from gultall import C_FLAGS, ROOT, acl_value
from qualify_m12c import label_pixels
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome, task_click
from qualify_m36e import editor_origin as structured_editor_origin
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import dialog_active, editor_origin, launch_terminal
from qualify_m39b import active_application, locate
from qualify_m46b import UI_SONAME
from qualify_m30a import layout


HOME = "/home/user"
LATE_VA = 0xa00000
MAP = re.compile(r"M46C MAP root=(\w+) mount=(\d+) inode=(\d+) offset=(\w+) "
                 r"pa=(\w+) clean=(true|false) write=(true|false) va=(\w+)")
EVICT = re.compile(r"M46C EVICT root=(\w+) va=(\w+) pa=(\w+)")
RECLAIM = re.compile(r"M46C RECLAIM mount=(\d+) inode=(\d+) ui_leaves=(\d+) "
                     r"ui_frames=(\d+) probe_leaves=(\d+) probe_frames=(\d+)")


def debugfs(image, operation):
    return subprocess.check_output(["debugfs", "-R", operation, image], text=True,
                                   stderr=subprocess.DEVNULL)


def inode(image, path):
    return int(re.search(r"Inode: (\d+)", debugfs(image, f"stat {path}"))[1])


def stage(system, enrolled, out):
    disk = boot_image(system, enrolled, out, installed_mode=True)
    table = layout(disk)
    root = out / "root.img"
    data = out / "enrolled.img"
    recovery = subprocess.run(["e2fsck", "-p", data])
    if recovery.returncode not in (0, 1, 2):
        recovery.check_returncode()
    script = (ROOT / "payloads/link.ld").read_text().replace(
        " data PT_LOAD FLAGS(6);", " data PT_LOAD FLAGS(6);\n late PT_LOAD FLAGS(4);"
    ).replace(" .gultall.command 0",
              f" .late {LATE_VA:#x} : {{ *(.late) }} :late\n .gultall.command 0")
    link = out / "image.ld"
    link.write_text(script)
    entry = out / "entry.o"
    subprocess.run([*C_FLAGS, ROOT / "payloads/entry.c", "-o", entry], check=True)
    batch = []
    data_batch = []
    acl = out / "probe.acl"
    acl.write_bytes(acl_value(False, 0o755))
    home_acl = out / "home.acl"
    debugfs(data, f'ea_get -f "{home_acl}" {HOME} trusted.gultall.acl')
    data_acl = out / "data-file.acl"
    data_acl.write_bytes(acl_value(False, 0o700, owner=home_acl.read_bytes()[4:20]))
    late_offset = None
    for name, defines in (("m46c_image", []), ("m46c_old", ["-DIMAGE_VALUE=17"]),
                          ("m46c_new", ["-DIMAGE_VALUE=23"])):
        obj, elf = out / f"{name}.o", out / name
        subprocess.run([*C_FLAGS, f"-DIMAGE_PROBE_VA={LATE_VA:#x}", *defines,
                        ROOT / "payloads/qualification/m46c_image.c",
                        "-o", obj], check=True)
        subprocess.run(["ld.lld", "-T", link if defines else ROOT / "payloads/link.ld",
                        "-o", elf, entry, obj], check=True)
        if defines:
            headers = subprocess.check_output(["llvm-readelf", "-lW", elf], text=True)
            offset = int(re.search(rf"LOAD\s+(0x\w+)\s+0x0*{LATE_VA:x}\b", headers)[1], 16)
            assert late_offset in (None, offset)
            late_offset = offset
            dest = f"{HOME}/m46c-{'live' if name == 'm46c_old' else 'next'}"
            data_batch.extend((f'write "{elf}" {dest}', f"sif {dest} mode 0100700",
                               f"sif {dest} uid 1000", f"sif {dest} gid 1000",
                               f'ea_set -f "{data_acl}" {dest} trusted.gultall.acl'))
        else:
            batch.extend((f'write "{elf}" /tests/{name}', f"sif /tests/{name} mode 0100755",
                          f'ea_set -f "{acl}" /tests/{name} trusted.gultall.acl'))
    for image, lines in ((root, batch), (data, data_batch)):
        commands = image.with_suffix(".debugfs")
        commands.write_text("\n".join(lines) + "\n")
        subprocess.run(["debugfs", "-w", "-f", commands, image], check=True)
        subprocess.run(["e2fsck", "-fn", image], check=True)
    disk.unlink()
    create_image(disk, table.identity,
                 [(part.kind, part.identity, part.name, out / name)
                  for part, name in zip(table.parts, ("efi.img", "root.img", "enrolled.img"),
                                        strict=True)])
    return (disk, inode(root, "/lib/ld.so"), inode(root, f"/lib/{UI_SONAME}"),
            late_offset, inode(data, f"{HOME}/m46c-live"), inode(data, f"{HOME}/m46c-next"))


def live_mappings(trace):
    live = {}
    for line in trace.splitlines():
        if match := MAP.search(line):
            root, mount, number, offset, physical, shared, writable, va = match.groups()
            live[(root, int(va, 16))] = (
                int(mount), int(number), int(offset, 16), physical,
                shared == "true", writable == "true",
            )
        elif match := EVICT.search(line):
            root, va, _ = match.groups()
            live.pop((root, int(va, 16)), None)
    return live


def discover_ui_mount(trace, ld_inode, ui_inode):
    live = live_mappings(trace)
    ui_roots = {root for (root, _), entry in live.items() if entry[1] == ui_inode}
    mounts = {entry[0] for (root, _), entry in live.items()
              if root in ui_roots and entry[1] == ld_inode}
    assert len(mounts) == 1, (mounts, ui_roots)
    return next(iter(mounts))


def check_ui(trace, ui_mount, ui_inode):
    live = {key: entry for key, entry in live_mappings(trace).items()
            if entry[:2] == (ui_mount, ui_inode)}
    by_offset = defaultdict(list)
    clean_roots = set()
    private_frames = set()
    writable_entries = []
    for (root, va), (_, _, offset, physical, shared, writable) in live.items():
        if shared:
            clean_roots.add(root)
            by_offset[offset].append((root, va, physical))
        else:
            private_frames.add(physical)
            if writable:
                writable_entries.append((root, va, physical))
    assert len(clean_roots) >= 3, clean_roots
    assert by_offset and all(len({pa for _, _, pa in entries}) == 1
                             for entries in by_offset.values()), by_offset
    shared_offsets = [offset for offset, entries in by_offset.items()
                      if len({root for root, _, _ in entries}) >= 2]
    assert shared_offsets, by_offset
    clean_leaves = sum(len(entries) for entries in by_offset.values())
    clean_frames = {pa for entries in by_offset.values() for _, _, pa in entries}
    assert len(clean_frames) < clean_leaves, by_offset
    assert private_frames and len(writable_entries) >= len(clean_roots), writable_entries
    assert len({pa for _, _, pa in writable_entries}) == len(writable_entries), writable_entries
    return {"mount": ui_mount, "inode": ui_inode, "roots": len(clean_roots),
            "shared_leaves": clean_leaves, "clean_frames": len(clean_frames),
            "shared_offsets": len(shared_offsets), "private_frames": len(private_frames)}


def check_ui_refault(trace, ui_mount, ui_inode):
    before, remainder = trace.split("M46C OLD PRIMED", 1)
    reclaim = RECLAIM.search(remainder)
    assert reclaim, remainder[-3000:]
    assert (int(reclaim[1]), int(reclaim[2])) == (ui_mount, ui_inode), reclaim.groups()
    assert (int(reclaim[3]) > 0 and int(reclaim[4]) > 0
            and int(reclaim[5]) >= 2 and int(reclaim[6]) >= 1), reclaim.groups()
    pre_ui = {key: (entry[2], entry[3]) for key, entry in live_mappings(before).items()
              if entry[:2] == (ui_mount, ui_inode) and entry[4]}
    evicted = {}
    refaulted = []
    for line in remainder.splitlines():
        if match := EVICT.search(line):
            root, va_hex, physical = match.groups()
            key = (root, int(va_hex, 16))
            if key in pre_ui:
                offset, expected_pa = pre_ui[key]
                assert physical == expected_pa, (key, physical, expected_pa)
                evicted[key] = offset
        elif match := MAP.search(line):
            root, mount, number, offset_hex, physical, shared, writable, va_hex = match.groups()
            key = (root, int(va_hex, 16))
            if key in evicted and (int(mount), int(number)) == (ui_mount, ui_inode):
                assert shared == "true" and writable == "false", match.groups()
                offset = int(offset_hex, 16)
                assert offset == evicted[key], (key, offset, evicted[key])
                refaulted.append((root, key[1], offset, physical))
    assert evicted, "no clean UI mappings were evicted"
    assert refaulted, "no evicted UI address refaulted after pressure"
    return len(refaulted)


def check_replacement(trace, old, new, offset):
    first, remainder = trace.split("M46C OLD PRIMED", 1)
    old_maps = [(row[0], row[1], row[4]) for row in MAP.findall(first)
                if int(row[2]) == old and int(row[3], 16) == offset
                and row[5] == "true" and int(row[7], 16) == LATE_VA]
    assert len(old_maps) == 2 and len({row[0] for row in old_maps}) == 2, old_maps
    mount, physical = old_maps[0][1:]
    assert old_maps[1][1:] == (mount, physical), old_maps
    dropped = re.search(rf"M46C LAST mount={mount} inode={old} offset={offset:x} pa={physical}", remainder)
    assert dropped, remainder[-3000:]
    for root, _, pa in old_maps:
        assert re.search(rf"M46C EVICT root={root} va={LATE_VA:x} pa={pa}\b", remainder)
    assert any(re.search(rf"M46C REVOKED root={root} leaves=\d+ remote=[1-9]\d*", remainder)
               for root, _, _ in old_maps), old_maps
    refaults = [row for row in MAP.findall(remainder[dropped.end():])
                if row[1] == mount and int(row[2]) in (old, new) and int(row[3], 16) == offset]
    old_refaults = [row for row in refaults
                    if int(row[2]) == old and row[5] == "true" and int(row[7], 16) == LATE_VA]
    assert {(row[0], int(row[2])) for row in old_refaults} == {
        (root, old) for root, _, _ in old_maps
    }, refaults
    assert len({row[4] for row in old_refaults}) == 1, old_refaults
    assert any(int(row[2]) == new and row[5] == "true" and int(row[7], 16) == LATE_VA
               for row in refaults), refaults
    for number in (old, new):
        assert re.search(rf"M46C LAST mount={mount} inode={number} offset={offset:x} pa=\w+",
                         remainder[dropped.end():])


def focus_terminal(screen, terminal):
    for _ in range(5):
        current = read_ppm(screen.guest.capture("terminal-focus", display=screen.display))
        if dialog_active(current, terminal, (512, 288)):
            return
        task_click(screen, 0)
        time.sleep(0.6)
    raise AssertionError("Terminal did not become active")


def qualify(system, enrolled, out, accel):
    out.mkdir(parents=True)
    disk, ld_inode, ui_inode, offset, old, new = stage(system, enrolled, out)
    with boot(disk, out, "desktop", accel) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), "Milestone 46c", 181)
        sign_in(guest, "user", "password", 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        launch_terminal(screen)
        terminal = active_application(screen, (512, 288), "terminal-ready")
        command(guest, "cp /bin/paint ~/m46c-paint && acl set ~/m46c-paint --owner rwxm --world none && "
                "fetch > ~/m46c-fetch && cat /sys/summary > ~/m46c-summary && write ~/m46c-staged yes")
        snapshot = wait_file(guest, disk, out, f"{HOME}/m46c-staged", b"yes", timeout=60)
        assert "0.46.3" in debugfs(snapshot, f"cat {HOME}/m46c-fetch")
        assert json.loads(debugfs(snapshot, f"cat {HOME}/m46c-summary"))["kernel_release"] == "0.46.3"

        command(guest, "editor &")
        parent = editor_origin(screen.see("editor", editor_origin))
        screen.chord("ctrl", "o")
        locate(screen, parent, (512, 288), "editor-open-before-pressure")
        screen.key("esc")
        focus_terminal(screen, terminal)
        command(guest, "~/m46c-paint &")
        paint = paint_origin(screen.see("packaged-paint", paint_origin))
        screen.chord("ctrl", "o")
        locate(screen, paint, (640, 420), "paint-open-before-pressure")
        screen.key("esc")
        focus_terminal(screen, terminal)
        command(guest, "/tests/m46c_image delay > ~/m46c-result &")
        command(guest, "json-editor &")
        screen.see("structured-editor", structured_editor_origin)
        screen.chord("ctrl", "o")
        time.sleep(1)
        trace = guest.text()
        assert "M46C OLD PRIMED" not in trace, "eviction began before the resident sample"
        ui_mount = discover_ui_mount(trace, ld_inode, ui_inode)
        stats = check_ui(trace, ui_mount, ui_inode)
        (out / "resident.json").write_text(json.dumps(stats, indent=2) + "\n")

        wait_file(guest, disk, out, f"{HOME}/m46c-result",
                  b"M46C replacement, old refault and private state PASS\n", timeout=60)
        for _ in range(20):
            snapshot = data_snapshot(disk, out, "orphan-check.ext4", guest)
            if all("not in use" in debugfs(snapshot, f"testi <{n}>") for n in (old, new)):
                break
            time.sleep(0.25)
        else:
            raise AssertionError(f"ext4 inode retirement incomplete for {old} or {new}")
        check_replacement(guest.text(), old, new, offset)
        screen.key("esc")
        task_click(screen, 1)
        parent = editor_origin(screen.see("editor-after-pressure", editor_origin))
        screen.chord("ctrl", "o")
        locate(screen, parent, (512, 288), "editor-open-after-pressure")
        stats["ui_refaults"] = check_ui_refault(guest.text(), ui_mount, ui_inode)
        (out / "resident.json").write_text(json.dumps(stats, indent=2) + "\n")
    print(f"M46c {accel} UI sharing, eviction and ext4 replacement PASS {stats}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
