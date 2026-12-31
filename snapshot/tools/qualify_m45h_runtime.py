#!/usr/bin/env python3
"""Boot unfamiliar AML in QEMU and exercise committed S5, denials, and FADT overlap."""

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
from qualify_m32a_power import expect_reset
from qualify_m45e_global_lock import qtest
from qualify_m45h_power import BAR, RAM_TOP, REGISTER_OFFSET, SCAN_START, SLOT, configure_bar, find_fadt
from splash_pixels import Splash


def make_mismatched_amd_ecdt(path):
    """Build a valid ECDT carrying ThinkPad TP-R2X headers for a non-ThinkPad board."""
    acpi_path = b"\\_SB.PCI0.LPC0.EC0\x00"
    length = 65 + len(acpi_path)
    table = bytearray(length)
    table[0:4] = b"ECDT"
    struct.pack_into("<I", table, 4, length)
    table[8] = 1
    table[10:16] = b"LENOVO"
    table[16:24] = b"TP-R2X  "
    struct.pack_into("<I", table, 24, 0x1220)
    table[28:32] = b"GULT"
    struct.pack_into("<I", table, 32, 1)
    # EC_CONTROL = IO 0x66, EC_DATA = IO 0x62, GPE = 0x14
    table[36:48] = struct.pack("<BBBBQ", 1, 8, 0, 1, 0x66)
    table[48:60] = struct.pack("<BBBBQ", 1, 8, 0, 1, 0x62)
    table[64] = 0x14
    table[65:] = acpi_path
    table[9] = -sum(table) % 256
    path.write_bytes(table)


def find_ssdt(memory, table_id):
    offset = memory.find(b"SSDT")
    while offset != -1:
        if offset + 36 <= len(memory) and memory[offset + 16:offset + 24] == table_id:
            length = struct.unpack_from("<I", memory, offset + 4)[0]
            if 36 <= length <= len(memory) - offset and sum(memory[offset:offset + length]) % 256 == 0:
                return SCAN_START + offset, bytearray(memory[offset:offset + length])
        offset = memory.find(b"SSDT", offset + 4)
    raise ValueError(f"SSDT {table_id!r} not found in OVMF firmware range")


def patch_firmware(guest, stream, output, table_id, *, sentinel=None, facs_offset=0,
                   patch_smi_b0=False, overlap_pm1=False):
    capture = output / "firmware.bin"
    guest.qmp("pmemsave", {"val": SCAN_START, "size": RAM_TOP - SCAN_START, "filename": str(capture)})
    memory = capture.read_bytes()
    fadt_addr, fadt = find_fadt(memory)
    facs_base = (
        struct.unpack_from("<Q", fadt, 132)[0] if len(fadt) >= 140 else 0
    ) or struct.unpack_from("<I", fadt, 36)[0]
    assert facs_base != 0, "FADT missing FACS pointer"

    fadt_changed = False
    if patch_smi_b0:
        struct.pack_into("<I", fadt, 48, 0x00B0)
        fadt[52] = 0xA0
        fadt[53] = 0xA1
        fadt_changed = True
    if overlap_pm1:
        # Overlap PM1a_CNT_BLK (0x602..0x604) with PM1a_EVT_BLK (0x600..0x604).
        struct.pack_into("<I", fadt, 64, 0x0602)
        if len(fadt) >= 184 and fadt[176:184] != b"\x00" * 8:
            struct.pack_into("<Q", fadt, 176, 0x0602)
        fadt_changed = True
    if fadt_changed:
        fadt[9] = 0
        fadt[9] = -sum(fadt) % 256
        qtest(stream, f"write {fadt_addr:#x} {len(fadt)} 0x{fadt.hex()}")

    if sentinel is not None:
        ssdt_addr, ssdt = find_ssdt(memory, table_id)
        needle = struct.pack("<I", sentinel)
        pos = ssdt.find(needle)
        assert pos != -1, f"sentinel {sentinel:#x} missing from SSDT"
        struct.pack_into("<I", ssdt, pos, facs_base + facs_offset)
        ssdt[9] = 0
        ssdt[9] = -sum(ssdt) % 256
        qtest(stream, f"write {ssdt_addr:#x} {len(ssdt)} 0x{ssdt.hex()}")

    return facs_base


