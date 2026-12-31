"""Open, edit and run source and copied executables from File Manager."""
import argparse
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
from qualify_m16 import mouse, button
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m37a_corrections import account_ids
from qualify_m39b import active_application
from qualify_m40b_tray import right_click
from qualify_m46e import KEYWORD, COMMENT, NUMBER, STRING

HOME = "/home/user"
ART = HOME + "/art"
FOLDER = HOME + "/scripts"
SOURCES = {
    "a file $x.py": b'# Python\nvalue = 48\nif value:\n    print("Python")\n    open("../ran", "w").write("done")\n',
    # Only the suffix can select module mode before the first await.
    "b.MJS": (b'const value = await Promise.resolve(91);\n// Module\n'
              b'if (!scriptArgs[0].endsWith("/b.MJS")) throw Error("path changed");\n'
              b'print("JavaScript", value);\nconst std = await import("std");\nstd.exit(19);\n'),
    "c.JS": b'import * as std from "std";\n// Script\nlet value = 48;\nprint("JavaScript");\nstd.exit(19);\n',
    "d.lua": b'-- Lua\nlocal value = 48\nprint("Lua")\nos.exit(21)\n',
    "e-script": b'#!/bin/lua\nprint("Lua shebang")\nos.exit(17)\n',
}


def stage(disk, out):
    with disk.open("rb") as stream:
        part = disk_layout.read_layout(stream).parts[2]
    data = disk_layout.extract_partition(disk, part, out / "data.ext4")
    owner = account_ids(data)["user"].bytes
    commands = [f"mkdir {FOLDER}"]

    def permissions(path, directory, mode):
        acl = out / f"acl-{mode}-{directory}"
        acl.write_bytes(gultall.acl_value(directory, mode, owner=owner))
        commands.extend([f'set_inode_field "{path}" mode 0{(0o40000 if directory else 0o100000) | mode:o}',
                         f'ea_set -f "{acl}" "{path}" trusted.gultall.acl'])

    permissions(FOLDER, True, 0o700)
    for name, contents in SOURCES.items():
        (out / name).write_bytes(contents)
    files = {name: out / name for name in SOURCES}
    files.update({"f-command": gultall.BUILD / "false.elf", "g-window": gultall.BUILD / "editor.elf"})
    for name, source in files.items():
        path = f"{FOLDER}/{name}"
        commands.append(f'write "{source}" "{path}"')
        permissions(path, False, 0o600 if "." in name else 0o700)
    commands.extend([f"mkdir {ART}", f"mkdir {ART}/custom"])
    permissions(ART, True, 0o700)
    permissions(ART + "/custom", True, 0o700)
    for name, contents in [
            ("custom/.folder.jsonc", b'{"icon":{"global":"file-markdown"}}'),
            ("a.sunday", b"world"), ("b.sparks", b"world"), ("c.pdf", b"document"),
            ("d.jpg", None), ("e.JPEG", None), ("f.PNG", None), ("custom/g.jpg", b"bad image")]:
        target = out / Path(name).name
        if contents is None:
            Image.new("RGB", (64, 32), "#da057b").save(target)
        else:
            target.write_bytes(contents)
        commands.append(f'write "{target}" "{ART}/{name}"')
        permissions(f"{ART}/{name}", False, 0o600)
    subprocess.run(["debugfs", "-w", "-f", "-", data], check=True,
                   input="\n".join(commands) + "\n", text=True, capture_output=True)
    replace_partition(disk, part, data)


def check(guest, disk, out):
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch(screen, "file manager")
    x, y = active_application(screen, (704, 424), "manager")

    def artwork(folder, names, label):
        screen.chord("ctrl", "l")
        type_text(guest, folder + "\n")
        expected = []
        for name in names:
            if name is None:
                expected.append(None)
                continue
            root = gultall.ROOT / "config/icons"
            path = (root / "files" if name.startswith("file-") else root) / (name + ".png")
            with Image.open(path) as source:
                rgba = source.convert("RGBA").resize((32, 32), Image.Resampling.BILINEAR)
                expected.append([(3 * (v * 32 + u), color[:3])
                                 for v in range(32) for u in range(32)
                                 if (color := rgba.getpixel((u, v)))[3] == 255])

        def close_color(pixel, rgb):
            return all(abs(a - b) <= 3 for a, b in zip(pixel, rgb, strict=True))

        def matches(im):
            for row, points in enumerate(expected):
                pixels = region(im, x + 144, y + 128 + row * 35, 32, 32)
                if points is None:
                    if not close_color(pixels[1584:1587], (218, 5, 123)):
                        return False
                elif sum(close_color(pixels[i:i + 3], rgb) for i, rgb in points) < len(points) * .75:
                    return False
            return True

        screen.see(label, matches)

    artwork(ART, ["file-markdown", "sunday-drive", "sand-sparks", "file-pdf",
                  None, None, None], "artwork")
    artwork(ART + "/custom", ["file-image"], "broken-jpeg")
    artwork(FOLDER, ["file-python", "file-javascript", "file-javascript", "file-lua",
                     "program", "program", "editor"], "files")

    def double(index):
        screen.move(x + 247, y + 144 + index * 35)
        for _ in range(2):
            mouse(guest, button(True), button(False), display=1)
            time.sleep(.06)

    def close():
        screen.chord("alt", "f4")
        active_application(screen, (704, 424), "back-to-manager")
        time.sleep(.4)

    def status(name, expected):
        active_application(screen, (512, 308), name)
        time.sleep(.7)
        guest.capture(name + "-output", display=1)
        command(guest, f'echo $? > ~/{name}-status')
        wait_file(guest, disk, out, f"{HOME}/{name}-status", str(expected).encode())
        close()

    for index, (name, code) in enumerate((("source", 0), ("module", 19), ("js", 19), ("lua", 21))):
        right_click(screen, (x + 247, y + 144 + 35 * index))
        time.sleep(.4)
        guest.capture("run-menu-" + name, display=1)
        screen.key("down")
        screen.key("ret")
        if index == 0:
            wait_file(guest, disk, out, HOME + "/ran", b"done")
        status(name, code)
    for index in range(4):
        double(index)
        ox, oy = active_application(screen, (512, 284), f"editor-{index}")
        screen.see(f"highlight-{index}", lambda im: all(
            region(im, ox + 4, oy + 26, 480, 160).count(color) >= 3
            for color in (KEYWORD, COMMENT, NUMBER, STRING)))
        close()
    double(4)
    status("shebang", 17)
    double(5)
    status("command", 1)
    double(6)
    active_application(screen, (512, 284), "direct-gui")
    close()
    assert "USER_FAULT" not in guest.text()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "m48a-files")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / "live.img"
    shutil.copyfile(gultall.SYSTEM_IMAGE, disk)
    stage(disk, out)
    with Guest(4, "files", root=out, system_image=disk, graphics=True, ram=4096,
               accel="kvm", graphics_size=(1024, 768), debug_exit=False) as guest:
        check(guest, disk, out)
    print("KVM File Manager script associations, Run and GUI marker PASS")


if __name__ == "__main__":
    main()
