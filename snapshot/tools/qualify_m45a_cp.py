#!/usr/bin/env python3
"""Check recursive cp identity, links and quarantine on disposable native ext4."""

import argparse
from pathlib import Path
import shutil
import subprocess

import disk_layout
from qualify_m30a import layout
from qualify_m34a import replace_partition

from qualify_m34d import boot
from qualify_m39a import read_file, wait_file
from qualify_m40d import Desktop


def qualify(image, output, accel):
    output.mkdir(parents=True)
    disk = output / "system.img"
    shutil.copyfile(image, disk)
    script = output / "copy.sh"
    script.write_text("\n".join((
        "cd ~",
        "mkdir src src/sub",
        "write src/sub/data original",
        "ln -s sub/data src/link",
        "ln -s src/sub alias",
        "cp -R src alias/cycle 2> alias-error",
        "echo $? > alias-status",
        "quarantine on src/sub src/sub/data",
        "cp --recursive src new",
        "quarantine list new/sub new/sub/data > marks",
        "write new/sub/data changed",
        "cat new/link src/link > links",
        "cp -r src/sub /tmp/refused 2> mark-error",
        "echo $? > mark-status",
        "stat /tmp/refused 2> refusal",
        "quarantine --nofollow on src/link",
        "cp -r src/link denied 2> link-error",
        "echo $? > link-status",
        "write done yes",
        "",
    )))
    script.chmod(0o644)
    system = layout(disk).parts[1]
    volume = disk_layout.extract_partition(disk, system, output / "system.ext4")
    subprocess.run(["debugfs", "-w", "-R", f'write "{script}" /etc/copy.sh', volume], check=True)
    replace_partition(disk, system, volume)
    with boot(disk, output, "guest", accel) as guest:
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest, disk, output, {})
        desktop.shell("shell /etc/copy.sh")
        prefix = "/home/user/"
        data = wait_file(guest, disk, output, prefix + "done", b"yes")
        for name, expected in {
            "alias-error": b"cp: alias/cycle: error -22: Invalid argument\n",
            "alias-status": b"1\n",
            "marks": b"new/sub: marked\nnew/sub/data: marked\n",
            "links": b"changedoriginal",
            "link-error": b"cp: src/link: error -95: Operation not supported\n",
            "link-status": b"1\n",
            "mark-error": b"cp: /tmp/refused: error -95: Operation not supported\n",
            "mark-status": b"1\n",
            "refusal": b"stat: /tmp/refused: error -2: No such file or directory\n",
        }.items():
            actual = read_file(data, prefix + name)
            assert actual == expected, (name, actual, expected)
        assert read_file(data, prefix + "src/sub/cycle", missing_ok=True) is None
        assert read_file(data, prefix + "denied", missing_ok=True) is None
    print("Native recursive cp links, alias protection and quarantine passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("tcg", "kvm"), default="tcg")
    args = parser.parse_args()
    qualify(args.image.resolve(), args.output.resolve(), args.accel)
