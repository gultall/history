#!/usr/bin/env python3
"""Exercise native job control on the recovery console and in two Terminals."""

import argparse
from pathlib import Path
import time

from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m18a import Desktop
from qualify_m19b import A, B, PROMPT, read_rows, signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m31b import Console, recovery_copy
import gultall

VERSION = "Milestone 31c"


def interrupt(guest, display=0):
    guest.key("ctrl", True, display=display)
    guest.tap("c", display=display)
    guest.key("ctrl", False, display=display)


def recovery(image, out, accel, probe=False, version=VERSION):
    system = recovery_copy(image, out)
    with Guest(4, "serial", root=out, system_image=system, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait(f"OS VERSION: {version}", timeout=60)
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        shell = Console(guest)
        shell.command("cat /etc/version.jsonc", version)
        shell.command("false&", "[1] started")
        shell.status(0)
        shell.command("wait %1")
        shell.status(1)
        shell.command("true &", "[2] started")
        shell.command("false &", "[3] started")
        shell.command("wait")
        shell.status(1)
        shell.command("wait")
        shell.status(0)
        shell.command("sleep 90 &", "[4] started")
        shell.complete((("jo",), "tab"), "[4] Running sleep 90")
        shell.command("true &", "[5] started")
        shell.command("sleep 1")
        shell.command("jobs", "[5] Done (0) true")
        shell.command("fg %5")
        shell.status(0)
        shell.command("wait %5", "unknown job")
        shell.status(1)
        shell.command("cd / &", "background execution requires an external command")
        shell.status(2)
        shell.command("true && |", "expected a command at byte 8")
        shell.status(2)
        shell.command("alias stay='sleep 90'")
        shell.command("stay &", "[6] started")
        before = guest.text()
        console_text(guest, "fg %6\n")
        time.sleep(.25)
        assert guest.text().count(PROMPT) == before.count(PROMPT), guest.text()[-1000:]
        interrupt(guest)
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
        shell.status(130)
        shell.command("jobs", "[4] Running sleep 90")

        before = guest.text()
        console_text(guest, "cat /dev/klog-follow\n")
        # The real device has replayed its retained boot records and waits at EOF.
        replayed = "SPLASH complete: textual console active"
        guest.wait(replayed, count=before.count(replayed) + 1)
        assert guest.text().count(PROMPT) == before.count(PROMPT), guest.text()[-1000:]
        interrupt(guest)
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
        shell.status(130)
        shell.command("jobs", "[4] Running sleep 90")
        if probe:
            shell.command("/tests/job_probe", "M31C NATIVE JOB PROBE PASS")
            shell.status(0)
            print(f"{accel}: native blocked cat output, foreground input, exit races, session and lender teardown passed",
                  flush=True)
        print(f"{accel}: recovery job grammar, completion status, selection, and blocked log read passed",
              flush=True)


def terminals(image, out, accel, version=VERSION):
    with Guest(4, "desktop", root=out, system_image=image, graphics=True,
               accel=accel, ram=1024, debug_exit=False, extra_options=("-snapshot",)) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), version, 181)
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest)

        def launch():
            desktop.menu()
            desktop.click(25, desktop.app_y(0))

        def prompt(im, origin):
            return any(bar(im, origin, len(PROMPT), row, GRAY) for row in range(11))

        launch()
        desktop.see("a-initial", lambda im: prompt(im, A))
        desktop.move(550, 560)
        letters = normal_letters(guest, desktop, punctuation=":/._-[]()%$&")
        image = read_ppm(guest.capture("trained", display=1))
        row = next(row for row in range(11) if bar(image, A, len(PROMPT), row, GRAY))
        for i, char in enumerate("gultall"):
            letters[signature(image, A, i, row)] = char

        def rows(im, origin):
            return read_rows(im, letters, origin, 48, 11)

        def shown(origin, label, expected):
            return desktop.see(label, lambda im: prompt(im, origin) and
                               any(expected == row for row in rows(im, origin)))

        def command(origin, line, label, expected):
            type_text(guest, line + "\n")
            return shown(origin, label, expected)

        command(A, "sleep 90 &", "a-background-job", "[1] started")
        type_text(guest, "jo")
        desktop.key("tab")
        desktop.key("ret")
        shown(A, "a-list-job", "[1] Running sleep 90")
        type_text(guest, "cat /dev/klog-follow\n")
        desktop.see("a-cat-reading", lambda im: not prompt(im, A) and
                    any("SPLASH complete" in row for row in rows(im, A)))

        launch()
        desktop.see("b-initial", lambda im: prompt(im, (93, 121)))
        desktop.drag(149, 105, 674, 105)
        desktop.see("b-moved", lambda im: prompt(im, B))
        desktop.move(1150, 475)
        type_text(guest, "cat /dev/klog-follow\n")
        desktop.see("both-reading", lambda im: not prompt(im, A) and not prompt(im, B)
                    and any("SPLASH complete" in row for row in rows(im, B)))
        interrupt(guest, display=1)
        desktop.see("only-b-returned", lambda im: prompt(im, B) and not prompt(im, A))
        image = command(B, "echo $?", "b-interrupted-status", "130")
        assert not prompt(image, A)
        command(B, "false &", "b-background-job", "[1] started")
        type_text(guest, "wait %1\n")
        desktop.see("b-wait-returned", lambda im: prompt(im, B) and
                    any(row.endswith("wait %1") for row in rows(im, B)))
        command(B, "echo $?", "b-wait-status", "1")

        desktop.click(58, 50)
        desktop.move(550, 560)
        interrupt(guest, display=1)
        desktop.see("a-cat-returned", lambda im: prompt(im, A))
        command(A, "echo $?", "a-interrupted-status", "130")
        command(A, "jobs", "a-background-survived", "[1] Running sleep 90")
        type_text(guest, "fg %1\n")
        desktop.see("a-foreground-selected", lambda im: not prompt(im, A) and
                    any(row.endswith("fg %1") for row in rows(im, A)))
        interrupt(guest, display=1)
        desktop.see("a-fg-returned", lambda im: prompt(im, A))
        command(A, "echo $?", "a-fg-status", "130")
        print(f"{accel}: two production Terminals, foreground interruption, session isolation, jobs, fg and wait passed",
              flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--phase", choices=("all", "recovery", "terminal"), default="all")
    parser.add_argument("--version", default=VERSION)
    parser.add_argument("--probe", action="store_true", help="run /tests/job_probe in recovery")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    out = args.output.resolve()
    if args.phase != "terminal":
        recovery(args.image.resolve(), out, args.accel, args.probe, args.version)
    if args.phase != "recovery":
        terminals(args.image.resolve(), out, args.accel, args.version)


if __name__ == "__main__":
    main()
