#!/usr/bin/env python3
"""Verify stdout append through the native Terminal on ramfs and ext4."""

import argparse
from pathlib import Path
import shutil
import subprocess

from m36_launcher import launcher
import gultall
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import wait_file
from qualify_m43a import terminal_ready

HOME = "/home/user"
SCRIPT = r"""echo -n :second >> "$1" || exit 10
echo -n first:second > "$2.expected" || exit 11
cmp "$2.expected" "$1" || exit 12
cat "$1" /tmp/shell-append-missing >> "$2.stdout" 2>> "$2.stderr" && exit 13
echo "$?" > "$2.status"
echo 1 > "$2.status-expected"
cmp "$2.status" "$2.status-expected" || exit 14
cmp "$2.stdout" "$2.expected" || exit 15
echo 'cat: /tmp/shell-append-missing: error -2: No such file or directory' > "$2.expected"
cmp "$2.stderr" "$2.expected" || exit 16
false && echo wrong >> "$1"
echo -n first:second > "$2.expected"
cmp "$1" "$2.expected" || exit 17
echo -n new > "$1" || exit 18
echo -n new > "$2.expected"
cmp "$1" "$2.expected" || exit 19
echo '>>' \>\> > "$2.literal"
echo '>> >>' > "$2.expected"
cmp "$2.literal" "$2.expected" || exit 20
shell -c 'echo wrong >>/etc/version.jsonc' > "$2.denied-out" 2> "$2.denied-err"
echo "$?" > "$2.status"
cmp "$2.status" "$2.status-expected" || exit 21
echo -n > "$2.expected"
cmp "$2.denied-out" "$2.expected" || exit 22
echo 2 > "$2.status-expected"
shell -c 'echo wrong >>' 2> "$2.missing-err"
echo "$?" > "$2.status"
cmp "$2.status" "$2.status-expected" || exit 23
shell -c 'echo wrong >> ""' 2> "$2.empty-err"
echo "$?" > "$2.status"
cmp "$2.status" "$2.status-expected" || exit 24
"""


def seed_script(disk, out):
    partition = layout(disk).parts[-1]
    data = data_snapshot(disk, out, "append-fixture.ext4")
    source, acl, commands = (out / name for name in ("append-script", "append.acl", "seed.debugfs"))
    source.write_text(SCRIPT)
    acl.write_bytes(gultall.acl_value(False, 0o644))
    target = f"{HOME}/shell-append-script"
    commands.write_text(
        f'write "{source}" {target}\nea_set -f "{acl}" {target} trusted.gultall.acl\n'
    )
    subprocess.run(["debugfs", "-w", "-f", commands, data], check=True, capture_output=True)
    replace_partition(disk, partition, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = out / "boot.img"
    shutil.copyfile(args.image, disk)
    seed_script(disk, out)

    with boot(disk, out, "terminal", args.accel) as guest:
        guest.wait("init: automatic login admitted account=1000", timeout=60)
        screen = launcher(guest)
        close_welcome(guest, screen, "owner-welcome")
        screen.menu()
        command(guest, "terminal")
        terminal_ready(screen, "shell-append-terminal")
        for tag, directory in (("ramfs", "/tmp"), ("ext4", HOME)):
            log = f"{directory}/shell-append log"
            base = f"{directory}/shell-append"
            flag = f"{HOME}/shell-append-{tag}-status"
            command(guest, f"echo -n first >>'{log}' && shell ~/shell-append-script '{log}' '{base}' "
                           f"&& echo 0 >'{flag}' || echo $? >'{flag}'")
            wait_file(guest, disk, out, flag, b"0\n")
            print(f"{tag}: SHELL-006 PASS", flush=True)


if __name__ == "__main__":
    main()
