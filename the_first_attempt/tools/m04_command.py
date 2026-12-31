#!/usr/bin/env python3
"""Run the native M04 command process against a persistent engineering disk.

Refresh the boot artifact while preserving the entire native data partition.
This is a development runner, not an installer or an update protocol.
"""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
from qemu_entropy import devices as entropy_devices
import selectors
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zlib

from boot import memory_size
from m01_qemu import CODE, VARS, Incomplete, decode_console, fatal_diagnostic, validate_serial

DATA_TYPE = bytes.fromhex("406dc82ff05f5d4a947ba764cae7db28")
UUID = b"PINGU-M04-DATA01"


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


class Prompts:
    """Only kernel-framed prompt events advance scripts; console data cannot."""
    def __init__(self):
        self.sequence = 0

    def step(self, line):
        prefix = b"PINGU-COMMAND/1 prompt="
        if not line.startswith(prefix):
            return False
        value = line[len(prefix):]
        if value != str(self.sequence + 1).encode():
            raise Incomplete("invalid or repeated native prompt event")
        self.sequence += 1
        return True


def data_digest(path, validate_uuid=True):
    start, remaining = data_span(path, validate_uuid)
    result = hashlib.sha256()
    with path.open("rb") as source:
        source.seek(start)
        while remaining:
            block = source.read(min(1024 * 1024, remaining))
            if not block:
                raise ValueError("truncated data partition")
            result.update(block)
            remaining -= len(block)
    return result.hexdigest()


def data_span(path, validate_uuid=True):
    """Validate this runner's GPT layout without validating/repairing file data."""
    with path.open("rb") as source:
        source.seek(512)
        header = bytearray(source.read(512))
        if header[:8] != b"EFI PART" or struct.unpack_from("<I", header, 12)[0] != 92:
            raise ValueError("unsupported GPT header")
        checksum = struct.unpack_from("<I", header, 16)[0]
        struct.pack_into("<I", header, 16, 0)
        if zlib.crc32(header[:92]) != checksum:
            raise ValueError("GPT header checksum")
        lba, count, size, checksum = struct.unpack_from("<QIII", header, 72)
        if (lba, count, size) != (2, 128, 128):
            raise ValueError("unsupported GPT table layout")
        source.seek(lba * 512)
        entries = source.read(count * size)
        if zlib.crc32(entries) != checksum:
            raise ValueError("GPT entries checksum")
        selected = []
        spans = []
        for at in range(0, len(entries), size):
            entry = entries[at:at + size]
            if entry[:16] == bytes(16):
                continue
            first, last = struct.unpack_from("<QQ", entry, 32)
            if first > last or first < 34 or (last + 1) * 512 > path.stat().st_size - 33 * 512:
                raise ValueError("GPT bounds")
            spans.append((first, last))
            if entry[:16] == DATA_TYPE:
                selected.append((first * 512, (last - first + 1) * 512))
        if any(a[1] >= b[0] for a, b in zip(sorted(spans), sorted(spans)[1:])):
            raise ValueError("overlapping GPT partitions")
        if selected != [(282624 * 512, (524254 - 282624 + 1) * 512)]:
            raise ValueError("unsupported or ambiguous native data partition")
        start, length = selected[0]
        source.seek(start + 1128)
        if validate_uuid and source.read(16) != UUID:
            raise ValueError("native data UUID mismatch; refusing to format or replace data")
        return start, length