def exercise_allowed(system, output, iasl, accel, *, board, check_enable, adebtabl=False):
    output.mkdir()
    image = recovery_copy(system, output)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["entries"][config["default"]]["options"] += " no-acpi-trackpad"
    boot_configuration.store(esp, config)
    source = Path(__file__).with_name("fixtures") / "m45h-runtime.asl"
    prefix = output / "fixture"
    is_i440fx = board == "pc"
    if is_i440fx:
        defines = ("-D", "GULTALL_BOARD_TWO")
        oem_id, table_id = "PINERY", b"FIRTEST9"
        smbios = "type=1,manufacturer=Pinery,product=BoardTwo"
    elif adebtabl:
        defines = ("-D", "GULTALL_ADEBTABL")
        oem_id, table_id = "FOREST", b"ADebTabl"
        smbios = "type=1,manufacturer=Forest,product=DebugIdentity"
    else:
        defines = ()
        oem_id, table_id = "NIMBUS", b"ODDFW123"
        smbios = "type=1,manufacturer=Nimbus,product=FieldTest"
    subprocess.run([iasl, *defines, "-p", prefix, source], check=True)
    fixture = prefix.with_suffix(".aml")

    def configure(args):
        args[args.index("-m") + 1] = "1024M,slots=2,maxmem=2048M"
        if is_i440fx:
            args[args.index("-machine") + 1] = f"pc,i8042=off,x-oem-id={oem_id},x-oem-table-id={table_id.decode()}"
        else:
            args[args.index("-machine") + 1] += f",x-oem-id={oem_id},x-oem-table-id={table_id.decode()}"

    peer_path = output / "qtest.sock"
    with Guest(2, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True,
               extra_options=("-acpitable", f"file={fixture}", "-smbios", smbios,
                              "-no-shutdown", "-qtest", f"unix:{peer_path},server=on,wait=off",
                              "-qtest-log", "/dev/null"),
               command_transform=configure) as guest:
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect(str(peer_path))
            with peer.makefile("rwb", buffering=0) as stream:
                guest.wait("BOOT 1: kernel entry")
                guest.qmp("stop")
                facs_base = patch_firmware(guest, stream, output, table_id,
                                           sentinel=0x55AA1122, facs_offset=0x200)
                if check_enable:
                    assert int(qtest(stream, "inw 0x604")[0], 16) & 1
                    qtest(stream, "outw 0x604 0")
                    assert int(qtest(stream, "inw 0x604")[0], 16) & 1 == 0
                guest.qmp("cont")
                if check_enable:
                    guest.wait("ACPI SCI: requesting firmware ACPI mode via 0x00b2")
                    guest.wait("ACPI SCI: firmware ACPI mode enabled")
                    assert int(qtest(stream, "inw 0x604")[0], 16) & 1

        guest.wait("Startup stopped: [R]")
        if not is_i440fx and not adebtabl:
            splash = Splash(guest.capture("recovery-splash"))
            splash.version_label("Milestone 45h")
        guest.tap("r")
        guest.wait("gultall:/ $ ")
        console = Console(guest)
        console.command("cat /sys/summary", "0.45.8")
        console.command("fetch", "0.45.8")
        console.command("cat /sys/power", '"ac_connected":true')
        expected_power = "ACPI power: S5=true reset=false" if is_i440fx else "ACPI power: S5=true reset=true"
        assert expected_power in guest.text()
        if adebtabl:
            assert "ACPI debug buffer unavailable: Invalid" in guest.text()
        assert "AML trackpad discovery" not in guest.text()
        assert "ACPI: hardware FACS Global Lock available" in guest.text()
        assert "ACPI vendor SMI command 0x42 completed (_PSR/_LID)" in guest.text()

        if not is_i440fx:
            # Q35 signals _E03 when it adds a memory device.
            guest.qmp("object-add", {"qom-type": "memory-backend-ram", "id": "extra",
                                     "size": 128 * 1024 * 1024})
            guest.qmp("device_add", {"driver": "pc-dimm", "id": "dimm", "memdev": "extra"})
            guest.wait("ACPI runtime rejected SystemIO write, width=32: GPE 0x03:")
            guest.wait("ACPI GPE 0x03 masked after AML error")

        for count in (1, 2):
            guest.qmp("system_powerdown")
            guest.wait("ACPI power button delivered", count=count)
        assert guest.qmp("query-status")["running"]
        assert "SCI switched to polling" not in guest.text()

        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect(str(peer_path))
            with peer.makefile("rwb", buffering=0) as stream:
                assert int(qtest(stream, f"readl {facs_base + 0x200:#x}")[0], 16) == 0x13572468
                type_text(guest, "shutdown\n")
                guest.wait("power: services retired and native storage flushed")
                guest.wait("Runtime AML fixture _PTS(5) read timer under Global Lock")
                guest.wait("ACPI vendor SMI command 0x42 completed (_PTS)")
                guest.wait("power: firmware prepared S5")
                require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
                assert int(qtest(stream, f"readl {facs_base + 0x200:#x}")[0], 16) == 0x24681357


