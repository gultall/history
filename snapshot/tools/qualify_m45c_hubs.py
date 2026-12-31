#!/usr/bin/env python3
"""Drive external hub and composite HID hot-plug on a disposable QEMU guest."""

import argparse
import json
from pathlib import Path
import re
import shutil
from tempfile import TemporaryDirectory
import time

from m36_launcher import launcher
from m45c_usb_fixture import (
    BOLT_MOUSE, CONFIGURATION, DelayedHub, INTERRUPT_EXHAUSTION, KEYBOARD, Peripheral,
)
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m18a import TIP
from qualify_m19b import type_text
from qualify_m27_usb_root import PROMPT
from qualify_m29c import expect
from qualify_m36a import close_welcome
from qualify_m37a_administrator import debugfs, wait_file
from qualify_m39a import dialog_active
from qualify_m39b import active_application, terminal_focus
from qualify_m45a_hotplug import media, policy_image
from qualify_m45b_hid import SEAT, SYNC, TERMINAL, boot, enter, select_mouse

DETACH = "USB HID: detached"


def add(guest, driver, identifier, port, **properties):
    guest.qmp("device_add", {
        "driver": driver, "id": identifier, "bus": "xhci.0", "port": port, **properties,
    })


def remove(guest, identifier):
    guest.qmp("device_del", {"id": identifier})


def wait_new(guest, token, before, count=1):
    guest.wait(token, count=before.count(token) + count)


def shell_over_usb(guest, command, *tokens):
    before = guest.text()
    enter(guest, command)
    wait_new(guest, PROMPT, before)
    result = guest.text()[len(before):].replace("\x18\x1b[0m\x1b[?25h", "")
    assert all(token in result for token in tokens), result
    return result


def qualify_hub(image, output, accel, interrupt_tests=False):
    output.mkdir()
    disk = output / "system.img"
    shutil.copyfile(image, disk)
    child_disk = media(output, "hub-child")
    with boot(disk, output, "guest", accel) as guest:
        guest.wait("SPLASH ready: Milestone 45c")
        label_pixels(guest.capture("splash-version"), "Milestone 45c", 181)
        guest.wait(PROMPT)
        expect(guest, "cat /sys/summary", '"kernel_release":"0.45.3"')
        expect(guest, "fetch", "Milestone 45c", "0.45.3")

        # A direct mouse remains online while the external hub is retired.
        before = guest.text()
        add(guest, "usb-mouse", "direct", "4")
        wait_new(guest, SEAT, before)
        add(guest, "usb-hub", "hub", "3", **{"port-power": True})
        before = guest.text()
        add(guest, "usb-kbd", "kbd", "3.1", display="display1")
        add(guest, "usb-mouse", "mouse", "3.2")
        wait_new(guest, SEAT, before, 2)
        wait_new(guest, SYNC, before)
        wait_new(guest, PROMPT, before)
        time.sleep(.35)
        rows = shell_over_usb(guest, "lsusb", "QEMU USB Hub", "QEMU USB Keyboard", "QEMU USB Mouse")
        hub = re.search(r"port (\d+) \(full-speed\).*QEMU USB Hub", rows)[1]
        if interrupt_tests:
            guest.wait(f"{INTERRUPT_EXHAUSTION} path={hub} channel=0")
        assert re.search(fr"port {hub}\.1 \(full-speed\).*QEMU USB Keyboard", rows), rows
        assert re.search(fr"port {hub}\.2 \(full-speed\).*QEMU USB Mouse", rows), rows
        before = guest.text()
        enter(guest, "echo hub-keyboard")
        wait_new(guest, PROMPT, before)
        assert "\nhub-keyboard\n" in guest.text()[len(before):].replace("\x18\x1b[0m\x1b[?25h", "")

        guest.qmp("blockdev-add", {"node-name": "child-disk", "driver": "raw",
                  "file": {"driver": "file", "filename": str(child_disk)}})
        add(guest, "usb-storage", "child-disk-usb", "3.8", drive="child-disk")
        guest.wait(f"USB: published removable disk usb{hub}.8")
        part = f"/dev/usb{hub}.8p1"
        shell_over_usb(guest, f"disk mount --read-only {part} /mnt/hub", "Mounted /mnt/hub")
        shell_over_usb(guest, "cat /mnt/hub/note", "hub-child")

        before = guest.text()
        remove(guest, "mouse")
        wait_new(guest, DETACH, before)
        add(guest, "usb-mouse", "mouse-new", "3.2")
        wait_new(guest, SEAT, before)
        time.sleep(.35)
        before = guest.text()
        enter(guest, "cat /mnt/hub/cold")
        guest.wait("USB transfer started")
        assert "USB transfer finished" not in guest.text()[len(before):]
        remove(guest, "hub")
        guest.wait("cat: /mnt/hub/cold: error -5")
        wait_new(guest, DETACH, before, 2)
        wait_new(guest, SYNC, before)
        wait_new(guest, PROMPT, before)
        time.sleep(.35)
        rows = expect(guest, "lsusb", "QEMU USB HARDDRIVE", "QEMU USB Mouse")
        assert f"port {hub}." not in rows and "QEMU USB Hub" not in rows, rows
        expect(guest, "cat /etc/version.jsonc", "Milestone 45c")
        expect(guest, f"disk unmount {part}", "error -2")

        before = guest.text()
        add(guest, "usb-hub", "hub-new", "3", **{"port-power": True})
        add(guest, "usb-kbd", "kbd-new", "3.1", display="display1")
        add(guest, "usb-mouse", "mouse-again", "3.2")
        wait_new(guest, SEAT, before, 2)
        time.sleep(.35)
        shell_over_usb(guest, "lsusb", f"port {hub}.1", f"port {hub}.2")


