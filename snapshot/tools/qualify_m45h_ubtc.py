#!/usr/bin/env python3
"""Exercise a captured USB-C callback without granting its private mailbox."""

import argparse
import json
from pathlib import Path
import socket
import struct
import subprocess
import time

import boot_configuration
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m31b import Console, recovery_copy
from qualify_m45h_power import BAR, REGISTER_OFFSET, SLOT, VIEW, configure_bar


def exercise(system, output, iasl, accel):
    output.mkdir(parents=True)
    image = recovery_copy(system, output)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["timeout"] = 120
    boot_configuration.store(esp, config)

    tools = Path(__file__).resolve().parent
    source = tools / "fixtures/m45h-ubtc.asl"
    subprocess.run([iasl, "-p", output / "invoke", source], check=True)
    # Relocate only the private SystemMemory region to observable storage.
    # Keep the captured _CRS, lock rules, command sequence and Notify intact.
    capture = tools.parent / "qualification/evidence/m45e/amd-p16s/firmware/SSDT3.dat"
    table = bytearray(capture.read_bytes())
    needle = struct.pack("<I", 0xFEEC2100)
    assert sum(table) % 256 == 0 and table.count(needle) == 1
    struct.pack_into("<I", table, table.index(needle), BAR + 0x100)
    table[9] = 0
    table[9] = -sum(table) % 256
    fixture = output / "ubtc.aml"
    fixture.write_bytes(table)

    shared = output / "registers.bin"
    expected = bytearray([0xA5] * 4096)
    expected[REGISTER_OFFSET:REGISTER_OFFSET + len(VIEW)] = VIEW
    expected[0x100] = 0  # idle SCMD would cause SECM to write command 2
    with shared.open("wb") as stream:
        stream.write(expected)
        stream.truncate(1024 * 1024)
    peer = output / "peer.sock"
    options = (
        "-acpitable", f"file={fixture}", "-acpitable", f"file={output / 'invoke.aml'}",
        "-object", f"memory-backend-file,id=regs,mem-path={shared},size=1M,share=on",
        "-device", f"ivshmem-plain,memdev=regs,addr={SLOT:x}.0",
        "-nic", "none", "-no-shutdown", "-qtest", f"unix:{peer},server=on,wait=off",
        "-qtest-log", "/dev/null",
    )
    with Guest(2, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, extra_options=options) as guest:
        guest.wait("Use Up and Down to select an entry.", timeout=90)
        guest.qmp("stop")
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(peer))
            with client.makefile("rwb", buffering=0) as stream:
                configure_bar(stream)
        guest.qmp("cont")
        guest.tap("ret")
        guest.wait("gultall:/ $ ", timeout=75)
        guest.wait("ACPI runtime rejected SystemMemory read, width=8: _PSR/_LID: "
                   "outside the authorized firmware resource or conflicts with its owner "
                   "(page offset=0x100)")
        guest.wait(r"Aborting method \_SB.UBTC.SECM due to previous error (AE_BAD_ADDRESS)")
        assert "AE_NOT_FOUND" not in guest.text()
        for count in (1, 2):
            guest.qmp("system_powerdown")
            guest.wait("ACPI power button delivered", count=count)
        console = Console(guest)
        deadline = time.monotonic() + 10
        while '"ac_connected":true' not in console.command("cat /sys/power"):
            assert time.monotonic() < deadline, guest.text()[-2000:]
            time.sleep(0.2)
        assert "UBTC callback unexpectedly returned" not in guest.text()
        assert "switched to polling" not in guest.text()
        type_text(guest, "shutdown\n")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
        assert shared.read_bytes()[:4096] == expected
    print(f"{accel}: private UBTC mailbox isolated, AC sampling, buttons and S5 passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    exercise(args.image.resolve(), args.output.resolve(), args.iasl, args.accel)
