#!/usr/bin/env python3
"""Run the NVMe qualification workload in disposable Gultall guests."""

import argparse
from pathlib import Path
import re
import shutil
import statistics
import struct
import time

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m27_usb_root import PROMPT, command, require_power_event
from qualify_m45a_recovery_mount import installed_recovery
from qualify_m45e import report

VERSION = "Milestone 45f"
RELEASE = "0.45.6"
FIRST = 2048
PAGE = 4096


def disposable(path):
    with path.open("xb") as disk:
        disk.truncate(32 * 1024 * 1024)
    return path


def boot(root, name, image, accel, mode, *, queues=64, mqes=2047):
    directory = root / name
    directory.mkdir()
    if mode in ("REJECT", "TIMEOUT", "root"):
        system = installed_recovery(image.resolve(), directory)
    else:
        system = directory / "system.img"
        shutil.copyfile(image, system)
    options = ["-nic", "none", "-no-shutdown"]
    if mode != "root":
        disk = disposable(directory / "probe.raw")
        backend = f"file={disk}"
        if mode in ("FLUSH", "REJECT", "TIMEOUT"):
            backend = (f"file.driver=blkdebug,file.image.driver=file,"
                       f"file.image.filename={disk}")
        if mode == "REJECT":
            config = directory / "reject.conf"
            config.write_text(f'[inject-error]\nevent = "read_aio"\n'
                              f'errno = "5"\nsector = "{FIRST}"\nonce = "on"\n')
            backend += f",file.config={config}"
        options += ["-drive", f"if=none,id=probe,format=raw,cache=writeback,{backend}",
                    "-device", f"nvme,drive=probe,serial=M45F-{mode},addr=b.0,"
                               f"max_ioqpairs={queues},mqes={mqes}"]
        if mode == "TIMEOUT":
            witness = disposable(directory / "witness.raw")
            options += ["-drive", f"if=none,id=witness,format=raw,file={witness}",
                        "-device", "nvme,drive=witness,serial=M45F-WITNESS,addr=c.0"]

    def native_root(args):
        at = next(i for i, arg in enumerate(args) if arg.startswith("virtio-blk-pci,"))
        args[at] = "nvme,drive=system,serial=M45F-ROOT,addr=b.0,bootindex=1"
        args[args.index("-machine") + 1] += ",sata=off"
        args.extend(("-device", "intel-iommu,intremap=off"))

    return Guest(4, name, root=root, system_image=system, ram=1024, accel=accel,
                 debug_exit=False, text_profile=True, system_usb=mode != "root",
                 extra_options=options, command_transform=native_root if mode == "root" else None)


def monitor(guest, text):
    return guest.qmp("human-monitor-command", {"command-line": text})


def wait_suspended(guest, tag):
    deadline = time.monotonic() + 5
    while True:
        log = (guest.directory / "stderr.log").read_text()
        if f"Suspended request '{tag}'" in log:
            return
        assert time.monotonic() < deadline, log
        time.sleep(.01)