def wait_endpoints(peripheral):
    deadline = time.monotonic() + 5
    while peripheral.endpoints != {0x81, 0x82} and time.monotonic() < deadline:
        assert peripheral.error is None, peripheral.error
        time.sleep(.02)
    assert peripheral.endpoints == {0x81, 0x82}, peripheral.endpoints


def boot_key(peripheral, key=0, modifiers=0):
    peripheral.report(0x81, bytes([modifiers, 0, key, 0, 0, 0, 0, 0]))
    time.sleep(.04)


def composite_text(peripheral, text):
    punctuation = {" ": 44, "-": 45, "/": 56, ".": 55, "\n": 40}
    for character in text:
        code = punctuation[character] if character in punctuation else ord(character) - ord("a") + 4
        boot_key(peripheral, code)
        boot_key(peripheral)


def qualify_composite(image, output, accel, interrupt_tests=False):
    output.mkdir()
    disk = policy_image(image, output, None)
    with TemporaryDirectory(prefix="p45c-", dir="/tmp") as temporary:
        path = Path(temporary) / "hid.sock"
        peripheral = Peripheral(path)
        try:
            with Guest(4, "guest", root=output, system_image=disk, ram=1024, accel=accel,
                       debug_exit=False, text_profile=True, system_usb=True,
                       extra_options=("-vga", "none", "-device", "VGA,id=display1",
                                      "-chardev", f"socket,id=fixture,path={path}")) as guest:
                guest.wait("init: desktop ready", timeout=60)
                add(guest, "usb-hub", "backup-hub", "2")
                add(guest, "usb-mouse", "backup", "2.1")
                guest.wait(SEAT)
                select_mouse(guest)
                screen = launcher(guest)
                close_welcome(guest, screen, "welcome")
                screen.menu()
                type_text(guest, "terminal\n")
                x, y = active_application(screen, TERMINAL, "terminal-active")
                terminal_focus(screen, (x, y))

                before = guest.text()
                add(guest, "usb-redir", "composite", "3", chardev="fixture", **{"msos-desc": False})
                peripheral.plug()
                wait_new(guest, SEAT, before, 2)
                wait_endpoints(peripheral)
                assert peripheral.configurations == [CONFIGURATION]
                assert CONFIGURATION[4] == 2
                type_text(guest, "cat /sys/usb > /data/home/user/mhub\n")
                composite_text(peripheral, "write /data/home/user/mboth typed\n")
                snapshot = wait_file(guest, disk, output, "/home/user/mboth", b"typed")
                report, _ = debugfs(snapshot, "cat /home/user/mhub")
                devices = json.loads(report)["devices"]
                matches = [device for device in devices if device["vendor"] == 0x1209]
                assert len(matches) == 1 and matches[0]["kind"] == "keyboard-mouse", devices
                if interrupt_tests:
                    usb_path = matches[0]["path"]
                    for channel in (0, 1):
                        guest.wait(f"{INTERRUPT_EXHAUSTION} path={usb_path} channel={channel}")

                # Move the Terminal through the composite mouse, then unplug
                # with both Shift and the drag button still held.
                screen.move(x + 120, y - 13)
                peripheral.report(0x82, bytes([1, 0, 0]))
                time.sleep(.1)
                peripheral.report(0x82, bytes([1, 25, 15]))
                moved = (x + 25, y + 15)
                screen.see("composite-drag", lambda im: dialog_active(im, moved, TERMINAL))
                boot_key(peripheral, modifiers=2)
                before = guest.text()
                peripheral.unplug()
                wait_new(guest, DETACH, before, 2)
                screen.x, screen.y = x + 145, y + 2
                screen.move(x + 185, y + 32)
                screen.see("composite-unplug-canceled-drag", lambda im: dialog_active(im, moved, TERMINAL))
                type_text(guest, "write /data/home/user/mreleased lowercase\n")
                wait_file(guest, disk, output, "/home/user/mreleased", b"lowercase")

                before = guest.text()
                peripheral.plug()
                wait_new(guest, SEAT, before, 2)
                wait_endpoints(peripheral)
                composite_text(peripheral, "write /data/home/user/magain again\n")
                wait_file(guest, disk, output, "/home/user/magain", b"again")
                peripheral.report(0x82, bytes([0, 12, 9]))
                screen.see("composite-pointer-reconnected",
                           lambda im: pixel(im, screen.x + 12, screen.y + 9) == TIP)
        finally:
            peripheral.close()