def exercise_denied(system, output, iasl, accel):
    output.mkdir()
    image = recovery_copy(system, output)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["entries"][config["default"]]["options"] += " no-acpi-trackpad"
    boot_configuration.store(esp, config)
    source = Path(__file__).with_name("fixtures") / "m45h-runtime.asl"
    prefix = output / "fixture"
    subprocess.run([iasl, "-D", "GULTALL_DENIED", "-p", prefix, source], check=True)
    fixture = prefix.with_suffix(".aml")
    ecdt = output / "mismatched-ecdt.bin"
    make_mismatched_amd_ecdt(ecdt)

    def configure(args):
        args[args.index("-m") + 1] = "1024M,slots=2,maxmem=2048M"
        args[args.index("-machine") + 1] += ",x-oem-id=NIMBUS,x-oem-table-id=ODDFW123"

    peer_path = output / "qtest.sock"
    with Guest(2, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True,
               extra_options=("-acpitable", f"file={ecdt}",
                              "-acpitable", f"file={fixture}", "-smbios",
                              "type=1,manufacturer=Nimbus,product=FieldTest",
                              "-no-shutdown", "-qtest", f"unix:{peer_path},server=on,wait=off",
                              "-qtest-log", "/dev/null"),
               command_transform=configure) as guest:
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect(str(peer_path))
            with peer.makefile("rwb", buffering=0) as stream:
                guest.wait("BOOT 1: kernel entry")
                guest.qmp("stop")
                patch_firmware(guest, stream, output, b"ODDFW123",
                               sentinel=0x55AA3344, facs_offset=0x10, patch_smi_b0=True)
                qtest(stream, "outb 0xb2 0x77")
                guest.qmp("cont")

        guest.wait("Startup stopped: [R]")
        guest.tap("r")
        guest.wait("gultall:/ $ ")
        console = Console(guest)
        # EC0._REG failed on disallowed port 0x61, yet unrelated _PSR still runs.
        guest.wait("ACPI runtime rejected SystemIO write, width=8: button discovery: outside the authorized firmware resource or conflicts with its owner")
        # Wait for all runtime denial steps (including out-of-scope hypervisor/Maple Ridge quirks).
        guest.wait("ACPI runtime rejected SystemMemory read, width=32: _PSR/_LID: outside the authorized firmware resource or conflicts with its owner")
        guest.wait("ACPI runtime rejected SystemMemory write, width=32: _PSR/_LID: FACS Global Lock region protected")
        guest.wait("ACPI runtime rejected SystemIO write, width=8: _PSR/_LID: reserved or FADT OSPM mode-control command")
        guest.wait("ACPI runtime rejected SystemIO write, width=8: _PSR/_LID: outside the authorized firmware resource or conflicts with its owner")
        guest.wait("ACPI runtime rejected PCI_Config write, width=32: _PSR/_LID: non-zero PCI segment")
        guest.wait("ACPI runtime rejected SystemIO write, width=32: _PSR/_LID: outside the authorized firmware resource or conflicts with its owner")
        guest.wait("ACPI runtime rejected PCI_Config write, width=32: _PSR/_LID: outside the authorized firmware resource or conflicts with its owner", count=2)
        # After step 8, _PSR returns One even though EC _REG failed.
        deadline = time.monotonic() + 25
        while '"ac_connected":true' not in console.command("cat /sys/power"):
            assert time.monotonic() < deadline, guest.text()[-2000:]
            time.sleep(0.5)

        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect(str(peer_path))
            with peer.makefile("rwb", buffering=0) as stream:
                assert int(qtest(stream, "inb 0xb2")[0], 16) == 0x77
                qtest(stream, "outb 0x61 0x00")
                assert int(qtest(stream, "inb 0x61")[0], 16) & 3 == 0
                type_text(guest, "shutdown\n")
                guest.wait("power: services retired and native storage flushed")
                guest.wait("Runtime AML fixture _PTS(5) read timer under Global Lock")
                guest.wait("S5 AML access failed: space=0x1 address=0x61 width=8")
                guest.wait("ACPI runtime rejected SystemIO write, width=8: _PTS: outside the authorized firmware resource or conflicts with its owner")
                guest.wait("Power transition firmware preparation failed")
                assert "PITG write unexpectedly completed" not in guest.text()
                assert int(qtest(stream, "inb 0x61")[0], 16) & 3 == 0
                assert not guest.power_events


