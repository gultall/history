#!/usr/bin/env python3
"""Exercise FADT power register layouts against a QEMU shared MMIO BAR."""

import argparse
import json
from pathlib import Path
import socket
import struct

import boot_configuration
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m31b import recovery_copy
from qualify_m45e_global_lock import qtest

RAM_TOP = 0x40000000
SCAN_START = RAM_TOP - 32 * 1024 * 1024
BAR = 0xD0000000
REGISTER_OFFSET = 0x40
REGISTER = BAR + REGISTER_OFFSET
SLOT = 0x1D
VIEW = b"\x01\x00\x00\x00\xa5\xa5\xa5\xa5"
CASES = {
    "fixed": ("shutdown", b"\x01\x20\x00\x00\xa5\xa5\xa5\xa5"),
    "reduced": ("shutdown", b"\x20\x80\x00\x00\xa5\xa5\xa5\xa5"),
    "reset": ("reboot", b"\x01\x00\x5a\x00\xa5\xa5\xa5\xa5"),
}


def find_fadt(memory):
    offset = memory.find(b"RSD PTR ")
    while offset != -1:
        rsdp = memory[offset:offset + 36]
        if len(rsdp) == 36 and rsdp[15] >= 2 and not (sum(rsdp[:20]) % 256 or sum(rsdp) % 256):
            return fadt_from_rsdp(memory, rsdp)
        offset = memory.find(b"RSD PTR ", offset + 8)
    raise ValueError("OVMF's ACPI 2.0 root pointer was missing from the captured firmware range")


def fadt_from_rsdp(memory, rsdp):
    xsdt = struct.unpack_from("<Q", rsdp, 24)[0] - SCAN_START
    assert xsdt >= 0 and memory[xsdt:xsdt + 4] == b"XSDT"
    length = struct.unpack_from("<I", memory, xsdt + 4)[0]
    for (address,) in struct.iter_unpack("<Q", memory[xsdt + 36:xsdt + length]):
        offset = address - SCAN_START
        if offset >= 0 and memory[offset:offset + 4] == b"FACP":
            length = struct.unpack_from("<I", memory, offset + 4)[0]
            return address, bytearray(memory[offset:offset + length])
    raise ValueError("XSDT does not reference a FADT in the captured firmware range")


def descriptor(bits, address):
    return struct.pack("<BBBBQ", 0, bits, 0, bits // 8, address)


def edit_fadt(guest, stream, directory, scenario):
    capture = directory / "firmware.bin"
    guest.qmp("pmemsave", {"val": SCAN_START, "size": RAM_TOP - SCAN_START, "filename": str(capture)})
    memory = capture.read_bytes()
    address, fadt = find_fadt(memory)
    assert len(fadt) >= 244 and sum(fadt) % 256 == 0
    if scenario == "fixed":
        fadt[172:184] = descriptor(16, REGISTER)
    if scenario == "reduced":
        length = max(len(fadt), 268)
        # OVMF places the FADT in its own ACPI allocation. Only extend it
        # after checking that the tail fits in the same page and is unused.
        tail = address - SCAN_START + len(fadt)
        assert address % 4096 + length <= 4096
        assert not any(memory[tail:tail + length - len(fadt)])
        fadt.extend(bytes(length - len(fadt)))
        struct.pack_into("<I", fadt, 4, length)
        fadt[8] = max(fadt[8], 5)
        flags = struct.unpack_from("<I", fadt, 112)[0] | (1 << 20)
        struct.pack_into("<I", fadt, 112, flags)
        fadt[244:256] = descriptor(8, REGISTER)
        fadt[256:268] = descriptor(8, REGISTER + 1)
    if scenario == "reset":
        fadt[116:128] = descriptor(8, REGISTER + 2)
        fadt[128] = 0x5A
    fadt[9] = 0
    fadt[9] = -sum(fadt) % 256
    qtest(stream, f"write {address:#x} {len(fadt)} 0x{fadt.hex()}")


def configure_bar(stream):
    # Allocate the fixture's uncached shared-memory BAR above guest RAM.
    config = 0x80000000 | (SLOT << 11)
    for offset, value in ((0x18, BAR), (0x1C, 0)):
        qtest(stream, f"outl 0xcf8 {config | offset:#x}")
        qtest(stream, f"outl 0xcfc {value:#x}")
    qtest(stream, f"outl 0xcf8 {config | 4:#x}")
    command = int(qtest(stream, "inw 0xcfc")[0], 16)
    qtest(stream, f"outw 0xcfc {command | 2:#x}")
    assert bytes.fromhex(qtest(stream, f"read {REGISTER:#x} {len(VIEW)}")[0][2:]) == VIEW


def exercise(system, directory, accel, scenario):
    directory.mkdir()
    image = recovery_copy(system, directory)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["timeout"] = 120
    boot_configuration.store(esp, config)
    shared = directory / "registers.bin"
    with shared.open("wb") as stream:
        stream.truncate(1024 * 1024)
        stream.seek(REGISTER_OFFSET)
        stream.write(VIEW)
    peer = directory / "peer.sock"
    options = (
        "-object", f"memory-backend-file,id=regs,mem-path={shared},size=1M,share=on",
        "-device", f"ivshmem-plain,memdev=regs,addr={SLOT:x}.0",
        "-nic", "none", "-no-shutdown", "-qtest", f"unix:{peer},server=on,wait=off",
        "-qtest-log", "/dev/null",
    )
    with Guest(2, "guest", root=directory, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, extra_options=options) as guest:
        guest.wait("Use Up and Down to select an entry.", timeout=90)
        guest.qmp("stop")
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(peer))
            with client.makefile("rwb", buffering=0) as stream:
                configure_bar(stream)
                edit_fadt(guest, stream, directory, scenario)
        guest.qmp("cont")
        guest.tap("ret")
        guest.wait("gultall:/ $ ", timeout=75)
        assert "ACPI power: S5=true reset=true" in guest.text()
        action, expected = CASES[scenario]
        type_text(guest, f"{action}\n")
        guest.wait("power: services retired and native storage flushed")
        # The shared-memory test device records the exact writes and stays on.
        guest.wait("Power transition failed after service retirement")
        with shared.open("rb") as stream:
            stream.seek(REGISTER_OFFSET)
            actual = stream.read(len(VIEW))
        assert actual == expected, (actual.hex(), expected.hex())
    print(f"{accel}: {scenario} FADT writes matched the MMIO fixture", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--case", choices=CASES, action="append")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for scenario in args.case or CASES:
        exercise(args.image.resolve(), args.output.resolve() / scenario, args.accel, scenario)
