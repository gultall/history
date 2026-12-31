#!/usr/bin/env python3
"""Boot the production image and run the hosted Rust probe from Terminal."""

import argparse
import json
from pathlib import Path

from qualify_m12c import label_pixels
from qualify_m32a_accounts import read
from qualify_m32a_login import boot_image
from qualify_m34d import boot
from qualify_m37a_administrator import command, wait_file
from qualify_m46g import terminal


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = boot_image(args.image, args.image, out, installed_mode=True)
    with boot(disk, out, "rust", args.accel) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=90)
        label_pixels(guest.capture("splash", display=0), "Milestone 46i", 181)
        terminal(guest)
        command(guest, "cd ~ && fetch > release && cat /sys/summary > summary")
        command(guest, "lsusb > usb && lspci -n > pci && lspci -nn > names && write listed yes")
        command(guest, "lsusb -n 2> usage")
        command(guest, "echo $? > invalid")
        # Submit status collection with the probe so Terminal input can wait
        # for the foreground job without dropping follow-up keystrokes.
        command(guest, '/tests/rust_std "two words" > rust-out 2> rust-err'
                ' && echo 0 > rust-status || echo $? > rust-status && write rust-done yes')
        snapshot = wait_file(guest, disk, out, "/home/user/rust-done", b"yes", timeout=45)
        assert b"0.46.9" in read(snapshot, "/home/user/release")
        assert json.loads(read(snapshot, "/home/user/summary"))["kernel_release"] == "0.46.9"
        assert read(snapshot, "/home/user/listed").strip() == b"yes"
        assert b"0600: 8086:29c0" in read(snapshot, "/home/user/pci")
        assert b"Host bridge [0600]" in read(snapshot, "/home/user/names")
        assert read(snapshot, "/home/user/invalid") == b"2\n"
        assert read(snapshot, "/home/user/usage") == b"Usage: lsusb [-h | --help]\n"
        status, stdout, stderr = (read(snapshot, f"/home/user/rust-{f}")
                                  for f in ("status", "out", "err"))
        assert (status, stdout, stderr) == (
            b"0\n", b"args env\nfs io\nthread sync time\nprocess pipes\nnet unsupported\n", b""
        ), (status, stdout, stderr[:1000])
    print(f"{args.accel} M46i splash, release, lsusb, lspci, hosted Rust and unsupported networking passed")


if __name__ == "__main__":
    main()
