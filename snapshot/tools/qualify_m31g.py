#!/usr/bin/env python3
"""Exercise M31g job suspension through recovery and the graphical Terminal."""

import argparse
from pathlib import Path
import time

from check_framebuffer import read_ppm
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m18a import DESKTOP, Desktop
from qualify_m19b import A, B, PROMPT, read_rows, signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m31b import Console, recovery_copy

VERSION = "Milestone 31g"
READY = ("writer ready", "relay ready", "reader ready")
DONE = ("writer done", "relay done", "reader done")


def chord(guest, key, display):
    guest.key("ctrl", True, display=display)
    guest.tap(key, display=display)
    guest.key("ctrl", False, display=display)


def pipeline(gate):
    probe = "/tests/stream_probe"
    return f"{probe} source | {probe} relay {gate} | {probe} sink"


def replacement_loan(guest, cli):
    console_text(guest, "/tests/job_probe reloan\n")
    guest.wait("RELOAN accepted\n")
    guest.wait("RELOAN lender waiting\n")
    chord(guest, "z", 0)
    guest.wait("RELOAN lender input\n")
    guest.wait("RELOAN background\n")
    guest.tap("b", display=0)
    guest.wait("RELOAN foreground\n")
    guest.tap("f", display=0)
    guest.wait("RELOAN second stop ready\n")
    chord(guest, "z", 0)
    guest.wait("RELOAN resumed again\n")
    guest.tap("g", display=0)
    guest.wait("RELOAN released again\n")
    guest.wait("RELOAN renewed input\n")
    output = cli.enter(lambda: guest.tap("h", display=0))
    assert "RELOAN NATIVE JOB PROBE PASS" in output, output
    cli.status(0)