def qualify_delayed_hub(image, output, accel):
    output.mkdir()
    disk = output / "system.img"
    shutil.copyfile(image, disk)
    direct_disk = media(output, "direct-disk")
    with TemporaryDirectory(prefix="p45c-delay-", dir="/tmp") as temporary:
        path = Path(temporary) / "hub.sock"
        hub = DelayedHub(path)
        try:
            with Guest(4, "guest", root=output, system_image=disk, ram=1024, accel=accel,
                       debug_exit=False, text_profile=True, system_usb=True,
                       extra_options=("-chardev", f"socket,id=fixture,path={path}")) as guest:
                guest.wait(PROMPT)
                guest.qmp("blockdev-add", {"node-name": "direct-disk", "driver": "raw",
                          "file": {"driver": "file", "filename": str(direct_disk)}})
                before_disk = guest.text()
                add(guest, "usb-storage", "direct-disk-usb", "4", drive="direct-disk")
                guest.wait("USB: published removable disk usb")
                match = re.search(
                    r"USB: published removable disk (usb\d+)",
                    guest.text()[len(before_disk):],
                )
                assert match is not None, guest.text()[len(before_disk):]
                # Mount the secondary disk without reading its file yet so the
                # read below must acquire the xHCI gate and perform BOT DMA.
                part = f"/dev/{match[1]}p1"
                expect(guest, f"disk mount --read-only {part} /mnt/direct", "Mounted /mnt/direct")

                # Pre-type the command so a single Enter queues the BOT read
                # immediately while hub GET_STATUS is still holding the gate.
                type_text(guest, "cat /mnt/direct/note")
                add(guest, "usb-redir", "delayed-hub", "3", chardev="fixture", **{"msos-desc": False})
                hub.plug()
                assert hub.stalled.wait(10), hub.error
                before = guest.text()
                type_text(guest, "\n")
                guest.wait("stopped (Timeout)", count=before.count("stopped (Timeout)") + 1, timeout=15)
                wait_new(guest, PROMPT, before)
                result = guest.text()[len(before):]
                assert "direct-disk" in result, result
                assert "error -5" not in result, result
                assert "USB storage transport failed" not in result, result
                # Wait past the delayed reply window and verify storage and root stay healthy.
                time.sleep(0.6)
                expect(guest, "cat /etc/version.jsonc", "Milestone 45c")
                expect(guest, "cat /mnt/direct/note", "direct-disk")
                rows = expect(guest, "lsusb", "QEMU USB HARDDRIVE")
                assert "Delayed Hub Fixture" not in rows, rows
        finally:
            hub.close()


