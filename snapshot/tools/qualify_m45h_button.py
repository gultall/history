#!/usr/bin/env python3
"""Drive an AMDI0030 level through _AEI, _EVT, Notify and the guest input path."""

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
from qualify_m31b import recovery_copy
from qualify_m45e_global_lock import qtest
from qualify_m45h_power import (RAM_TOP, REGISTER, REGISTER_OFFSET, SCAN_START,
                               SLOT, VIEW, configure_bar, find_fadt)


BUTTON = "ACPI power button delivered"
ARMED = "ACPI AMDI0030: polling _AEI pin 0"
HIGH = 1 << 16
IRQ = 1 << 11
UNMASK = 1 << 12
OUTPUT = 1 << 23


def exercise(system, directory, iasl, accel, case):
    directory.mkdir(parents=True)
    image = recovery_copy(system, directory)
    source = Path(__file__).with_name("fixtures") / "m45h-gpio-button.asl"
    trackpad = case in ("PIN0", "PIN8")
    enabled = case in ("IRQ", "UNMASKED", "PIN0", "PIN8")
    accepted = case in ("INPUT", "IRQ", "UNMASKED", "PIN8")
    defines = ["-D", case]
    if trackpad:
        # Keep the claimed GPIO after the emulated I2C probe fails.
        esp = f"{image}@@{OFFSET}"
        config = json.loads(boot_configuration.native(esp).stdout)
        config["entries"][config["default"]]["options"] += " acpi-amd-gpio-pin-test"
        boot_configuration.store(esp, config)
        defines += ["-D", "GULTALL_GPIO_TRACKPAD"]
        if case == "PIN0":
            defines += ["-D", "GULTALL_GPIO_BIND_PIN0"]
    subprocess.run([iasl, *defines, "-p", directory / "fixture", source], check=True)
    shared = directory / "registers.bin"
    expected = bytearray(1 << 20)
    expected[REGISTER_OFFSET:REGISTER_OFFSET + len(VIEW)] = VIEW
    shared.write_bytes(expected)
    peer = directory / "peer.sock"
    options = ("-acpitable", f"file={directory / 'fixture.aml'}",
               "-object", f"memory-backend-file,id=regs,mem-path={shared},size=1M,share=on",
               "-device", f"ivshmem-plain,memdev=regs,addr={SLOT:x}.0",
               "-no-shutdown", "-qtest", f"unix:{peer},server=on,wait=off",
               "-qtest-log", "/dev/null")
    with Guest(3, "guest", root=directory, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, extra_options=options) as guest:
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(peer))
            with client.makefile("rwb", buffering=0) as stream:
                guest.wait("BOOT 1: kernel entry")
                guest.qmp("stop")
                capture = directory / "firmware.bin"
                guest.qmp("pmemsave", {"val": SCAN_START, "size": RAM_TOP - SCAN_START,
                                       "filename": str(capture)})
                address, fadt = find_fadt(capture.read_bytes())
                assert sum(fadt) % 256 == 0
                fadt[112] |= 0x10  # Control-method button
                fadt[9] = 0
                fadt[9] = -sum(fadt) % 256
                qtest(stream, f"write {address:#x} {len(fadt)} 0x{fadt.hex()}")
                configure_bar(stream)

                def level(high):
                    # Preserve unrelated debounce and W1C status in the mock.
                    word = 0x3000005f | (HIGH if high else 0)
                    if enabled:
                        word |= IRQ
                    if case == "UNMASKED":
                        word |= UNMASK
                    if case == "OUTPUT":
                        word |= OUTPUT
                    qtest(stream, f"writel {REGISTER:#x} {word:#x}")
                    struct.pack_into("<I", expected, REGISTER_OFFSET, word)

                def check_window():
                    # I2C probe traffic is outside the GPIO window.
                    end = 0x1000 if trackpad else len(expected)
                    assert shared.read_bytes()[:end] == expected[:end]

                level(True)
                guest.qmp("cont")
                guest.wait("gultall:/ $ ", timeout=80)
                assert "ACPI SCI configured vector=" in guest.text()
                if trackpad:
                    assert f"interrupt={case[-1]} flags=0x3 gpio=1" in guest.text()
                    assert "parent GSI=7" in guest.text()
                for edge in range(3):
                    check_window()
                    level(False)
                    time.sleep(0.2)
                    check_window()
                    level(True)
                    if accepted and edge:
                        guest.wait(BUTTON, count=edge, timeout=3)
                    time.sleep(0.25)
                    assert guest.text().count(BUTTON) == (edge if accepted else 0)
                check_window()
                assert (ARMED in guest.text()) == accepted
                if accepted:
                    irq_state = (f"irq_enabled={str(enabled).lower()} "
                                 f"irq_unmasked={str(case == 'UNMASKED').lower()}")
                    assert irq_state in guest.text()
                    assert guest.text().count("ACPI AMDI0030: _AEI pin 0 high=") == 4
                    assert guest.text().count("_EVT(0) status=Ok(()) button=false") == 1
                    assert guest.text().count("_EVT(0) status=Ok(()) button=true") == 2
                elif case == "PIN0":
                    assert "_AEI pin 0 unavailable: claimed by trackpad" in guest.text()
                elif case == "OUTPUT":
                    assert "_AEI pin 0 unavailable: configured as output" in guest.text()
                assert "SCI switched to polling" not in guest.text()
        type_text(guest, "shutdown\n")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
    print(f"{accel}: GPIO button {case} passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--lock-image", type=Path,
                        help="GULTALL_M27_S5_TESTS=1 image for retained trackpad claims")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    for name in ("IRQ", "UNMASKED", "INPUT", "FOREIGN", "OUTPUT"):
        exercise(args.image.resolve(), args.output.resolve() / name, args.iasl, args.accel, name)
    if args.lock_image:
        for name in ("PIN0", "PIN8"):
            exercise(args.lock_image.resolve(), args.output.resolve() / name, args.iasl, args.accel, name)
