#!/usr/bin/env python3
"""Exercise the installed ls in Terminal on a disposable live system."""

import argparse
from pathlib import Path
import re
import shutil
import subprocess
import time

from check_framebuffer import read_ppm
import disk_layout
import gultall
from qualify_m11c import Guest
from qualify_m32a_accounts import read
from qualify_m34a import replace_partition
from m36_launcher import launcher
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import launch_terminal


HOME = "/home/user"
SETUP = """cd /home/user || exit 1
mkdir test && cd test && mkdir folder || exit 2
write regular sample && ln -s regular link || exit 3
ls regular > ~/single && ls -l > ~/long || exit 4
cp /bin/echo unmarked && stat unmarked > ~/stat-before || exit 5
echo 'int main(void){return 0;}' > main.c && clang main.c || exit 7
stat a.out > ~/stat-after && ls -l -- a.out > ~/exe || exit 8
"""
STEPS = [
    SETUP,
    "cd ~/test && acl set unmarked --owner rwxm --world rxm && ./unmarked ran-unmarked > ~/ran",
    """write ~/etc/ls.jsonc '{"colors":{"file":"red","executable":"green"}}'""",
    """write ~/etc/ls.jsonc '{"colors":{"directory":"bright-green","file":"red","executable":"green"}}'""",
    """write ~/etc/ls.jsonc '{"color":false}'""",
    """write ~/etc/ls.jsonc '{"colors":{"directory":"invalid"}}'""",
]


def stage(image, output):
    with image.open("rb") as stream:
        data = disk_layout.read_layout(stream).parts[2]
    volume = disk_layout.extract_partition(image, data, output / "data.ext4")
    # Install a system override in the copy. Personal layers below inherit
    # and then replace this directory color.
    acl = output / "fixture.acl"
    acl.write_bytes(gultall.acl_value(False, 0o644))
    settings = output / "ls.jsonc"
    settings.write_text('{"colors":{"directory":"magenta"}}\n')
    inputs = {"/etc/ls.jsonc": settings}
    for i, source in enumerate(STEPS):
        script = output / f"step{i}"
        script.write_text("echo\n" * 11 + source + f"\nwrite ~/done{i} yes\n")
        inputs[f"{HOME}/step{i}"] = script
    batch = output / "stage.debugfs"
    batch.write_text("".join(f'write "{file}" {name}\nea_set -f "{acl}" {name} trusted.gultall.acl\n'
                             for name, file in inputs.items()))
    subprocess.run(["debugfs", "-w", "-f", batch, volume], check=True, capture_output=True)
    replace_partition(image, data, volume)


def colors(guest, step, rows):
    # The 800x600 desktop opens a 48-column Terminal with 10x22 cells.
    # Blank lines before each command force scrolling. The shell reserves
    # two lines below the listing for a separator and the new prompt.
    time.sleep(.4)
    width, _, pixels = read_ppm(guest.capture(f"listing-{step}", display=1))
    result = []
    for row in range(9 - rows, 9):
        line = b"".join(pixels[(width*y + 99)*3:(width*y + 579)*3]
                        for y in range(151 + row*22, 173 + row*22))
        result.append(set(zip(line[::3], line[1::3], line[2::3])))
    return result


def run(production, output, accel):
    output.mkdir(parents=True, exist_ok=True)
    image = output / "system.img"
    shutil.copyfile(production, image)
    stage(image, output)
    with Guest(4, "ls-colors", root=output, system_image=image, ram=4096, accel=accel,
               debug_exit=False, graphics=True, graphics_size=(800, 600)) as guest:
        guest.wait("init: automatic login admitted account=1000", timeout=90)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        launch_terminal(screen)

        def step(i):
            command(guest, f"shell ~/step{i}")
            snapshot = wait_file(guest, image, output, f"{HOME}/done{i}", b"yes", timeout=30)
            # Start ls directly so it inherits the foreground console.
            if i == 0:
                command(guest, "cd test")
                command(guest, "ls regular unmarked link a.out /bin/ls /dev/klog")
            elif i == 1:
                command(guest, "ls unmarked")
            else:
                command(guest, "ls")
            return snapshot

        snapshot = step(0)
        assert read(snapshot, f"{HOME}/single") == b"regular\n"
        listing = read(snapshot, f"{HOME}/long")
        assert re.search(rb"^-rw----r-- +6 .{16} regular$", listing, re.M), listing
        assert b" link -> regular\n" in listing and b" folder/\n" in listing, listing
        assert b"unmarked: file bytes=" in read(snapshot, f"{HOME}/stat-before")
        assert b"a.out: file executable bytes=" in read(snapshot, f"{HOME}/stat-after")
        assert read(snapshot, f"{HOME}/exe").startswith(b"-rwx---r-x ")
        gray, cyan, green = (170, 170, 170), (85, 255, 255), (85, 255, 85)
        expected = [gray, gray, cyan, green, green, (255, 255, 85)]
        for i, row in enumerate(colors(guest, 0, len(expected))):
            assert expected[i] in row, (i, expected[i])
        snapshot = step(1)
        assert read(snapshot, f"{HOME}/ran") == b"ran-unmarked\n"
        assert green in colors(guest, 1, 1)[0]
        for i, directory in [(2, (170, 0, 170)), (3, green), (4, gray), (5, gray)]:
            snapshot = step(i)
            rows = colors(guest, i, 8)
            assert directory in rows[0], (i, directory)
            if i < 4:
                assert (170, 0, 0) in rows[3] and cyan in rows[4] and (0, 170, 0) in rows[7], i
            else:
                assert all(r == g == b for row in rows for r, g, b in row), i
        # Redirection takes the command off the foreground console, so
        # compare the diagnostic prefix with the same text drawn by echo.
        prefix = "ls: ls.jsonc (using plain output)"
        command(guest, f"echo '{prefix}'")
        time.sleep(.4)

        def text_row(path, row):
            width, _, pixels = read_ppm(path)
            start = 151 + row * 22
            return b"".join(pixels[(width*y + 99)*3:(width*y + 99 + 10*len(prefix))*3]
                            for y in range(start, start + 22))

        warning = text_row(guest.directory / "listing-5.ppm", 0)
        reference = text_row(guest.capture("warning-reference", display=1), 8)
        assert any(reference) and warning == reference
    print(f"{accel}: ls operands, long format, executable colors and settings PASS")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.SYSTEM_IMAGE)
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "ls-color")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    run(args.image.resolve(), args.output.resolve(), args.accel)
