#!/usr/bin/env python3
"""Exercise native S5 and runtime _PSR with a synthetic FACS lock peer."""

import argparse
import json
from pathlib import Path
import re
import socket
import subprocess

import boot_configuration
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_s5 import make_ecdt
from qualify_m27_usb_root import PROMPT, require_power_event
from qualify_m31b import recovery_copy


def qtest(stream, request):
    stream.write((request + "\n").encode())
    while True:
        reply = stream.readline().decode().strip().split()
        if reply and reply[0] == "IRQ":
            continue
        assert reply and reply[0] == "OK", (request, reply)
        return reply[1:]


def exercise(image, output, ecdt, ssdt, scenario):
    directory = output / scenario
    directory.mkdir()
    system = recovery_copy(image, directory)
    esp = f"{system}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    runtime = scenario == "runtime"
    flag = "acpi-global-lock-psr-test" if runtime else "acpi-global-lock-test"
    config["entries"][config["default"]]["options"] += f" {flag}"
    boot_configuration.store(esp, config)
    peer_path = directory / "peer.sock"
    with Guest(4, "guest", root=directory, system_image=system, ram=1024, accel="kvm",
               debug_exit=False, text_profile=True, system_usb=True,
               extra_options=("-acpitable", f"file={ecdt}", "-acpitable", f"file={ssdt}",
                              "-no-shutdown", "-qtest", f"unix:{peer_path},server=on,wait=off",
                              "-qtest-log", "/dev/null")) as guest:
        guest.wait(PROMPT)
        assert "ACPI power: S5=true reset=true" in guest.text()
        address, = re.findall(r"ACPI Global Lock test: FACS word at (0x[0-9a-f]+)", guest.text())
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect(str(peer_path))
            with peer.makefile("rwb", buffering=0) as stream:
                if runtime:
                    exercise_runtime(guest, stream, address)
                    return
                if scenario == "timeout":
                    qtest(stream, f"writel {address} 0x2")
                type_text(guest, "shutdown\n")
                if scenario == "timeout":
                    guest.wait("ACPI S5: hardware Global Lock timed out")
                    guest.wait("Power transition firmware preparation failed")
                    assert "power: firmware prepared S5" not in guest.text()
                    assert "ACPI S5: hardware Global Lock acquired" not in guest.text()
                    assert guest.qmp("query-status")["status"] == "running"
                    assert not guest.power_events
                    assert int(qtest(stream, f"readl {address}")[0], 16) & 3 == 3
                else:
                    guest.wait("ACPI S5: hardware Global Lock acquired")
                    guest.wait("ACPI S5: hardware Global Lock released")
                    guest.wait("power: firmware prepared S5")
                    require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
                    assert int(qtest(stream, f"readl {address}")[0], 16) & 3 == 0
    print(f"{scenario}: native ACPI S5 Global Lock check passed")


def exercise_runtime(guest, stream, address):
    success = "Gultall _PSR fixture read completed"
    acquired = "ACPI _PSR test: hardware Global Lock acquired"
    released = "ACPI _PSR test: hardware Global Lock released"
    guest.wait(acquired)
    guest.wait(released)
    guest.wait(success)
    guest.qmp("stop")
    assert int(qtest(stream, f"readl {address}")[0], 16) & 3 == 0
    qtest(stream, f"writel {address} 0x2")
    before = guest.text()
    guest.qmp("cont")
    guest.wait("ACPI _PSR test: hardware Global Lock timed out")
    after = guest.text()[len(before):]
    assert success not in after and acquired not in after and released not in after
    assert int(qtest(stream, f"readl {address}")[0], 16) & 3 == 3
    qtest(stream, f"writel {address} 0x0")
    guest.wait(success, count=before.count(success) + 1)
    assert guest.qmp("query-status")["status"] == "running"
    assert not guest.power_events
    print("runtime: lock timeout blocked the _PSR field and the next free sample recovered")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True,
                        help="system image built with GULTALL_M27_S5_TESTS=1")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    ecdt = output / "ecdt.bin"
    make_ecdt(ecdt)
    fixture = Path(__file__).with_name("fixtures") / "m27-s5.asl"
    prefix = output / "s5-global-lock"
    subprocess.run([args.iasl, "-D", "GULTALL_GLOBAL_LOCK", "-p", prefix, fixture], check=True)
    for scenario in ("free", "timeout"):
        exercise(args.image.resolve(), output, ecdt, prefix.with_suffix(".aml"), scenario)
    prefix = output / "psr-global-lock"
    subprocess.run([args.iasl, "-D", "GULTALL_PSR_LOCK", "-p", prefix, fixture], check=True)
    exercise(args.image.resolve(), output, ecdt, prefix.with_suffix(".aml"), "runtime")