def qualify_report_mouse(image, output, accel):
    """Verify explicit SET_PROTOCOL(1) and bounded diagnostics for Bolt-layout mice."""
    output.mkdir()
    disk = output / "system.img"
    shutil.copyfile(image, disk)
    with TemporaryDirectory(prefix="p45c-bolt-", dir="/tmp") as temporary:
        path = Path(temporary) / "bolt.sock"
        # Start both interfaces in boot protocol (0) to prove the kernel
        # explicitly issues SET_PROTOCOL(1) rather than relying on reset defaults.
        peripheral = Peripheral(
            path,
            reports=(KEYBOARD, BOLT_MOUSE),
            packets=(8, 64),
            initial_protocols={0: 0, 1: 0},
        )
        try:
            with Guest(
                4, "guest", root=output, system_image=disk, ram=1024, accel=accel,
                debug_exit=False, text_profile=True, system_usb=True,
                extra_options=("-chardev", f"socket,id=fixture,path={path}"),
            ) as guest:
                guest.wait(PROMPT)
                add(guest, "usb-hub", "bolt-hub", "3", **{"port-power": True})
                before = guest.text()
                add(guest, "usb-redir", "bolt", "3.2", chardev="fixture", **{"msos-desc": False})
                peripheral.plug()
                wait_new(guest, SEAT, before, 2)
                wait_endpoints(peripheral)
                assert peripheral.protocols == {0: 0, 1: 1}, peripheral.protocols
                assert (1, 1) in peripheral.set_protocols, peripheral.set_protocols

                # Send a valid 9-byte ID 2 mouse report, an unrelated ID 4 report,
                # and a malformed 4-byte boot-format report to exercise every counter.
                peripheral.report(0x82, bytes([2, 0, 0, 5, 0, 3, 0, 1, 0]))
                time.sleep(0.05)
                peripheral.report(0x82, bytes([4, 0]))
                time.sleep(0.05)
                peripheral.report(0x82, bytes([0, 2, 2, 0]))
                time.sleep(0.05)
                peripheral.report(0x82, bytes([2, 0, 0, 1, 0, 0, 0, 0xff, 0]))
                time.sleep(0.1)

                # Exercise a rapid burst of held-button reversal motion (R45C-05)
                # and verify zero seat FIFO overflows and populated timing stats.
                peripheral.report(0x82, bytes([2, 1, 0, 0, 0, 0, 0, 0, 0]))
                for step in range(48):
                    dx = 12 if (step // 8) % 2 == 0 else -12
                    x_lo, x_hi = (dx & 0xffff).to_bytes(2, "little")
                    peripheral.report(0x82, bytes([2, 1, 0, x_lo, x_hi, 0, 0, 0, 0]))
                    if step % 8 == 7:
                        # Let usbredir drain each reversal burst before filling
                        # its endpoint queue with the next one.
                        time.sleep(.12)
                peripheral.report(0x82, bytes([2, 0, 0, 0, 0, 0, 0, 0, 0]))
                time.sleep(0.2)

                before = guest.text()
                peripheral.unplug()
                wait_new(guest, "max_gap_us=", before, 2)
                serial = guest.text()
                mouse = next(line for line in serial[len(before):].splitlines()
                             if DETACH in line and "dci=5" in line)
                assert "n=54 " in mouse and "ok=52 other=1 bad=1 id_mis=1 err=0 loss=1" in mouse, mouse
                assert "seat_ovf=0" in mouse, mouse
                assert "max_b=" in mouse and "max_gap_us=" in mouse, mouse
                assert "set_proto=1 get_proto=Some(1) id=Some(2) len=9" in serial, serial
                assert "INPUT seat overflow" not in serial, serial
        finally:
            peripheral.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--interrupt-tests", action="store_true")
    parser.add_argument(
        "--case",
        choices=("hub", "composite", "delayed-hub", "report-mouse", "all"),
        default="all",
    )
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    if args.case in ("all", "hub"):
        qualify_hub(args.image, output / "hub", args.accel, args.interrupt_tests)
        print("Hub topology, input, storage, subtree retirement and reconnect passed")
    if args.case in ("all", "composite"):
        qualify_composite(args.image, output / "composite", args.accel, args.interrupt_tests)
        print("Composite keyboard and mouse, held-input release and reconnect passed")
    if args.case in ("all", "delayed-hub"):
        qualify_delayed_hub(args.image, output / "delayed-hub", args.accel)
        print("Delayed hub GET_STATUS retirement with queued unrelated disk read passed")
    if args.case in ("all", "report-mouse"):
        qualify_report_mouse(args.image, output / "report-mouse", args.accel)
        print("Report-mode mouse SET_PROTOCOL(1) and bounded diagnostics passed")


if __name__ == "__main__":
    main()
