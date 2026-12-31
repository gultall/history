#!/usr/bin/env python3
"""Interrupt real native ext4 writes at selected phases in a graphical guest."""

import boot_configuration
import argparse
from pathlib import Path
import re
import subprocess

from check_framebuffer import read_ppm
from disk_layout import SECTOR, read_layout, system_partitions
from qualify_m11c import Guest
from qualify_m18a import Desktop
from qualify_m19b import A, B, CELL_H, CELL_W, PAD, PROMPT, read_rows, signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m31g import chord

CASES = (40, 41, 42, 43, 44, 45)
TARGET = "/home/fs007-controlled"
PREFIX = "fs007-prefix"
PREFIX_BYTES = len(PREFIX) + 1
BLOCK_BYTES = 4096
C = (149, 177)


def esp_address(image):
    with image.open("rb") as source:
        esp, _ = system_partitions(read_layout(source))
    return f"{image}@@{esp.first * SECTOR}"


def configure(image, case, kernel=None):
    """Edit only the disposable image's ESP and retain its disk identities."""
    address = esp_address(image)
    config = boot_configuration.read_text(address)
    config = re.sub(r" m23-test=\d+", "", config)
    if case:
        config, changed = re.subn(r"^    cmdline: .+$", rf"\g<0> m23-test={case}", config,
                                  flags=re.MULTILINE)
        assert changed
    path = image.with_suffix(".limine.conf")
    path.write_text(config)
    boot_configuration.store_text(address, path)
    if kernel is not None:
        subprocess.run(["mcopy", "-o", "-i", address, kernel, "::/gultall"], check=True)


def needs_recovery(image):
    # This fixture uses the single-disk GPT layout. Check the data superblock
    # read-only after QEMU has stopped.
    with image.open("rb") as source:
        part = next(part for part in read_layout(source).parts if part.name == "Gultall data")
        source.seek(part.first * SECTOR + 1024)
        superblock = source.read(1024)
    assert superblock[56:58] == b"\x53\xef"
    return bool(int.from_bytes(superblock[96:100], "little") & 4)


class Terminals:
    def __init__(self, guest):
        self.guest = guest
        guest.wait("OS VERSION: Milestone 31h", timeout=60)
        guest.wait("init: desktop ready", timeout=60)
        self.desktop = Desktop(guest)
        self.open("a-open", A)
        self.desktop.move(565, 550)
        self.letters = normal_letters(guest, self.desktop, punctuation=":/._-[]()%$&|*=<>?")
        image = read_ppm(guest.capture("trained", display=1))
        row = next(row for row in range(11) if bar(image, A, len(PROMPT), row, GRAY))
        for col, char in enumerate("gultall"):
            self.letters[signature(image, A, col, row)] = char

    def open(self, label, origin):
        self.desktop.menu()
        self.desktop.click(25, self.desktop.app_y(0))
        self.desktop.see(
            label, lambda image: any(bar(image, origin, len(PROMPT), row, GRAY)
                                     for row in range(11)))

    def rows(self, image, origin):
        return read_rows(image, self.letters, origin, 48, 11)

    def verify(self, origin, label, *expected):
        def matches(image):
            rows = self.rows(image, origin)
            return all(any(token in row for row in rows if " $ " not in row)
                       for token in expected) and PROMPT.rstrip() in rows

        image = self.desktop.see(label, matches)
        print(f"{label}: {self.rows(image, origin)}", flush=True)
        return image

    def command(self, origin, text, label, *expected):
        type_text(self.guest, text + "\n")
        return self.verify(origin, label, *expected)

    def focus(self, x, y):
        self.desktop.click(x, y)
        self.desktop.move(1160, 540)

    def verify_colored(self, label):
        self.command(C, "clear", f"{label}-clear")
        image = self.command(C, "ls /home && echo fs007-color", label,
                             "fs007-color", TARGET.rsplit("/", 1)[1])
        rows = self.rows(image, C)
        assert all("using plain output" not in row for row in rows), rows
        width, _, pixels = image
        left = C[0] + PAD
        top = C[1] + PAD
        # Bright blue is the production ls directory palette.
        assert any(
            pixels[(y * width + x) * 3:(y * width + x) * 3 + 3] == b"\x55\x55\xff"
            for y in range(top, top + 11 * CELL_H)
            for x in range(left, left + 48 * CELL_W)
        ), rows


