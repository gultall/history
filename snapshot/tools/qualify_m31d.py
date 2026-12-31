#!/usr/bin/env python3
"""Qualify native pipes, redirection and job lifetime in both shell entry points."""
import argparse
from pathlib import Path
import time

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, read_rows, signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m31b import Console, recovery_copy
from qualify_m31c import interrupt

VERSION = "Milestone 31d"


def recovery(image, directory, accel):
    system = recovery_copy(image, directory)
    with Guest(4, "recovery", root=directory, system_image=system, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        shell = Console(guest)
        shell.command("/tests/stream_probe", "M31D native streams PASS")
        shell.status(0)
        shell.command("echo 'piped text'|cat|cat", "\npiped text\n")
        shell.status(0)
        shell.command("echo good>/tmp/good")
        shell.command("echo 'longer old contents'>/tmp/result")
        data = shell.command("cat /tmp/good /tmp/missing >/tmp/result", "cat: /tmp/missing: error -2")
        assert "\ngood\n" not in data
        shell.status(1)
        shell.command("cmp /tmp/good /tmp/result")
        shell.status(0)
        shell.command("cat </tmp/result", "\ngood\n")
        data = shell.command("cat /tmp/good /tmp/missing|cat>/tmp/piped", "cat: /tmp/missing: error -2")
        assert "\ngood\n" not in data
        shell.status(0)
        shell.command("cmp /tmp/good /tmp/piped")
        shell.status(0)
        shell.command("wc -c </tmp/piped", "\n5 -\n")
        shell.command("cat /bin/cat|cat >/tmp/binary")
        shell.command("cmp /bin/cat /tmp/binary")
        shell.status(0)
        shell.command("alias show='cat'")
        shell.command("echo aliased|show", "\naliased\n")
        shell.command("alias reviewcounter='wc -c'")
        shell.complete([("echo abc|reviewc",), "tab"], "\n4 -\n")
        shell.status(0)
        shell.complete([("cat </tmp/res",), "tab"], "\ngood\n")
        shell.status(0)
        shell.complete([("PATH=/tmp /bin/echo ready|</tmp/result PATH=/bin ca",), "tab"], "\ngood\n")
        shell.status(0)
        shell.command("man --plain cat >/tmp/manual")
        shell.status(0)
        shell.command("grep -F SYNOPSIS /tmp/manual", "SYNOPSIS")
        shell.status(0)
        output = shell.command("man --plain /missing >/tmp/manual-error", "man: cannot open executable")
        assert "SYNOPSIS" not in output
        shell.status(1)
        shell.command("wc -c /tmp/manual-error", "\n0 /tmp/manual-error\n")
        shell.status(0)
        shell.command("VALUE=child printenv VALUE|cat", "\nchild\n")
        shell.command("echo a | | cat", "requires an external command")
        shell.status(2)
        shell.command("echo a >", "expected a redirection operand")
        shell.status(2)
        shell.command("cat </tmp/missing", "shell: redirection")
        shell.status(1)
        shell.command("cat --invalid|cat >/tmp/usage", "usage: cat:")
        shell.command("echo -n ''>/tmp/empty")
        shell.command("cmp /tmp/empty /tmp/usage")
        shell.status(0)
        for line, status in (("false|true", 0), ("true|false", 1),
                             ("sleep 1|false", 1), ("false|sleep 1", 0)):
            shell.command(line)
            shell.status(status)
        shell.command("sleep 1|false &", "[1] started")
        shell.command("wait %1")
        shell.status(1)
        before = guest.text().count(" $ ")
        console_text(guest, "cat /dev/klog-follow|cat\n")
        time.sleep(.5)
        assert guest.text().count(" $ ") == before
        interrupt(guest)
        guest.wait(" $ ", count=before + 1)
        shell.status(130)
        shell.command("cat /bin/cat|head -n 0")
        shell.status(0)
        shell.command("sleep 90|cat &", "[2] started")
        before = guest.text().count(" $ ")
        console_text(guest, "fg %2\n")
        time.sleep(.5)
        assert guest.text().count(" $ ") == before
        interrupt(guest)
        guest.wait(" $ ", count=before + 1)
        shell.status(130)
        shell.command("echo returned|cat", "\nreturned\n")
        shell.command("echo filter|grep -F filter", "\nfilter\n")
        before = guest.text().count(" $ ")
        console_text(guest, "cat|cat\n")
        time.sleep(.5)
        assert guest.text().count(" $ ") == before
        console_text(guest, "keyboard input\n")
        guest.wait("keyboard input")
        guest.key("ctrl", True)
        guest.tap("d")
        guest.key("ctrl", False)
        guest.wait(" $ ", count=before + 1)
        shell.status(0)
        print(f"{accel}: recovery streams, byte comparison, statuses, and cancellation PASS", flush=True)


def terminal(image, directory, accel):
    with Guest(4, "desktop", root=directory, system_image=image, graphics=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), VERSION, 181)
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        desktop.see("initial", lambda image: any(bar(image, A, len(PROMPT), row, GRAY) for row in range(11)))
        desktop.move(550, 560)
        letters = normal_letters(guest, desktop, punctuation=":/._-[]()%$&")
        image = read_ppm(guest.capture("trained", display=1))
        row = next(row for row in range(11) if bar(image, A, len(PROMPT), row, GRAY))
        for col, char in enumerate("gultall"):
            letters[signature(image, A, col, row)] = char

        def shown(label, expected):
            desktop.see(label, lambda image: expected in read_rows(image, letters, A, 48, 11))

        type_text(guest, "alias reviewcounter=cat\necho completed|reviewc")
        guest.tap("tab", display=1)
        type_text(guest, "\n")
        shown("terminal-completion", "completed")
        type_text(guest, "echo something|cat >/tmp/pipe\ncat </tmp/pipe\n")
        shown("terminal-readback", "something")
        type_text(guest, "cat /dev/klog-follow|cat\n")
        desktop.see("terminal-blocked", lambda image:
                    any("SPLASH complete" in row for row in read_rows(image, letters, A, 48, 11))
                    and not any(bar(image, A, len(PROMPT), row, GRAY) for row in range(11)))
        interrupt(guest, 1)
        desktop.see("terminal-prompt-restored", lambda image: any(bar(image, A, len(PROMPT), row, GRAY) for row in range(11)))
        type_text(guest, "echo $?\n")
        shown("terminal-interrupted", "130")
        print(f"{accel}: rendered splash version and Terminal pipeline cancellation PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--phase", choices=("all", "recovery", "terminal"), default="all")
    args = parser.parse_args()
    directory = args.output.resolve()
    directory.mkdir(parents=True, exist_ok=True)
    if args.phase != "terminal":
        recovery(args.image.resolve(), directory, args.accel)
    if args.phase != "recovery":
        terminal(args.image.resolve(), directory, args.accel)


if __name__ == "__main__":
    main()
