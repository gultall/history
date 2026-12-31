#!/usr/bin/env python3
"""Collect installed-guest performance trials and framebuffer witnesses."""

import boot_configuration
import argparse
from datetime import datetime, timezone
import gzip
import os
from pathlib import Path
from statistics import median
import subprocess
import time

from m36_launcher import CASCADE_LEFT, active_origin, launcher
import gultall
from qualify_boot_time import MARKERS, digest, write_json
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel, read_ppm
from qualify_m32a_login import boot_image
from qualify_m30a import layout
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34d import data_snapshot
from qualify_m34a import ICONS, artwork, opaque_points, replace_partition
from qualify_m36a import ALICE, close_welcome
from qualify_m36f import BAR, BLUE, ICON as CALCULATOR_ICON, INK
from qualify_m37a_administrator import command
from qualify_m39a import editor_origin, read_file

BOOT = {
    "firmware_handoff": "BdsDxe: starting",
    "kernel": MARKERS["kernel"],
    "device_discovery": "BOOT 7: validating ACPI",
    "smp": "BOOT 8: preparing processors",
    "mount": "STARTUP kernel: Mounting system volumes",
    "data_mounted": "ext4: mounted /data PARTUUID",
    "splash_wait": "SPLASH input window open",
    "start_init": "BOOT: starting /bin/init from system root",
    "init": "Init configuring default seat",
    "services": "Init reading service configuration",
    "greeter": "Starting graphical sign-in",
    "sign_in": MARKERS["sign_in"],
}
NS_PER_MS = 1_000_000
TERMINAL_ICON = opaque_points(gultall.ROOT / "config/icons/terminal.png")


def clock():
    return time.monotonic_ns()


def boot_trace(guest, result, capture_splash, build_date):
    assert guest.qmp("query-status")["status"] == "prelaunch"
    start = clock()
    guest.qmp("cont")
    result["resume_request_ns"] = start
    result["resume_ack_ns"] = clock()
    events = result["boot_ns"] = {}
    deadline = start + 90_000_000_000
    while clock() < deadline:
        transcript = guest.text(raw=True)
        observed = clock()
        if "FATAL" in transcript or "USER_FAULT" in transcript or guest.proc.poll() is not None:
            raise ValueError(transcript[-2000:])
        for name, marker in BOOT.items():
            if marker in transcript:
                events.setdefault(name, observed - start)
        if "sign_in" in events:
            missing = BOOT.keys() - events.keys()
            if missing:
                raise ValueError(f"missing boot markers {sorted(missing)}")
            return
        if capture_splash and "splash_wait" in events:
            label_pixels(guest.capture("m42b-splash", display=0), "Milestone 42b", 181,
                         build_date=build_date)
            capture_splash = False
        time.sleep(.005)
    raise ValueError(f"graphical sign-in timeout: {transcript[-2000:]}")


def calculator_origin(image):
    point = active_origin(image, BAR)
    if point is not None and pixel(image, point[0] + 8, point[1] + 34) == BLUE:
        return point
    return None


def sample(guest, name, observe, samples, period):
    end = clock() + 10_000_000_000
    while clock() < end:
        before = clock()
        path = guest.capture(name, display=1)
        received = clock()
        image = read_ppm(path)
        value = observe(image)
        checked = clock()
        samples.append([before, received, checked, bool(value)])
        if value:
            return value, received
        time.sleep(period)
    raise ValueError(f"missing visible witness for {name}: {guest.text()[-1500:]}")


def block_stats(guest):
    # Parent backing-node time is included in the top-level request. Retain
    # both records without adding their costs together.
    return guest.qmp("query-blockstats")


def launch(guest, screen, name, run, result, period):
    is_editor = name == "editor"
    origin = editor_origin if is_editor else calculator_origin
    icon = ICONS["editor"] if is_editor else CALCULATOR_ICON
    witness = f"{name}-{run}"
    menu_row = screen.search(name, icon)
    screen.move(CASCADE_LEFT + 38, menu_row + 12)
    screen.see(f"{witness}-hover", lambda im: artwork(im, CASCADE_LEFT + 11, menu_row, icon))
    result["block_before"] = block_stats(guest)
    result["activation_ns"] = clock()
    mouse(guest, button(True), button(False))
    result["activation_ack_ns"] = clock()

    def document(image, point):
        x, y = point
        if is_editor:
            return region(image, x + 4, y + 25, 25, 42)
        return region(image, x + 6, y + 94, 452, 29)

    def initial(image):
        point = origin(image)
        if point is None:
            return None
        contents = document(image, point)
        if not is_editor and not any(contents[i:i + 3] == INK for i in range(0, len(contents), 3)):
            return None
        return point, contents

    (point, before), first = sample(guest, f"{witness}-frame", initial,
                                     result["frame_samples"], period)
    result["first_frame_ns"] = first
    result["input_request_ns"] = clock()
    guest.tap("x" if is_editor else "7", display=1, delay=0)
    result["input_ack_ns"] = clock()

    def changed(image):
        if origin(image) != point:
            return False
        after = document(image, point)
        if not is_editor:
            return after != before
        # The caret alone occupies two rows. A document witness must contain
        # changes on at least four rows within the first two character cells.
        stride = 25 * 3
        return sum(before[i:i + stride] != after[i:i + stride]
                   for i in range(0, len(before), stride)) >= 4

    _, response = sample(guest, f"{witness}-response", changed,
                         result["response_samples"], period)
    result["response_ns"] = response
    result["block_after"] = block_stats(guest)
    if is_editor:
        screen.chord("ctrl", "z")
    screen.chord("alt", "f4")
    screen.see(f"{witness}-closed", lambda im: origin(im) is None)