def verify_prefix(ui, origin, size, block_write):
    ui.command(origin, f"stat {TARGET}", "prefix-size", f"file bytes={size} ")
    if size and block_write:
        # cmp emits EOF for the shorter file only after its entire prefix matches.
        ui.command(origin, f"cmp {TARGET} /bin/ls", "block-prefix", f"cmp: EOF on {TARGET}")
        return
    expected = "/tmp/expected" if size else "/tmp/empty"
    if not size:
        ui.command(origin, "echo -n >/tmp/empty && echo empty-ready", "empty", "empty-ready")
    ui.command(origin, f"cmp {TARGET} {expected} && echo fs007-prefix-ok", "prefix",
               "fs007-prefix-ok")


def run_trial(image, output, case, accel, block_write):
    with Guest(4, f"case-{case}", root=output, system_image=image, graphics=True,
               ram=1024, accel=accel, debug_exit=False) as guest:
        ui = Terminals(guest)
        ui.command(A, f"echo {PREFIX} >/tmp/expected && echo fixture-ready", "fixture",
                   "fixture-ready")
        ui.open("b-open", (93, 121))
        ui.desktop.drag(149, 105, 674, 105)
        ui.verify(B, "b-moved")
        ui.command(B, "stat /home && echo fs007-baseline", "baseline",
                   "fs007-baseline")
        ui.focus(60, 50)
        writer = f"cp /bin/ls {TARGET}" if block_write else f"cat /tmp/expected /tmp/expected >{TARGET}"
        type_text(guest, writer + "\n")
        if case == 45:
            guest.wait("FS007 injecting checkpoint device completion error")
            ui.verify(A, "writer-failed")
            ui.command(A, "echo writer-status-$?", "writer-status", "writer-status-1")
        else:
            guest.wait(f"FS007 awaiting Ctrl+C at case {case}")
            chord(guest, "c", 1)
            guest.wait(f"FS007 observed cancellation at case {case}")
            ui.verify(A, "writer-interrupted")
            ui.command(A, "echo writer-status-$?", "writer-status", "writer-status-130")

        ui.focus(650, 105)
        if case == 45:
            ui.command(B, "ls /home", "b-fenced", "ls: /home: error -5")
        else:
            size = 0 if case == 40 else BLOCK_BYTES if block_write else PREFIX_BYTES
            verify_prefix(ui, B, size, block_write)
            ui.command(B, "write /home/fs007-later later && echo fs007-write-ok", "b-write",
                       "fs007-write-ok")
            ui.command(B, "cat /home/fs007-later", "b-read", "later")

        ui.open("c-open", C)
        ui.desktop.move(1160, 540)
        if case == 45:
            ui.command(C, "ls /tmp", "c-plain", "using plain output")
            ui.command(C, f"stat {TARGET}", "c-fenced", "error -5")
        else:
            ui.verify_colored("c-color")
    assert needs_recovery(image) == (case == 45)


def verify_replay(image, output, accel, block_write):
    configure(image, 0)
    with Guest(4, "case-45-replay", root=output, system_image=image, graphics=True,
               ram=1024, accel=accel, debug_exit=False) as guest:
        ui = Terminals(guest)
        if not block_write:
            ui.command(A, f"echo {PREFIX} >/tmp/expected && echo fixture-ready", "replay-fixture",
                       "fixture-ready")
        verify_prefix(ui, A, BLOCK_BYTES if block_write else PREFIX_BYTES, block_write)
        ui.command(A, "write /home/fs007-replayed yes && echo replay-write-ok",
                   "write-after-replay", "replay-write-ok")
    assert not needs_recovery(image)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--kernel", type=Path, help="Optional m23-tests kernel for the ESP")
    parser.add_argument("--case", choices=CASES, type=int, action="append")
    parser.add_argument("--block-write", action="store_true", help="Exercise cp's 4 KiB writes")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    for case in args.case or CASES:
        image = out / f"case-{case}.img"
        if image.exists():
            parser.error(f"disposable image already exists: {image}; choose a new output")
        subprocess.run(["cp", "--reflink=auto", "--sparse=always", args.image, image],
                       check=True)
        configure(image, case, args.kernel)
        run_trial(image, out, case, args.accel, args.block_write)
        if case == 45:
            verify_replay(image, out, args.accel, args.block_write)
        print(f"FS007 case {case} PASS", flush=True)


if __name__ == "__main__":
    main()
