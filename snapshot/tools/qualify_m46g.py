#!/usr/bin/env python3
"""Compile hosted mapping probes in Gultall and verify their data across reboot."""

import argparse
import json
import shutil
from pathlib import Path
import subprocess
from uuid import uuid4

import disk_layout
from gultall import BUILD, acl_value, build_ext4, build_lock, build_posix, posix_probes
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m30a import layout
from qualify_m32a_accounts import read
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot, data_snapshot
from qualify_m37a_administrator import command, wait_file
from qualify_m37a_corrections import account_ids
from qualify_m39e import frame_reclamation
from qualify_m46f import desktop, opened

HOME = "/home/user"
ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "payloads/qualification/shared_mapping.c"
HEADER = ROOT / "payloads/lib/gultall.h"


def seed(disk, out, sdk=False):
    volume = out / "enrolled.img"
    acl = out / "probe.acl"
    owner = account_ids(volume)["user"].bytes
    acl.write_bytes(acl_value(False, 0o644, owner=owner))
    setup = out / "m46g-setup"
    setup.write_text("""cd ~ || exit $?
fetch > m46g-fetch && cat /sys/summary > m46g-summary || exit $?
clang -pthread shared_mapping.c -o m46g-main 2> m46g-build-error || exit $?
cp m46g-main m46g-peer && cp m46g-main m46g-exec || exit $?
acl set m46g-peer --owner rwxm --world none || exit $?
acl set m46g-exec --owner rwxm --world none || exit $?
file -b m46g-main > m46g-file || exit $?
write m46g-build yes
""")
    assets = {SOURCE.name: SOURCE, HEADER.name: HEADER, setup.name: setup}
    probes = {name: f"./m46g-main {args}" for name, args in (
        ("main", ""), ("race", "i"), ("recovery", "r"), ("race-recovery", "s"),
        ("full", "f"), ("shrink", "t"), ("unmount", "u"),
    )}
    # The injected journal error fences the data volume. Serve executable
    # faults from ramfs so the probe can still check the resulting EIO.
    probes["error"] = (
        "cp m46g-main /tmp/m46g-error && "
        "acl set /tmp/m46g-error --owner rwxm --world none && /tmp/m46g-error e"
    )
    executables = {}
    if sdk:
        with build_lock(BUILD):
            posix_probes(build_posix(), "shared_mapping_sdk", "qualification/shared_mapping_sdk")
        fixture = out / "sdk.data"
        fixture.write_bytes(bytes(8192))
        for language, stem in (("c", "shared_mapping_sdk"), ("rust", "shared_mapping_sdk_rust")):
            name = f"m46g-sdk-{language}"
            probes[f"sdk-{language}"] = f"./{name}"
            executables[name] = BUILD / f"{stem}.elf"
            assets[f"{name}.data"] = fixture
    for name, probe in probes.items():
        driver = out / f"m46g-run-{name}"
        if name == "error":
            # Keep diagnostics on the Terminal after the data volume is fenced.
            driver.write_text(f'cd ~ || exit $?\n{probe}\n')
            assets[driver.name] = driver
            continue
        driver.write_text(f'cd ~ || exit $?\n{probe} 2> m46g-{name}-error\n'
                          f'echo $? > m46g-{name}-status\nwrite m46g-{name}-done yes\n')
        assets[driver.name] = driver
    executable_acl = out / "executable.acl"
    executable_acl.write_bytes(acl_value(False, 0o755, owner=owner))
    script = out / "probe.debugfs"
    assets.update(executables)
    script.write_text("".join(
        f'write "{source}" {HOME}/{name}\n'
        f'ea_set -f "{executable_acl if name in executables else acl}" {HOME}/{name} trusted.gultall.acl\n'
        for name, source in assets.items()
    ))
    subprocess.run(["debugfs", "-w", "-f", script, volume], check=True, capture_output=True)
    for name, source in assets.items():
        assert read(volume, f"{HOME}/{name}") == source.read_bytes()
    replace_partition(disk, layout(disk).parts[-1], volume)


def terminal(guest):
    sign_in(guest, "user", "password", 1000, 1)
    opened(desktop(guest))


def run_probe(guest, disk, out, name, timeout=45):
    command(guest, f"shell ~/m46g-run-{name}")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46g-{name}-done", b"yes", timeout=timeout)
    status = read(snapshot, f"{HOME}/m46g-{name}-status")
    diagnostic = read(snapshot, f"{HOME}/m46g-{name}-error")
    assert status == b"0\n" and not diagnostic, (name, status, diagnostic)


def secondary_disk(out):
    tree = out / "secondary-tree"
    tree.mkdir()
    volume = out / "secondary.ext4"
    build_ext4(tree, volume, 32)
    acl = out / "secondary.acl"
    acl.write_bytes(acl_value(True, 0o755, owner=account_ids(out / "enrolled.img")["user"].bytes))
    subprocess.run(["debugfs", "-w", "-R", f'ea_set -f "{acl}" / trusted.gultall.acl',
                    volume], check=True, capture_output=True)
    image = out / "secondary.img"
    disk_layout.create_image(image, uuid4(),
                             [(disk_layout.LINUX, uuid4(), "Mapped writeback", volume)])
    return image