def recovery(image, out, accel):
    system = recovery_copy(image, out)
    with Guest(4, "recovery", root=out, system_image=system, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        guest.wait(PROMPT)
        cli = Console(guest)

        console_text(guest, "cat\n")
        time.sleep(.25)
        cli.enter(lambda: chord(guest, "z", 0))
        cli.status(148)
        cli.command("jobs", "[1] Stopped cat")
        cli.command("wait %1")
        cli.status(148)
        console_text(guest, "fg %1\n")
        time.sleep(.25)
        console_text(guest, "console after fg\n")
        guest.wait("console after fg\n")
        cli.enter(lambda: chord(guest, "d", 0))
        cli.status(0)

        gate = "/tmp/stop-go"
        console_text(guest, pipeline(gate) + "\n")
        for line in READY:
            guest.wait(line)
        cli.enter(lambda: chord(guest, "z", 0))
        cli.command("jobs", "[2] Stopped")
        cli.command(f"write {gate} go")
        time.sleep(.25)
        assert not any(line in guest.text() for line in DONE), guest.text()[-1500:]
        cli.command("bg %2")
        for line in DONE:
            guest.wait(line)
        cli.command("wait %2")
        cli.status(37)

        console_text(guest, "cat\n")
        time.sleep(.25)
        cli.enter(lambda: chord(guest, "z", 0))
        cli.command("bg %3")
        cli.command("wait %3")
        cli.status(1)

        cli.command("/tests/job_probe", "M31C NATIVE JOB PROBE PASS")
        cli.status(0)
        cli.command("/tests/stream_probe", "M31D native streams PASS")
        cli.status(0)
        replacement_loan(guest, cli)
        print(f"{accel}: recovery resume, blocked pipeline, exit status, native teardown and reloan passed",
              flush=True)


def terminal(image, out, accel):
    with Guest(4, "desktop", root=out, system_image=image, graphics=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), VERSION, 181)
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
        letters = normal_letters(guest, desktop, punctuation=":/._-[]()%$&|")
        im = read_ppm(guest.capture("trained", display=1))
        row = next(row for row in range(11) if bar(im, A, len(PROMPT), row, GRAY))
        for col, char in enumerate("gultall"):
            letters[signature(im, A, col, row)] = char

        def rows(im, origin):
            return read_rows(im, letters, origin, 48, 11)

        def contains(im, origin, *expected):
            lines = rows(im, origin)
            return all(any(word in line for line in lines) for word in expected)

        def command(origin, line, label, *expected):
            type_text(guest, line + "\n")
            return desktop.see(label, lambda im: prompt(im, origin) and
                               contains(im, origin, *expected))

        type_text(guest, "cat\n")
        desktop.see("a-reading", lambda im: not prompt(im, A) and contains(im, A, "cat"))
        chord(guest, "z", 1)
        desktop.see("a-stopped-cat", lambda im: prompt(im, A) and contains(im, A, "[1] Stopped"))
        command(A, "jobs", "a-jobs-cat", "[1] Stopped cat")
        type_text(guest, "fg %1\n")
        desktop.see("a-foreground-cat", lambda im: not prompt(im, A) and contains(im, A, "fg %1"))
        type_text(guest, "read after fg\n")
        desktop.see("a-cat-output", lambda im: contains(im, A, "read after fg"))
        chord(guest, "d", 1)
        desktop.see("a-cat-returned", lambda im: prompt(im, A))
        command(A, "echo $?", "a-cat-status", "0")

        gate = "/tmp/stop-go"
        type_text(guest, pipeline(gate) + "\n")
        desktop.see("a-pipeline-blocked", lambda im: not prompt(im, A) and contains(im, A, *READY))

        launch()
        desktop.see("b-initial", lambda im: prompt(im, (93, 121)))
        desktop.drag(149, 105, 674, 105)
        desktop.see("b-moved", lambda im: prompt(im, B))
        desktop.move(1150, 475)
        type_text(guest, "sleep 7 && echo other continued\n")
        desktop.see("b-running-before-stop", lambda im: not prompt(im, B) and
                    contains(im, B, "sleep 7"))
        desktop.click(58, 50)
        desktop.move(550, 560)
        chord(guest, "z", 1)
        desktop.see("a-pipeline-stopped", lambda im: prompt(im, A) and
                    contains(im, A, "[2] Stopped") and not prompt(im, B))
        desktop.see("b-completed-during-stop", lambda im: prompt(im, A) and
                    {PROMPT.rstrip(), "other continued"}.issubset(rows(im, B)))
        desktop.click(650, 105)
        desktop.move(1150, 475)
        command(B, f"write {gate} go", "b-open-gate", "write")
        type_text(guest, f"cat {gate}\n")
        im = desktop.see("b-file-read", lambda im: prompt(im, B) and "go" in rows(im, B))
        assert not any(contains(im, A, line) for line in DONE), rows(im, A)

        desktop.click(58, 50)
        desktop.move(550, 560)
        command(A, "fg %2", "a-pipeline-completed", *DONE)
        command(A, "echo $?", "a-pipeline-status", "37")
        type_text(guest, pipeline("/tmp/stop-close") + "\n")
        desktop.see("a-pipeline-close-ready", lambda im: not prompt(im, A) and contains(im, A, *READY))
        chord(guest, "z", 1)
        desktop.see("a-pipeline-close-stopped", lambda im: prompt(im, A) and
                    contains(im, A, "[3] Stopped"))
        desktop.click(536, 50)
        desktop.check("a-window-closed", (48, 75, DESKTOP))
        command(B, "echo still running", "b-survives-close", "still running")
        print(f"{accel}: Terminal resume, blocked pipeline, session isolation and window close passed",
              flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--phase", choices=("all", "recovery", "terminal", "splash"), default="all")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    image = args.image.resolve()
    if args.phase in ("all", "recovery"):
        recovery(image, out, args.accel)
    if args.phase in ("all", "terminal"):
        terminal(image, out, args.accel)
    if args.phase == "splash":
        with Guest(4, "splash", root=out, system_image=image, graphics=True,
                   accel=args.accel, ram=1024, debug_exit=False) as guest:
            guest.wait("BOOT 1: kernel entry", timeout=60)
            label_pixels(guest.capture("version", display=0), VERSION, 181)
            guest.wait(f"OS VERSION: {VERSION}")
        print(f"{args.accel}: production M31g splash pixels and version marker passed", flush=True)


if __name__ == "__main__":
    main()
