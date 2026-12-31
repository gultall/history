#!/usr/bin/env python3
"""Compare boot or Editor launch times on two installed Gultall images."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import time

import gultall
from qualify_m11c import Guest

MARKERS = {
    "kernel": "BOOT 1: kernel entry",
    "sign_in": "init: graphical sign-in ready",
}
NS_PER_MS = 1_000_000


def compare(reference, candidate):
    def phases(runs):
        return {
            "firmware_and_loader_ms": median(row["kernel_ms"] for row in runs),
            "kernel_and_services_ms": median(row["sign_in_ms"] - row["kernel_ms"] for row in runs),
            "total_ms": median(row["sign_in_ms"] for row in runs),
        }

    before, after = phases(reference), phases(candidate)
    delta = {phase: after[phase] - value for phase, value in before.items()}
    # Boundary decisions use the underlying times, without rounding for display.
    potential = delta["total_ms"] >= max(250, before["total_ms"] / 10)
    return {"reference_median": before, "candidate_median": after, "delta": delta,
            "delta_percent": 100 * delta["total_ms"] / before["total_ms"],
            "potential_regression": potential}


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def measure_boot(guest, result, timeout):
    if guest.qmp("query-status")["status"] != "prelaunch":
        raise ValueError("VM was not paused before vCPU start")
    # vCPUs first run between issuing cont and receiving its reply.
    # Save both bounds and measure from the request using host monotonic time.
    start = time.monotonic_ns()
    result["resume_request_ns"] = start
    guest.qmp("cont")
    result["resume_ack_ns"] = time.monotonic_ns()
    deadline = start + int(timeout * 1_000_000_000)
    while time.monotonic_ns() < deadline:
        transcript = guest.text(raw=True)
        observed = time.monotonic_ns()
        if "FATAL" in transcript or "USER_FAULT" in transcript:
            raise ValueError("guest logged a fatal error or userspace fault")
        for key, marker in MARKERS.items():
            if marker in transcript and f"{key}_ms" not in result:
                result[f"{key}_ms"] = (observed - start) / NS_PER_MS
        if "sign_in_ms" in result:
            if ("kernel_ms" not in result
                    or transcript.index(MARKERS["kernel"]) >= transcript.index(MARKERS["sign_in"])):
                raise ValueError("sign-in observed without an earlier kernel marker")
            break
        if guest.proc.poll() is not None:
            raise ValueError(f"QEMU exited with status {guest.proc.returncode}")
        time.sleep(.005)
    else:
        raise ValueError("timed out waiting for graphical sign-in")


def run_boot(image, output, name, args):
    directory = output / name
    directory.mkdir()
    result = {"image": str(image), "serial": f"{name}/serial.log",
              "stderr": f"{name}/stderr.log", "started_utc": datetime.now(timezone.utc).isoformat()}
    options = ("-snapshot",) if args.editor_only else ("-S", "-snapshot")
    try:
        with Guest(args.cpus, name, root=output, system_image=image, graphics=True,
                   graphics_size=(800, 600), ram=args.ram, accel=args.accel,
                   debug_exit=False, extra_options=options) as guest:
            result["qemu_command"] = guest.command
            if args.editor_only:
                import editor_timing
                editor_timing.measure(guest, result, args.timeout)
            else:
                measure_boot(guest, result, args.timeout)
    except (OSError, ValueError, AssertionError) as error:
        result["error"] = str(error) or type(error).__name__
    write_json(directory / "timing.json", result)
    key, label = ("typed_ms", "visible input") if args.editor_only else ("sign_in_ms", "sign-in")
    outcome = result.get("error", f"{result.get(key, 0):.2f} ms to {label}")
    print(f"{name}: {outcome}", flush=True)
    return result


def series(name, images, output, args):
    runs = {key: [] for key in images}
    attempts = {key: 0 for key in images}
    for index in range(args.runs + args.retries):
        keys = tuple(images) if index % 2 == 0 else tuple(reversed(images))
        for key in keys:
            if len(runs[key]) >= args.runs:
                continue
            attempts[key] += 1
            result = run_boot(images[key], output, f"{name}-{key}-{attempts[key]:02}", args)
            if "error" not in result:
                runs[key].append(result)
        if all(len(rows) == args.runs for rows in runs.values()):
            break
    outcome = {"attempts": attempts, "successes": {key: len(rows) for key, rows in runs.items()}}
    if all(len(rows) == args.runs for rows in runs.values()):
        comparison = compare
        if args.editor_only:
            import editor_timing
            comparison = editor_timing.compare
        outcome.update(comparison(runs["reference"], runs["candidate"]))
    return outcome


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path, help="new directory for timings and serial logs")
    parser.add_argument("--reference-commit", required=True)
    parser.add_argument("--candidate-commit", required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--cpus", type=int, choices=range(1, 257), default=4)
    parser.add_argument("--ram", type=gultall.memory_size, default="1G")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--retries", type=int, default=2, help="extra attempts per image and series")
    parser.add_argument("--editor-only", action="store_true", help="measure Menu click to visible input")
    parser.add_argument("--timeout", type=float, default=90, help="seconds after resume or Editor click")
    args = parser.parse_args()
    if args.runs < 5 or args.retries < 0 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("use at least five runs, nonnegative retries and a positive finite timeout")
    for commit in (args.reference_commit, args.candidate_commit):
        if not re.fullmatch(r"[0-9a-f]{40}", commit):
            parser.error("supply full image source commit IDs")
    images = {"reference": args.reference.resolve(), "candidate": args.candidate.resolve()}
    if any(not path.is_file() for path in images.values()):
        parser.error("supply regular installed images")
    output = args.output.resolve()
    output.mkdir(parents=True)
    gultall.BUILD.mkdir(exist_ok=True)
    report = {
        "host": list(os.uname()), "host_logical_cpus": os.cpu_count(),
        "qemu": subprocess.check_output(["qemu-system-x86_64", "--version"], text=True).splitlines()[0],
        "firmware": {"path": str(gultall.FIRMWARE.resolve()), "sha256": digest(gultall.FIRMWARE)},
        "configuration": {"cpus": args.cpus, "ram": args.ram, "accelerator": args.accel,
                          "runs_per_image": args.runs, "retries_per_image": args.retries,
                          "disks": "fresh QEMU snapshot per run"},
        "images": {key: {"path": str(path), "sha256": digest(path),
                         "source_commit": getattr(args, f"{key}_commit")} for key, path in images.items()},
    }
    config = report["configuration"]
    if args.editor_only:
        import editor_timing
        config["editor_timeout_seconds"] = args.timeout
        config["editor_poll_ms"] = editor_timing.POLL_MS
        config["probe_key"] = "x"
    else:
        config["boot_timeout_seconds"] = args.timeout
    summary = output / "summary.json"
    write_json(summary, report)
    if args.editor_only:
        report["editor"] = series("editor", images, output, args)
        complete = "delta" in report["editor"]
        report["status"] = "complete" if complete else "incomplete"
        write_json(summary, report)
        print(f"{report['status']}: {summary}")
        return 0 if complete else 1
    report["initial"] = series("initial", images, output, args)
    report["status"] = "incomplete"
    if "potential_regression" in report["initial"]:
        if report["initial"]["potential_regression"]:
            report["status"] = "potential_regression"
            write_json(summary, report)
            report["confirmation"] = series("confirmation", images, output, args)
            confirmed = report["confirmation"].get("potential_regression")
            if confirmed is not None:
                report["status"] = "confirmed_regression" if confirmed else "regression_not_confirmed"
        else:
            report["status"] = "within_threshold"
    write_json(summary, report)
    print(f"{report['status']}: {summary}")
    return {"incomplete": 1, "potential_regression": 1,
            "confirmed_regression": 2}.get(report["status"], 0)


if __name__ == "__main__":
    raise SystemExit(main())