def refresh(source, working, allow_damaged_uuid=False):
    """Atomically refresh boot bytes; preserve even damaged native metadata."""
    if source.resolve() == working.resolve():
        raise ValueError("working disk must differ from build artifact")
    span = data_span(source)
    existed = working.exists()
    if existed and (data_span(working, not allow_damaged_uuid) != span or working.stat().st_size != source.stat().st_size):
        raise ValueError("incompatible working disk")
    working.parent.mkdir(parents=True, exist_ok=True)
    fd, name = tempfile.mkstemp(prefix=".m04-refresh-", dir=working.parent)
    temp = Path(name)
    try:
        with os.fdopen(fd, "w+b") as target, source.open("rb") as artifact:
            shutil.copyfileobj(artifact, target)
            if existed:
                with working.open("rb") as old:
                    old.seek(span[0])
                    target.seek(span[0])
                    remaining = span[1]
                    while remaining:
                        block = old.read(min(1024 * 1024, remaining))
                        if not block:
                            raise ValueError("truncated working data")
                        target.write(block)
                        remaining -= len(block)
            target.flush()
            os.fsync(target.fileno())
        os.replace(temp, working)
    finally:
        temp.unlink(missing_ok=True)
    return existed


def run(args):
    if args.accelerator == "kvm" and not os.access("/dev/kvm", os.R_OK | os.W_OK):
        raise ValueError("KVM unavailable")
    if args.require_existing and not args.working_image.is_file():
        raise ValueError("recovery requires an existing working disk; select the preserved data image")
    preserved = refresh(args.image, args.working_image, args.allow_damaged_uuid)
    initial = digest(args.working_image)
    before_repair = data_digest(args.working_image, not args.allow_damaged_uuid) if args.verify_data_unchanged_before else None
    verified_read_only = False
    with args.image.open("rb") as artifact:
        artifact.seek(135168 * 512 + 232)
        build = artifact.read(32).hex()
    commands = args.script.read_text().splitlines() if args.script else None
    with tempfile.TemporaryDirectory(prefix="pingu-command-") as directory:
        directory = Path(directory)
        variables = directory / "vars.fd"
        shutil.copyfile(VARS, variables)
        cpus = args.cpus
        topology = f"{cpus},sockets=1,cores={cpus // 2 if cpus % 2 == 0 else cpus},threads={2 if cpus % 2 == 0 else 1}"
        argv = ["qemu-system-x86_64", "-machine", f"pc-q35-11.1,accel={args.accelerator}",
                "-m", args.memory, "-smp", topology, "-cpu", "qemu64",
                "-drive", f"if=pflash,format=raw,readonly=on,file={CODE}",
                "-drive", f"if=pflash,format=raw,file={variables}",
                "-drive", f"if=none,id=osdisk,format=raw,file={args.working_image}",
                "-device", "virtio-blk-pci,drive=osdisk",
                "-device", "virtio-net-pci,netdev=net0", "-netdev", "user,id=net0",
                "-device", "qemu-xhci", "-device", "usb-kbd", "-device", "usb-mouse",
                "-serial", "stdio", "-display", args.display, "-monitor", "none", "-no-reboot"]
        raw = bytearray()
        tail = bytearray()
        transcript = bytearray()
        pending = 0
        prompts = Prompts()
        exit_sent = False
        started = time.monotonic()
        with (directory / "stderr.log").open("w+b") as errors:
            argv += entropy_devices()
            proc = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors)
            def send(data):
                proc.stdin.write(data)
                proc.stdin.flush()
            try:
                with selectors.DefaultSelector() as selector:
                    selector.register(proc.stdout, selectors.EVENT_READ)
                    if commands is None:
                        selector.register(sys.stdin, selectors.EVENT_READ)
                    complete = False
                    while not complete:
                        if args.timeout and time.monotonic() - started > args.timeout:
                            raise Incomplete("command run timed out")
                        for key, _ in selector.select(.1):
                            if key.fileobj is sys.stdin:
                                line = sys.stdin.readline()
                                if not line:
                                    if exit_sent:
                                        selector.unregister(sys.stdin)
                                        continue
                                    raise Incomplete("input ended before native clean shutdown")
                                if len(line.rstrip("\n").encode()) > 4095 or "\x00" in line:
                                    raise ValueError("invalid command line")
                                exit_sent = line.strip() == "exit"
                                send(line.encode())
                                continue
                            chunk = os.read(proc.stdout.fileno(), 65536)
                            if not chunk:
                                raise Incomplete("serial disconnected before completion")
                            raw.extend(chunk)
                            tail.extend(chunk)
                            while b"\n" in tail:
                                line, _, remainder = tail.partition(b"\n")
                                tail[:] = remainder
                                if fatal_diagnostic(bytes(line)):
                                    raise Incomplete("fatal guest diagnostic: " + line.decode(errors="replace"))
                                decoded = decode_console(bytes(line))
                                if decoded:
                                    transcript.extend(decoded)
                                    sys.stdout.write(decoded.decode("utf-8", errors="backslashreplace"))
                                    sys.stdout.flush()
                                if prompts.step(bytes(line)) and commands is not None:
                                    if pending == len(commands):
                                        raise Incomplete("script ended before exit")
                                    text = commands[pending]
                                    pending += 1
                                    if len(text.encode()) > 4095 or "\x00" in text:
                                        raise ValueError("invalid command line")
                                    if args.verify_data_unchanged_before and text.split(" ", 1)[0] == args.verify_data_unchanged_before:
                                        if data_digest(args.working_image, not args.allow_damaged_uuid) != before_repair:
                                            raise Incomplete("recovery examination changed original data before explicit repair")
                                        verified_read_only = True
                                    print(text, flush=True)
                                    send(text.encode() + b"\n")
                                if line.startswith(b"PINGU-TEST/1 ") and b'"kind":"run-end"' in line:
                                    complete = True
                        if proc.poll() is not None and not complete:
                            raise Incomplete("QEMU exited before completion")
                verdict = validate_serial(bytes(raw), expected_build=build, expected_test="m04.storage", expected_cpus=args.cpus)
                if commands is not None and pending != len(commands):
                    raise Incomplete("unused script commands")
                if args.verify_data_unchanged_before and not verified_read_only:
                    raise Incomplete("required pre-repair examination checkpoint was not reached")
                verdict.update(read_only_examination_verified=verified_read_only, artifact_sha256=digest(args.image), initial_disk_sha256=initial,
                               data_preserved=preserved, accelerator=args.accelerator,
                               cpus=args.cpus, memory=args.memory, display=args.display, argv=argv,
                               console_sha256=hashlib.sha256(transcript).hexdigest())
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                args.serial_output.write_bytes(raw)
                args.serial_output.with_suffix(".console").write_bytes(transcript)
        verdict["final_disk_sha256"] = digest(args.working_image)
        return verdict


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--working-image", type=Path, required=True)
    parser.add_argument("--serial-output", type=Path, required=True)
    parser.add_argument("--script", type=Path)
    parser.add_argument("--accelerator", choices=("tcg", "kvm"), default="tcg")
    parser.add_argument("--timeout", type=float, default=0)
    parser.add_argument("--cpus", type=int, default=8)
    parser.add_argument("--memory", type=memory_size, default="512M")
    parser.add_argument("--display", choices=("none", "gtk", "sdl"), default="none")
    parser.add_argument("--verify-data-unchanged-before", metavar="COMMAND")
    parser.add_argument("--require-existing", action="store_true")
    parser.add_argument("--allow-damaged-uuid", action="store_true", help="preserve an existing damaged data UUID for explicit native diagnosis")
    args = parser.parse_args()
    if not 1 <= args.cpus <= 255:
        parser.error("CPU count must be 1..255")
    if args.verify_data_unchanged_before and not args.script:
        parser.error("read-only examination checkpoint requires a script")
    args.working_image.parent.mkdir(parents=True, exist_ok=True)
    args.serial_output.parent.mkdir(parents=True, exist_ok=True)
    # Prevent concurrent runners from refreshing or opening the same writer disk.
    with args.working_image.with_suffix(".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        verdict = run(args)
    args.serial_output.with_suffix(".json").write_text(json.dumps(verdict, sort_keys=True, indent=2) + "\n")
    print(json.dumps(verdict, sort_keys=True))


if __name__ == "__main__":
    main()
