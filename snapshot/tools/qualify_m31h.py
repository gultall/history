#!/usr/bin/env python3
"""Exercise pathname expansion, substitution, and stderr in a production guest."""

import argparse
from pathlib import Path
import time

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m31b import Console, recovery_copy
from qualify_m31e import create_script
from qualify_m31g import chord

VERSION = "Milestone 31h"
PROBE = "/tests/stream_probe"


def recovery(image, out, accel):
    image = recovery_copy(image, out)
    with Guest(4, "recovery", root=out, system_image=image, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        guest.wait(PROMPT)
        shell = Console(guest)
        cmd = shell.command

        cmd("mkdir /tmp/g /tmp/g/sub /tmp/g/sub/deep")
        cmd("cd /tmp/g")
        for filename in ("z.c", "a space.c", ".hidden.c", "b.c", "literal*", "sub/f.c", "sub/deep/d.c"):
            cmd(f"write '{filename}' x")
        cmd(f"{PROBE} args *.c", "\n<a space.c>\n<b.c>\n<z.c>\n")
        cmd(f"{PROBE} args [a-b]*.c ?.c .*.c", "\n<a space.c>\n<b.c>\n<b.c>\n<z.c>\n<.hidden.c>\n")
        cmd(f"{PROBE} args ./*/*.c */*/?.c s*/ /tmp/g//[bz].c",
            "\n<./sub/f.c>\n<sub/deep/d.c>\n<sub/>\n</tmp/g//b.c>\n</tmp/g//z.c>\n")
        cmd(f"""{PROBE} args missing* "*.c" literal\\* literal'*' 'a 'sp*.c '[abc'""",
            "\n<missing*>\n<*.c>\n<literal*>\n<literal*>\n<a space.c>\n<[abc>\n")
        cmd("P='?.c'")
        cmd(f'{PROBE} args $P "$P"', "\n<b.c>\n<z.c>\n<?.c>\n")
        cmd("remount-root", "writable until reboot")
        shell.status(0)
        cmd("ln -s m31h-loop /m31h-loop")
        shell.status(0)
        cmd("echo /m31h-loop/*", "error -40")
        shell.status(1)

        cmd(f'{PROBE} args "pre$(echo two words)post" $(echo two words)',
            "\n<pretwo wordspost>\n<two>\n<words>\n")
        cmd(f'{PROBE} args "$(echo "$(echo nested)")" "$(echo \'a)b\')" "$()" $()',
            "\n<nested>\n<a)b>\n<>\n")
        cmd(f'{PROBE} args "$(cat)"', "\n<>\n")
        cmd(f'{PROBE} args "$( {PROBE} both )"', "\nerr\n<out>\n")
        cmd(f'echo "$( {PROBE} many )" | wc -c', "\n5121 -\n")
        cmd(f'{PROBE} args "$( {PROBE} nul )"', "command substitution: error -22")
        shell.status(1)
        cmd('echo "$(m31h-missing)"', "command substitution exited with status 127")
        shell.status(127)
        cmd('echo "$(exit 37)" || echo recovered', "\nrecovered\n")
        cmd('true || echo "$(m31h-missing)"')
        shell.status(0)
        cmd('echo "$(echo incomplete"', "unclosed command substitution")
        shell.status(2)

        cmd("alias take=echo")
        cmd("LOCAL='local value'")
        cmd(f"""{PROBE} args "$(take "$LOCAL")" "$(cd / && pwd)" "$(pwd)" """,
            "\n<local value>\n</>\n</tmp/g>\n")
        create_script(guest, shell, "/tmp/capture-script",
                      'VALUE="$(echo "$1")"\n'
                      f'{PROBE} args "$VALUE" "$(echo "$#")"\n'
                      'false\n'
                      f'{PROBE} args "$(echo "$?")"\n')
        cmd("shell /tmp/capture-script 'script argument'",
            "\n<script argument>\n<1>\n<1>\n")
        shell.status(0)

        for directory in ("/tmp/g", ""):
            base = f"{directory}/m31h"
            cmd(f"{PROBE} append-probe /tmp {base}-native", "M31H native files PASS")
            shell.status(0)
            cmd(f"echo stale >{base}-err")
            cmd(f"{PROBE} both 2>{base}-err|cat >{base}-out")
            shell.status(0)
            cmd(f"{PROBE} both 2>>{base}-err|cat")
            shell.status(0)
            cmd(f"cat {base}-out {base}-err", "\nout\nerr\nerr\n")
            cmd(f"{PROBE} both 2>>{base}-created 2>{base}-last >{base}-out")
            shell.status(0)
            cmd(f"wc -c {base}-created", f"\n0 {base}-created\n")
            cmd(f"cat {base}-out {base}-last", "\nout\nerr\n")
        cmd(f"{PROBE} both 2>/tmp/g", "shell: redirection: /tmp/g: error -21")
        shell.status(1)
        cmd(f"{PROBE} both 2>*.c", "redirection requires one nonempty path")
        shell.status(2)

        console_text(guest, f'echo "$({PROBE} relay /tmp/capture-gate)"\n')
        guest.wait("relay ready\n")
        shell.enter(lambda: chord(guest, "z", 0))
        shell.status(148)
        cmd("jobs", f"Stopped {PROBE} relay /tmp/capture-gate")
        console_text(guest, "fg\n")
        time.sleep(.35)
        shell.enter(lambda: chord(guest, "c", 0))
        shell.status(130)

        cmd(PROBE, "M31D native streams PASS")
        shell.status(0)
        print(f"{accel}: recovery globbing, capture, stream separation, failures and job control PASS", flush=True)


def terminal(image, out, accel):
    with Guest(4, "desktop", root=out, system_image=image, graphics=True,
               accel=accel, ram=1024, debug_exit=False, extra_options=("-snapshot",)) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), VERSION, 181)
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        desktop.see("terminal-open", lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        desktop.move(720, 450)
        letters = normal_letters(guest, desktop, punctuation=":/._-[]()%$&|*?<>")

        def cmd(label, command, expected):
            type_text(guest, "clear\n")
            desktop.see(label + "-ready", lambda im: bar(im, A, len(PROMPT), 1, GRAY))
            type_text(guest, command + "\n")
            desktop.see(label, lambda im: expected in read_rows(im, letters, A, 48, 11))

        cmd("capture-terminal", 'echo "$(echo terminal value)"', "terminal value")
        cmd("setup-terminal", 'write "/tmp/a file.m31h" yes && echo ready', "ready")
        cmd("glob-terminal", "cat /tmp/*.m31h", "yes")
        cmd("redirect-terminal", 'cat "/tmp/a file.m31h" /tmp/m31h-absent 2>/tmp/stderr | cat', "yes")
        cmd("stderr-terminal", "cat /tmp/stderr", "cat: /tmp/m31h-absent: error -2")
        print(f"{accel}: production splash pixels and Terminal globbing, capture and stderr PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--phase", choices=("recovery", "terminal", "all"), default="all")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.phase in ("all", "recovery"):
        recovery(args.image.resolve(), out, args.accel)
    if args.phase in ("all", "terminal"):
        terminal(args.image.resolve(), out, args.accel)


if __name__ == "__main__":
    main()
