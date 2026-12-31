#!/usr/bin/env python3
"""Exercise shared SCI recovery and storm containment on a Q35 guest."""

import argparse
from pathlib import Path
import re
import socket
import struct
import subprocess
import time

from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m31b import Console, recovery_copy
from qualify_m45e_global_lock import qtest
from qualify_m45h_power import RAM_TOP, SCAN_START, find_fadt


RETRY = "ACPI SCI: unclaimed interrupt, retrying route"
POLL = "ACPI SCI switched to polling after repeated unclaimed interrupts"
BUTTON = "ACPI power button delivered"


def exercise(system, output, accel):
    output.mkdir(parents=True)
    image = recovery_copy(system, output)
    peer = output / "qtest.sock"
    options = ("-no-shutdown", "-qtest", f"unix:{peer},server=on,wait=off",
               "-qtest-log", "/dev/null")
    with Guest(3, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, extra_options=options) as guest:
        guest.wait("gultall:/ $ ", timeout=80)
        guest.wait("ACPI SCI configured vector=")
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(peer))
            with client.makefile("rwb", buffering=0) as stream:
                def irq(level):
                    qtest(stream, f"set_irq_in /machine/q35/ioapic unnamed-gpio-in 9 {level}")

                guest.qmp("system_powerdown")
                guest.wait(BUTTON)
                # Simulate an interrupt in flight whose status has already
                # disappeared when the guest resumes and checks the sources.
                time.sleep(0.05)
                guest.qmp("stop")
                irq(1)
                irq(0)
                guest.qmp("cont")
                guest.wait(RETRY, timeout=5)
                assert "SCI switched to polling" not in guest.text()
                guest.qmp("system_powerdown")
                guest.wait(BUTTON, count=2, timeout=1)
                # A transient level should outlive immediate retries and
                # clear before the masked resample. Require an actual new
                # SCI after recovery, then start another budget window.
                time.sleep(1.1)
                irq(1)
                time.sleep(0.05)
                irq(0)
                time.sleep(0.25)
                assert POLL not in guest.text()
                guest.qmp("system_powerdown")
                guest.wait(BUTTON, count=3, timeout=1)
                # Start a fresh window, then hold the level asserted without
                # setting any PM status. Re-arming must stop.
                time.sleep(1.1)
                irq(1)
                try:
                    guest.wait(POLL, timeout=5)
                finally:
                    irq(0)

        Console(guest).command("cat /sys/summary", "0.45.8")
        assert guest.text().count(RETRY) == guest.text().count(POLL) == 1
        assert guest.text().count(BUTTON) == 3
        assert guest.text().count("ACPI SCI sources pm1_sts_en=Some") == 2
        assert guest.text().count("fixed_button=true gpe_active_lo_to_hi=") == 2
        type_text(guest, "shutdown\n")
        guest.wait("power: services retired and native storage flushed")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
    print(f"{accel}: isolated SCI retry, later power button, held SCI fallback and S5 passed")


