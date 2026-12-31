#!/usr/bin/env python3
"""Exercise desktop volume actions on a disposable native USB guest."""

import argparse
from pathlib import Path
from time import sleep
import shutil
import subprocess

from m36_launcher import launcher
from qualify_m16 import button, mouse, pixel
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import SIZE
from qualify_m39b import active_application
from qualify_m45a_hotplug import insert, media
from qualify_m45b_hid import boot, attach, select_mouse
from qualify_m45d_uas import attach_uas, set_attached, wait_partition

def qualify(system, output, accel):
    output.mkdir(parents=True)
    disk = output / "desktop.img"
    shutil.copyfile(system, disk)
    external = media(output, "external")
    volume = output / "external.ext4"
    subprocess.run(["e2label", volume, "USATEST"], check=True)
    replace_partition(external, layout(external).parts[0], volume)

    with boot(disk, output, "guest", accel) as guest:
        guest.wait("init: desktop ready", timeout=75)
        attach(guest, "mouse", 4)
        select_mouse(guest)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        before = guest.text()
        attach_uas(guest, external)
        wait_partition(guest, before)
        guest.wait("mountd: mounted /mnt/USATEST read-write")

        def right(x, y):
            screen.move(x, y)
            mouse(guest, button(True, "right"), display=1)
            mouse(guest, button(False, "right"), display=1)

        shade = bytes.fromhex("213248")
        selected = bytes.fromhex("245789")
        teal = bytes.fromhex("008080")
        # Enable icons on an already-mounted disk through the background menu.
        right(300, 52)
        screen.see("desktop-volume-preference", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 171)
        screen.see("volume-visible", lambda im: pixel(im, 61, 246) != teal)

        right(61, 246)
        screen.see("volume-open-menu", lambda im: pixel(im, 260, 250) == shade)
        screen.click(103, 260)
        active_application(screen, SIZE, "volume-file-manager")
        screen.chord("alt", "f4")
        sleep(1)

        # Launch Terminal rooted in the volume. Keep its cwd pinned for unmount.
        right(61, 246)
        screen.see("volume-menu", lambda im: pixel(im, 260, 250) == shade)
        screen.click(103, 282)
        terminal = active_application(screen, (512, 288), "volume-terminal")
        sleep(0.8)
        command(guest, "pwd > ~/m45d-volume-cwd")
        wait_file(guest, disk, output, "/home/user/m45d-volume-cwd", b"/mnt/USATEST")

        right(61, 246)
        screen.see("volume-unmount-menu", lambda im: pixel(im, 260, 250) == shade)
        screen.click(103, 309)
        panel_x = (screen.width - 400) // 2
        panel_y = (screen.top - 82) // 2
        screen.see("volume-busy-dialog", lambda im: pixel(im, panel_x + 375, panel_y + 58) == selected)
        screen.key("esc")
        screen.click(terminal[0] + 180, terminal[1] - 18)
        sleep(0.5)
        command(guest, "exit")
        sleep(2)

        right(61, 246)
        screen.see("volume-retry-menu", lambda im: pixel(im, 260, 250) == shade)
        screen.click(103, 309)
        screen.see("volume-icon-unmounted", lambda im: pixel(im, 61, 246) == teal)

        before = guest.text()
        set_attached(guest, False)
        sleep(1)
        set_attached(guest, True)
        wait_partition(guest, before)
        guest.wait("mountd: mounted /mnt/USATEST read-write", count=2)
        screen.see("volume-reconnected", lambda im: pixel(im, 61, 246) != teal)
        duplicate = media(output, "duplicate")
        volume = output / "duplicate.ext4"
        subprocess.run(["e2label", volume, "USATEST"], check=True)
        replace_partition(duplicate, layout(duplicate).parts[0], volume)
        partition = insert(guest, duplicate, "duplicate")
        guest.wait(f"mountd: mounted /mnt/USATEST ({Path(partition).name}) read-write")
        screen.see("two-volume-icons", lambda im: pixel(im, 61, 316) != teal)

        # Removing the UAS drive leaves the other same-label volume visible.
        set_attached(guest, False)
        screen.see("volume-disconnected", lambda im: pixel(im, 61, 316) == teal
                   and pixel(im, 61, 246) != teal)

        right(300, 52)
        screen.see("hide-volume-menu", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 171)
        screen.see("remaining-volume-hidden", lambda im: pixel(im, 61, 246) == teal)
        right(300, 52)
        screen.see("show-volume-menu", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 171)
        screen.see("remaining-volume-restored", lambda im: pixel(im, 61, 246) != teal)

        # R45D-05: Control Panel -> Appearance -> Desktop Removable Volumes checkbox
        # shares the same preference with the background menu.
        accent = bytes.fromhex("8cb8ff")
        input_bg = bytes.fromhex("141e2c")
        right(300, 52)
        screen.see("configure-desktop-menu", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 145)
        app = active_application(screen, (522, 352), "appearance-open")
        # Switch to Desktop tab and verify Removable Volumes is checked.
        screen.click(app[0] + 443, app[1] + 24)
        screen.see(
            "appearance-desktop-checked",
            lambda im: pixel(im, app[0] + 28, app[1] + 161) == accent,
        )
        # Uncheck via mouse and Cancel: volume stays visible.
        screen.click(app[0] + 33, app[1] + 166)
        screen.see(
            "appearance-desktop-unchecked",
            lambda im: pixel(im, app[0] + 28, app[1] + 161) == input_bg,
        )
        screen.click(app[0] + 329, app[1] + 332)
        sleep(0.5)
        screen.see("volume-still-visible-after-cancel", lambda im: pixel(im, 61, 246) != teal)

        # Reopen Appearance, toggle via keyboard (Tab x4 + Space) and Apply.
        right(300, 52)
        screen.see("configure-desktop-menu-2", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 145)
        app = active_application(screen, (522, 352), "appearance-reopen")
        screen.click(app[0] + 443, app[1] + 24)
        screen.see(
            "appearance-desktop-rechecked",
            lambda im: pixel(im, app[0] + 28, app[1] + 161) == accent,
        )
        for _ in range(4):
            screen.key("tab")
        screen.key("spc")
        screen.see(
            "appearance-desktop-kbd-unchecked",
            lambda im: pixel(im, app[0] + 28, app[1] + 161) == input_bg,
        )
        screen.click(app[0] + 450, app[1] + 332)
        screen.see("volume-hidden-via-appearance-apply", lambda im: pixel(im, 61, 246) == teal)
        # Re-enable via mouse and click OK.
        screen.click(app[0] + 33, app[1] + 166)
        screen.see(
            "appearance-desktop-reenabled",
            lambda im: pixel(im, app[0] + 28, app[1] + 161) == accent,
        )
        screen.click(app[0] + 208, app[1] + 332)
        screen.see("volume-restored-via-appearance-ok", lambda im: pixel(im, 61, 246) != teal)

        # R45D-01: Drag the volume icon to open space, move Home to the fourth cell,
        # then reconnect the UAS drive; all icons remain distinct and non-overlapping.
        def drag(x0, y0, x1, y1):
            screen.move(x0, y0)
            mouse(guest, button(True, "left"), display=1)
            screen.move(x1, y1)
            mouse(guest, button(False, "left"), display=1)

        drag(61, 246, 260, 120)
        screen.see(
            "volume-dragged",
            lambda im: pixel(im, 260, 120) != teal and pixel(im, 61, 246) == teal,
        )
        drag(61, 106, 61, 246)
        screen.see(
            "home-moved-to-fourth-cell",
            lambda im: pixel(im, 61, 246) != teal and pixel(im, 61, 106) == teal,
        )
        before = guest.text()
        set_attached(guest, True)
        wait_partition(guest, before)
        guest.wait("mountd: mounted /mnt/USATEST read-write", count=3)
        # Reconnected UAS volume takes an unoccupied cell (cell 4 at y=316) without
        # obscuring Home (cell 3 at y=246) or moving the dragged BOT volume at (260, 120).
        screen.see(
            "reconnected-volume-unoccupied",
            lambda im: pixel(im, 61, 316) != teal
            and pixel(im, 61, 246) != teal
            and pixel(im, 260, 120) != teal,
        )

        # R45D-01 follow-up: Hide volumes, move Home into the dragged volume's spot,
        # then show volumes again. Home keeps the spot, the displaced volume takes a
        # free cell across refreshes, right-click at (260, 120) opens Home's one-row
        # menu, and moving Home away does not pull the volume back to (260, 120).
        right(300, 52)
        screen.see("hide-volume-before-reuse", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 171)
        screen.see(
            "volumes-hidden-before-reuse",
            lambda im: pixel(im, 260, 120) == teal
            and pixel(im, 61, 316) == teal
            and pixel(im, 61, 246) != teal,
        )
        drag(61, 246, 260, 120)
        screen.see(
            "home-moved-to-vacated-spot",
            lambda im: pixel(im, 260, 120) != teal and pixel(im, 61, 246) == teal,
        )
        right(300, 52)
        screen.see("show-volume-after-reuse", lambda im: pixel(im, 501, 55) == shade)
        screen.click(365, 171)
        screen.see(
            "restored-volume-yields-to-home",
            lambda im: pixel(im, 260, 120) != teal
            and pixel(im, 61, 246) != teal
            and pixel(im, 61, 316) != teal,
        )
        sleep(2)
        screen.see(
            "restored-volume-after-refresh",
            lambda im: pixel(im, 260, 120) != teal
            and pixel(im, 61, 246) != teal
            and pixel(im, 61, 316) != teal,
        )
        right(260, 120)
        screen.see(
            "home-menu-at-reused-spot",
            lambda im: pixel(im, 460, 124) == shade and pixel(im, 460, 176) == teal,
        )
        screen.key("esc")
        screen.see(
            "home-menu-dismissed",
            lambda im: pixel(im, 460, 124) != shade,
        )
        drag(260, 120, 400, 300)
        screen.see(
            "displaced-volume-stays-put",
            lambda im: pixel(im, 260, 120) == teal
            and pixel(im, 61, 246) != teal
            and pixel(im, 61, 316) != teal
            and pixel(im, 400, 300) != teal,
        )

        # R45D-04: Capture System Properties -> Hardware with both UAS and BOT storage.
        right(61, 176)
        screen.see("filesystem-menu", lambda im: pixel(im, 260, 180) == shade)
        screen.click(103, 214)
        props = active_application(screen, (595, 456), "system-properties")
        # Hardware tab is the third tab in System Properties (General, Computer, Hardware, Advanced).
        screen.click(props[0] + 350, props[1] + 22)
        sleep(0.3)
        screen.key("pgdn")
        screen.key("pgdn")
        sleep(0.3)
        guest.capture("hardware-usb-storage")

    print("Desktop volume setting, Appearance checkbox, drag/placement, hide/show conflict handling, Hardware icons, Terminal cwd, busy dialog, unmount retry, reconnect and removal passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    args = parser.parse_args()
    qualify(args.image.resolve(), args.output.resolve(), args.accel)
