#!/usr/bin/env python3
"""Exercise AML output updates and ownership refusals on ADL-S GPIO windows."""
import argparse
import json
from pathlib import Path
import socket
import struct
import subprocess

import boot_configuration
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m31b import Console, recovery_copy
from qualify_m45h_power import REGISTER_OFFSET, SLOT, VIEW, configure_bar


REJECTIONS = {
    "PINP_LOCKED": "GPP_D PADCFGLOCK locked",
    "PINP_COMBINED": "GPP_D Preserve mismatch",
    "PINP_UPPER": "GPP_D Preserve mismatch",
    "PINP_SPLIT": "invalid range or width",
    "OTHER_OWNER": "GPP_D PAD_OWN not host",
    "LOCKED_TX": "GPP_D PADCFGLOCKTX locked",
    "NATIVE": "GPP_D HOSTSW_OWN not ACPI",
    "NATIVE_MATCH": "GPP_D HOSTSW_OWN not ACPI",
    "IRQ_ENABLED": "GPP_D native IRQ enabled",
    "IRQ_ROUTED": "GPP_D interrupt routed",
    "ALT_MODE": "GPP_D alternate function",
    "BAD_BAR": "GPP_D PADBAR mismatch",
    "BAD_BITS": "GPP_D Preserve mismatch",
    "LOOPBACK": "outside GPP_D physical PADCFG0",
    "INCOMPLETE": "GPP_D community not registered for this window",
    "READ_ONLY": "read-only GPIO resource",
}


# Recheck the ownership, lock and function boundaries with TX disconnected.
DISABLED_CONFLICTS = ("LOCKED_TX", "ALT_MODE", "IRQ_ENABLED", "IRQ_ROUTED", "NATIVE")
REJECTIONS.update({f"DISABLED_{name}": REJECTIONS[name] for name in DISABLED_CONFLICTS})


for conflict in ("OTHER_OWNER", "ALT_MODE", "IRQ_ENABLED", "IRQ_ROUTED", "NATIVE"):
    REJECTIONS[f"PINP_{conflict}"] = REJECTIONS[conflict]

CASES = ("PINP_ON", "PINP_OFF", "PINP_TXLOCK", "PINP_MATCH", "OUTPUT", "ALT_HID",
         "LOCKED_MATCH", "TX_DISABLED", "INPUT_SET", "INPUT_CLEAR", *REJECTIONS)


def exercise(system, directory, iasl, accel, case):
    directory.mkdir()
    image = recovery_copy(system, directory)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["timeout"] = 120
    config["entries"][config["default"]]["options"] += " no-acpi-trackpad"
    boot_configuration.store(esp, config)
    source = Path(__file__).with_name("fixtures") / "m45h-adls.asl"
    variant = "ALT_HID" if case == "INPUT_CLEAR" else case
    pinp = case.startswith("PINP_")
    defines = ["-D", "PINP_CASE"] if pinp else []
    subprocess.run([iasl, *defines, "-D", variant, "-p", directory / "fixture", source], check=True)

    shared = directory / "registers.bin"
    expected = bytearray(1 << 20)
    expected[REGISTER_OFFSET:REGISTER_OFFSET + len(VIEW)] = VIEW
    # The last community has GPP_D followed by a loopback and JTAG.
    pad = 19
    cfg = 0x40000200
    if case == "TX_DISABLED" or case.startswith("DISABLED_"):
        cfg |= 1 << 8  # TX and RX disabled
    elif case in ("INPUT_SET", "INPUT_CLEAR"):
        cfg = 0x40000102  # TX disabled, RX enabled, RXSTATE high
    elif pinp:
        cfg = 0x40000201 if case in ("PINP_OFF", "PINP_MATCH") else 0x40000301
    initial = {
        0x110: 1 << 18,
        0x0c: 0x700,
        0xa8: 0x100,  # non-host ownership on the preceding pad
        0x114: 1 << 18,
        0x150: 1 << 20,
        0x220: 1 << 18,
        0x830: cfg,
        0x834: 0x12345678,
        0x880: cfg,
    }
    for offset, value in initial.items():
        struct.pack_into("<I", expected, offset, value)
    changes = {
        "ALT_HID": (0x830, cfg | 1),
        "TXLOCK": (0x114, 1 << pad),
        "LOCKED": (0x110, 1 << pad),
        "MATCH": (0x110, 1 << pad),
        "OTHER_OWNER": (0xa8, 1 << 12),
        "LOCKED_TX": (0x114, 1 << pad),
        "LOCKED_MATCH": (0x114, 1 << pad),
        "NATIVE_MATCH": (0x150, 1 << pad),
        "NATIVE": (0x150, 1 << pad),
        "IRQ_ENABLED": (0x220, 1 << pad),
        "IRQ_ROUTED": (0x830, cfg | (1 << 19)),
        "ALT_MODE": (0x830, cfg | (1 << 10)),
        "BAD_BAR": (0x0c, 0x600),
    }
    change = variant.removeprefix("DISABLED_").removeprefix("PINP_")
    if change in changes:
        struct.pack_into("<I", expected, *changes[change])
    if case in ("LOCKED_MATCH", "NATIVE_MATCH"):
        expected[0x830] |= 1
    shared.write_bytes(expected)
    peer = directory / "peer.sock"
    options = (
        "-acpitable", f"file={directory / 'fixture.aml'}",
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
        guest.qmp("cont")
        guest.tap("ret")
        guest.wait("gultall:/ $ ", timeout=75)
        if case not in REJECTIONS:
            assert "ACPI runtime rejected SystemMemory write" not in guest.text(), guest.text()[-2000:]
            Console(guest).command("cat /sys/power", '"ac_connected":true')
            if case not in ("LOCKED_MATCH", "PINP_MATCH"):
                expected[0x831 if pinp else 0x830] ^= 1
        else:
            access = "read" if change in ("OTHER_OWNER", "BAD_BAR") else "write"
            offset = 0x880 if case == "LOOPBACK" else 0x830
            guest.wait(f"ACPI runtime rejected SystemMemory {access}, width={32 if pinp else 8}: "
                       f"_PSR/_LID: {REJECTIONS[case]} (Intel GPIO offset={offset:#x})")
            Console(guest).command("cat /sys/power", '"ac_connected":null')
        assert shared.read_bytes() == expected
        guest.qmp("system_powerdown")
        guest.wait("ACPI power button delivered")
        type_text(guest, "shutdown\n")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
        assert shared.read_bytes() == expected
    print(f"{accel}: ADL-S {case} passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    for case in CASES:
        exercise(args.image.resolve(), args.output.resolve() / case, args.iasl, args.accel, case)