def control_method(system, output, accel, iasl):
    """Expose a stray fixed source and an unclaimed high-numbered GPE."""
    output.mkdir(parents=True)
    image = recovery_copy(system, output)
    peer = output / "qtest.sock"
    source = Path(__file__).with_name("fixtures") / "m45h-ec-button.asl"
    subprocess.run([iasl, "-p", output / "button", source], check=True)
    options = ("-no-shutdown", "-qtest", f"unix:{peer},server=on,wait=off",
               "-acpitable", f"file={output / 'button.aml'}",
               "-qtest-log", "/dev/null", "-chardev", "null,id=regs", "-device",
               "isa-serial,iobase=0x820,irq=5,chardev=regs",
               "-chardev", "null,id=ec", "-device", "isa-serial,iobase=0x830,irq=6,chardev=ec")
    with Guest(3, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, extra_options=options) as guest:
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(peer))
            with client.makefile("rwb", buffering=0) as stream:
                guest.wait("BOOT 1: kernel entry")
                guest.qmp("stop")
                capture = output / "firmware.bin"
                guest.qmp("pmemsave", {"val": SCAN_START, "size": RAM_TOP - SCAN_START,
                                       "filename": str(capture)})
                address, fadt = find_fadt(capture.read_bytes())
                assert len(fadt) >= 244 and sum(fadt) % 256 == 0
                assert struct.unpack_from("<I", fadt, 56)[0] == 0x600
                fadt[112] |= 0x10  # PWR_BUTTON, fixed button not owned
                # Two independent UART configuration bytes stand in for
                # GPE1 status and enable. No firmware handler for GPE 193.
                struct.pack_into("<I", fadt, 84, 0x823)
                fadt[93:95] = bytes((2, 192))
                struct.pack_into("<BBBBQ", fadt, 232, 1, 16, 0, 1, 0x823)
                fadt[9] = 0
                fadt[9] = -sum(fadt) % 256
                qtest(stream, f"write {address:#x} {len(fadt)} 0x{fadt.hex()}")
                qtest(stream, "outb 0x837 0")
                qtest(stream, "outb 0x827 0x28")
                guest.qmp("cont")
                guest.wait("gultall:/ $ ", timeout=80)
                line = "set_irq_in /machine/q35/ioapic unnamed-gpio-in 9"

                def press(number):
                    guest.qmp("stop")
                    qtest(stream, "outb 0x837 0x20")
                    qtest(stream, f"{line} 1")
                    qtest(stream, f"{line} 0")
                    guest.qmp("cont")
                    deadline = time.monotonic() + 2
                    while int(qtest(stream, "inb 0x837")[0], 16) != 0x84:
                        assert time.monotonic() < deadline, guest.text()[-500:]
                    qtest(stream, "outb 0x837 1")
                    guest.wait(f"ACPI EC received query=0x28 ({number}/4) irq=true", timeout=3)
                    guest.wait(BUTTON, count=number)

                press(1)
                time.sleep(0.05)
                guest.qmp("stop")
                # The redundant fixed assertion follows the EC query.
                # Keep RTC_EN set to prove the RMW preserves other enables.
                qtest(stream, "outw 0x602 0x500")
                guest.qmp("system_powerdown")
                guest.qmp("cont")
                notice = "ACPI SCI: masked stray fixed source for control-method power button"
                guest.wait(notice, timeout=2)
                time.sleep(0.3)
                # Masking the source alone used to leave PWRBTN_STS set.
                assert not int(qtest(stream, "inw 0x600")[0], 16) & 0x100
                assert int(qtest(stream, "inw 0x602")[0], 16) == 0x400
                assert RETRY not in guest.text() and POLL not in guest.text()
                assert guest.text().count(BUTTON) == 1
                press(2)
                time.sleep(0.05)
                # A separate unknown assertion must still hit the storm cap.
                qtest(stream, "outb 0x823 3")
                qtest(stream, "outb 0x824 6")
                qtest(stream, f"{line} 1")
                try:
                    guest.wait(POLL, timeout=5)
                finally:
                    qtest(stream, f"{line} 0")
                for port, expected in [(0x823, 3), (0x824, 6)]:
                    assert int(qtest(stream, f"inb {port:#x}")[0], 16) == expected
                text = guest.text()
                assert text.count(BUTTON) == 2 and text.count(notice) == 1
                events = re.findall(
                    r"pm1_sts_en=Some\(\(([0-9a-f]+), ([0-9a-f]+)\)\) "
                    r"fixed_button=false gpe_active_lo_to_hi=\[([^\]]+)\]", text)
                assert len(events) == 2, text[-1500:]
                for status, enable, masks in events:
                    assert not int(status, 16) & 0x100 and int(enable, 16) == 0x400
                    assert int(masks.split(", ")[3], 16) == 2
                # Q35 only latches a press with PWRBTN_EN set. Pause the
                # CPU and restore the mask before resuming so the guest
                # sees pending status with no enabled button or EC query.
                guest.qmp("stop")
                qtest(stream, "outw 0x602 0x500")
                guest.qmp("system_powerdown")
                qtest(stream, "outw 0x602 0x400")
                guest.qmp("cont")
                before = int(qtest(stream, "inw 0x600")[0], 16)
                assert before & 0x100, hex(before)
                type_text(guest, "shutdown\n")
                require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
                after = int(qtest(stream, "inw 0x600")[0], 16)
                print(f"{accel}: PM1a_STS before S5 {before:#06x}, after S5 {after:#06x}")
                assert not after & 0x8100 and after & before == before & ~0x8100, hex(after)
                assert int(qtest(stream, "inw 0x602")[0], 16) == 0x400
                assert guest.text().count(BUTTON) == 2
    print(f"{accel}: EC buttons, fixed isolation, GPE fallback and S5 status retirement passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    exercise(args.image.resolve(), args.output.resolve(), args.accel)
    control_method(args.image.resolve(), args.output.resolve() / "control", args.accel, args.iasl)
