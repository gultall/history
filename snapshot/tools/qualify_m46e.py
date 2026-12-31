#!/usr/bin/env python3
"""Verify Editor syntax colors and a native edit-build-run on a disposable image."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

import disk_layout
from m36_launcher import launcher
from gultall import acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m19b import type_text
from qualify_m21 import thumb
from qualify_m32a_accounts import read
from qualify_m32b import region
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m37a_corrections import account_ids
from qualify_m39a import editor_origin, launch_terminal
from qualify_m39b import active_application, terminal_focus

HOME = "/home/user"
C = b'''#include <stdio.h>
/* Toggle this delimiter
int hidden = 42;
*/
int main(void) {
    puts("M46e native build");
    return 0;
}
'''
JSON = b'''{
  "active": true,
  /* across
     two lines */
  "count": 42,
  "name": "Gultall"
}
'''
LUA = b'''local number = 42
--[=[
local commented = 17
]] still a comment
]=]
local greeting = [==[
]=] still a string
]==]
print("Lua syntax verified")
'''
LARGE = b"int row = 42;\n" * 40_000
OVERLONG = b"int " + b"x" * 5000 + b"\n"
CHECK = b"""cd /home/user || exit 1
clang syntax.c -o syntax && ./syntax > syntax-run || exit 2
fetch > syntax-fetch && cat /sys/summary > syntax-summary || exit 3
write syntax-done yes
"""
KEYWORD = bytes.fromhex("c7b2ff")
COMMENT = bytes.fromhex("a6b694")
STRING = bytes.fromhex("f3bc91")
NUMBER = bytes.fromhex("9adfc9")
NAME = bytes.fromhex("9ccfff")
INK = bytes.fromhex("edf1f5")


def stage(disk, output):
    with disk.open("rb") as stream:
        layout = disk_layout.read_layout(stream)
    _, _, data = layout.parts
    volume = disk_layout.extract_partition(disk, data, output / "data.ext4")
    acl = output / "fixture.acl"
    acl.write_bytes(acl_value(False, 0o644, owner=account_ids(volume)["user"].bytes))
    commands = []
    for name, text in (("syntax.c", C), ("syntax.jsonc", JSON), ("syntax.lua", LUA),
                       ("large.c", LARGE), ("overlong.c", OVERLONG), ("syntax-check.sh", CHECK)):
        fixture = output / name
        fixture.write_bytes(text)
        commands += [f'write "{fixture}" {HOME}/{name}',
                     f'ea_set -f "{acl}" {HOME}/{name} trusted.gultall.acl']
    script = output / "stage.debugfs"
    script.write_text("\n".join(commands) + "\n")
    subprocess.run(["debugfs", "-w", "-f", script, volume], check=True, capture_output=True)
    assert read(volume, f"{HOME}/syntax.c") == C
    replace_partition(disk, data, volume)


def colors(screen, label, expected, absent=(), *, y=28, height=190, bottom=False):
    def matches(image):
        origin = editor_origin(image)
        if origin is None:
            return False
        if bottom and not any(offset > 180 for offset in thumb(image, origin, 260)):
            return False
        x0, y0 = origin
        content = region(image, x0 + 5, y0 + y, 480, height)
        return all(content.count(color) >= 3 for color in expected) and all(
            color not in content for color in absent
        )

    return screen.see(label, matches)


def select_syntax(screen, index):
    screen.chord("alt", "v")
    for _ in range(index):
        screen.key("down")
    screen.key("ret")


def open_editor(screen, file):
    command(screen.guest, f"editor ~/{file}")
    screen.see(f"opened-{file}", lambda image: editor_origin(image) is not None)


def verify(guest, disk, output):
    guest.wait("BOOT 1: kernel entry", timeout=60)
    label_pixels(guest.capture("version", display=0), "Milestone 46e", 181)
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch_terminal(screen)
    terminal = active_application(screen, (512, 288), "syntax-terminal")

    open_editor(screen, "syntax.c")
    colors(screen, "c-highlighting", (KEYWORD, COMMENT, STRING))
    screen.key("down")
    screen.chord("shift", "right")
    screen.chord("shift", "right")
    screen.key("delete")
    colors(screen, "c-delimiter-removed", (NUMBER,), (COMMENT,), y=70, height=19)
    screen.chord("ctrl", "z")
    colors(screen, "c-delimiter-restored", (COMMENT,), (NUMBER,), y=70, height=19)
    select_syntax(screen, 2)
    colors(screen, "c-plain-override", (INK,), (KEYWORD, COMMENT, STRING))
    select_syntax(screen, 1)
    colors(screen, "c-automatic", (KEYWORD, COMMENT, STRING))
    screen.chord("ctrl", "end")
    type_text(guest, "// saved in Editor\n")
    screen.chord("ctrl", "s")
    wait_file(guest, disk, output, f"{HOME}/syntax.c", C + b"// saved in Editor\n")
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)
    command(guest, "shell ~/syntax-check.sh")
    snapshot = wait_file(guest, disk, output, f"{HOME}/syntax-done", b"yes", timeout=120)
    assert read(snapshot, f"{HOME}/syntax-run") == b"M46e native build\n"
    assert b"0.46.5" in read(snapshot, f"{HOME}/syntax-fetch")
    assert json.loads(read(snapshot, f"{HOME}/syntax-summary"))["kernel_release"] == "0.46.5"

    open_editor(screen, "syntax.jsonc")
    colors(screen, "json-highlighting", (COMMENT, NUMBER, NAME, STRING))
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)

    open_editor(screen, "large.c")
    colors(screen, "large-file-first-page", (KEYWORD, NUMBER))
    type_text(guest, "/*")
    start = time.monotonic()
    screen.chord("ctrl", "end")
    type_text(guest, "edited\n")
    screen.key("pgup")
    colors(screen, "large-file-retokenized", (COMMENT,), (KEYWORD, NUMBER), bottom=True)
    elapsed = time.monotonic() - start
    screen.chord("ctrl", "s")
    wait_file(guest, disk, output, f"{HOME}/large.c", b"/*" + LARGE + b"edited\n")
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)

    open_editor(screen, "overlong.c")
    colors(screen, "overlong-plain-fallback", (INK,), (KEYWORD,))
    type_text(guest, "X")
    screen.chord("ctrl", "s")
    wait_file(guest, disk, output, f"{HOME}/overlong.c", b"X" + OVERLONG)
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)

    open_editor(screen, "syntax.lua")
    colors(screen, "lua-highlighting", (KEYWORD, COMMENT, NUMBER, STRING))
    select_syntax(screen, 2)
    colors(screen, "lua-plain-override", (INK,), (KEYWORD, COMMENT, NUMBER, STRING))
    select_syntax(screen, 5)
    colors(screen, "lua-manual-override", (KEYWORD, COMMENT, NUMBER, STRING))
    screen.chord("ctrl", "end")
    type_text(guest, "-- saved in Editor\n")
    screen.chord("ctrl", "s")
    wait_file(guest, disk, output, f"{HOME}/syntax.lua", LUA + b"-- saved in Editor\n")
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)
    command(guest, "lua ~/syntax.lua > ~/syntax-lua-result")
    wait_file(guest, disk, output, f"{HOME}/syntax-lua-result", b"Lua syntax verified")

    print(f"Large-file scroll and recolor observed after {elapsed:.2f} seconds", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    disk = output / "live.img"
    shutil.copyfile(args.image, disk)
    stage(disk, output)
    with Guest(4, "editor", root=output, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(800, 600), debug_exit=False) as guest:
        verify(guest, disk, output)
    print(f"{args.accel}: M46e Editor highlighting, native C build, and Lua execution passed")


if __name__ == "__main__":
    main()