def guest_files(guest, disk, directory, name, shell, result, timeout=30):
    # Only pause briefly to copy the data partition. Keep the command's output
    # and exit status even when the guest workload fails.
    short_name = {"fetch": "f", "sys-summary": "s", "klog": "k", "io": "i", "memory": "m"}[name]
    guest_name = f"~/.m42{short_name}"
    command(guest, f"{shell} >{guest_name} 2>{guest_name}e "
                   f"&& write {guest_name}r yes || write {guest_name}r no")
    address = f"/home/{ALICE[0]}/.m42{short_name}"
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        time.sleep(2)
        paused = clock()
        snapshot = data_snapshot(disk, directory, "witness.ext4", guest)
        result.setdefault("snapshot_intervals_ns", []).append([name, paused, clock()])
        check = subprocess.run(["debugfs", "-R", f"cat {address}r", snapshot],
                               check=True, capture_output=True)
        status = check.stdout.strip()
        if status:
            raw = read_file(snapshot, address)
            (directory / f"{name}.txt").write_bytes(raw)
            (directory / f"{name}-stderr.txt").write_bytes(read_file(snapshot, address + "e"))
            if status != b"yes":
                raise ValueError(f"guest command {name} failed. See retained stdout and stderr")
            snapshot.unlink()
            return raw
    raise ValueError(f"guest command {name} timed out")

def trial(disk, output, name, args, *, application=None, benchmarks=False, capture_splash=False):
    result = {"name": name, "started_utc": datetime.now(timezone.utc).isoformat()}
    directory = output / name
    directory.mkdir()
    try:
        writable = benchmarks or application is not None or args.raw_boot
        if writable:
            copy = directory / "trial.img"
            subprocess.run(["cp", "--reflink=auto", "--sparse=always", disk, copy], check=True)
            disk = copy
        options = ("-S",) if writable else ("-S", "-snapshot")
        with Guest(args.cpus, name, root=output, system_image=disk, graphics=True,
                   graphics_size=(800, 600), ram=args.ram, accel=args.accel,
                   debug_exit=False, extra_options=options) as guest:
            result["qemu_command"] = guest.command
            result["block_devices"] = guest.qmp("query-block")
            boot_trace(guest, result, capture_splash, args.build_date)
            result["sign_in_block"] = block_stats(guest)
            if application or benchmarks:
                sign_in(guest, *ALICE, 1001, 1)
                screen = launcher(guest)
                close_welcome(guest, screen, "welcome")
                time.sleep(.35)
            if application:
                result["launch"] = {}
                for run in ["first", "relaunch"]:
                    row = result["launch"][run] = {"frame_samples": [], "response_samples": []}
                    launch(guest, screen, application, run, row, args.capture_interval)
            if benchmarks or (application and args.trace):
                terminal_row = screen.search("terminal", TERMINAL_ICON)
                screen.click(CASCADE_LEFT + 38, terminal_row + 12)
                screen.see("terminal-open", lambda image: image[2].count(bytes(3)) > 18000)
                time.sleep(1.2)
            if args.trace and application:
                compressed = guest_files(guest, disk, directory, "klog", "cat /dev/klog | gzip -c",
                                         result, timeout=90)
                archive = directory / "klog.txt"
                archive.rename(directory / "klog.gz")
                transcript = gzip.decompress(compressed)
                if b"M42B USER" not in transcript or b"M42B FAULT" not in transcript:
                    raise ValueError("incomplete kernel profile transcript")
                archive.write_bytes(transcript)
            if benchmarks:
                suites = ("io", "memory") if args.suite == "both" else (args.suite,)
                for suite in suites:
                    before = block_stats(guest)
                    raw = guest_files(guest, disk, directory, suite, f"/tests/perf_m42b {suite}", result, 240)
                    result[f"{suite}_block"] = {"before": before, "after": block_stats(guest)}
                    if not raw.endswith(b"M42B BENCH PASS\n"):
                        raise ValueError(f"{suite} pass marker absent")
                if args.check_splash and name == "bench-01":
                    guest_files(guest, disk, directory, "fetch", "fetch", result)
                    summary = guest_files(guest, disk, directory, "sys-summary", "cat /sys/summary", result)
                    if b'"kernel_release":"0.42.2"' not in summary or (
                        b"0.42.2" not in (directory / "fetch.txt").read_bytes()
                    ):
                        raise ValueError("fetch or /sys/summary did not report kernel release 0.42.2")
            result["block_final"] = block_stats(guest)
        if writable:
            copy.unlink()
    except (OSError, EOFError, ValueError, AssertionError, subprocess.SubprocessError) as error:
        result["error"] = str(error) or type(error).__name__
    write_json(output / name / "timing.json", result)
    print(name, result.get("error", "passed"), flush=True)
    return result


