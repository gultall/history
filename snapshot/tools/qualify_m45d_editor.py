#!/usr/bin/env python3
"""Exercise Editor replacement, disk exhaustion and a late flush error."""

import argparse
from pathlib import Path
import re
import struct
import subprocess
import time

from m36_launcher import launcher
from qualify_m19b import type_text
from qualify_m26 import arm_flush_error, disk_stats, once_flush_error
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import acl_value, editor_origin, launch_terminal, read_file, wait_file
from qualify_m39b import active_application, dialog_active, enter, locate, terminal_focus

ORIGINAL = "/home/alice/m45d-original.txt"
ALIAS = "/home/alice/m45d-alias.txt"
WITNESS = "/home/alice/m45d-editor-witness"
WINDOW = (512, 288)


def debugfs(volume, command_line):
    return subprocess.check_output(["debugfs", "-R", command_line, volume], text=True)


def make_fixture(system, enrolled, output, mode):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    volume = output / "enrolled.img"
    entries = struct.Struct("<IIIBB2x32sIIII16s32s16sI")
    accounts = read_file(volume, "/state/accounts")
    owner = next(row[12] for row in entries.iter_unpack(accounts[40:]) if row[0] == 1001)
    acl = output / "original.acl"
    acl.write_bytes(acl_value(False, 0o644, owner=owner))

    original = b"original" if mode == "normal" else b"original line from M45d\n" * (
        22000 if mode == "full" else 320000)
    content = output / "original.txt"
    content.write_bytes(original)
    recipe = output / "fixture.debugfs"
    recipe.write_text(f'write "{content}" {ORIGINAL}\n'
                      f'ea_set -f "{acl}" {ORIGINAL} trusted.gultall.acl\n'
                      f'ln {ORIGINAL} {ALIAS}\n'
                      f'sif {ORIGINAL} links_count 2\n')
    subprocess.run(["debugfs", "-w", "-f", recipe, volume], check=True)

    if mode == "full":
        header = subprocess.check_output(["dumpe2fs", "-h", volume], text=True)
        blocks = int(re.search(r"Free blocks:\s+(\d+)", header)[1]) - 24
        size = int(re.search(r"Block size:\s+(\d+)", header)[1])
        empty = output / "empty.bin"
        empty.touch()
        recipe.write_text(f'write "{empty}" /home/alice/space-pad\n'
                          f'ea_set -f "{acl}" /home/alice/space-pad trusted.gultall.acl\n'
                          f'fallocate /home/alice/space-pad 0 {blocks - 1}\n'
                          f'sif /home/alice/space-pad size {blocks * size}\n')
        subprocess.run(["debugfs", "-w", "-f", recipe, volume], check=True)

    subprocess.run(["e2fsck", "-fn", volume], check=True)
    replace_partition(disk, layout(disk).parts[2], volume)
    return disk, volume, original


def confirm_overwrite(screen, parent):
    screen.chord("ctrl", "shift", "s")
    picker = locate(screen, parent, WINDOW, "overwrite-picker")
    enter(screen, "~/m45d-alias.txt")
    screen.see("overwrite-question", lambda image: dialog_active(image, picker, (650, 390))
               and image[2].count(bytes.fromhex("ae7818")) > 50)
    screen.key("left")
    screen.key("ret")


def verify_original(guest, disk, output, volume, original):
    snapshot = wait_file(guest, disk, output, ORIGINAL, original)
    assert read_file(snapshot, ALIAS) == original
    for path in (ORIGINAL, ALIAS):
        old = debugfs(volume, f"stat {path}")
        now = debugfs(snapshot, f"stat {path}")
        for pattern in (r"^Inode:.*", r"^User:.*", r"^Links:\s+\d+"):
            assert re.search(pattern, old, re.MULTILINE)[0] == re.search(pattern, now, re.MULTILINE)[0]
        attribute = f"ea_get {path} trusted.gultall.acl"
        assert debugfs(volume, attribute) == debugfs(snapshot, attribute)
    return snapshot


def qualify(system, enrolled, output, mode, accel):
    disk, volume, original = make_fixture(system, enrolled, output, mode)
    fault = output / "late-flush.blkdebug" if mode == "late" else None
    if fault:
        once_flush_error(fault)

    with boot(disk, output, "desktop", accel, system_blkdebug=fault) as guest:
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        launch_terminal(screen)
        terminal = active_application(screen, WINDOW, "terminal")
        command(guest, "editor ~/m45d-original.txt")
        parent = editor_origin(screen.see("editor-open", editor_origin))
        screen.chord("ctrl", "home")
        type_text(guest, "draft-")

        before = disk_stats(guest, "system") if fault else None
        screen.chord("ctrl", "s")
        if mode == "normal":
            wait_file(guest, disk, output, ORIGINAL, b"draft-" + original)
            wait_file(guest, disk, output, ALIAS, original)
            confirm_overwrite(screen, parent)
            wait_file(guest, disk, output, ALIAS, b"draft-" + original)
            screen.chord("ctrl", "home")
            screen.chord("shift", "end")
            type_text(guest, "short")
            screen.chord("ctrl", "s")
            wait_file(guest, disk, output, ALIAS, b"short")
            wait_file(guest, disk, output, ORIGINAL, b"draft-" + original)
            print("Editor Save and confirmed Save As preserved the hard-linked original until replacement")
            return

        if fault:
            deadline = time.monotonic() + 8
            while disk_stats(guest, "system")["wr_operations"] < before["wr_operations"] + 24:
                assert time.monotonic() < deadline, "Editor did not begin staging on disk"
                time.sleep(.02)
            arm_flush_error(guest, disk)

        locate(screen, parent, WINDOW, "editor-save-error", size=(448, 112))
        verify_original(guest, disk, output, volume, original)
        screen.key("esc")
        if fault:
            stats = disk_stats(guest, "system")
            assert stats["failed_flush_operations"] == before["failed_flush_operations"] + 1
        else:
            confirm_overwrite(screen, parent)
            locate(screen, parent, WINDOW, "editor-overwrite-enospc", size=(448, 112))
            snapshot = verify_original(guest, disk, output, volume, original)
            assert ".gultall-save-" not in debugfs(snapshot, "ls -p /home/alice")
            screen.key("esc")

        screen.chord("ctrl", "shift", "s")
        locate(screen, parent, WINDOW, "recovery-picker")
        enter(screen, "/tmp/recovered.txt")
        screen.see("recovery-complete", lambda image: editor_origin(image) == parent)
        if not fault:
            screen.chord("alt", "f4")
            terminal_focus(screen, terminal)
            command(guest, "rm ~/space-pad")
            time.sleep(1)
            command(guest, "cp /tmp/recovered.txt ~/m45d-editor-witness")
            wait_file(guest, disk, output, WITNESS, b"draft-" + original)
            verify_original(guest, disk, output, volume, original)
    print(f"Editor preserved the original contents and ACL after {mode} failure")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--mode", choices=("normal", "full", "late"), required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.mode, args.accel)
