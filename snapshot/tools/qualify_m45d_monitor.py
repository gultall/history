#!/usr/bin/env python3
"""Exercise removable whole-disk /sys/disk reports and Resource Monitor Disk I/O."""

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
from time import monotonic, sleep

from m36_launcher import launcher
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m27_usb_root import PROMPT, command as console_command
from qualify_m29a import boot as console_boot
from qualify_m30a import layout
from qualify_m32a_accounts import read as ext4_read
from qualify_m32b import region
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command as gui_command, wait_file
from qualify_m38a import BLUE, CYAN, GREEN, HEIGHT, WIDTH, color_count, monitor
from qualify_m39b import active_application
from qualify_m45a_hotplug import insert, media
from qualify_m45a_recovery_mount import installed_recovery
from qualify_m45b_hid import attach, boot as desktop_boot, select_mouse
from qualify_m45d_uas import attach_uas, set_attached, wait_partition

PANEL = bytes.fromhex("101720")
ID_PATTERN = re.compile(r"^usb\d+(?:\.\d+)?-\d+$")
ANSI_ESCAPE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")


def list_sys_disks(guest):
    raw = ANSI_ESCAPE.sub("", console_command(guest, "ls /sys/disk"))
    entries = []
    for line in raw.splitlines():
        text = line.strip()
        if not text or text == "ls /sys/disk" or "gultall:" in text:
            continue
        for token in text.split():
            name = token.rstrip("/")
            if name and name not in (".", ".."):
                entries.append(name)
    return entries


def wait_sys_disks(guest, predicate, description, timeout=15.0):
    deadline = monotonic() + timeout
    last = []
    while monotonic() < deadline:
        last = list_sys_disks(guest)
        if predicate(last):
            return last
        sleep(0.25)
    raise AssertionError(f"timed out waiting for {description}; saw {last!r}")


def read_console_stats(guest, disk_id):
    raw = console_command(guest, f"cat /sys/disk/{disk_id}/stats")
    for line in raw.splitlines():
        text = line.strip()
        if text.startswith("{") and text.endswith("}"):
            data = json.loads(text)
            assert data["version"] == 2, data
            return data
    raise AssertionError(f"missing JSON stats for {disk_id}: {raw!r}")


