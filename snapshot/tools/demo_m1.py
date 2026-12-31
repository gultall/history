#!/usr/bin/env python3
"""Observe a real normal guest and capture its framebuffer through QEMU.

Build the normal image first. This does not qualify physical hardware. Inspect
framebuffer.ppm to verify visible CPU/RAM and A/B/C; serial assertions alone do
not prove framebuffer output.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
import time

import gultall


def response(proc):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if select.select([proc.stdout], [], [], 1)[0]:
            line = proc.stdout.readline()
            if not line:
                raise RuntimeError("QEMU closed QMP")
            message = json.loads(line)
            if "error" in message:
                raise RuntimeError(message)
            if "return" in message or "QMP" in message:
                return message
    raise TimeoutError("QMP response timeout")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--expect-filesystem", action="store_true", help="require real C and Rust filesystem demonstrations")
    parser.add_argument("--expect-ipc", action="store_true", help="require independent-process byte IPC")
    parser.add_argument("--expect-semaphore", action="store_true", help="require the M7 producer-consumer demonstration")
    parser.add_argument("--expect-mutex", action="store_true", help="require the eight-thread M6 mutex demonstration")
    parser.add_argument("--expect-commit", action="store_true", help="also require the M5 committed-memory demonstration")
    parser.add_argument("--expect-demand", action="store_true", help="wait for and verify the M4 sparse demand demonstration")
    parser.add_argument("--keyboard", action="store_true", help="attach a real virtio keyboard to normal Gultall")
    parser.add_argument("--capture-splash", action="store_true", help="capture the M2 splash before the text-console transition")
    parser.add_argument("--expect-early-panic", action="store_true", help="inspect the boot-panic-test feature before RAM setup")
    parser.add_argument("--usb-image", type=Path, help="boot a partitioned USB image via emulated xHCI")
    parser.add_argument("--cpus", type=int, default=4)
    parser.add_argument("--ram", type=gultall.memory_size, default="128")
    parser.add_argument("--vga", choices=["std", "virtio"], default="std")
    parser.add_argument("--width", type=int, default=1280)
    parser.add_argument("--height", type=int, default=800)
    parser.add_argument("--seconds", type=float, default=2)
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "m1")
    args = parser.parse_args()
    if (args.expect_demand or args.expect_commit or args.expect_mutex or args.expect_semaphore or args.expect_ipc) and args.expect_early_panic:
        parser.error("--expect-demand/--expect-commit cannot be combined with --expect-early-panic")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    serial = output / "serial.log"
    serial.write_text("")
    image = args.usb_image.resolve() if args.usb_image else gultall.BUILD / gultall.FIXTURE_IMAGE
    command = gultall.command(args.cpus, args.ram, f"file:{serial}", keyboard=args.keyboard,
                                system_image=image if args.usb_image else None)
    if args.usb_image:
        disk = next(i for i, value in enumerate(command) if "drive=system," in value)
        command[disk:disk + 1] = ["qemu-xhci,id=xhci,addr=14.0", "-device",
                                  "usb-storage,bus=xhci.0,drive=system,bootindex=1"]
        command[command.index("-machine") + 1] += ",sata=off"
        command += ["-device", "intel-iommu,intremap=off", "-nic", "none", "-snapshot"]
    index = command.index("-monitor")
    device = "VGA" if args.vga == "std" else "virtio-vga"
    command[index:index + 2] = ["-qmp", "stdio", "-vga", "none", "-device",
                                f"{device},xres={args.width},yres={args.height}"]
    with (output / "qemu.log").open("w") as errors:
        proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=errors, bufsize=0, env={**os.environ, "TMPDIR": str(output)})
        try:
            response(proc)
            def execute(name, **arguments):
                proc.stdin.write((json.dumps({"execute": name, "arguments": arguments}) + "\n").encode())
                response(proc)
            execute("qmp_capabilities")
            if args.capture_splash:
                deadline = time.monotonic() + 45
                while "SPLASH ready:" not in serial.read_text(errors="replace"):
                    if proc.poll() is not None or time.monotonic() >= deadline:
                        raise TimeoutError("no splash-ready marker")
                    time.sleep(.01)
                execute("stop")
                if "SPLASH complete:" in serial.read_text(errors="replace"):
                    raise RuntimeError("missed splash capture window")
                execute("screendump", filename=str(output / "splash.ppm"))
                execute("cont")
            # M7 adds 1000 transfers after the M6 counter while B/C keep running;
            # allow a larger single-CPU observation budget for the full sequence.
            deadline = time.monotonic() + (90 if args.expect_semaphore else 45)
            while True:
                transcript = serial.read_text(errors="replace")
                expected_panic = args.expect_early_panic and "FATAL" in transcript and "intentional early-boot diagnostic test" in transcript
                if expected_panic:
                    if "BOOT 3:" in transcript:
                        raise RuntimeError("panic test ran after RAM initialization")
                    break
                if "FATAL" in transcript or proc.poll() is not None:
                    raise RuntimeError("guest failed; inspect serial.log and qemu.log")
                cpus_online = f"CPUS discovered={args.cpus} online={args.cpus}\n"
                legacy_progress = cpus_online in transcript and all(
                    transcript.split(cpus_online, 1)[-1].count(c) >= 4 for c in "ABC")
                services_started = "Starting system services..." in transcript
                if not args.expect_early_panic and cpus_online in transcript and (services_started or legacy_progress):
                    if (not args.expect_filesystem or all(t in transcript for t in gultall.FILESYSTEM_DEMO)) and (not args.expect_demand or "DEMAND: verified 256 pages; sparse release PASS" in transcript) and (not args.expect_commit or gultall.COMMIT_DEMO in transcript) and (not args.expect_mutex or gultall.MUTEX_DEMO in transcript) and (not args.expect_semaphore or gultall.SEMAPHORE_DEMO in transcript) and (not args.expect_ipc or gultall.IPC_DEMO in transcript and gultall.SHARED_SYNC_DEMO in transcript and gultall.ATTACH_DEMO in transcript):
                        break
                if time.monotonic() >= deadline:
                    raise TimeoutError("no CPU/userspace or demand progress")
                time.sleep(.1)
            time.sleep(args.seconds)
            execute("stop")
            execute("screendump", filename=str(output / "framebuffer.ppm"))
            transcript = serial.read_text(errors="replace")
            if "FRAMEBUFFER unavailable" in transcript or "FRAMEBUFFER physical=" not in transcript or ("FATAL" in transcript and not args.expect_early_panic):
                raise RuntimeError("missing framebuffer or fatal guest diagnostic")
            if not args.expect_early_panic and not re.search(r"MEMORY supplied=\d+ usable=\d+ reserved=\d+ free=\d+", transcript):
                raise RuntimeError("missing RAM summary")
            if args.capture_splash and not args.expect_early_panic and "SPLASH complete: textual console active" not in transcript:
                raise RuntimeError("no splash-to-console transition")
            if args.expect_filesystem:
                gultall.validate_filesystem_guest(transcript, demo=True)
            if args.expect_commit:
                gultall.validate_commit_demo(transcript)
            if args.expect_demand:
                gultall.validate_demand_demo(transcript)
            files = [image, gultall.ROOT / "target/x86_64-unknown-none/release/gultall", gultall.FIRMWARE,
                     serial, output / "framebuffer.ppm"]
            if args.capture_splash:
                files.append(output / "splash.ppm")
            manifest = {"command": command, "source_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
                        "source_status": subprocess.check_output(["git", "status", "--short"], text=True),
                        "sha256": {str(p): hashlib.sha256(p.read_bytes()).hexdigest() for p in files},
                        "result": ("expected pre-allocator panic observed" if args.expect_early_panic else "serial checks passed") + "; framebuffer requires visual inspection; ThinkPad unverified"}
            (output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
            observed = "Expected early panic observed" if args.expect_early_panic else "Serial checks passed"
            content = "the fatal message before RAM setup" if args.expect_early_panic else "CPU, RAM, and startup output"
            if args.expect_demand:
                content += " and demand fault/resident progress"
            if args.capture_splash:
                print(f"Inspect {output / 'splash.ppm'} for the guest-rendered Gultall splash.")
            print(f"{observed}. Inspect {output / 'framebuffer.ppm'} for {content}.")
            if not args.expect_early_panic and "SPLASH complete:" in transcript:
                print("Check boot-summary pixels with:")
                print(f"python3 tools/check_framebuffer.py {output / 'framebuffer.ppm'} {serial}")
        finally:
            if proc.poll() is None:
                proc.terminate()
            proc.wait(timeout=10)


if __name__ == "__main__":
    main()
