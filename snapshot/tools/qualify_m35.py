#!/usr/bin/env python3
"""Observe production boot artwork, Esc, and sign-in through desktop readiness."""
import boot_configuration
import argparse
import json
from pathlib import Path
import re
import subprocess
import time

from check_framebuffer import read_ppm
from gultall import set_limine_timeout, version_label
from qualify_m11c import Guest
from qualify_m12c import has_console_text
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_greeter import focus
from qualify_m32a_login import boot_image
from qualify_m32b import content_origin
from qualify_m34a import replace_partition
from splash_pixels import ROOT, Splash


def fixture(system, enrolled, output, width, height, firmware, service_capture, greeter_failure,
            loader_timeout=0):
    output.mkdir()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    esp, root, _ = layout(disk).parts
    config = output / "limine.conf"
    raw = set_limine_timeout(config.read_text(), loader_timeout).replace(
        "1920x1080x32", f"{width}x{height}x32")
    if firmware:
        raw = raw.replace("cmdline: ", "cmdline: firmware-desktop ")
    config.write_text(raw)
    boot_configuration.store_text(output / "efi.img", config)
    replace_partition(disk, esp, output / "efi.img")

    if service_capture:
        # The extra native one-shot holds the services phase for capture. Init
        # waits on its real completion using the shipping service mechanism.
        service = output / "sleep.jsonc"
        service.write_text(json.dumps({
            "version": 1, "path": "/bin/sleep", "args": ["sleep", "4"],
            "wait": "once", "startup": "completed", "grants": [],
        }))
        result = subprocess.run(
            ["debugfs", "-w", "-R", f'write "{service}" /etc/init/services/15-m35-sleep.jsonc',
             output / "root.img"], check=True, capture_output=True, text=True)
        assert "Allocated inode:" in result.stdout, result
    if greeter_failure:
        subprocess.run(["debugfs", "-w", "-R", "rm /bin/greeter", output / "root.img"],
                       check=True, capture_output=True)
        missing = subprocess.run(["debugfs", "-R", "stat /bin/greeter", output / "root.img"],
                                 check=True, capture_output=True, text=True)
        assert "File not found" in missing.stderr, missing
    version = subprocess.check_output(
        ["debugfs", "-R", "cat /etc/version.jsonc", output / "root.img"], stderr=subprocess.DEVNULL)
    assert version == (ROOT / "config/version.jsonc").read_bytes()
    replace_partition(disk, root, output / "root.img")
    return disk


def observe(guest, name, display, predicate):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        image = read_ppm(guest.capture(name, display=display))
        if predicate(image):
            return
        time.sleep(.1)
    raise AssertionError(f"Missing {name} pixels. Serial tail: {guest.text()[-2000:]}")


def console_text(guest, name, text):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        path = guest.capture(name, display=0)
        if has_console_text(path, text):
            return path
        time.sleep(.05)
    raise AssertionError(f"Missing firmware text {text!r}. Serial tail: {guest.text()[-2000:]}")


def escape_hint(splash):
    if splash.panorama:
        return all(max(splash.at(x, y)) < 90 for x, y in ((1135, 724), (1140, 761)))
    # The mockup's high-contrast keycap border on the firmware splash.
    return all(min(splash.at(x, y)) >= 205 for x, y in (
        (1140, 727), (1106, 743), (1164, 743), (1135, 761),
    ))


def press_at_first_invitation(guest):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        splash = Splash(guest.capture("02-first-invitation", display=0))
        if escape_hint(splash):
            # Supply one press based on visible pixels, without waiting for
            # an input-readiness or presentation-window message from serial.
            guest.tap("esc", display=0)
            splash.label("Text mode", 1195, 721, 24, centered=False)
            return
    raise AssertionError(f"Missing visible Escape invitation. Serial tail: {guest.text()[-2000:]}")


