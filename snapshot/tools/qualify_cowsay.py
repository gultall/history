#!/usr/bin/env python3
"""Exercise the installed cowsay and guest-authored templates."""

import argparse
from pathlib import Path

import gultall
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m19b import PROMPT
from qualify_m31b import Console, recovery_copy
from qualify_m31e import create_script


def qualify(guest, shell):
    shell.command("cowsay hello", "\n< hello >\n")
    shell.status(0)
    listing = shell.command("cowsay -l")
    for name in ("default", "otter", "pine"):
        assert f"\n{name}\n" in listing, listing
    shell.status(0)
    shell.command("cowsay -f pine hello", "/________\\")
    shell.status(0)
    shell.command("man --plain cowsay", "Create an animal")
    shell.status(0)
    shell.command("gultallsay hello", "shell: gultallsay: error -2")
    shell.status(127)

    shell.command("mkdir /tmp/animals")
    shell.status(0)
    create_script(
        guest, shell, "/tmp/animals/lynx.cow",
        '# Guest-authored lynx\n$the_cow = <<"ART";\n$thoughts ($eyes) $tongue\nART\n',
    )
    shell.command("cd /tmp")
    shell.command("cowsay -f ./animals/lynx.cow -e '^^' -T ' U' hello", "\n\\ (^^)  U\n")
    shell.status(0)
    listing = shell.command("COWPATH=/tmp/absent:/tmp/animals cowsay -l", "\nlynx\n")
    assert "\npine\n" in listing, listing
    shell.status(0)

    create_script(guest, shell, "/tmp/message", "one\nlongword\n")
    shell.command("cat /tmp/message | COWPATH=/tmp/animals cowsay -f lynx -W 4 >/tmp/result")
    shell.status(0)
    output = shell.command("cat /tmp/result")
    expected = " ______\n/ one  \\\n| long |\n\\ word /\n ------\n\\ (oo)   \n"
    assert output.partition("\n")[2].rpartition("\n")[0] == expected, output
    shell.command("COWPATH=/tmp/animals cowsay -f lynx.cow -n </tmp/message", "\n\\ longword /\n")
    shell.status(0)

    def enter_message():
        type_text(guest, "cowsay -f lynx\n")
        guest.wait("cowsay -f lynx\n")
        type_text(guest, "console input\n")
        guest.key("ctrl", True)
        guest.tap("d")
        guest.key("ctrl", False)

    shell.command("export COWPATH=/tmp/animals")
    output = shell.enter(enter_message)
    assert "\n< console input >\n" in output, output
    shell.status(0)

    create_script(guest, shell, "/tmp/animals/bad.cow", "$the_cow = <<EOC;\nunterminated\n")
    shell.command("cowsay -f bad fail >/tmp/out 2>/tmp/err")
    shell.status(1)
    shell.command("stat /tmp/out", "bytes=0")
    shell.command("cat /tmp/err", "unsupported or malformed cowfile")
    shell.command("cowsay -f absent hello", "cowsay: absent: error -2")
    shell.status(1)
    shell.command("cowsay -W 0 hello", "usage:")
    shell.status(2)
    shell.command("cowsay -e x hello", "usage:")
    shell.status(2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    image = recovery_copy(args.image.resolve(), out)
    with Guest(4, "cowsay", root=out, system_image=image, text_profile=True,
               accel=args.accel, ram=1024, debug_exit=False) as guest:
        guest.wait("init: starting console recovery shell", timeout=60)
        guest.wait(PROMPT)
        qualify(guest, Console(guest))
    print(f"{args.accel}: cowsay built-in and custom art, streams, fallback and errors PASS")


if __name__ == "__main__":
    main()
