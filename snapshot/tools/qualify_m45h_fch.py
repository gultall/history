#!/usr/bin/env python3
"""Check AMD S5 fields using the opt-in m27-s5-tests guest and an ivshmem BAR."""

import argparse
import json
from pathlib import Path
import socket
import subprocess

import boot_configuration
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m31b import recovery_copy
from qualify_m45e_global_lock import qtest
from qualify_m45h_power import REGISTER_OFFSET, SLOT, VIEW, configure_bar


def pmcsr(stream):
    # Q35 ECAM for 00:1c.0. Check the capability list instead of trusting
    # the firmware fixture's hardcoded PM register address.
    def read(reg):
        return int(qtest(stream, f"readb {0xe00e0000 + reg:#x}")[0], 16)

    offset = read(0x34)
    seen = set()
    while offset and offset not in seen:
        seen.add(offset)
        if read(offset) == 1:
            break
        offset = read(offset + 1)
    assert offset == 0xc8 and read(offset) == 1, seen
    assert read(4) & 4 == 0
    return read(offset + 4) | (read(offset + 5) << 8)


def exercise(system, directory, iasl, accel, reject):
    directory.mkdir()
    image = recovery_copy(system, directory)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["timeout"] = 120
    config["entries"][config["default"]]["options"] += " acpi-amd-fch-test"
    boot_configuration.store(esp, config)

    source = Path(__file__).with_name("fixtures") / "m45h-fch.asl"
    defines = ["-D", reject] if reject else []
    subprocess.run([iasl, *defines, "-p", directory / "fixture", source], check=True)
    shared = directory / "registers.bin"
    expected = bytearray([0xA5] * 4096)
    expected[REGISTER_OFFSET:REGISTER_OFFSET + len(VIEW)] = VIEW
    expected[0x2B0] = 0xBB
    with shared.open("wb") as stream:
        stream.write(expected)
        stream.truncate(1024 * 1024)

    peer = directory / "peer.sock"
    options = (
        "-acpitable", f"file={directory / 'fixture.aml'}",
        "-object", f"memory-backend-file,id=regs,mem-path={shared},size=1M,share=on",
        "-device", f"ivshmem-plain,memdev=regs,addr={SLOT:x}.0",
        "-device", "e1000e,id=spare,addr=1c.0,romfile=",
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
                before = pmcsr(stream)
                assert before & 3 == 0
                guest.qmp("cont")
                guest.tap("ret")
                guest.wait("gultall:/ $ ", timeout=75)
                assert "ACPI fixture: AMD FCH shared BAR registered" in guest.text()
                assert shared.read_bytes()[:4096] == expected
                type_text(guest, "shutdown\n")
                guest.wait("power: services retired and native storage flushed")
                if reject:
                    if reject == "BAD_PMCSR":
                        guest.wait("S5 AML access failed: space=0x2 address=0xe00e00cd width=8")
                    else:
                        width = 32 if reject == "FCH_BAD_WIDTH" else 8
                        guest.wait(f"S5 AML access failed: space=0x0 address=0xd0000288 width={width}")
                        guest.wait("AMD FCH offset=0x288")
                    guest.wait("Power transition firmware preparation failed")
                    assert not guest.power_events
                else:
                    require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
                assert pmcsr(stream) == before
        if reject in (None, "BAD_PMCSR"):
            expected[0x288] = 0xA7
            expected[0x2B0] = 0xB7
            expected[0x3BB] = 0xE5
        assert shared.read_bytes()[:4096] == expected
    print(f"{accel}: {directory.name} passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    for case in (None, "FCH_BAD_WIDTH", "FCH_BAD_BITS", "BAD_PMCSR"):
        exercise(args.image.resolve(), args.output.resolve() / (case or "spts"),
                 args.iasl, args.accel, case)