def benchmark(root, name, image, accel, *, expected_pairs=None, mqes=2047):
    guest = boot(root, name, image, accel, "BENCH",
                 queues=1 if expected_pairs == 1 else 64, mqes=mqes)
    try:
        guest.wait("M45f benchmark PASS", timeout=90)
        pattern = re.compile(r"benchmark PASS bytes=(\d+) workers=(\d+) write_ns=(\d+) read_ns=(\d+)\n")
        deadline = time.monotonic() + 5
        while True:
            log = guest.text()
            data = pattern.search(log)
            if data:
                break
            assert time.monotonic() < deadline, log[-2000:]
            time.sleep(.025)
        size, workers, write_ns, read_ns = map(int, data.groups())
        if expected_pairs is not None:
            assert f"active={expected_pairs}" in log, log
            assert f"depth={min(mqes + 1, 9)}" in log, log
            if mqes > 1:
                assert "M45f overlapping commands on queue" in log, log
    finally:
        guest.close()
    with (guest.directory / "probe.raw").open("rb") as disk:
        disk.seek(FIRST * 512)
        for pattern in range(size // PAGE):
            words = struct.unpack("<512Q", disk.read(PAGE))
            assert all(word == pattern ^ ((1 << 64) - 1 - i)
                       for i, word in enumerate(words)), pattern
    rates = tuple(round(size / (1024 * 1024) * 1e9 / ns, 2) for ns in (write_ns, read_ns))
    print(f"{name}: {workers} workers, write {rates[0]} MiB/s, read {rates[1]} MiB/s, persistent data PASS",
          flush=True)
    return rates


def failures(root, image, accel):
    guest = boot(root, "rejected", image, accel, "REJECT")
    try:
        guest.wait("M45f isolated command rejection PASS")
        guest.wait(PROMPT)
    finally:
        guest.close()
    print("One rejected request, subsequent retry and concurrent peer reads PASS", flush=True)
    guest = boot(root, "timeout", image, accel, "TIMEOUT")
    try:
        guest.wait("M45f waiting to submit stalled reads")
        tags = [f"held-{index}" for index in range(4)]
        for tag in tags:
            assert monitor(guest, f'qemu-io probe "break read_aio {tag}"') == ""
            wait_suspended(guest, tag)
        guest.wait("M45f timeout retirement and surviving controller PASS")
        log = guest.text()
        assert "M45f timeout with 4 pending commands on 4 queues" in log
        assert "lost completion, DMA isolation Ok(())" in log
        for tag in tags:
            assert monitor(guest, f'qemu-io probe "resume {tag}"') == ""
        guest.wait(PROMPT)
        assert VERSION in command(guest, "cat /etc/version.jsonc")
    finally:
        guest.close()
    print("Timeout with commands outstanding, late release and surviving storage PASS", flush=True)


def flush_barrier(root, image, accel):
    guest = boot(root, "flush-barrier", image, accel, "FLUSH")
    try:
        guest.wait("M45f waiting to submit held write")
        assert monitor(guest, 'qemu-io probe "break write_aio held-write"') == ""
        wait_suspended(guest, "held-write")
        guest.wait("M45f flush waiting for outstanding write")
        assert monitor(guest, 'qemu-io probe "resume held-write"') == ""
        guest.wait("M45f flush across an outstanding write PASS")
    finally:
        guest.close()
    with (guest.directory / "probe.raw").open("rb") as disk:
        disk.seek(FIRST * 512)
        assert disk.read(PAGE) == bytes([0x3b]) * PAGE
    print("Flush waited for an outstanding write and persisted its data PASS", flush=True)


def root_smoke(root, image, accel):
    guest = boot(root, "native-root", image, accel, "root")
    try:
        guest.wait(f"OS VERSION: {VERSION}")
        label_pixels(guest.capture("splash-version"), VERSION, 181)
        guest.wait(PROMPT)
        assert "NVMe 005800: namespace 1 ready" in guest.text()
        assert report(guest, "summary")["kernel_release"] == RELEASE
        assert RELEASE in command(guest, "fetch")
        assert VERSION in command(guest, "cat /etc/version.jsonc")
        type_text(guest, "shutdown\n")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
        assert "NVMe 005800: orderly shutdown complete" in guest.text()
    finally:
        guest.close()
    print("Native NVMe root, splash, packaged version, summary, fetch and shutdown PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--production", type=Path)
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True)
    candidate = []
    baseline = []
    for trial in range(args.trials):
        if args.baseline:
            baseline.append(benchmark(root, f"baseline-{trial}", args.baseline, args.accel))
        candidate.append(benchmark(root, f"candidate-{trial}", args.candidate, args.accel,
                                   expected_pairs=4))
    if baseline:
        for label, after, before in zip(("write", "read"), zip(*candidate), zip(*baseline)):
            fast, serial = statistics.median(after), statistics.median(before)
            print(f"{label} median: {serial:.2f} -> {fast:.2f} MiB/s ({fast / serial:.2f}x)",
                  flush=True)
    benchmark(root, "one-pair", args.candidate, args.accel, expected_pairs=1)
    benchmark(root, "one-slot", args.candidate, args.accel, expected_pairs=1, mqes=1)
    flush_barrier(root, args.candidate, args.accel)
    failures(root, args.candidate, args.accel)
    if args.production:
        root_smoke(root, args.production, args.accel)


if __name__ == "__main__":
    main()
