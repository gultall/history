#!/usr/bin/env python3
"""Observe PS/2 keyboard, motion and all three buttons with IRQs masked."""

import argparse
import json
from pathlib import Path
import shutil

import boot_configuration
from flash_gultall import OFFSET
from qualify_m16 import button, mouse, rel
from qualify_m27_usb_root import PROMPT, command
from qualify_m45b_hid import boot


def qualify(source, output, accel):
    output.mkdir(parents=True)
    for name in ("irq", "polling"):
        disk = output / f"{name}.img"
        shutil.copyfile(source, disk)
        if name == "polling":
            esp = f"{disk}@@{OFFSET}"
            config = json.loads(boot_configuration.native(esp).stdout)
            entry = config["entries"][config["default"]]
            assert "trackpad-diagnostics" in entry["options"], entry
            entry["options"] += " i8042-poll-test"
            boot_configuration.store(esp, config)

        with boot(disk, output, name, accel) as guest:
            guest.wait("INPUT registered /dev/keyboard-i8042")
            guest.wait("INPUT registered /dev/relmouse-trackpoint")
            guest.wait(PROMPT)
            response = command(guest, "echo m45e keyboard input")
            assert "m45e keyboard input" in response.splitlines(), response
            mouse(guest, rel("x", 10), display=1)
            guest.wait("I8042 TrackPoint first packet received")
            for key in ("left", "right", "middle"):
                mouse(guest, button(True, key), display=1)
                guest.wait(f"I8042 TrackPoint first {key} press received")
                mouse(guest, button(False, key), display=1)
            if name == "polling":
                assert "I8042 periodic capture recovered keyboard output" in guest.text()
                assert "I8042 periodic capture recovered AUX output" in guest.text()
            else:
                assert "I8042 periodic capture enabled" not in guest.text()
        print(f"{name}: PS/2 keyboard, motion and three buttons passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True,
                        help="system image built with GULTALL_TRACKPOINT_TESTS=1 and --trackpad-diagnostics")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    qualify(args.image.resolve(), args.output.resolve(), args.accel)
