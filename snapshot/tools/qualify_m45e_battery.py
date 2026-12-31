#!/usr/bin/env python3
"""Check normal boot diagnostics and Resource Monitor's battery views in QEMU."""

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import time

from check_framebuffer import read_ppm
from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m16 import pixel
from qualify_m27_s5 import make_ecdt
from qualify_m32a_accounts import read
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38a import monitor
from qualify_m39a import launch_terminal
from qualify_m45d_monitor import active_application
from qualify_m45e import check_concise_boot_log


def boot(image, output, accel, tables=(), *, nvme=False):
    output.mkdir()
    disk = output / "guest.img"
    shutil.copyfile(image, disk)
    options = tuple(part for table in tables for part in ("-acpitable", f"file={table}"))

    def configure(args):
        if nvme:
            controller = next(index for index, arg in enumerate(args)
                              if arg.startswith("virtio-blk-pci,disable-legacy=on,drive=system,"))
            args[controller] = "nvme,drive=system,serial=M45E-POWER,addr=0c.0,bootindex=1"
            args[args.index("-machine") + 1] += ",sata=off"
            args += ["-device", "intel-iommu,intremap=off", "-nic", "none"]

    return disk, Guest(4, "guest", root=output, system_image=disk, graphics=True, ram=1024,
                       accel=accel, graphics_size=(800, 600), debug_exit=False,
                       extra_options=options, command_transform=configure)


def terminal(guest):
    guest.wait("init: desktop ready", timeout=75)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch_terminal(screen)
    origin = active_application(screen, (512, 312), "terminal")
    time.sleep(.5)
    return screen, origin


def observe(guest, disk, output, name, capture_log=False):
    log = "dmesg > ~/m45e-boot-log && " if capture_log else ""
    command(guest, f"{log}cat /sys/battery > ~/{name} && write ~/{name}-ready yes")
    snap = wait_file(guest, disk, output, f"/home/user/{name}-ready", b"yes", timeout=30)
    report = json.loads(read(snap, f"/home/user/{name}"))
    assert report["version"] == 1 and {"present", "charge_percent", "rate", "voltage_mv"} <= report.keys()
    (output / f"{name}.json").write_text(json.dumps(report, indent=2) + "\n")
    return report, snap


def normal_case(image, output, accel):
    disk, guest = boot(image, output, accel)
    with guest:
        screen, _ = terminal(guest)
        report, snap = observe(guest, disk, output, "battery-free", capture_log=True)
        assert report["present"] in (False, None) and report["charge_percent"] is None, report
        dmesg = read(snap, "/home/user/m45e-boot-log").decode()
        (output / "dmesg.txt").write_text(dmesg)
        for pattern in (
            r"CPU: .+ \(family: 0x[0-9a-f]+, model: 0x[0-9a-f]+, stepping: 0x[0-9a-f]+\)",
            r"ACPI validated MADT cpus=\d+",
            r"CLOCK source=TSC hz=\d+ calibration-reference=PIT",
            r"CLOCK selected=\w+ resolution-ns=\d+", r"DMI: SMBIOS \d+\.\d+", r"DMI: system manufacturer=.+",
        ):
            assert re.search(pattern, dmesg), pattern
        check_concise_boot_log(dmesg, guest.text())
        x, y = monitor(guest, screen)
        screen.see("battery-tab-absent", lambda frame: (
            pixel(frame, x + 216, y + 37) == bytes.fromhex("293749")
            and pixel(frame, x + 316, y + 37) == bytes.fromhex("1b222e")
        ))


def battery_case(image, output, accel, iasl):
    tables = output.parent / "tables"
    tables.mkdir()
    ecdt = tables / "ecdt.bin"
    make_ecdt(ecdt)
    prefix = tables / "battery"
    fixture = Path(__file__).with_name("fixtures") / "m44-power.asl"
    subprocess.run([iasl, "-D", "GULTALL_M44_DESKTOP", "-D", "GULTALL_M45E_BATTERY",
                    "-p", prefix, fixture], check=True)
    disk, guest = boot(image, output, accel, (ecdt, prefix.with_suffix(".aml")), nvme=True)
    with guest:
        guest.wait("NVMe 006000: namespace 1 ready")
        assert "xHCI controller ready" not in guest.text()
        screen, (terminal_x, terminal_y) = terminal(guest)
        charging, _ = observe(guest, disk, output, "charging")
        assert (charging["present"], charging["charge_percent"], charging["state"],
                charging["ac_connected"], charging["rate"], charging["voltage_mv"]) == (
                    True, 75, "charging", True, 5000, 11000), charging
        x, y = monitor(guest, screen)
        screen.see("battery-tab-present", lambda im: pixel(im, x + 316, y + 37) == bytes.fromhex("293749"))
        screen.click(x + 346, y + 39)
        screen.move(790, 540)
        screen.see("battery-selected", lambda im: pixel(im, x + 316, y + 37) == bytes.fromhex("2355a1"))

        def level(frame, percent):
            row = y + 175 + (368 - 225 - 1) * (100 - percent) // 100
            return sum(pixel(frame, column, row) == bytes.fromhex("68e977")
                       for column in range(x + 62, x + 612)) >= 2

        screen.see("battery-charging-75", lambda frame: level(frame, 75))
        deadline = time.monotonic() + 40
        while True:
            frame = read_ppm(guest.capture("battery-discharging-64", display=1))
            if level(frame, 64):
                break
            if time.monotonic() >= deadline:
                raise AssertionError("Resource Monitor did not plot the discharging observation")
            time.sleep(.3)
        assert level(frame, 75), "charging history was lost when switching to battery"
        screen.click(terminal_x + 86, terminal_y - 16)
        active_application(screen, (512, 288), "terminal-resumed")
        discharging, _ = observe(guest, disk, output, "discharging")
        assert discharging["charge_percent"] in (64, 7), discharging
        assert (discharging["present"], discharging["state"], discharging["ac_connected"],
                discharging["rate"], discharging["voltage_mv"]) == (
                    True, "discharging", False, 5000, 11000), discharging


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--iasl", default="iasl")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    normal_case(args.image.resolve(), out / "normal", args.accel)
    battery_case(args.image.resolve(), out / "synthetic", args.accel, args.iasl)
    print(f"{args.accel}: normal dmesg and Resource Monitor battery checks passed, including runtime ACPI on NVMe without xHCI")


if __name__ == "__main__":
    main()
