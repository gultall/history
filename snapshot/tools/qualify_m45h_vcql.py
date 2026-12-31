#!/usr/bin/env python3
"""Deliver EC queries through mock I/O ports to the guest's real ACPICA worker."""

import argparse
from pathlib import Path
import socket
import subprocess
import time

from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m31b import recovery_copy
from qualify_m45e_global_lock import qtest
from qualify_m45h_runtime import patch_firmware


def exercise(system, output, iasl, accel):
    output.mkdir(parents=True)
    image = recovery_copy(system, output)
    source = Path(__file__).with_name("fixtures") / "m45h-vcql.asl"
    subprocess.run([iasl, "-p", output / "ec", source], check=True)
    peer = output / "qtest.sock"
    options = ["-acpitable", f"file={output / 'ec.aml'}", "-no-shutdown",
               "-qtest", f"unix:{peer},server=on,wait=off", "-qtest-log", "/dev/null"]
    # Two independent scratch registers stand in for EC data and status.
    for index, base in enumerate((0x820, 0x830)):
        options.extend(["-chardev", f"null,id=ec{index}", "-device",
                        f"isa-serial,iobase={base},irq={5 + index},chardev=ec{index}"])
    with Guest(3, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, extra_options=tuple(options)) as guest:
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(peer))
            with client.makefile("rwb", buffering=0) as stream:
                guest.wait("BOOT 1: kernel entry")
                guest.qmp("stop")
                base = patch_firmware(guest, stream, output, b"ECINTEL1",
                                      sentinel=0x55aa1122, facs_offset=0x200)
                address = base + 0x200
                qtest(stream, "outb 0x837 0")
                qtest(stream, "outb 0x827 0x3c")
                qtest(stream, f"writel {address:#x} 0x1520")
                guest.qmp("cont")
                guest.wait("gultall:/ $ ", timeout=80)
                assert "embedded controller=true" in guest.text()

                receipt = "ACPI EC received query=0x3c"
                assert "ACPI EC received query=" not in guest.text()
                for n in range(1, 9):
                    # Six alternating transitions exceed the trace limit.
                    # Then return an empty reply and withhold the final one.
                    if n == 7:
                        qtest(stream, "outb 0x827 0")
                    qtest(stream, "outb 0x837 0x20")
                    guest.qmp("system_powerdown")
                    deadline = time.monotonic() + 2
                    while int(qtest(stream, "inb 0x837")[0], 16) != 0x84:
                        assert time.monotonic() < deadline, guest.text()[-500:]
                    if n < 8:
                        qtest(stream, "outb 0x837 1")
                    if n <= 6:
                        result = f"ACPI _Q3C: lap mode={n % 2}"
                        guest.wait(result, count=(n + 1) // 2, timeout=5)
                        log = guest.text()
                        assert log.count(receipt) == min(n, 4)
                        if n <= 4:
                            assert log.index(f"{receipt} ({n}/4)") < log.rindex(result)
                        value = int(qtest(stream, f"readl {address:#x}")[0], 16)
                        assert value == 0x1520 | ((n % 2) << 17), hex(value)
                    elif n == 7:
                        guest.wait("ACPI EC received query=0x00 (1/4)")
                    else:
                        guest.wait("ACPI EC switched to polling after a transport error")
                        qtest(stream, "outb 0x837 0")
                    guest.wait("ACPI power button delivered", count=n)
                # Timing out the EC cannot detach the fixed power button.
                guest.qmp("system_powerdown")
                guest.wait("ACPI power button delivered", count=9)
                assert guest.text().count("ACPI _Q3C: lap mode=") == 6
                assert guest.text().count("ACPI EC received query=") == 5
                assert "SCI switched to polling" not in guest.text()
        type_text(guest, "shutdown\n")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
    print(f"{accel}: _Q3C field entry and exit, EC timeout isolation and S5 passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    exercise(args.image.resolve(), args.output.resolve(), args.iasl, args.accel)
