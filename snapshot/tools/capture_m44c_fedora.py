#!/usr/bin/env python3
"""Capture battery, Arc and turbostat evidence from the P16 running Fedora."""
import argparse
import json
import platform
from pathlib import Path
import subprocess
import time

SYS = Path("/sys")


def read(path):
    try:
        return path.read_text().strip()
    except OSError:
        return None


def snapshot(battery, gpu):
    battery_time = time.monotonic_ns()
    remaining = read(battery / "energy_now")
    status = read(battery / "status")
    runtime = read(gpu / "power/runtime_status")
    pci_state = read(gpu / "power_state")
    hwmon = [
        path for path in sorted((gpu / "hwmon").glob("hwmon*"))
        if read(path / "name") in ("i915", "xe")
        and (path / "energy1_input").is_file()
    ]
    gpu_time = time.monotonic_ns()
    energy = read(hwmon[0] / "energy1_input") if len(hwmon) == 1 else None
    return {
        "battery_sample_ns": battery_time,
        "battery_energy_uwh": int(remaining) if remaining is not None else None,
        "battery_status": status,
        "battery_capacity_percent": read(battery / "capacity"),
        "dg2_sample_ns": gpu_time,
        "dg2_energy_uj": int(energy) if energy is not None else None,
        "dg2_energy_source": str(hwmon[0]) if energy is not None else None,
        "dg2_runtime_status": runtime,
        "dg2_pci_state": pci_state,
        "suspend_clock_offset_ns": time.clock_gettime_ns(time.CLOCK_BOOTTIME) - time.monotonic_ns(),
        "backlight": {
            path.name: {field: read(path / field) for field in ("actual_brightness", "max_brightness", "bl_power")}
            for path in sorted((SYS / "class/backlight").glob("*"))
        },
    }


def capture(output, seconds):
    battery = SYS / "class/power_supply/BAT0"
    gpu = SYS / "bus/pci/devices/0000:03:00.0"
    if (read(gpu / "vendor"), read(gpu / "device")) != ("0x8086", "0x56b0"):
        raise ValueError("expected the P16 Arc Pro A30M at 0000:03:00.0")
    output.mkdir()
    metadata = {field: read(SYS / "class/dmi/id" / field)
                for field in ("product_name", "product_version", "bios_version")}
    metadata["kernel"] = platform.release()
    (output / "machine.json").write_text(json.dumps(metadata, indent=2) + "\n")
    print("Measurement starts in 30 seconds.", flush=True)
    time.sleep(30)
    start = snapshot(battery, gpu)
    (output / "start.json").write_text(json.dumps(start, indent=2) + "\n")
    if start["battery_status"] != "Discharging" or start["battery_energy_uwh"] is None:
        raise ValueError("expected a discharging battery with an energy_now reading")

    result = subprocess.run(
        ["sudo", "-n", "turbostat", "--Summary", "sleep", str(seconds)],
        text=True, capture_output=True,
    )
    stop = snapshot(battery, gpu)
    (output / "stop.json").write_text(json.dumps(stop, indent=2) + "\n")
    (output / "turbostat.txt").write_text(result.stderr + result.stdout)
    result.check_returncode()
    if (stop["battery_status"] != "Discharging"
        or stop["battery_energy_uwh"] is None
        or abs(stop["suspend_clock_offset_ns"] - start["suspend_clock_offset_ns"]) > 100_000_000):
        raise ValueError("check the captured endpoints for AC, a missing battery sample, or suspend")
    print(f"Trial saved to {output}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--seconds", type=int, default=120)
    args = parser.parse_args()
    if args.seconds <= 0:
        parser.error("--seconds must be positive")
    try:
        capture(args.output, args.seconds)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{error}\n")
