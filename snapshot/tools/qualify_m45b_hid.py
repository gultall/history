#!/usr/bin/env python3
"""Exercise native xHCI HID hot-plug on a disposable Gultall guest."""

import argparse
from pathlib import Path
import shutil
import time

from m36_launcher import launcher
from m36i_graphics import CANVAS, WHITE, paint_origin
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m36d import reads
from qualify_m43a import BLUE, double_click, settings_menu
from qualify_m43b import check_icon
from qualify_m19b import type_text
from qualify_m27_usb_root import PROMPT
from qualify_m29c import expect
from qualify_m36a import close_welcome
from qualify_m37a_administrator import wait_file
from qualify_m39a import dialog_active
from qualify_m39b import active_application, terminal_focus
from qualify_m45a_hotplug import insert, media, policy_image

SEAT = "init: USB input attached to default seat"
DETACH = "USB HID: detached"
SYNC = "resynchronized seat; Caps Lock and Num Lock reset off"
TERMINAL = (512, 288)


def boot(disk, output, name, accel):
    # A named firmware framebuffer lets existing desktop drivers select
    # the scanout, with the default keyboard and mouse on i8042.
    return Guest(4, name, root=output, system_image=disk, ram=1024, accel=accel,
                 debug_exit=False, text_profile=True, system_usb=True,
                 extra_options=("-vga", "none", "-device", "VGA,id=display1"))


def attach(guest, kind, port, *, console=False, identifier=None):
    before = guest.text()
    properties = {"driver": f"usb-{kind}", "id": identifier or kind, "bus": "xhci.0", "port": str(port)}
    if kind == "kbd":
        properties["display"] = "display1"
    guest.qmp("device_add", properties)
    guest.wait(SEAT, count=before.count(SEAT) + 1)
    if console:
        guest.wait(SYNC, count=before.count(SYNC) + 1)
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    else:
        time.sleep(.2)


def detach(guest, kind, *, console=False):
    before = guest.text()
    guest.qmp("device_del", {"id": kind})
    guest.wait(DETACH, count=before.count(DETACH) + 1)
    if console:
        guest.wait(SYNC, count=before.count(SYNC) + 1)
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    else:
        time.sleep(.2)


