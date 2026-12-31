#!/usr/bin/env python3
"""Drive shared desktop dialogs and the live Run As handoff on a disposable image."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from disk_layout import extract_partition, read_layout, system_partitions
from m36_launcher import launcher
from m36i_graphics import CANVAS, RED, paint_origin
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_accounts import read
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import editor_origin, launch_terminal
from qualify_m39b import active_application, enter, locate, terminal_focus

HOME = "/home/user"
TERMINAL = (512, 288)
UI_SONAME = "libgultall_ui.so.1"


def packaged_elfs(image, output):
    with image.open("rb") as stream:
        _, system = system_partitions(read_layout(stream))
    report = []
    with TemporaryDirectory(dir=output) as scratch:
        work = Path(scratch)
        volume = extract_partition(image, system, work / "system.ext4")
        for name in ("/bin/editor", "/bin/paint", "/bin/desktop-shell", f"/lib/{UI_SONAME}"):
            binary = work / Path(name).name
            binary.write_bytes(read(volume, name))
            info = subprocess.check_output(["llvm-readelf", "-l", "-d", binary], text=True)
            if name in ("/bin/editor", "/bin/paint"):
                assert "Requesting program interpreter: /lib/ld.so" in info, name
                assert f"Shared library: [{UI_SONAME}]" in info, name
                assert "Shared library: [libc.so]" not in info, name
            elif name == "/bin/desktop-shell":
                assert "Requesting program interpreter:" not in info, name
            else:
                assert f"Library soname: [{UI_SONAME}]" in info, name
                assert "Shared library: [libc.so]" not in info, name
            report.append(f"{name}\n{info}")
    (output / "packaged-elfs.txt").write_text("\n".join(report))


def witness(screen, disk, output, name, expected=b"yes"):
    return wait_file(screen.guest, disk, output, f"{HOME}/{name}", expected, timeout=45)


def shared_dialogs(screen, disk, output, paint_command):
    guest = screen.guest
    terminal = active_application(screen, TERMINAL, "terminal-ready")
    command(guest, "editor")
    parent = editor_origin(screen.see("editor-open", editor_origin))
    type_text(guest, "M46b shared dialog")
    screen.chord("ctrl", "shift", "s")
    locate(screen, parent, (512, 288), "editor-shared-save-as")
    enter(screen, "~/m46b-editor.txt")
    witness(screen, disk, output, "m46b-editor.txt", b"M46b shared dialog")
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)

    command(guest, f"{paint_command} &")
    parent = paint_origin(screen.see("paint-open", paint_origin))
    x, y = parent
    screen.click(x + 50, y + 66)
    cx, cy = x + CANVAS[0], y + CANVAS[1]
    screen.drag(cx + 20, cy + 25, cx + 132, cy + 25)
    screen.move(786, 542)
    sample = cx + 75, cy + 25
    screen.check("paint-stroke", (*sample, RED))
    screen.chord("ctrl", "n")
    locate(screen, parent, (640, 420), "paint-shared-discard", (448, 112))
    screen.key("esc")
    screen.see("paint-discard-cancelled", lambda image: paint_origin(image) == parent
               and pixel(image, *sample) == RED)
    screen.chord("alt", "tab")
    terminal_focus(screen, terminal)
    return parent


def process_witness(screen, disk, output, label):
    command(screen.guest, f"cat /sys/processes > ~/m46b-{label}.json && write ~/m46b-{label} yes")
    disk_snapshot = witness(screen, disk, output, f"m46b-{label}")
    snapshot = read(disk_snapshot, f"{HOME}/m46b-{label}.json")
    (output / f"{label}.json").write_bytes(snapshot)
    return {row["name"]: row["pid"] for row in json.loads(snapshot)["processes"]}


def live_runas(screen, disk, output, other_window, release, paint_name):
    guest = screen.guest
    command(guest, "dmesg -w > ~/m46b-background.log &")
    before = process_witness(screen, disk, output, "before")
    target = "runas Administrator /bin/cat /etc/version.jsonc"
    prompt = "init: trusted runas prompt ready"
    command(guest, f"{target} > ~/m46b-cancel-output || write ~/m46b-cancelled yes")
    guest.wait(prompt, timeout=45)
    screen.key("esc")
    cancelled = witness(screen, disk, output, "m46b-cancelled")
    assert read(cancelled, f"{HOME}/m46b-cancel-output") == b""
    after_cancel = process_witness(screen, disk, output, "after-cancel")

    command(guest, f"{target} > ~/m46b-authorized-output && write ~/m46b-authorized yes")
    guest.wait(prompt, count=2, timeout=45)
    command(guest, "password")
    completed = witness(screen, disk, output, "m46b-authorized")
    contents = read(completed, f"{HOME}/m46b-authorized-output")
    assert json.loads(contents)["label"] == f"Milestone {release}", contents
    after_auth = process_witness(screen, disk, output, "after-auth")
    for process in ("terminal", "dmesg", paint_name):
        assert before[process] == after_cancel[process] == after_auth[process], process

    # The live wildcard policy reuses authentication for this second command.
    command(guest, "runas Administrator /bin/editor --m46b-unknown 2> ~/m46b-editor-error "
            "|| write ~/m46b-editor-runas yes")
    snapshot = witness(screen, disk, output, "m46b-editor-runas")
    error = read(snapshot, f"{HOME}/m46b-editor-error")
    assert error == b"usage: editor: unknown option --m46b-unknown\n", error
    screen.chord("alt", "tab")
    screen.see("paint-survived-runas", lambda image: paint_origin(image) == other_window)


def qualify(system, output, accel, release, package_paint):
    output.mkdir(parents=True)
    if release == "46b":
        packaged_elfs(system, output)
    disk = output / "live.img"
    shutil.copyfile(system, disk)
    with boot(disk, output, "desktop", accel) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), f"Milestone {release}", 181)
        guest.wait("init: automatic login admitted account=1000", timeout=120)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        launch_terminal(screen)
        command(guest, "fetch > ~/m46b-fetch && cat /sys/summary > ~/m46b-summary && "
                "write ~/m46b-ready yes")
        snapshot = witness(screen, disk, output, "m46b-ready")
        version = {"46a": "0.46.1", "46b": "0.46.2"}[release]
        assert version.encode() in read(snapshot, f"{HOME}/m46b-fetch")
        assert json.loads(read(snapshot, f"{HOME}/m46b-summary"))["kernel_release"] == version
        paint_command = "paint"
        if package_paint:
            command(guest, "cp /bin/paint ~/m46b-paint && acl set ~/m46b-paint --owner rwxm "
                    "--world none && write ~/m46b-package-ready yes")
            witness(screen, disk, output, "m46b-package-ready")
            paint_command = "~/m46b-paint"
        other_window = shared_dialogs(screen, disk, output, paint_command)
        live_runas(screen, disk, output, other_window, release, paint_command.rsplit("/", 1)[-1])
    print(f"M{release} Editor, Paint and live Run As on {accel}: PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--release", choices=("46a", "46b"), default="46b")
    parser.add_argument("--package-paint", action="store_true",
                        help="install the Paint ELF as a separately owned home-directory app")
    args = parser.parse_args()
    qualify(args.system.resolve(), args.output.resolve(), args.accel, args.release, args.package_paint)


if __name__ == "__main__":
    main()