def run(system, enrolled, output, accel, scenario, build_date):
    firmware = scenario not in ("normal", "details-late")
    early_escape = scenario in ("details-ps2", "details-virtio")
    late_escape = scenario == "details-late"
    greeter_failure = scenario == "failure"
    service_capture = not (early_escape or late_escape or greeter_failure)
    width, height, cpus = (1920, 1080, 2) if firmware else (800, 600, 4)
    disk = fixture(system, enrolled, output, width, height, firmware, service_capture, greeter_failure,
                   loader_timeout=int(late_escape))
    release = version_label((ROOT / "config/version.jsonc").read_bytes())
    display = 0 if firmware else 1
    options = {"extra_devices": ("virtio-mouse-pci,id=mouse,display=display0",), "keyboards": 1,
               "resolution": (width, height), "ps2_only": scenario == "details-ps2"} if firmware else {
                   "graphics_size": (width, height)}
    with Guest(cpus, "guest", root=output, graphics=not firmware, system_image=disk, ram=1024,
               debug_exit=False, accel=accel, **options) as guest:
        guest.wait(f"SPLASH ready: {release}")
        splash = Splash(guest.capture("01-splash", display=0))
        assert (splash.width, splash.height) == (width, height), (splash.width, splash.height)
        if early_escape:
            assert not escape_hint(splash), "Initial splash advertises Escape before keyboard startup"
            press_at_first_invitation(guest)
        splash.artwork()
        splash.version(release, build_date)
        assert splash.at(930, 590) == (255, 255, 255), "Initial progress advanced before service work"
        if greeter_failure:
            guest.wait("Startup stopped: [R]")
            guest.tap("r")
            guest.wait("Graphical sign-in failed; using text")
            guest.wait("init: local maintenance shell active")
            fallback = guest.capture("03-text-recovery", display=0)
            assert has_console_text(fallback, "Graphical sign-in failed; using text")
            assert has_console_text(fallback, "SPLASH complete: textual console active")
            assert guest.text().count("init: desktop greeter launch failed") == 3
            print(f"{accel}: failed greeter recovered to the text console", flush=True)
            return
        if late_escape:
            guest.wait("SPLASH input window open")
            time.sleep(.85)
            assert "Init reading service configuration" in guest.text()
            assert "init: graphical sign-in ready" not in guest.text()
            guest.tap("esc", display=0, delay=0)
        if early_escape or late_escape:
            guest.wait("SPLASH details: Escape pressed")
            # The smaller late-Escape console has already scrolled past the
            # CPU inventory. Check captured init progress on that display.
            before_escape = ("Starting graphical sign-in..." if late_escape
                             else f"CPUS discovered={cpus} online={cpus}")
            details = console_text(guest, "03-escape", before_escape)
            assert Splash(details).at(750, 400) in [(0, 0, 0), (255, 255, 255)]
        else:
            guest.wait("Init waiting for startup work")
            active = Splash(guest.capture("02-service-progress", display=0))
            active.artwork()
            active.version(release, build_date)
            usable = int(re.search(r"MEMORY supplied=\d+ usable=(\d+)", guest.text())[1]) >> 20
            active.label(f"{cpus} processors, {usable} MiB usable memory", 836, 505, 32)
            active.label("Init waiting for startup work", 836, 629, 30)
            assert active.at(900, 590) == (57, 121, 153) and active.at(1180, 590) == (255, 255, 255)

        guest.wait("init: graphical sign-in ready")
        observe(guest, "04-sign-in", display, focus)
        if not firmware:
            console_text(guest, "04-firmware-transcript", "Starting graphical sign-in...")
        user, password = FIXTURE_ACCOUNTS[1]
        type_text(guest, user, display)
        guest.tap("tab", display=display)
        observe(guest, "05-password", display, lambda image: focus(image, password=True))
        type_text(guest, password + "\n", display)
        guest.wait("init: manual login admitted account=1001")
        guest.wait("init: desktop ready")
        observe(guest, "06-desktop", display, lambda image: content_origin(image) is not None)
        log = guest.text()
        assert log.count("SPLASH details: Escape pressed") == int(early_escape or late_escape)
        tokens = ("event=3: System services ready",
                  "Starting graphical sign-in...", "event=0: Graphical sign-in ready",
                  "Starting graphical desktop...", "event=1: Graphical desktop ready")
        if service_capture:
            tokens = ("Init waiting for startup work", *tokens)
        positions = [log.index(token) for token in tokens]
        assert positions == sorted(positions) and "FATAL " not in log
    print(f"{accel}: {width}x{height} {scenario} boot passed", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path, help="Bitblast image containing both fixture accounts")
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--build-date", default="2026.11.27", help="Expected UTC build date, YYYY.MM.DD")
    scenarios = ("normal", "details-ps2", "details-virtio", "firmware", "failure", "details-late")
    parser.add_argument("--scenario", choices=scenarios, action="append",
                        help="run only the selected boot scenarios")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    for scenario in args.scenario or scenarios:
        run(args.system.resolve(), args.enrolled.resolve(), args.output.resolve() / scenario,
            args.accel, scenario, args.build_date)


if __name__ == "__main__":
    main()