def verify(system, enrolled, out, accel, *, installed_source=False, instrumented=False):
    out.mkdir(parents=True, exist_ok=False)
    disk = boot_image(system, enrolled, out, installed_mode=not installed_source)
    seed(disk, out, sdk=not instrumented)
    if instrumented:
        coherence = boot(disk, out, "coherence", accel)
    else:
        secondary = secondary_disk(out)
        extra = ("-no-shutdown", "-drive", f"if=none,id=secondary,format=raw,file={secondary}",
                 "-device", "virtio-blk-pci,disable-legacy=on,drive=secondary,addr=0b.0")
        coherence = Guest(4, "coherence", root=out, graphics=True, system_image=disk,
                          ram=1024, debug_exit=False, accel=accel, graphics_size=(800, 600),
                          allow_reboot=True, extra_options=extra)
    with coherence as guest:
        guest.wait("BOOT 1: kernel entry", timeout=90)
        label_pixels(guest.capture("splash", display=0), "Milestone 46h", 181)
        terminal(guest)
        command(guest, "shell ~/m46g-setup")
        snapshot = wait_file(guest, disk, out, f"{HOME}/m46g-build", b"yes", timeout=150)
        assert b"ELF" in read(snapshot, f"{HOME}/m46g-file")
        assert b"0.46.8" in read(snapshot, f"{HOME}/m46g-fetch")
        assert json.loads(read(snapshot, f"{HOME}/m46g-summary"))["kernel_release"] == "0.46.8"
        run_probe(guest, disk, out, "main", timeout=130)
        log = guest.text(raw=True)
        assert log.count("USER_FAULT") == log.count("reason=file-mapping-eof") == 2
        if instrumented:
            guest.wait("M46H EVICT", expected_fault=2)
        if not instrumented:
            run_probe(guest, disk, out, "sdk-c")
            run_probe(guest, disk, out, "sdk-rust")
            run_probe(guest, disk, out, "full", timeout=240)
            run_probe(guest, disk, out, "shrink", timeout=240)
            run_probe(guest, disk, out, "unmount", timeout=140)
        if instrumented:
            command(guest, "shell ~/m46g-run-race")
            guest.wait("M46G mapped writeback race and allocation retry PASS", timeout=140, expected_fault=2)
            guest.wait("M46G SYNC_SNAPSHOT offset=0x1000", expected_fault=2)
            count, _, pairs = frame_reclamation(guest.text(raw=True))
            # At least one page refaults after eviction. Each allocation must
            # have a matching physical return, even for a repeated VA.
            data_pages = sum(kind == "data" for _, _, kind in pairs)
            assert data_pages >= 132 + 300
            assert guest.text(raw=True).count("kind=data lifetime=") > 2 * data_pages
            print(f"{accel} verified {count} frame lifetimes across {data_pages} data addresses")
            assert any(kind == "table" for _, _, kind in pairs)
    with boot(disk, out, "recovery", accel) as guest:
        terminal(guest)
        run_probe(guest, disk, out, "recovery")
        if instrumented:
            run_probe(guest, disk, out, "race-recovery")
        command(guest, "shutdown")
        guest.wait("power: services retired and native storage flushed", timeout=50)
    data = data_snapshot(disk, out, "recovered-data.ext4")
    subprocess.run(["e2fsck", "-fn", data], check=True)
    if not instrumented:
        assert read(data, f"{HOME}/m46g-sdk-c.data")[4096 + 71] == ord("C")
        assert read(data, f"{HOME}/m46g-sdk-rust.data")[4096 + 71] == ord("R")
        assert read(data, f"{HOME}/m46g.zero") == bytes(8192)
        assert read(data, f"{HOME}/m46g.partial") == b"a" + bytes(8191)
        part, = layout(secondary).parts
        detached = disk_layout.extract_partition(secondary, part, out / "detached.ext4")
        subprocess.run(["e2fsck", "-fn", detached], check=True)
        assert read(detached, "/mapped") == b""
        print(f"{accel}: C and Rust SDK mappings and full-volume orphan reclamation passed")
        print(f"{accel}: full-volume shrink, writeback errors, and zero-filled regrowth passed")
    if instrumented:
        failure_disk = out / "failure.img"
        shutil.copyfile(disk, failure_disk)
        with boot(failure_disk, out, "delayed-error", accel) as guest:
            terminal(guest)
            command(guest, "shell ~/m46g-run-error")
            try:
                guest.wait("M46G mapped delayed writeback error PASS", timeout=50)
            except (ValueError, TimeoutError):
                guest.capture("delayed-error-failure", display=1)
                raise
    print(f"{accel}: M46h shared visibility, live resize, eviction, execution exclusion, and reboot passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--installed-source", action="store_true")
    parser.add_argument("--instrumented", action="store_true")
    args = parser.parse_args()
    verify(args.system, args.enrolled, args.output.resolve(), args.accel,
           installed_source=args.installed_source, instrumented=args.instrumented)
