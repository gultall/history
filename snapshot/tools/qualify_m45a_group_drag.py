#!/usr/bin/env python3
"""Verify pointer selection and guarded moves through the live File Manager."""
import argparse
from pathlib import Path
import shutil
import time

from qualify_m34d import boot
from qualify_m39a import read_file, wait_file
from qualify_m40d import Desktop


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--conflicts", action="store_true", help="skip first, overwrite second")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = out / "system.img"
    shutil.copyfile(args.image, disk)
    with boot(disk, out, "guest", args.accel) as guest:
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest, disk, out, {})
        setup = ["mkdir ~/group ~/group/drop", "write ~/group/alpha aaa",
                 "write ~/group/bravo bbb", "write ~/group/charlie ccc"]
        if args.conflicts:
            setup.extend(["write ~/group/drop/alpha original", "write ~/group/drop/charlie old"])
        for line in setup:
            desktop.shell(line)
            time.sleep(.4)
        origin = desktop.manager("~/group", (15, 55))
        desktop.rows("initial-rows", origin, 4)
        screen = desktop.screen
        screen.click(*desktop.row(origin, 1))
        guest.key("ctrl", True, display=1)
        screen.click(*desktop.row(origin, 3))
        guest.key("ctrl", False, display=1)
        time.sleep(.4)
        guest.capture("selected", display=1)
        desktop.drag(origin, 3, origin, confirm=False, label="group")
        if args.conflicts:
            time.sleep(.8)
            guest.capture("skip-first", display=1)
            screen.key("ret")
            time.sleep(.8)
            screen.key("tab")
            guest.capture("overwrite-second", display=1)
            screen.key("ret")
        desktop.rows("after", origin, 3 if args.conflicts else 2)
        data = wait_file(guest, disk, out, "/home/user/group/drop/charlie", b"ccc")
        assert read_file(data, "/home/user/group/drop/alpha") == (
            b"original" if args.conflicts else b"aaa")
        assert read_file(data, "/home/user/group/bravo") == b"bbb"
        assert read_file(data, "/home/user/group/alpha", missing_ok=True) == (
            b"aaa" if args.conflicts else None)
        assert read_file(data, "/home/user/group/charlie", missing_ok=True) is None
    print("File Manager group drag, source refresh and destination contents verified")


if __name__ == "__main__":
    main()