def qualify_console(image, output, accel):
    output.mkdir(parents=True)
    system = installed_recovery(image, output)
    uas = media(output, "uas")
    bot = media(output, "bot")

    with console_boot(output, "guest", system, (), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)

        baseline = set(list_sys_disks(guest))
        assert baseline, "expected at least one static /sys/disk entry"
        for disk_id in sorted(baseline):
            stats = read_console_stats(guest, disk_id)
            assert stats["device_name"] == disk_id, (disk_id, stats)

        # Attach UAS disk and verify fresh boot-local ID, device_name and capacity.
        before = guest.text()
        attach_uas(guest, uas)
        guest.wait("UAS transport")
        uas_part = wait_partition(guest, before)
        uas_dev = Path(uas_part).name[:-2]
        disks = wait_sys_disks(
            guest,
            lambda items: len(set(items) - baseline) == 1,
            "UAS /sys/disk entry",
        )
        uas_id1 = next(iter(set(disks) - baseline))
        assert ID_PATTERN.match(uas_id1), uas_id1
        s0 = read_console_stats(guest, uas_id1)
        assert s0["device_name"] == uas_dev, (uas_dev, s0)
        assert s0["capacity_bytes"] == uas.stat().st_size, (uas.stat().st_size, s0)
        assert s0["logical_block_bytes"] > 0, s0

        # Real read and write I/O + flush via unmount must advance all counters.
        assert "Mounted /mnt/uas" in console_command(guest, f"disk mount {uas_part} /mnt/uas")
        assert "error " not in console_command(guest, "cat /mnt/uas/cold > /mnt/uas/note")
        assert f"Unmounted {uas_part}" in console_command(guest, f"disk unmount {uas_part}")
        s1 = read_console_stats(guest, uas_id1)
        for key in ("read_operations", "write_operations", "read_bytes", "write_bytes"):
            assert s1[key] > s0[key], (key, s0, s1)

        # Idle interval: timestamp advances while counters stay flat.
        sleep(2.1)
        s2 = read_console_stats(guest, uas_id1)
        assert s2["sampled_at_ns"] > s1["sampled_at_ns"], (s1, s2)
        for key in ("read_operations", "write_operations", "read_bytes", "write_bytes"):
            assert s2[key] == s1[key], (key, s1, s2)

        # Attach Bulk-Only disk and verify its report and read counters.
        known = baseline | {uas_id1}
        bot_part = insert(guest, bot, "bot-media")
        bot_dev = Path(bot_part).name[:-2]
        disks = wait_sys_disks(
            guest,
            lambda items: len(set(items) - known) == 1,
            "Bulk-Only /sys/disk entry",
        )
        bot_id = next(iter(set(disks) - known))
        assert ID_PATTERN.match(bot_id), bot_id
        b0 = read_console_stats(guest, bot_id)
        assert b0["device_name"] == bot_dev, (bot_dev, b0)
        assert b0["capacity_bytes"] == bot.stat().st_size, (bot.stat().st_size, b0)
        assert "Mounted /mnt/bot" in console_command(
            guest, f"disk mount --read-only {bot_part} /mnt/bot"
        )
        assert "error " not in console_command(guest, "cksum /mnt/bot/cold")
        assert f"Unmounted {bot_part}" in console_command(guest, f"disk unmount {bot_part}")
        b1 = read_console_stats(guest, bot_id)
        assert b1["read_operations"] > b0["read_operations"], (b0, b1)
        assert b1["read_bytes"] > b0["read_bytes"], (b0, b1)

        # Detach UAS: old report disappears and returns -2; other disks stay readable.
        set_attached(guest, False)
        wait_sys_disks(
            guest,
            lambda items: uas_id1 not in items,
            f"retirement of {uas_id1}",
        )
        retired = console_command(guest, f"cat /sys/disk/{uas_id1}/stats")
        assert "error -2" in retired, retired
        read_console_stats(guest, bot_id)
        for disk_id in sorted(baseline):
            read_console_stats(guest, disk_id)

        # Reconnect on same port: fresh ID, same device_name, fresh baseline.
        before = guest.text()
        set_attached(guest, True)
        uas_part2 = wait_partition(guest, before)
        assert Path(uas_part2).name[:-2] == uas_dev, (uas_dev, uas_part2)
        known_without_uas = baseline | {bot_id}
        disks = wait_sys_disks(
            guest,
            lambda items: len(set(items) - known_without_uas) == 1,
            "reconnected UAS /sys/disk entry",
        )
        uas_id2 = next(iter(set(disks) - known_without_uas))
        assert ID_PATTERN.match(uas_id2) and uas_id2 != uas_id1, (uas_id1, uas_id2)
        r0 = read_console_stats(guest, uas_id2)
        assert r0["device_name"] == uas_dev, (uas_dev, r0)
        assert r0["read_bytes"] < s1["read_bytes"], (r0, s1)

        # Fast detach/reattach between samples gets yet another fresh ID.
        set_attached(guest, False)
        sleep(0.6)
        before = guest.text()
        set_attached(guest, True)
        wait_partition(guest, before)
        disks = wait_sys_disks(
            guest,
            lambda items: uas_id2 not in items and len(set(items) - known_without_uas) == 1,
            "fast-reconnected UAS /sys/disk entry",
        )
        uas_id3 = next(iter(set(disks) - known_without_uas))
        assert ID_PATTERN.match(uas_id3) and uas_id3 not in (uas_id1, uas_id2), (
            uas_id1,
            uas_id2,
            uas_id3,
        )

        # Remove Bulk-Only disk and confirm root remains usable.
        guest.qmp("device_del", {"id": "usb-bot-media"})
        wait_sys_disks(
            guest,
            lambda items: bot_id not in items,
            f"retirement of {bot_id}",
        )
        assert "Milestone 45d" in console_command(guest, "cat /etc/version.jsonc")


def labeled_ext4_disk(output, name, label):
    disk = media(output, name)
    volume = output / f"{name}.ext4"
    subprocess.run(["e2label", volume, label], check=True)
    replace_partition(disk, layout(disk).parts[0], volume)
    return disk


def is_selected_blue(raw):
    count = 0
    for i in range(0, len(raw), 3):
        r, g, b = raw[i], raw[i + 1], raw[i + 2]
        if b > 140 and b > r + 70:
            count += 1
    return count > 200


def row_has_icon(raw):
    non_panel = sum(raw[i : i + 3] != PANEL for i in range(0, len(raw), 3))
    return non_panel > 40


