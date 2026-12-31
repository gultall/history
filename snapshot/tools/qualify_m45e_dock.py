#!/usr/bin/env python3
"""Check HID and removable storage behind two externally attached USB hubs."""

import argparse
from pathlib import Path
import re

from qualify_m27_usb_root import PROMPT, command
from qualify_m45a_hotplug import media
from qualify_m45a_recovery_mount import installed_recovery
from qualify_m45b_hid import SEAT, SYNC, boot, select_mouse
from qualify_m45c_hubs import add, remove, shell_over_usb, wait_new


def require_paths(guest):
    rows = command(guest, "lsusb")
    match = re.search(r"port (\d+)\.3\.2 \(full-speed\).*QEMU USB Keyboard", rows)
    assert match, rows
    hub = match[1]
    assert re.search(fr"port {hub}\.3 \(full-speed\).*QEMU USB Hub", rows), rows
    assert re.search(fr"port {hub}\.3\.4 \(full-speed\).*QEMU USB Mouse", rows), rows
    return hub


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    image = installed_recovery(args.image.resolve(), output)
    storage = media(output, "dock-storage")

    with boot(image, output, "guest", "kvm") as guest:
        guest.wait(PROMPT)
        before = guest.text()
        add(guest, "usb-hub", "outer-hub", "3", **{"port-power": True})
        add(guest, "usb-hub", "inner-hub", "3.3", **{"port-power": True})
        add(guest, "usb-kbd", "dock-keyboard", "3.3.2", display="display1")
        add(guest, "usb-mouse", "dock-mouse", "3.3.4")
        guest.wait("USB HID: attached port", count=2)
        wait_new(guest, SEAT, before, 2)
        wait_new(guest, SYNC, before)
        wait_new(guest, PROMPT, before)
        hub = require_paths(guest)
        shell_over_usb(guest, "echo dock-keyboard-ok", "\ndock-keyboard-ok\n")
        select_mouse(guest)
        guest.qmp("input-send-event", {"events": [{"type": "rel", "data": {"axis": "x", "value": 8}}]})
        guest.wait(f"USB HID stats: path={hub}.3.4")

        guest.qmp("blockdev-add", {"node-name": "dock-disk", "driver": "raw",
                                  "file": {"driver": "file", "filename": str(storage)}})
        add(guest, "usb-storage", "dock-storage", "3.3.5", drive="dock-disk")
        guest.wait(f"USB: published removable disk usb{hub}.3.5")
        part = f"/dev/usb{hub}.3.5p1"
        shell_over_usb(guest, f"disk mount --read-only {part} /mnt/dock", "Mounted /mnt/dock")
        shell_over_usb(guest, "cat /mnt/dock/note", "dock-storage")
        shell_over_usb(guest, f"disk unmount {part}", "Unmounted")

        before = guest.text()
        remove(guest, "inner-hub")
        wait_new(guest, "USB HID: detached port", before, 2)
        wait_new(guest, SYNC, before)
        wait_new(guest, PROMPT, before)
        # Both HID removals can resynchronize the seat separately. Check a
        # complete inventory reply after the shell has settled.
        for _ in range(3):
            rows = command(guest, "lsusb")
            if f"port {hub} (full-speed)" in rows:
                break
        assert f"port {hub}.3" not in rows and f"port {hub} (full-speed)" in rows, rows
        before = guest.text()
        add(guest, "usb-hub", "replacement-hub", "3.3", **{"port-power": True})
        add(guest, "usb-kbd", "replacement-kbd", "3.3.2", display="display1")
        guest.wait(f"USB HID: attached port {hub}.3.2", count=2)
        wait_new(guest, SEAT, before)
        wait_new(guest, SYNC, before)
        wait_new(guest, PROMPT, before)
        shell_over_usb(guest, "echo dock-reconnected", "\ndock-reconnected\n")
    print("kvm: nested USB HID, storage readback, subtree removal and keyboard reconnect passed")


if __name__ == "__main__":
    main()
