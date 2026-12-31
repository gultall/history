"""Verify file previews and fallback artwork on a disposable M47e disk."""
import argparse
from pathlib import Path
import shutil
import subprocess
import time

from PIL import Image

import disk_layout
from gultall import acl_value
from m36_launcher import launcher
from qualify_desktop034 import launch
from qualify_m11c import Guest
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m34d import data_snapshot
from qualify_m39a import read_file
from qualify_m36a import close_welcome
from qualify_m39b import active_application

GREEN = (42, 242, 85)
VIOLET = (170, 20, 220)
TEXT = (226, 237, 247)


def seed(disk, out):
    part = layout(disk).parts[2]
    root = out / "data.ext4"
    disk_layout.extract_partition(disk, part, root)
    Image.new("RGB", (640, 640), GREEN).save(out / "a.PNG")
    Image.new("RGB", (16385, 2), GREEN).save(out / "e.png")
    Image.new("RGB", (64, 64), VIOLET).save(out / "other.png")
    (out / "b.pdf").write_bytes(b"%PDF-1.4")
    (out / "c.png").write_bytes(b"bad")
    shutil.copyfile(out / "a.PNG", out / "d.png")
    (out / "f.txt").write_bytes(b"text")
    (out / "g").write_bytes(b"#!/bin/sh\nwrite /home/user/ran yes\n")
    commands = ["mkdir /art", "mkdir /art/folder"]
    for path, mode in [("art", 0o755), ("art/folder", 0o755), ("other.png", 0o644),
                       ("art/a.PNG", 0o644), ("art/b.pdf", 0o644), ("art/c.png", 0o644),
                       ("art/d.png", 0o600), ("art/e.png", 0o644), ("art/f.txt", 0o644),
                       ("art/g", 0o755)]:
        directory = path in ("art", "art/folder")
        name = Path(path).name
        if not directory:
            commands.append(f"write {name} /{path}")
            if mode == 0o755:
                commands.append(f"set_inode_field /{path} mode 0100755")
        (out / f"{name}.acl").write_bytes(acl_value(directory, mode))
        commands.append(f"ea_set -f {name}.acl /{path} trusted.gultall.acl")
    subprocess.run(["debugfs", "-w", "-f", "-", root], cwd=out,
                   input="\n".join(commands) + "\n", text=True, check=True)
    replace_partition(disk, part, root)


def exercise(guest, disk, out):
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch(screen, "file manager")
    x, y = active_application(screen, (704, 424), "files")
    screen.move(20, 510)

    def go(path):
        screen.chord("ctrl", "l")
        type_text(guest, path + "\n")

    def art(im, i, grid):
        if grid:
            left, top, size = 168 + i % 5 * 106, 132 + i // 5 * 112, 48
        else:
            left, top, size = 144, 128 + i * 35, 32
        a, b = x + left, y + top
        pixels = region(im, a, b, size, size)
        return list(zip(pixels[::3], pixels[1::3], pixels[2::3]))

    def check(im, grid):
        tiles = [art(im, i, grid) for i in range(7)]
        return (tiles[0].count((232, 183, 78)) > 100 and tiles[1].count(GREEN) > 750
                and sum(r > 140 and g < 75 and b < 90 for r, g, b in tiles[2]) > 30
                and all(tile.count((38, 128, 77)) > 35 for tile in tiles[3:6])
                and tiles[6].count(TEXT) > 100)

    go("/data/art")
    screen.see("list", lambda im: check(im, False))
    screen.chord("ctrl", "2")
    screen.see("icons", lambda im: check(im, True))
    screen.see("program", lambda im: art(im, 7, True).count((17, 24, 32)) > 200)
    # Cache writes can leave an in-flight allocation bitmap in a paused snapshot.
    deadline = time.monotonic() + 10
    while True:
        snapshot = data_snapshot(disk, out, "after.img", guest)
        try:
            witness = read_file(snapshot, "/home/user/ran", missing_ok=True)
            break
        except AssertionError as error:
            if time.monotonic() > deadline or b"bitmap checksum does not match" not in error.args[0]:
                raise
            time.sleep(.2)
    assert witness is None
    screen.chord("ctrl", "t")
    time.sleep(.5)
    go("/usr/icons")
    screen.chord("ctrl", "pgup")
    screen.see("original", lambda im: check(im, True))
    screen.chord("ctrl", "pgdn")
    screen.chord("ctrl", "1")
    screen.see("other", lambda im: art(im, 0, False).count((136, 58, 156)) > 35
               and GREEN not in art(im, 1, False))

    launch(screen, "terminal")
    time.sleep(1)
    type_text(guest, "mkdir ~/testart && cp /data/art/a.PNG ~/testart/live.png\n")
    time.sleep(.6)
    screen.chord("alt", "tab")
    time.sleep(.4)
    go("/home/user/testart")
    screen.see("before", lambda im: art(im, 0, False).count(GREEN) > 750)
    screen.chord("alt", "tab")
    time.sleep(.4)
    type_text(guest, "rm ~/testart/live.png && cp /data/other.png ~/testart/live.png\n")
    time.sleep(.5)
    screen.chord("alt", "tab")
    screen.see("after", lambda im: art(im, 0, False).count(VIOLET) > 750)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = out / "live.img"
    shutil.copyfile(args.image, disk)
    seed(disk, out)
    with Guest(4, "art", root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(800, 600), debug_exit=False) as machine:
        exercise(machine, disk, out)