def qualify_gui(image, output, accel):
    output.mkdir(parents=True)
    disk = output / "desktop.img"
    shutil.copyfile(image, disk)
    uas = labeled_ext4_disk(output, "uas-gui", "USAMON")
    bot = labeled_ext4_disk(output, "bot-gui", "BOTMON")

    def user_file(name):
        return f"/home/user/{name}"

    def snapshot_json(snapshot, name):
        data = json.loads(ext4_read(snapshot, user_file(name)).decode())
        assert data["version"] == 2, data
        return data

    def snapshot_list(snapshot, name):
        raw = ANSI_ESCAPE.sub("", ext4_read(snapshot, user_file(name)).decode())
        result = []
        for tok in raw.split():
            item = tok.rstrip("/")
            if item and item not in (".", ".."):
                result.append(item)
        return result

    with desktop_boot(disk, output, "guest", accel) as guest:
        guest.wait("init: desktop ready", timeout=75)
        attach(guest, "mouse", 4)
        select_mouse(guest)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")

        # Launch Terminal first so Alt+Tab switches cleanly between Terminal and Resource Monitor.
        screen.menu()
        type_text(guest, "terminal")
        sleep(0.3)
        screen.key("ret")
        active_application(screen, (512, 288), "terminal")
        sleep(0.5)
        gui_command(guest, "ls /sys/disk > ~/disks-base && write ~/base-ready yes")
        base_snap = wait_file(guest, disk, output, user_file("base-ready"), b"yes")
        base_disks = set(snapshot_list(base_snap, "disks-base"))
        assert base_disks, "expected static disk in GUI guest"

        # Launch Resource Monitor and open the Disk I/O tab.
        x, y = monitor(guest, screen)
        screen.click(x + 228, y + 37)
        screen.move(790, 540)
        screen.see("disk-tab-initial", lambda im: pixel(im, x + 214, y + 29) == BLUE)

        disk_side = min(185, max(112, WIDTH // 4))
        disk_plot = (x + disk_side + 48, y + 98, WIDTH - disk_side - 73, HEIGHT - 302)
        disk_plot_active = (
            disk_plot[0],
            disk_plot[1],
            disk_plot[2],
            disk_plot[3] - 8,
        )

        def row_present(im, row):
            ry = y + 92 + row * 32
            return row_has_icon(region(im, x + 20, ry + 4, 24, 24))

        def row_selected(im, row):
            ry = y + 92 + row * 32
            return is_selected_blue(region(im, x + 14, ry, disk_side - 16, 30))

        def click_row(row):
            ry = y + 92 + row * 32
            screen.click(x + 60, ry + 15)
            screen.move(790, 540)

        screen.see(
            "initial-single-disk",
            lambda im: row_present(im, 0) and row_selected(im, 0) and not row_present(im, 1),
        )

        # Attach UAS volume and select it in Resource Monitor.
        before = guest.text()
        attach_uas(guest, uas)
        wait_partition(guest, before)
        guest.wait("mountd: mounted /mnt/USAMON read-write")
        screen.see("uas-row-appeared", lambda im: row_present(im, 1))
        click_row(1)
        screen.see("uas-row-selected", lambda im: row_selected(im, 1))

        # Capture before stats and drive sustained read+write I/O on UAS.
        screen.chord("alt", "tab")
        sleep(0.3)
        gui_command(guest, "ls /sys/disk > ~/disks-uas && write ~/uas-list-ready yes")
        uas_list_snap = wait_file(guest, disk, output, user_file("uas-list-ready"), b"yes")
        uas_added = set(snapshot_list(uas_list_snap, "disks-uas")) - base_disks
        assert len(uas_added) == 1, uas_added
        uas_id = next(iter(uas_added))
        gui_command(
            guest,
            f"cat /sys/disk/{uas_id}/stats > ~/uas-before && write ~/uas-before-ready yes",
        )
        uas_before_snap = wait_file(guest, disk, output, user_file("uas-before-ready"), b"yes")
        uas_before = snapshot_json(uas_before_snap, "uas-before")

        gui_command(
            guest,
            "cat /mnt/USAMON/cold > /mnt/USAMON/note && cat /mnt/USAMON/cold > /mnt/USAMON/note "
            "&& cat /mnt/USAMON/cold > /mnt/USAMON/note && write ~/uas-io-done yes",
        )
        screen.chord("alt", "tab")
        screen.see(
            "uas-active-rw",
            lambda im: row_selected(im, 1)
            and color_count(region(im, *disk_plot_active), GREEN) > 6
            and color_count(region(im, *disk_plot_active), CYAN) > 6,
        )
        wait_file(guest, disk, output, user_file("uas-io-done"), b"yes")

        # Verify UAS counters advanced, then observe idle state.
        screen.chord("alt", "tab")
        sleep(0.3)
        gui_command(
            guest,
            f"cat /sys/disk/{uas_id}/stats > ~/uas-after && write ~/uas-after-ready yes",
        )
        uas_after_snap = wait_file(guest, disk, output, user_file("uas-after-ready"), b"yes")
        uas_after = snapshot_json(uas_after_snap, "uas-after")
        for key in ("read_operations", "write_operations", "read_bytes", "write_bytes"):
            assert uas_after[key] > uas_before[key], (key, uas_before, uas_after)

        screen.chord("alt", "tab")
        sleep(3.2)
        screen.see("uas-idle", lambda im: row_selected(im, 1))

        # Attach Bulk-Only disk, select it, and observe read activity.
        insert(guest, bot, "bot-gui")
        guest.wait("mountd: mounted /mnt/BOTMON read-write")
        screen.see("bot-row-appeared", lambda im: row_present(im, 2))
        click_row(2)
        screen.see("bot-row-selected", lambda im: row_selected(im, 2))

        screen.chord("alt", "tab")
        sleep(0.3)
        gui_command(guest, "ls /sys/disk > ~/disks-bot && write ~/bot-list-ready yes")
        bot_list_snap = wait_file(guest, disk, output, user_file("bot-list-ready"), b"yes")
        bot_added = set(snapshot_list(bot_list_snap, "disks-bot")) - base_disks - {uas_id}
        assert len(bot_added) == 1, bot_added
        bot_id = next(iter(bot_added))
        gui_command(
            guest,
            f"cat /sys/disk/{bot_id}/stats > ~/bot-before && write ~/bot-before-ready yes",
        )
        bot_before_snap = wait_file(guest, disk, output, user_file("bot-before-ready"), b"yes")
        bot_before = snapshot_json(bot_before_snap, "bot-before")

        gui_command(
            guest,
            "cksum /mnt/BOTMON/cold && cat /mnt/BOTMON/cold > /mnt/BOTMON/note "
            "&& write ~/bot-io-done yes",
        )
        screen.chord("alt", "tab")
        screen.see(
            "bot-active-rw",
            lambda im: row_selected(im, 2)
            and color_count(region(im, *disk_plot_active), GREEN) > 6
            and color_count(region(im, *disk_plot_active), CYAN) > 6,
        )
        wait_file(guest, disk, output, user_file("bot-io-done"), b"yes")
        screen.chord("alt", "tab")
        sleep(0.3)
        gui_command(
            guest,
            f"cat /sys/disk/{bot_id}/stats > ~/bot-after && write ~/bot-after-ready yes",
        )
        bot_after_snap = wait_file(guest, disk, output, user_file("bot-after-ready"), b"yes")
        bot_after = snapshot_json(bot_after_snap, "bot-after")
        assert bot_after["read_bytes"] > bot_before["read_bytes"], (bot_before, bot_after)
        assert bot_after["read_operations"] > bot_before["read_operations"], (
            bot_before,
            bot_after,
        )

        # Select UAS row and detach while Resource Monitor is sampling.
        screen.chord("alt", "tab")
        click_row(1)
        screen.see("uas-reselected", lambda im: row_selected(im, 1))
        set_attached(guest, False)
        screen.see(
            "after-uas-removal",
            lambda im: not row_present(im, 2)
            and row_present(im, 0)
            and row_present(im, 1)
            and (row_selected(im, 0) or row_selected(im, 1)),
        )

        # Reconnect UAS, select it, then perform a fast detach/reattach between samples.
        before = guest.text()
        set_attached(guest, True)
        wait_partition(guest, before)
        screen.see("uas-reconnected", lambda im: row_present(im, 2))
        click_row(2)
        screen.see("uas-reconnected-selected", lambda im: row_selected(im, 2))

        set_attached(guest, False)
        sleep(0.6)
        before = guest.text()
        set_attached(guest, True)
        wait_partition(guest, before)
        screen.see("uas-fast-reattached", lambda im: row_present(im, 2))
        click_row(2)
        sleep(1.3)
        screen.see(
            "uas-fresh-baseline",
            lambda im: row_selected(im, 2)
            and color_count(region(im, *disk_plot_active), GREEN) == 0
            and color_count(region(im, *disk_plot_active), CYAN) == 0,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    image = args.image.resolve()
    qualify_console(image, output / "console", args.accel)
    qualify_gui(image, output / "gui", args.accel)
    print("Removable disk reports and Resource Monitor hot-plug passed")


if __name__ == "__main__":
    main()
