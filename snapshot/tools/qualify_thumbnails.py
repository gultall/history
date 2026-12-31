"""Exercise large thumbnails, cache reuse and settings on a disposable live image."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

from PIL import Image

import disk_layout
import gultall
from m36_launcher import launcher
from qualify_desktop034 import launch
from qualify_m11c import Guest
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m34a import replace_partition
from qualify_m34d import data_snapshot
from qualify_m36a import close_welcome
from qualify_m39a import read_file, wait_dialog
from qualify_m39b import active_application
from qualify_m40f import wheel

CACHE = "/home/user/var/cache/thumbnails"


def stage(disk, out):
    with disk.open("rb") as stream:
        part = disk_layout.read_layout(stream).parts[2]
    data = disk_layout.extract_partition(disk, part, out / "data.ext4")
    Image.new("RGB", (6000, 4000), "#ef4380").save(out / "a.png")
    Image.new("RGB", (6000, 4000), "#39b6ed").save(out / "b.jpg")
    Image.new("RGB", (32, 32), "#ffe021").save(out / "yellow", format="PNG")
    # Keep length and inode constant when repairing the broken image in place.
    (out / "c.png").write_bytes((out / "yellow").read_bytes()[:8]
                                + bytes((out / "yellow").stat().st_size - 8))
    (out / "repair.acl").write_bytes(gultall.acl_value(False, 0o666))
    (out / "d.pdf").write_bytes(b"%PDF")
    (out / "dir.acl").write_bytes(gultall.acl_value(True, 0o755))
    (out / "file.acl").write_bytes(gultall.acl_value(False, 0o644))
    commands = ["mkdir /photos", "ea_set -f dir.acl /photos trusted.gultall.acl"]
    extra = [f"note{i}.py" for i in range(8)]
    for name in extra:
        (out / name).write_bytes(b"print(48)")
    for name in ["a.png", "b.jpg", "c.png", "d.pdf", *extra]:
        commands += [f"write {name} /photos/{name}",
                     f"ea_set -f file.acl /photos/{name} trusted.gultall.acl"]
    commands += ["write yellow /yellow", "ea_set -f file.acl /yellow trusted.gultall.acl",
                 "ea_set -f repair.acl /photos/c.png trusted.gultall.acl"]
    subprocess.run(["debugfs", "-w", "-f", "-", data], cwd=out, check=True,
                   input="\n".join(commands) + "\n", text=True, capture_output=True)
    replace_partition(disk, part, data)


def check(guest, disk, out):
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch(screen, "file manager")
    size = (704, 424)
    x, y = active_application(screen, size, "manager")

    def go(path):
        screen.chord("ctrl", "l")
        type_text(guest, path + "\n")

    def tile(im, row):
        return region(im, x + 144, y + 128 + row * 35, 32, 32)

    def preview(im):
        pink = tile(im, 0)[1584:1587]
        blue = tile(im, 1)[1584:1587]
        return (pink == bytes.fromhex("ef4380") and blue[2] > 225 and blue[0] < 70
                and tile(im, 2).count(bytes.fromhex("26804d")) > 35)

    def records(count):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            time.sleep(.3)
            snapshot = data_snapshot(disk, out, "cache.img", guest)
            result = subprocess.run(["debugfs", "-R", "ls -p " + CACHE, snapshot],
                                    text=True, capture_output=True, check=True)
            if "bitmap checksum does not match" in result.stderr:
                continue
            assert not result.stderr.splitlines()[1:], result.stderr
            items = [line.split("/") for line in result.stdout.splitlines() if ".gth/" in line]
            if len(items) == count:
                return sorted((row[5], row[1], int(row[6])) for row in items)
        raise AssertionError(result.stdout)

    go("/data/photos")
    screen.see("files-first", lambda im: tile(im, 3).count(bytes.fromhex("c82e40")) > 35)
    wheel(screen, x + 260, y + 188, 4)
    screen.see("scrolled", lambda im: tile(im, 0).count(bytes.fromhex("19649c")) > 35)
    wheel(screen, x + 260, y + 188, -4)
    screen.see("large-previews", preview)
    original = records(3)
    assert sorted(size for _, _, size in original) == [48, 13360, 13360], original
    go("/data")
    screen.see("away", lambda im: tile(im, 0).count(bytes.fromhex("e8b74e")) > 35)
    # Remove a positive and a negative disk record behind the window's back.
    # Reading and decoding the sources again would recreate both records.
    kept = next(row for row in original if row[2] > 48)
    launch(screen, "terminal")
    time.sleep(1)
    for name, _, _ in original:
        if name != kept[0]:
            type_text(guest, f"rm ~/var/cache/thumbnails/{name}\n")
    assert records(1) == [kept]
    screen.chord("alt", "tab")
    time.sleep(.4)
    go("/data/photos")
    screen.see("revisit", preview)
    assert records(1) == [kept]
    screen.chord("alt", "tab")
    time.sleep(.4)
    type_text(guest, "cat /data/yellow > /data/photos/c.png\n")
    time.sleep(.5)
    screen.chord("alt", "tab")
    time.sleep(.4)
    go("/data")
    screen.see("away-again", lambda im: tile(im, 0).count(bytes.fromhex("e8b74e")) > 35)
    go("/data/photos")
    screen.see("repaired", lambda im: tile(im, 2)[1584:1587] == bytes.fromhex("ffe021"))
    screen.chord("ctrl", "comma")
    a, b = wait_dialog(screen, (x, y), size, (380, 402), "settings")
    screen.click(a + 70, b + 370)
    screen.click(a + 290, b + 70)
    screen.click(a + 60, b + 140)
    screen.click(a + 135, b + 210)
    screen.click(a + 144, b + 265)
    time.sleep(.4)
    guest.capture("preferences", display=1)
    screen.click(a + 210, b + 370)
    screen.move(15, 510)
    screen.see("disabled", lambda im: all(tile(im, i).count(bytes.fromhex("26804d")) > 35
                                         for i in range(3)))
    assert not records(0)
    settings = json.loads(read_file(out / "cache.img", "/home/user/etc/file-manager.jsonc"))
    assert settings["thumbnails"] == "never" and settings["thumbnail_cache_mib"] == 4
    assert settings["thumbnail_limit_mib"] == 4
    assert "USER_FAULT" not in guest.text()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "thumbnail-test")
    out = parser.parse_args().output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / "live.img"
    shutil.copyfile(gultall.SYSTEM_IMAGE, disk)
    stage(disk, out)
    with Guest(4, "photos", root=out, system_image=disk, graphics=True, ram=4096,
               accel="kvm", graphics_size=(1024, 768), debug_exit=False) as guest:
        check(guest, disk, out)
    print("KVM large PNG/JPEG previews, failure cache, revisit, preferences and clear PASS")
