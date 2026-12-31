#!/usr/bin/env python3
"""Check main and library DWARF reports in a disposable live M47a system."""
import argparse
import hashlib
from pathlib import Path
import shutil
import time

from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m16 import button, mouse, pixel, read_ppm, rel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_accounts import read
from qualify_m34c import origins
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38b import wait_json, HISTORY
from qualify_m39a import dialog_active, launch_terminal
from qualify_m39b import active_application, terminal_focus


def exercise(guest, disk, output, module):
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch_terminal(screen)
    terminal = active_application(screen, (512, 312), "terminal")
    command(guest, "cd ~")
    source = "lanterns.c"
    target = "lanterns"
    if module:
        command(guest, "write light.c 'void toggle_light(void) { __builtin_trap(); }'")
        command(guest, "write main.c 'void toggle_light(void); int main(void) { toggle_light(); }'")
        command(guest, "clang -g -O0 -fPIC -shared light.c -Wl,-soname,liblight.so -o liblight.so"
                       " && write library yes")
        wait_file(guest, disk, output, "/home/user/library", b"yes", timeout=90)
        command(guest, "clang -g -O0 main.c -L. -llight '-Wl,-rpath,$ORIGIN' -o main && write ready yes")
        source, target = "light.c", "liblight.so"
    else:
        command(guest, "sed 's/toggle(index - 1);/__builtin_trap();/' /usr/share/examples/lanterns.c > lanterns.c")
        command(guest, "clang -g -O0 lanterns.c /lib/libgultall_ui.so.1 -o lanterns && write ready yes")
    snapshot = wait_file(guest, disk, output, "/home/user/ready", b"yes", timeout=90)
    digest = hashlib.sha256(read(snapshot, "/home/user/" + target)).hexdigest()
    damaged = read(snapshot, "/home/user/" + source)
    lines = damaged.splitlines()
    line = next(i for i, text in enumerate(lines, 1) if b"__builtin_trap" in text)
    command(guest, "./main" if module else "./lanterns")
    if not module:
        active_application(screen, (274, 270), "lanterns")
        screen.key("spc")
    guest.wait("USER_FAULT", timeout=30, expected_fault=True)
    records = wait_json(guest, disk, output, "history", HISTORY, bool)
    fault = max(records, key=lambda r: r["sequence"])
    assert fault["module_sha256" if module else "sha256"] == digest, fault

    def notice(name, expanded):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            im = read_ppm(guest.capture(name, display=1))
            # Fitting the taller frame can shift it above the cascade origin.
            candidates = ((min(x, im[0] - 515), y) for x, _ in origins()
                          for y in range(25, im[1] - 119))
            for x, y in candidates:
                if (dialog_active(im, (x, y), (510, 119))
                        and pixel(im, x + 5, y + 5) == bytes.fromhex("172333")
                        and (pixel(im, x + 20, y + 150) == bytes.fromhex("101a28")) == expanded):
                    return x, y
            time.sleep(.1)
        raise AssertionError(f"missing {name}")

    x, y = notice("notice", False)
    if module:
        screen.key("tab")
        screen.key("ret")
    else:
        mouse(guest, rel('x', x + 290 - screen.x), rel('y', y + 90 - screen.y), display=1)
        screen.x, screen.y = x + 290, y + 90
        time.sleep(.2)
        mouse(guest, button(True), button(False), display=1)
    notice("details", True)
    screen.key("ret")
    notice("collapsed", False)
    screen.key("esc")
    time.sleep(.5)
    terminal_focus(screen, terminal)
    command(guest, f"crash-report /data/home/user/{target} > personal && write mine yes")
    personal = wait_file(guest, disk, output, "/home/user/mine", b"yes", timeout=60)
    own = read(personal, "/home/user/personal")
    print(own, flush=True)
    command(guest, f"runas Administrator /bin/crash-report /data/home/user/{target} > report 2> errors"
                   " && write finished yes || write finished failed")
    guest.wait("init: trusted runas prompt ready", expected_fault=True)
    command(guest, "password")
    snapshot = wait_file(guest, disk, output, "/home/user/finished", b"yes", timeout=60)
    report = read(snapshot, "/home/user/report").decode()
    print(report, flush=True)
    assert report.encode() == own
    assert f'Process {fault["pid"]}, thread {fault["tid"]},' in report
    assert ("toggle_light at " if module else "play at ") in report
    assert f"{source}:{line}\n" in report

    if module:
        return

    # Use the reported line in the guest Editor. Verify the actual saved
    # bytes before rebuilding and repeating the action that faulted.
    command(guest, "editor lanterns.c")
    def observe(name, ready):
        # These frames are taken after the expected USER_FAULT, which the
        # ordinary desktop observer treats as a reason to stop polling.
        until = time.monotonic() + 10
        while time.monotonic() < until:
            frame = read_ppm(guest.capture(name, display=1))
            if ready(frame):
                return frame
            time.sleep(.05)
        raise AssertionError(f"missing Editor frame: {name}")

    # The notice advances the cascade by one. Move Editor clear of the
    # taskbar if its status strip is initially obscured.
    image = observe("editor-open", lambda im: any(
        dialog_active(im, xy, (512, 284)) for xy in origins() if xy != terminal and xy[0]+512 < im[0]))
    ex, ey = next(xy for xy in origins() if xy != terminal and xy[0]+512 < image[0]
                  and dialog_active(image, xy, (512, 284)))
    if ey + 284 > screen.top:
        sx, sy = ex + 100, ey - 13
        mouse(guest, rel('x', sx - screen.x), rel('y', sy - screen.y), display=1)
        time.sleep(.2)
        mouse(guest, button(True), display=1)
        time.sleep(.1)
        mouse(guest, rel('y', 121 - ey), display=1)
        time.sleep(.1)
        mouse(guest, button(False), display=1)
        screen.x, screen.y = sx, 108

    def editor_position(frame):
        return next(((x, y) for x, y in [*origins(), (ex, 121)]
                     if x + 512 < frame[0] and y + 284 < frame[1]
                     and dialog_active(frame, (x, y), (512, 284))
                     and pixel(frame, x + 2, y + 281) == bytes.fromhex("262930")), None)

    x, y = editor_position(observe("repair-editor", editor_position))

    def line_status(image):
        return region(image, x + 6, y + 284 - 27, 300, 26)

    screen.chord("ctrl", "home")
    status = line_status(observe("repair-line-1", editor_position))
    seen = {status}
    for number in range(2, line + 1):
        screen.key("down")
        observed = observe(f"repair-line-{number}", lambda im: line_status(im) not in seen)
        seen.add(line_status(observed))
    screen.key("home")
    screen.chord("shift", "end")
    repaired = lines[line - 1].replace(b"__builtin_trap();", b"toggle(index - 1);")
    type_text(guest, repaired.decode())
    screen.chord("ctrl", "s")
    expected = damaged.replace(lines[line - 1], repaired, 1)
    saved = wait_file(guest, disk, output, "/home/user/lanterns.c", expected)
    assert read(saved, "/home/user/lanterns.c") == expected
    guest.capture("repaired", display=1)
    screen.chord("alt", "f4")
    terminal_focus(screen, terminal)
    command(guest, "clang -g -O0 lanterns.c /lib/libgultall_ui.so.1 -o lanterns && write rebuilt yes")
    wait_file(guest, disk, output, "/home/user/rebuilt", b"yes", timeout=90)
    command(guest, "./lanterns && write survived yes")
    x, y = active_application(screen, (274, 270), "rebuilt")
    time.sleep(.4)
    before = region(read_ppm(guest.capture("before-retry", display=1)), x + 100, y + 72, 70, 30)
    screen.key("spc")
    observe("retry", lambda im: region(im, x + 100, y + 72, 70, 30) != before)
    screen.chord("alt", "f4")
    wait_file(guest, disk, output, "/home/user/survived", b"yes")
    print("Guest Editor repair, rebuild and retry passed.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--case", choices=("game", "library", "both"), default="both")
    args = parser.parse_args()
    for case in ("game", "library"):
        if args.case not in (case, "both"):
            continue
        out = args.output.resolve() / case
        out.mkdir(parents=True, exist_ok=True)
        disk = out / "live.img"
        shutil.copyfile(args.image, disk)
        with Guest(4, "report", root=out, system_image=disk, graphics=True, ram=4096,
                   accel=args.accel, graphics_size=(800, 600), debug_exit=False) as guest:
            exercise(guest, disk, out, case == "library")


if __name__ == "__main__":
    main()