def stats(values):
    if values:
        return {"samples": values, "median": median(values), "range": [min(values), max(values)]}
    return {"samples": []}


def summarize(results):
    good = [row for row in results if "error" not in row]
    launches = {}
    for app in ["editor", "calculator"]:
        launches[app] = {}
        for run in ["first", "relaunch"]:
            rows = [row["launch"][run] for row in good if row["name"].startswith(app)]
            launches[app][run] = {
                label: stats([(row[end] - row[start]) / NS_PER_MS for row in rows])
                for label, start, end in [
                    ("frame_ms", "activation_ns", "first_frame_ns"),
                    ("response_ms", "activation_ns", "response_ns"),
                    ("input_ms", "input_request_ns", "response_ns"),
                ]
            }
    return {"boot_ms": {key: stats([row["boot_ns"][key] / NS_PER_MS for row in good])
                        for key in BOOT},
            "launch": launches, "failures": [row["name"] for row in results if "error" in row]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path, help="Bitblast fixture with Alice and auto-login disabled")
    parser.add_argument("output", type=Path)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--cpus", type=int, default=4)
    parser.add_argument("--ram", default="1G", type=gultall.memory_size)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--capture-interval", type=float, default=.01)
    parser.add_argument("--mode", choices=("boot", "launch", "bench", "all"), default="all")
    parser.add_argument("--suite", choices=("both", "io", "memory"), default="both")
    parser.add_argument("--loader-timeout", type=int,
                        help="change Limine timeout on the disposable disk for a boot-only comparison")
    parser.add_argument("--check-splash", action="store_true")
    parser.add_argument("--build-date", help="expected YYYY.MM.DD splash date")
    parser.add_argument("--trace", action="store_true", help="retain the profiled kernel log after launch")
    parser.add_argument("--raw-boot", action="store_true",
                        help="use a private raw disk with host flushes for each boot-only trial")
    args = parser.parse_args()
    if len(args.commit) != 40 or any(c not in "0123456789abcdef" for c in args.commit):
        parser.error("supply the full image source commit ID")
    if min(args.cpus, args.runs) < 1 or not 0 <= args.capture_interval <= 1:
        parser.error("positive vCPU and sample counts and a capture interval in 0–1 seconds required")
    if args.loader_timeout is not None and (args.mode != "boot" or args.loader_timeout < 0):
        parser.error("an experimental loader timeout requires boot mode and a nonnegative value")
    if args.raw_boot and args.mode != "boot":
        parser.error("--raw-boot requires boot mode")
    output = args.output.resolve()
    output.mkdir(parents=True)
    system, enrolled = args.system.resolve(), args.enrolled.resolve()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    configuration = output / "limine.conf"
    if args.loader_timeout is not None:
        configuration.write_text(gultall.set_limine_timeout(configuration.read_text(), args.loader_timeout))
        efi = output / "efi.img"
        boot_configuration.store_text(efi, configuration)
        replace_partition(disk, layout(disk).parts[0], efi)
    metadata = {
        "source_commit": args.commit,
        "installed_loader_config": configuration.read_text(),
        "images": {str(path): digest(path) for path in (system, enrolled, disk)},
        "host": list(os.uname()), "host_logical_cpus": os.cpu_count(),
        "host_cpu": next((line.split(":", 1)[1].strip()
                          for line in Path("/proc/cpuinfo").read_text().splitlines()
                          if line.startswith("model name")), None),
        "qemu": subprocess.check_output(["qemu-system-x86_64", "--version"], text=True).splitlines()[0],
        "firmware": {str(gultall.FIRMWARE.resolve()): digest(gultall.FIRMWARE)},
        "vcpu": args.cpus, "ram": args.ram, "accel": args.accel,
        "capture_sleep_s": args.capture_interval, "boot_poll_sleep_s": .005,
        "cache": "fresh QEMU snapshot or private raw disk each VM; host page cache left intact",
        "benchmark_storage": "private raw disk with QEMU cache=writeback, guest flush enabled",
        "raw_boot": args.raw_boot,
    }
    write_json(output / "metadata.json", metadata)
    rows = []
    if args.check_splash:
        rowsplash = trial(disk, output, "version", args, capture_splash=True)
        if "error" in rowsplash:
            return 1
    for index in range(1, args.runs + 1):
        if args.mode in ("boot", "all"):
            rows.append(trial(disk, output, f"boot-{index:02}", args))
        if args.mode in ("launch", "all"):
            apps = ["editor", "calculator"]
            for app in apps if index % 2 else reversed(apps):
                rows.append(trial(disk, output, f"{app}-{index:02}", args, application=app))
        if args.mode in ("bench", "all"):
            rows.append(trial(disk, output, f"bench-{index:02}", args, benchmarks=True))
        write_json(output / "summary.json", summarize(rows))
    return int(any("error" in row for row in rows))


if __name__ == "__main__":
    raise SystemExit(main())
