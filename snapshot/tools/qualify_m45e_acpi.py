#!/usr/bin/env python3
"""Exercise export access, duplicate firmware tables, and binary reads in QEMU."""

import argparse
from pathlib import Path
import struct
import subprocess

from qualify_m32a_accounts import read
from qualify_m37a_administrator import command, wait_file
from qualify_m45e_battery import boot, terminal


HOME = "/home/user"


def make_ssdt(output, iasl, index):
    source = output / f"duplicate{index}.asl"
    # Generate nontrivial AML so one table spans multiple report read chunks.
    values = ", ".join(str((index + n) & 255) for n in range(2048))
    source.write_text(
        f'DefinitionBlock ("", "SSDT", 2, "GULT", "EXPORT{index}", 1) '
        f'{{ Name (B00{index}, Buffer () {{ {values} }}) }}\n'
    )
    subprocess.run([iasl, str(source)], check=True)
    return source.with_suffix(".aml")


def split_dump(data):
    while data:
        if data.startswith(b"RSD PTR "):
            length = struct.unpack_from("<I", data, 20)[0]
        else:
            length = struct.unpack_from("<I", data, 4)[0]
        assert 36 <= length <= len(data), data[:40]
        yield data[:length]
        data = data[length:]


def qualify(image, output, iasl, accel):
    output.mkdir(parents=True)
    duplicates = tuple(make_ssdt(output, iasl, index) for index in (1, 2))
    disk, guest = boot(image, output / "guest", accel, duplicates)
    with guest:
        terminal(guest)
        command(guest, "ls /sys/acpi > ~/acpi-list && write ~/list-ready yes")
        snap = wait_file(guest, disk, output, f"{HOME}/list-ready", b"yes")
        entries = [name for name in read(snap, f"{HOME}/acpi-list").decode().split()
                   if name not in ("./", "../")]
        assert {"RSDP", "XSDT", "FACP", "DSDT", "FACS", "SSDT", "SSDT1"} <= set(entries), entries
        tables = " ".join(f"/sys/acpi/{name}" for name in entries)
        command(guest, f"cat {tables} > ~/acpi-tables && write ~/dump-ready yes")
        snap = wait_file(guest, disk, output, f"{HOME}/dump-ready", b"yes")
        blobs = list(split_dump(read(snap, f"{HOME}/acpi-tables")))
        assert len(blobs) == len(entries), entries
        for table in blobs:
            if not table.startswith(b"FACS"):
                assert sum(table) % 256 == 0, table[:40]
        expected = [path.read_bytes() for path in duplicates]
        for injected in expected:
            assert injected in blobs, injected[:36]
    print(f"{accel}: {len(entries)} ACPI exports, unprivileged reads and duplicate SSDTs verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    qualify(args.image.resolve(), args.output.resolve(), args.iasl, args.accel)
