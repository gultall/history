#!/usr/bin/env python3
"""Drive persistent history and interactive editing through native guests."""

import argparse
from pathlib import Path
import re
import subprocess

from check_framebuffer import read_ppm
from disk_layout import create_image, extract_partition, read_layout
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m18a import Desktop
from qualify_m19b import A, B, PROMPT, read_rows, signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m31b import Console, recovery_copy
from qualify_m31e import create_script
from qualify_m31g import chord

VERSION = "Milestone 31i"
HISTORY = ".gultall-history-v1"


def recovery(image, out, accel):
    image = recovery_copy(image, out)
    with Guest(4, "recovery", root=out, system_image=image, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        guest.wait(PROMPT)
        cli = Console(guest)
        cli.command("printenv HOME")
        cli.status(1)
        cli.command("echo search older", "\nsearch older\n")
        cli.complete(("up",), "\nsearch older\n")
        cli.command("echo search latest", "\nsearch latest\n")

        chord(guest, "r", 0)
        console_text(guest, "search")
        chord(guest, "r", 0)
        guest.tap("ret")
        chord(guest, "left", 0)
        console_text(guest, "re")
        guest.tap("home")
        console_text(guest, "x")
        guest.tap("backspace")
        guest.tap("end")
        console_text(guest, "!")
        assert "\nsearch reolder!\n" in cli.enter(lambda: guest.tap("ret"))

        cli.command("false")
        console_text(guest, "echo draft")
        assert "^C" in cli.enter(lambda: chord(guest, "c", 0))
        cli.status(1)

        def continuation(line):
            before = guest.text()
            console_text(guest, line + "\n")
            guest.wait("\n> ", count=before.count("\n> ") + 1)
            output = guest.text()[len(before):]
            assert PROMPT not in output, output
            return output

        assert "\nline one\n" not in continuation("echo 'line one")
        cli.command("line two'", "\nline one\nline two\n")
        continuation("echo joined\\")
        cli.command("word", "\njoinedword\n")
        cli.command("RAIN=short RAINBOW=violet")
        continuation('echo "$RAIN\\')
        cli.command('BOW"', "\nviolet\n")
        continuation("BRO\\")
        cli.command("OK=flowing")
        cli.command('echo "$BROOK"', "\nflowing\n")
        cli.command("alias forecast='echo sunny'")
        continuation("fore\\")
        cli.command("cast", "\nsunny\n")
        continuation("alias joinedbody='echo bo\\")
        cli.command("dy'")
        cli.command("joinedbody", "\nbody\n")
        cli.command("alias forecast='echo \"$RAINBOW\"'")
        cli.command("forecast", "\nviolet\n")
        continuation("alias forecast='echo \"$RAIN\\")
        cli.command("BOW\"'")
        cli.command("forecast", "\nviolet\n")
        cli.command("forecast | cat", "\nviolet\n")
        cli.command('echo "$(forecast)"', "\nviolet\n")
        continuation("alias forecast='echo unexpected |\\")
        cli.command("| echo unexpected'", "usage: alias")
        cli.command("forecast", "\nviolet\n")

        create_script(guest, cli, "/tmp/alias-lines",
                      "alias oneline='echo scriptalias' # comment\noneline\n"
                      "alias split='echo notjoined\\\nbody'\nsplit\n")
        output = cli.command("shell /tmp/alias-lines", "\nscriptalias\n")
        assert "shell: /tmp/alias-lines:3:" in output, output
        assert "\nnotjoinedbody\n" not in output, output
        cli.status(2)
        continuation("false |\\")
        cli.command("| echo alternative", "\nalternative\n")
        continuation('echo "$\\')
        cli.command('(echo joinedcapture)"', "\njoinedcapture\n")
        assert "\nwaiting\n" not in continuation("echo waiting |")
        cli.command("cat", "\nwaiting\n")
        continuation("echo canceled |")
        cli.enter(lambda: guest.tap("esc"))
        continuation("echo 'canceled")
        cli.enter(lambda: chord(guest, "c", 0))
        cli.command("echo still here", "\nstill here\n")

        before = guest.text()
        console_text(guest, "cat /dev/klog-follow\n")
        token = "SPLASH complete: textual console active"
        guest.wait(token, count=before.count(token) + 1)
        cli.enter(lambda: chord(guest, "c", 0))
        cli.status(130)
        cli.command("HOME=/etc shell",
                    "persistent history (session recall remains available): error -30")
        cli.command("echo memoryfallback", "\nmemoryfallback\n")
        cli.complete(("up",), "\nmemoryfallback\n")
        print(f"{accel}: recovery with absent/read-only storage, search/edit, continuations and foreground Ctrl+C PASS",
              flush=True)


def debugfs(volume, command):
    return subprocess.check_output(["debugfs", "-R", command, volume], stderr=subprocess.PIPE)


def fixture(image, out):
    with image.open("rb") as stream:
        layout = read_layout(stream)
    volumes = [(part.kind, part.identity, part.name,
                extract_partition(image, part, out / f"volume-{i}.part"))
               for i, part in enumerate(layout.parts)]
    data = volumes[2][3]
    assert b"Mode:  0700" in debugfs(data, "stat /home/root")
    folder = f"/home/other/{HISTORY}"
    seed = out / "seed"
    seed.write_bytes(b"\x0b\0\0\0echo seeded")
    incomplete = out / "incomplete"
    incomplete.write_bytes(b"\x10\0\0\0echo torn")
    batch = out / "profile.debugfs"
    batch.write_text("mkdir /home/other\nset_inode_field /home/other mode 040700\n"
                     f"mkdir {folder}\n" +
                     "".join(f"write {seed} {folder}/{i:016x}\n"
                             for i in range(1, 128) if i != 2) +
                     f"write {incomplete} {folder}/0000000000000080\n"
                     f"symlink {folder}/0000000000000002 /missing-old\n"
                     f"mkdir {folder}/0000000000000081\n"
                     f"symlink {folder}/0000000000000082 /missing-next\n")
    subprocess.run(["debugfs", "-w", "-f", batch, data], capture_output=True, check=True)
    assert b"Mode:  0700" in debugfs(data, "stat /home/other")
    check_foreign_slots(data)
    return create_image(out / "profiles.img", layout.identity, volumes), layout.parts[2]


def check_foreign_slots(data):
    folder = f"/home/other/{HISTORY}"
    for slot, kind in (
        (2, b'Fast link dest: "/missing-old"'),
        (129, b"Type: directory"),
        (130, b'Fast link dest: "/missing-next"'),
    ):
        info = debugfs(data, f"stat {folder}/{slot:016x}")
        assert kind in info, info


def terminals(image, out, accel, restarted=False):
    name = "restart" if restarted else "two-terminals"
    with Guest(4, name, root=out, system_image=image, graphics=True,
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
        letters = normal_letters(guest, desktop, punctuation=":/._-[]()%$&|>^!+=")
        im = read_ppm(guest.capture("trained", display=1))
        row = next(row for row in range(11) if bar(im, A, len(PROMPT), row, GRAY))
        for col, char in enumerate("gultall"):
            letters[signature(im, A, col, row)] = char

        def rows(im, origin):
            return read_rows(im, letters, origin, 48, 11)

        def shown(label, expected, origin=A, *, ready=True):
            return desktop.see(label, lambda im: (not ready or prompt(im, origin))
                               and expected in rows(im, origin))

        def command(label, line, expected, origin=A):
            type_text(guest, line + "\n")
            return shown(label, expected, origin)

        def search(query):
            chord(guest, "r", 1)
            type_text(guest, query)

        def accept():
            desktop.key("ret")
            desktop.key("ret")

        if restarted:
            search("entryalpha")
            accept()
            shown("a-retained-after-restart", "entryalpha")
            search("entrybeta")
            accept()
            shown("b-retained-after-restart", "entrybeta")
            search("graphical")
            accept()
            shown("multiline-recalled-after-restart", "multiline")
            search("privateprofile")
            desktop.see("owner-no-private-match", lambda im:
                        any("no match" in row for row in rows(im, A)))
            desktop.key("esc")
            command("other-reopened", "HOME=/home/other shell", PROMPT.rstrip())
            search("privateprofile")
            accept()
            shown("other-retained-after-restart", "privateprofile!")
            print(f"{accel}: both Terminal entries survived restart and profiles remained separate",
                  flush=True)
            return

        command("search-old", "echo search older", "search older")
        command("search-new", "echo search latest", "search latest")
        search("search")
        chord(guest, "r", 1)
        desktop.key("ret")
        chord(guest, "left", 1)
        type_text(guest, "re")
        desktop.key("home")
        type_text(guest, "x")
        desktop.key("backspace")
        desktop.key("end")
        type_text(guest, "!\n")
        shown("older-edited", "search reolder!")

        type_text(guest, "echo graphical draft")
        chord(guest, "c", 1)
        shown("draft-cleared", PROMPT.rstrip())
        command("after-clear", "echo clean", "clean")
        type_text(guest, "echo 'graphical\n")
        shown("quote-continuation", ">", ready=False)
        command("quote-completed", "multiline'", "multiline")
        type_text(guest, "echo joined\\\n")
        shown("joined-continuation", ">", ready=False)
        command("joined-completed", "record", "joinedrecord")
        type_text(guest, "echo canceled |\n")
        shown("pipe-continuation", ">", ready=False)
        desktop.key("esc")
        shown("pipe-canceled", PROMPT.rstrip())
        command("after-cancel", "echo resumed", "resumed")

        type_text(guest, "clear\n")
        shown("before-cat", PROMPT.rstrip())
        type_text(guest, "cat /dev/klog-follow\n")
        desktop.see("cat-active", lambda im: not prompt(im, A) and
                    any("SPLASH complete" in row for row in rows(im, A)))
        chord(guest, "c", 1)
        shown("cat-interrupted", PROMPT.rstrip())
        command("interrupt-status", "echo $?", "130")

        launch()
        desktop.see("b-initial", lambda im: prompt(im, (93, 121)))
        desktop.drag(149, 105, 674, 105)
        desktop.see("b-moved", lambda im: prompt(im, B))
        desktop.click(58, 50)
        desktop.move(550, 560)
        command("profile-a-entry", "echo entryalpha", "entryalpha")
        desktop.click(650, 105)
        desktop.move(1150, 475)
        command("profile-b-entry", "echo entrybeta", "entrybeta", B)

        # The HOME supplied at the new shell's entry selects another prepared
        # profile. A partially written file in that profile must stay hidden.
        command("other-profile", "HOME=/home/other shell", PROMPT.rstrip(), B)
        search("echo torn")
        desktop.see("incomplete-record-skipped", lambda im:
                    any("no match" in row for row in rows(im, B)))
        desktop.key("esc")
        search("seeded")
        accept()
        shown("other-existing-history", "seeded", B)
        command("other-home-changed", "export HOME=/home/root", PROMPT.rstrip(), B)
        command("other-entry", "echo privateprofile", "privateprofile", B)
        desktop.key("up")
        desktop.key("end")
        type_text(guest, "!\n")
        shown("other-recall-after-collision", "privateprofile!", B)
        print(f"{accel}: graphical editing, fallback from incomplete record, job interrupt and concurrent sessions PASS",
              flush=True)


def persistence(image, out, accel):
    image, data_part = fixture(image, out)
    terminals(image, out, accel)
    data = extract_partition(image, data_part, out / "history-readback.part")
    check_foreign_slots(data)
    root = debugfs(data, f"ls -p /home/root/{HISTORY}")
    other = debugfs(data, f"ls -p /home/other/{HISTORY}")

    def names(listing):
        return re.findall(rb"^/\d+/100[0-7]+/\d+/\d+/([0-9a-f]{16})/",
                          listing, re.MULTILINE)

    assert len(names(other)) == 126 and b"0000000000000001" not in names(other), other

    def entries(home, listing):
        return {debugfs(data, f"cat /home/{home}/{HISTORY}/{name.decode()}")[4:]
                for name in names(listing)}

    root = entries("root", root)
    other = entries("other", other)
    assert {b"echo entryalpha", b"echo entrybeta", b"echo 'graphical\nmultiline'",
            b"echo joined\\\nrecord"} <= root
    assert {b"echo privateprofile", b"echo privateprofile!"} <= other
    assert b"echo privateprofile" not in root
    assert b"echo entryalpha" not in other and b"echo entrybeta" not in other
    terminals(image, out, accel, restarted=True)
    print(f"{accel}: on-disk record retention and exact multiline bytes PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--phase", choices=("all", "recovery", "terminal"), default="all")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.phase in ("all", "recovery"):
        recovery(args.image.resolve(), out, args.accel)
    if args.phase in ("all", "terminal"):
        persistence(args.image.resolve(), out, args.accel)


if __name__ == "__main__":
    main()