def exercise_overlap(system, output, iasl, accel):
    output.mkdir()
    image = recovery_copy(system, output)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["entries"][config["default"]]["options"] += " no-acpi-trackpad"
    boot_configuration.store(esp, config)
    source = Path(__file__).with_name("fixtures") / "m45h-runtime.asl"
    prefix = output / "fixture"
    subprocess.run([iasl, "-D", "GULTALL_OVERLAP", "-p", prefix, source], check=True)
    fixture = prefix.with_suffix(".aml")

    peer_path = output / "qtest.sock"
    with Guest(2, "guest", root=output, system_image=image, ram=1024, accel=accel,
               debug_exit=False, text_profile=True, allow_reboot=True,
               extra_options=("-acpitable", f"file={fixture}",
                              "-no-shutdown", "-qtest", f"unix:{peer_path},server=on,wait=off",
                              "-qtest-log", "/dev/null")) as guest:
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(5)
            peer.connect(str(peer_path))
            with peer.makefile("rwb", buffering=0) as stream:
                guest.wait("BOOT 1: kernel entry")
                guest.qmp("stop")
                patch_firmware(guest, stream, output, b"ODDFW123", overlap_pm1=True)
                guest.qmp("cont")

        guest.wait("Startup stopped: [R]")
        guest.tap("r")
        guest.wait("gultall:/ $ ")
        console = Console(guest)
        text = guest.text()
        assert "ACPI power: S5=false reset=true" in text
        assert "ACPI SCI route unavailable: Unsupported" in text
        assert "ACPI: hardware FACS Global Lock unavailable" in text
        assert "CLOCK source=ACPI_PM port=0x608" in text
        console.command("cat /sys/summary", "0.45.8")
        console.command("cat /sys/power", '"ac_connected":true')
        # Shutdown must be refused while reset via RESET_REG still succeeds.
        type_text(guest, "shutdown\n")
        guest.wait("gultall:/ $ ")
        assert guest.qmp("query-status")["running"] and not guest.power_events
        type_text(guest, "reboot\n")
        expect_reset(guest, "BOOT 1: kernel entry", 2)


GPIO_W1C_MASK = 0x30000000


def apply_gpio_w1c(initial, outgoing):
    preserved = (initial & GPIO_W1C_MASK) & ~(outgoing & GPIO_W1C_MASK)
    return (outgoing & ~GPIO_W1C_MASK) | preserved