def keyboard(guest, code, down):
    guest.qmp("input-send-event", {"device": "display1", "events": [
        {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": code}}},
    ]})
    time.sleep(.04)


def send_text(guest, text):
    # Send through the named USB keyboard while it is present.
    from qualify_m19b import PLAIN, SHIFT
    for ch in text:
        shift = ch.isupper() or ch in SHIFT
        if shift:
            keyboard(guest, "shift", True)
        key = SHIFT.get(ch, PLAIN.get(ch, ch.lower()))
        keyboard(guest, key, True)
        keyboard(guest, key, False)
        if shift:
            keyboard(guest, "shift", False)


def enter(guest, text):
    send_text(guest, text + "\n")


def select_mouse(guest, exclude=None):
    mice = guest.qmp("query-mice")
    index = next(item["index"] for item in mice
                 if item["name"] == "QEMU HID Mouse" and item["index"] != exclude)
    guest.qmp("human-monitor-command", {"command-line": f"mouse_set {index}"})
    assert any(item["index"] == index and item["current"] for item in guest.qmp("query-mice"))
    return index


def text_and_storage(image, output, accel):
    output.mkdir()
    disk = output / "system.img"
    shutil.copyfile(image, disk)
    with boot(disk, output, "guest", accel) as guest:
        guest.wait("SPLASH ready: Milestone 45b")
        label_pixels(guest.capture("splash-version"), "Milestone 45b", 181)
        guest.wait(PROMPT)
        expect(guest, "cat /sys/summary", "0.45.2")
        expect(guest, "fetch", "0.45.2")
        guest.qmp("device_add", {
            "driver": "usb-tablet", "id": "unsupported", "bus": "xhci.0", "port": "4",
        })
        guest.wait("enumeration: Unsupported")
        expect(guest, "lsusb", "QEMU USB Tablet")
        guest.qmp("device_del", {"id": "unsupported"})

        attach(guest, "kbd", 3, console=True)
        expect(guest, "lsusb", "QEMU USB Keyboard", "ID ")
        expect(guest, "lsusb --help", "Usage: lsusb")
        expect(guest, "man --plain lsusb", "/sys/usb")
        before = guest.text()
        enter(guest, "echo usb-keyboard")
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
        assert "\nusb-keyboard\n" in guest.text()[len(before):].replace("\x18\x1b[0m\x1b[?25h", "")
        keyboard(guest, "shift", True)
        detach(guest, "kbd", console=True)
        inventory = expect(guest, "lsusb", "QEMU USB HARDDRIVE")
        assert "QEMU USB Keyboard" not in inventory, inventory
        expect(guest, "echo fallback", "\nfallback\n")

        attach(guest, "kbd", 3, console=True)
        part = insert(guest, media(output, "external"), "external")
        expect(guest, f"disk mount --read-only {part} /mnt/test", "Mounted")
        expect(guest, "cat /mnt/test/note", "external")
        guest.qmp("device_del", {"id": "usb-external"})
        expect(guest, "cat /etc/version.jsonc", "Milestone 45b")
        detach(guest, "kbd", console=True)


def drag(screen, x, y, to_x, to_y):
    screen.move(x, y)
    mouse(screen.guest, button(True))
    time.sleep(.12)
    screen.move(to_x, to_y)
    mouse(screen.guest, button(False))
    time.sleep(.12)


def desktop(image, output, accel):
    output.mkdir()
    disk = policy_image(image, output, None)
    with boot(disk, output, "guest", accel) as guest:
        guest.wait("init: desktop ready", timeout=60)
        attach(guest, "mouse", 2, identifier="backup-mouse")
        backup = select_mouse(guest)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        attach(guest, "kbd", 3)
        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)
        screen.menu()
        enter(guest, "terminal")
        x, y = active_application(screen, TERMINAL, "terminal-active")
        terminal_focus(screen, (x, y))
        enter(guest, "write ~/m45b-usb typed")
        wait_file(guest, disk, output, "/home/user/m45b-usb", b"typed")

        keyboard(guest, "shift", True)
        detach(guest, "kbd")
        type_text(guest, "write ~/m45b-built-in lowercase\n")
        wait_file(guest, disk, output, "/home/user/m45b-built-in", b"lowercase")
        attach(guest, "kbd", 3)
        enter(guest, "write ~/m45b-reconnected again")
        wait_file(guest, disk, output, "/home/user/m45b-reconnected", b"again")

        # Start a title-bar drag on USB, then remove the mouse while held.
        screen.move(x + 120, y - 13)
        mouse(guest, button(True))
        time.sleep(.1)
        screen.move(x + 145, y + 2)
        moved = (x + 25, y + 15)
        screen.see("usb-drag", lambda im: dialog_active(im, moved, TERMINAL))
        detach(guest, "mouse")
        assert select_mouse(guest) == backup
        screen.move(x + 185, y + 32)
        screen.see("unplug-canceled-drag", lambda im: dialog_active(im, moved, TERMINAL))
        drag(screen, x + 145, y + 2, x + 125, y - 8)
        moved = (x + 5, y + 5)
        screen.see("surviving-mouse-drag", lambda im: dialog_active(im, moved, TERMINAL))

        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)
        drag(screen, x + 125, y - 8, x + 120, y - 13)
        screen.see("reconnected-usb-drag", lambda im: dialog_active(im, (x, y), TERMINAL))

        # Removing a second mouse holding right must not cancel a surviving left drag.
        guest.qmp("human-monitor-command", {"command-line": f"mouse_set {backup}"})
        assert any(item["index"] == backup and item["current"] for item in guest.qmp("query-mice"))
        screen.move(x + 120, y - 13)
        mouse(guest, button(True))
        time.sleep(.1)
        screen.move(x + 145, y - 13)
        screen.see("overlapping-drag-start", lambda im: dialog_active(im, (x + 25, y), TERMINAL))
        select_mouse(guest, exclude=backup)
        mouse(guest, button(True, "right"))
        time.sleep(.1)
        detach(guest, "mouse")
        assert select_mouse(guest) == backup
        screen.move(x + 195, y - 13)
        screen.see(
            "surviving-drag-after-secondary-unplug",
            lambda im: dialog_active(im, (x + 75, y), TERMINAL),
        )
        mouse(guest, button(False))
        time.sleep(.1)
        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)

        # Removing a mouse holding left in Terminal content must cancel the client
        # pointer grab without stopping a surviving keyboard's key repeat.
        def terminal_content(image):
            return region(image, x + 80, y + 32, TERMINAL[0] - 16, TERMINAL[1] - 48)

        send_text(guest, "echo ")
        keyboard(guest, "a", True)
        time.sleep(.6)
        screen.move(x + 155, y + 80)
        mouse(guest, button(True))
        time.sleep(.15)
        detach(guest, "mouse")
        assert select_mouse(guest) == backup
        after_unplug = screen.see(
            "repeat-after-client-unplug",
            lambda im: dialog_active(im, (x + 75, y), TERMINAL),
        )
        screen.see(
            "repeat-continued-after-client-unplug",
            lambda im: terminal_content(im) != terminal_content(after_unplug),
        )
        keyboard(guest, "a", False)
        time.sleep(.15)
        enter(guest, "b")
        enter(guest, "write ~/m45b-after-repeat ok")
        wait_file(guest, disk, output, "/home/user/m45b-after-repeat", b"ok")
        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)

        # Removing a second mouse holding right must not interrupt a surviving Paint stroke.
        enter(guest, "paint &")
        px, py = paint_origin(screen.see("paint-open", paint_origin))
        cx, cy = px + CANVAS[0], py + CANVAS[1]
        guest.qmp("human-monitor-command", {"command-line": f"mouse_set {backup}"})
        assert any(item["index"] == backup and item["current"] for item in guest.qmp("query-mice"))
        screen.move(cx + 40, cy + 60)
        mouse(guest, button(True))
        time.sleep(.1)
        screen.move(cx + 90, cy + 60)
        screen.see("paint-stroke-start", lambda im: pixel(im, cx + 70, cy + 60) != WHITE)
        select_mouse(guest, exclude=backup)
        mouse(guest, button(True, "right"))
        time.sleep(.1)
        detach(guest, "mouse")
        assert select_mouse(guest) == backup
        screen.move(cx + 150, cy + 60)
        screen.see(
            "paint-stroke-survived-secondary-unplug",
            lambda im: pixel(im, cx + 130, cy + 60) != WHITE,
        )
        mouse(guest, button(False))
        time.sleep(.1)
        screen.move(cx + 200, cy + 60)
        screen.see(
            "paint-stroke-ended-on-release",
            lambda im: pixel(im, cx + 185, cy + 60) == WHITE,
        )
        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)

        # Right-first order: hold right on the USB mouse before holding left on the
        # backup mouse. Removing the right-button mouse must preserve the left stroke.
        screen.move(cx + 40, cy + 90)
        mouse(guest, button(True, "right"))
        time.sleep(.1)
        guest.qmp("human-monitor-command", {"command-line": f"mouse_set {backup}"})
        assert any(item["index"] == backup and item["current"] for item in guest.qmp("query-mice"))
        mouse(guest, button(True))
        time.sleep(.1)
        screen.move(cx + 90, cy + 90)
        screen.see("paint-right-first-stroke-start", lambda im: pixel(im, cx + 70, cy + 90) != WHITE)
        detach(guest, "mouse")
        assert select_mouse(guest) == backup
        screen.move(cx + 150, cy + 90)
        screen.see(
            "paint-right-first-stroke-survived",
            lambda im: pixel(im, cx + 130, cy + 90) != WHITE,
        )
        mouse(guest, button(False))
        time.sleep(.1)
        screen.move(cx + 200, cy + 90)
        screen.see(
            "paint-right-first-stroke-ended",
            lambda im: pixel(im, cx + 185, cy + 90) == WHITE,
        )
        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)

        # Actual gesture loss: hold right on backup mouse, draw with left on USB mouse,
        # then unplug the USB mouse while right stays held. The left stroke must stop.
        guest.qmp("human-monitor-command", {"command-line": f"mouse_set {backup}"})
        assert any(item["index"] == backup and item["current"] for item in guest.qmp("query-mice"))
        screen.move(cx + 40, cy + 120)
        mouse(guest, button(True, "right"))
        time.sleep(.1)
        select_mouse(guest, exclude=backup)
        mouse(guest, button(True))
        time.sleep(.1)
        screen.move(cx + 90, cy + 120)
        screen.see("paint-loss-stroke-start", lambda im: pixel(im, cx + 70, cy + 120) != WHITE)
        detach(guest, "mouse")
        assert select_mouse(guest) == backup
        screen.move(cx + 150, cy + 120)
        screen.see(
            "paint-loss-stroke-canceled",
            lambda im: pixel(im, cx + 130, cy + 120) == WHITE,
        )
        mouse(guest, button(False, "right"))
        time.sleep(.1)
        attach(guest, "mouse", 4)
        select_mouse(guest, exclude=backup)
        assert "mountd: hid-usb-" not in guest.text()

        settings_menu(screen)
        panel = active_application(screen, (682, 438), "control-panel")
        double_click(screen, panel, 555, 210)
        sx, sy = active_application(screen, (595, 472), "system-properties")
        screen.move(sx + 335, sy + 24)
        mouse(guest, button(True))
        time.sleep(.12)
        mouse(guest, button(False))
        screen.see("hardware-tab", lambda im: pixel(im, sx + 20, sy + 78) == BLUE)

        def tree(image):
            return region(image, sx + 48, sy + 52, 508, 364)
        screen.move(sx + 25, sy + 144)
        initial = screen.see("hardware-initial", lambda im: pixel(im, sx + 20, sy + 78) == BLUE)
        mouse(guest, button(True, "wheel-down"), button(False, "wheel-down"))
        screen.see("usb-wheel-down", lambda im: tree(im) != tree(initial))
        mouse(guest, button(True, "wheel-up"), button(False, "wheel-up"))
        screen.see("usb-wheel-up", lambda im: tree(im) == tree(initial))
        screen.key("end")

        def mouse_row(image):
            for row in range(7):
                if reads(image, sx + 134, sy + 92 + row * 52,
                         "0627:0001    USB 00:14.0 port 8", threshold=68):
                    try:
                        check_icon(image, sx + 76, sy + 54 + row * 52, "mouse")
                    except AssertionError:
                        continue
                    return True
            return False

        screen.see("hardware-usb-mouse", mouse_row)
        detach(guest, "mouse")
        keyboard(guest, "f5", True)
        keyboard(guest, "f5", False)
        screen.see("hardware-usb-removed", lambda im: not mouse_row(im))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--case", choices=("text", "desktop", "all"), default="all")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    if args.case in ("text", "all"):
        text_and_storage(args.image, args.output.resolve() / "text", args.accel)
        print("USB keyboard, i8042 fallback, storage hot-plug and release passed")
    if args.case in ("desktop", "all"):
        desktop(args.image, args.output.resolve() / "desktop", args.accel)
        print("USB HID desktop hot-plug, wheel scrolling and Hardware inventory passed")


if __name__ == "__main__":
    main()
