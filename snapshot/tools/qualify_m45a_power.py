#!/usr/bin/env python3
"""Check explicit power transitions after persistent native-storage I/O failure."""

import argparse
from pathlib import Path
import shutil

import gultall
from m36_launcher import launcher
from qualify_m26 import arm_flush_error, disk_stats, once_flush_error, wait_for
from qualify_m27_usb_root import PROMPT, command as text_command
from qualify_m29a import boot as boot_text
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m43a import terminal_ready


def transition(image, output, accel, action, force):
    output.mkdir(parents=True)
    disk = output / "boot.img"
    shutil.copyfile(image, disk)
    config = None
    if force:
        config = output / "flush.conf"
        once_flush_error(config)
        config.write_text(config.read_text().replace('once = "on"', 'once = "off"'))
    with boot(disk, output, action, accel, system_blkdebug=config) as guest:
        guest.wait("init: automatic login admitted account=1000")
        screen = launcher(guest)
        close_welcome(guest, screen, "owner-welcome")
        screen.menu()
        command(guest, "terminal")
        terminal_ready(screen, "power-terminal")
        if force:
            arm_flush_error(guest, disk)
            command(guest, action)
            failure = "power: native data checkpoint or flush failed: Io"
            guest.wait(failure)
            assert guest.qmp("query-status")["running"] and not guest.power_events
            prior = disk_stats(guest, "system")["failed_flush_operations"]
            assert prior >= 1
            command(guest, f"{action} --force")
            guest.wait("power: forced transition requested, recent writes may be lost")
            guest.wait(failure, count=2)
            guest.wait("power: services retired after forced storage preflight")
            # A terminal checkpoint can reject the second attempt without
            # sending another flush to the device.
            assert disk_stats(guest, "system")["failed_flush_operations"] >= prior
        else:
            command(guest, action)
            guest.wait("power: services retired and native storage flushed")
        if action == "shutdown":
            wait_for(
                lambda: guest.qmp("query-status")["status"] == "shutdown"
                and ("SHUTDOWN", "guest-shutdown") in guest.power_events,
                "guest power-off",
            )
        else:
            def reset_seen():
                guest.qmp("query-status")
                return ("RESET", "guest-reset") in guest.power_events

            wait_for(reset_seen, "guest reset")
            if not force:
                guest.wait("BOOT 1: kernel entry", count=2, timeout=75)
    print(f"{action}, force={force}: reached firmware ({accel})", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    system = args.output / "unauthorized.img"
    shutil.copyfile(args.image, system)
    with boot_text(args.output, "unauthorized", system, (), args.accel) as guest:
        guest.wait(PROMPT)
        result = text_command(guest, "shutdown --force")
        assert "error -13" in result and not guest.power_events, result
    for action in ("shutdown", "reboot"):
        for force in (True, False):
            transition(args.image, args.output / f"{action}-{force}", args.accel, action, force)


if __name__ == "__main__":
    main()