def exercise_amd_gpio(system, output, iasl, accel, *, alias=False, trackpad_pin=None,
                      retain_pin_flag=False, non_amdi=False, s5_denied=False):
    output.mkdir()
    image = recovery_copy(system, output)
    esp = f"{image}@@{OFFSET}"
    config = json.loads(boot_configuration.native(esp).stdout)
    config["timeout"] = 120
    if trackpad_pin is None:
        config["entries"][config["default"]]["options"] += " no-acpi-trackpad"
    elif retain_pin_flag:
        config["entries"][config["default"]]["options"] += " acpi-amd-gpio-pin-test"
    boot_configuration.store(esp, config)

    expect_pin0_denied = non_amdi or (trackpad_pin == 0 and retain_pin_flag)
    source = Path(__file__).with_name("fixtures") / "m45h-gpio.asl"
    prefix = output / "gpio"
    defines = []
    if alias:
        defines += ["-D", "GULTALL_GPIO_ALIAS"]
    if non_amdi:
        defines += ["-D", "GULTALL_GPIO_NON_AMDI"]
    if trackpad_pin is not None:
        defines += ["-D", "GULTALL_GPIO_TRACKPAD"]
        if trackpad_pin == 8:
            defines += ["-D", "GULTALL_GPIO_BIND_PIN8"]
        elif trackpad_pin == 0:
            defines += ["-D", "GULTALL_GPIO_BIND_PIN0"]
    if not expect_pin0_denied:
        defines += ["-D", "GULTALL_GPIO_DEBN"]
    if s5_denied:
        defines += ["-D", "GULTALL_GPIO_S5_DENIED"]
    subprocess.run([iasl, *defines, "-p", prefix, source], check=True)
    fixture = prefix.with_suffix(".aml")

    shared = output / "registers.bin"
    with shared.open("wb") as stream:
        stream.truncate(1024 * 1024)
        stream.seek(REGISTER_OFFSET)
        # Match qualify_m45h_power.VIEW for configure_bar, then set upper bits via QTest.
        stream.write(struct.pack("<II", 0x00000001, 0xA5A5A5A5))

    peer = output / "peer.sock"
    options = (
        "-acpitable", f"file={fixture}",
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
                qtest(stream, f"writel {BAR + REGISTER_OFFSET:#x} 0x30010000")
        guest.qmp("cont")
        guest.tap("ret")
        guest.wait("gultall:/ $ ", timeout=75)
        console = Console(guest)
        assert "ACPI power: S5=true reset=true" in guest.text()
        buttons_delivered = 0
        if expect_pin0_denied:
            guest.wait("ACPI runtime rejected SystemMemory read, width=32: _PSR/_LID:")
            console.command("cat /sys/power", '"ac_connected":null')
            with shared.open("rb") as stream:
                stream.seek(REGISTER_OFFSET)
                pin0, pin1 = struct.unpack("<II", stream.read(8))
            assert pin0 == 0x30010000, hex(pin0)
            assert pin1 == 0xA5A5A5A5, hex(pin1)
        else:
            if trackpad_pin == 8:
                guest.wait("ACPI runtime rejected SystemMemory read, width=32: _PSR/_LID:")
            deadline = time.monotonic() + 20
            while '"ac_connected":true' not in console.command("cat /sys/power"):
                assert time.monotonic() < deadline, guest.text()[-2000:]
                time.sleep(0.5)
            with shared.open("rb") as stream:
                stream.seek(REGISTER_OFFSET)
                outgoing, pin1 = struct.unpack("<II", stream.read(8))
            assert outgoing == 0x0001005F, hex(outgoing)
            assert pin1 == 0xA5A5A5A5, hex(pin1)
            assert apply_gpio_w1c(0x30010000, outgoing) == 0x3001005F
            for initial in (0x00010000, 0x10010000, 0x20010000):
                guest.qmp("stop")
                with socket.socket(socket.AF_UNIX) as client:
                    client.settimeout(5)
                    client.connect(str(peer))
                    with client.makefile("rwb", buffering=0) as stream:
                        qtest(stream, f"writel {BAR + REGISTER_OFFSET:#x} {initial:#x}")
                        assert int(qtest(stream, f"readl {BAR + REGISTER_OFFSET:#x}")[0], 16) == initial
                guest.qmp("cont")
                buttons_delivered += 1
                guest.qmp("system_powerdown")
                guest.wait("ACPI power button delivered", count=buttons_delivered)
                deadline = time.monotonic() + 10
                while True:
                    with shared.open("rb") as stream:
                        stream.seek(REGISTER_OFFSET)
                        outgoing, pin1 = struct.unpack("<II", stream.read(8))
                    if (outgoing & 0xFF) != 0:
                        break
                    assert time.monotonic() < deadline, hex(outgoing)
                    time.sleep(0.02)
                assert outgoing == 0x0001005F, (hex(initial), hex(outgoing))
                assert pin1 == 0xA5A5A5A5, hex(pin1)
                latched = apply_gpio_w1c(initial, outgoing)
                assert latched == (initial | 0x5F), (hex(initial), hex(latched))
                guest.qmp("stop")
                with socket.socket(socket.AF_UNIX) as client:
                    client.settimeout(5)
                    client.connect(str(peer))
                    with client.makefile("rwb", buffering=0) as stream:
                        qtest(stream, f"writel {BAR + REGISTER_OFFSET:#x} {latched:#x}")
                guest.qmp("cont")
            console.command("cat /sys/power", '"ac_connected":true')
            with shared.open("rb") as stream:
                stream.seek(REGISTER_OFFSET)
                pin0, pin1 = struct.unpack("<II", stream.read(8))
            assert pin0 == 0x2001005F, hex(pin0)
            assert pin1 == 0xA5A5A5A5, hex(pin1)
        buttons_delivered += 1
        guest.qmp("system_powerdown")
        guest.wait("ACPI power button delivered", count=buttons_delivered)
        type_text(guest, "shutdown\n")
        guest.wait("power: services retired and native storage flushed")
        if s5_denied:
            guest.wait("S5 AML access failed: space=0x0 address=0xd0000044 width=32")
            guest.wait("Power transition firmware preparation failed")
            assert "PIN1 write unexpectedly completed" not in guest.text()
            with shared.open("rb") as stream:
                stream.seek(REGISTER_OFFSET + 4)
                pin1 = struct.unpack("<I", stream.read(4))[0]
            assert pin1 == 0xA5A5A5A5, hex(pin1)
            assert not guest.power_events
        else:
            require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--lock-image", type=Path,
                        help="optional GULTALL_M27_S5_TESTS=1 image for active AMDI0030 pin-ownership cases")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--iasl", default="iasl")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--check-enable", action="store_true",
                        help="also force legacy mode during early boot and observe the enable SMI")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    exercise_allowed(args.image.resolve(), args.output.resolve() / "allowed-q35",
                     args.iasl, args.accel, board="q35", check_enable=args.check_enable)
    print(f"{args.accel}: allowed Q35 runtime AML/NVS/SMI/S5 fixture passed", flush=True)
    exercise_allowed(args.image.resolve(), args.output.resolve() / "allowed-adebtabl",
                     args.iasl, args.accel, board="q35", check_enable=False, adebtabl=True)
    print(f"{args.accel}: ADebTabl identity invariance & optional debug ring fixture passed", flush=True)
    exercise_allowed(args.image.resolve(), args.output.resolve() / "allowed-i440fx",
                     args.iasl, args.accel, board="pc", check_enable=False)
    print(f"{args.accel}: allowed i440FX runtime AML/NVS/SMI/S5 fixture passed", flush=True)
    exercise_denied(args.image.resolve(), args.output.resolve() / "denied",
                    args.iasl, args.accel)
    print(f"{args.accel}: denied runtime/S5 AML policy & EC _REG independence fixture passed", flush=True)
    exercise_overlap(args.image.resolve(), args.output.resolve() / "overlap",
                     args.iasl, args.accel)
    print(f"{args.accel}: overlapping FADT register rejection fixture passed", flush=True)
    for label, kwargs in (
        ("gpio-unbound", dict(alias=False, trackpad_pin=None, s5_denied=True)),
        ("gpi0-unbound", dict(alias=True, trackpad_pin=None, s5_denied=True)),
        ("gpio-probe-rollback", dict(alias=False, trackpad_pin=0)),
        ("gpi0-probe-rollback", dict(alias=True, trackpad_pin=0)),
        ("gpi0-non-amdi", dict(alias=True, non_amdi=True)),
    ):
        exercise_amd_gpio(args.image.resolve(), args.output.resolve() / label,
                          args.iasl, args.accel, **kwargs)
        print(f"{args.accel}: AMDI0030 GPIO {label} fixture passed", flush=True)
    if args.lock_image:
        for label, kwargs in (
            ("gpio-bound-pin8", dict(alias=False, trackpad_pin=8, retain_pin_flag=True)),
            ("gpi0-bound-pin8", dict(alias=True, trackpad_pin=8, retain_pin_flag=True)),
            ("gpio-bound-pin0", dict(alias=False, trackpad_pin=0, retain_pin_flag=True)),
            ("gpi0-bound-pin0", dict(alias=True, trackpad_pin=0, retain_pin_flag=True)),
        ):
            exercise_amd_gpio(args.lock_image.resolve(), args.output.resolve() / label,
                              args.iasl, args.accel, **kwargs)
            print(f"{args.accel}: AMDI0030 GPIO {label} fixture passed", flush=True)
