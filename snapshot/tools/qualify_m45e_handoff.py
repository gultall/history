#!/usr/bin/env python3
"""Exercise firmware-active xHCI handoff with and without PCIe Device Status."""

import argparse
from pathlib import Path
import subprocess
import time

from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m45a_recovery_mount import installed_recovery
from qualify_m45e import check_root


def wait_serial(guest, token, timeout=60):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        text = guest.text()
        if token in text:
            return text
        if guest.proc.poll() is not None:
            raise ValueError(f"guest stopped waiting for {token}: {text[-2000:]}")
        time.sleep(0.05)
    raise ValueError(f"timeout waiting for {token}: {guest.text()[-2000:]}")


def mark_firmware_active(guest, kernel, socket, omit=None):
    script = guest.directory / "handoff.gdb"
    omit_literal = repr(omit)
    script.write_text(f"""
set confirm off
target remote {socket}
hbreak *_start
continue
python
import gdb
record = int(gdb.parse_and_eval('$rsi')) & ((1 << 64) - 1)
vm = gdb.selected_inferior()
rsdp = int.from_bytes(vm.read_memory(record + 112, 8), 'little')
gdb.execute('maintenance packet Qqemu.PhyMemMode:1')

def read(address, length):
    return bytes(vm.read_memory(address, length))

# QEMU lists explicit scopes for its one emulated segment-zero unit. Give
# that same unit the include-all flag observed in the physical handoff.
xsdt = int.from_bytes(read(rsdp + 24, 8), 'little')
length = int.from_bytes(read(xsdt + 4, 4), 'little')
dmar = None
for offset in range(36, length, 8):
    table = int.from_bytes(read(xsdt + offset, 8), 'little')
    if read(table, 4) == b'DMAR':
        dmar = table
        break
assert dmar is not None
data = bytearray(read(dmar, int.from_bytes(read(dmar + 4, 4), 'little')))
assert sum(data) % 256 == 0
assert data[48:50] == bytes(2) and data[54:56] == bytes(2)
assert 48 + int.from_bytes(data[50:52], 'little') == len(data)
data[52] |= 1
data[9] = (data[9] - sum(data)) % 256
vm.write_memory(dmar, data)
gdb.execute('maintenance packet Qqemu.PhyMemMode:0')

def config(requester, offset):
    gdb.execute(f'monitor o /w 0xcf8 {{0x80000000 | requester | (offset & ~3):#x}}')
    value = gdb.execute('monitor i /w 0xcfc', to_string=True)
    return int(value.split('=')[1], 16)

def mark_active(requester):
    assert config(requester, 8) >> 8 == 0x0c0330, hex(requester)
    low = config(requester, 0x10)
    high = config(requester, 0x14) if low & 7 == 4 else 0
    assert high or (low & ~15), f'firmware did not assign BAR 0 at {{requester:#x}}'
    base = high << 32 | (low & ~15)
    command = config(requester, 4) & 0xffff
    gdb.execute(f'monitor o /h 0xcfc {{command | 6:#x}}')
    assert config(requester, 4) & 6 == 6
    print(f'PCI {{requester:06x}} BAR 0 {{base:#x}}: ' + gdb.execute(f'monitor xp /8wx {{base:#x}}', to_string=True))

mark_active(0x8800)
bus = (config(0x8000, 0x18) >> 8) & 0xff
assert bus != 0
bridge_command = config(0x8000, 4) & 0xffff
gdb.execute(f'monitor o /h 0xcfc {{bridge_command | 2:#x}}')
conventional = bus << 16 | 0x8800
cap = config(conventional, 0x34) & 0xff
seen = set()
while cap:
    assert cap not in seen and cap >= 0x40 and cap % 4 == 0
    seen.add(cap)
    entry = config(conventional, cap)
    assert entry & 0xff != 0x10, 'fixture requires a conventional xHCI function'
    cap = (entry >> 8) & 0xff
mark_active(conventional)
omit = {omit_literal}
if omit is not None:
    target = 0x8800 if omit == 'pcie' else conventional
    xhci_bars = int.from_bytes(vm.read_memory(record + 240, 8), 'little')
    xhci_bar_count = int.from_bytes(vm.read_memory(record + 248, 8), 'little')
    table = record + xhci_bars
    matches = [
        index for index in range(xhci_bar_count)
        if int.from_bytes(vm.read_memory(table + index * 24, 8), 'little') == target
    ]
    assert len(matches) == 1, f'expected one xHCI BAR record for {{target:06x}}, got {{matches}}'
    slot = matches[0]
    last = xhci_bar_count - 1
    if slot != last:
        tail = bytes(vm.read_memory(table + last * 24, 24))
        vm.write_memory(table + slot * 24, tail)
    vm.write_memory(record + 248, last.to_bytes(8, 'little'))
    print(f'omitted xHCI BAR record for {{target:06x}} (count {{xhci_bar_count}} -> {{last}})')
end
delete breakpoints
detach
""")
    with (guest.directory / "handoff-gdb.log").open("w") as log:
        subprocess.run(["gdb", "-nx", "-batch", "-x", script, kernel],
                       stdout=log, stderr=subprocess.STDOUT, check=True, timeout=45)


def run_case(case, image, kernel, output):
    case_dir = output / case
    case_dir.mkdir(parents=True)
    system = installed_recovery(image, case_dir)
    socket = case_dir / "gdb"
    omit = None if case == "active" else ("pcie" if case == "missing-pcie" else "conventional")

    def configure(qemu):
        controller = qemu.index("qemu-xhci,id=xhci,addr=14.0,p3=1")
        qemu[controller] = "qemu-xhci,id=xhci,addr=11.0,p3=1"
        qemu += ["-device", "pcie-pci-bridge,id=legacy,addr=10.0",
                 "-device", "qemu-xhci,id=conventional,bus=legacy,addr=11.0",
                 "-device", "pcie-root-port,id=storage-port,addr=12.0",
                 "-device", "qemu-xhci,id=downstream,bus=storage-port"]

    with Guest(4, "guest", root=case_dir, system_image=system, ram=1024, accel="kvm",
               debug_exit=False, text_profile=True, system_usb=True, system_usb_superspeed_ports=1,
               extra_options=("-S", "-gdb", f"unix:{socket},server=on,wait=off", "-no-shutdown"),
               command_transform=configure) as guest:
        mark_firmware_active(guest, kernel, socket, omit=omit)
        bridges = {dev.get("qdev_id"): dev["pci_bridge"]["bus"]["secondary"]
                   for dev in guest.qmp("query-pci")[0]["devices"] if "pci_bridge" in dev}
        bus = bridges["legacy"]
        downstream = bridges["storage-port"]
        if case == "active":
            status = check_root(guest, "00:11.0", "intel-vtd", "device-isolation")
            for requester in ("008800", f"{bus:02x}8800"):
                guest.wait(f"USB {requester}: halted firmware xHCI before revoking bus mastering")
            guest.wait(f"USB {bus:02x}8800: controller preparation failed: Unsupported")
            assert {dev["pci"]: dev["mode"] for dev in status["controllers"]} == {
                "00:11.0": "intel-vtd", f"{bus:02x}:11.0": None,
                f"{downstream:02x}:00.0": "intel-vtd",
            }, status
            type_text(guest, "shutdown\n")
            guest.wait("PCI DMA: bridge 009000 forwarding retired")
            require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
            print("kvm: active: firmware-active PCIe and conventional xHCI halted, boot USB remained isolated")
        else:
            target = 0x8800 if case == "missing-pcie" else (bus << 16 | 0x8800)
            wait_serial(guest, f"USB {target:06x}: firmware BAR 0 unavailable for xHCI handoff")
            text = wait_serial(guest, "PCI DMA: native storage activation failed: Unsupported")
            for forbidden in ("halted firmware xHCI", "xHCI controller ready",
                              "PCI DMA: intel-vtd active"):
                assert forbidden not in text, f"{case}: unexpected {forbidden!r} in serial log"
            print(f"kvm: {case}: missing firmware BAR record for {target:06x} refused activation")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", required=True, type=Path)
    parser.add_argument("--kernel", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--case",
        choices=("all", "active", "missing-pcie", "missing-conventional"),
        default="all",
    )
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    cases = (
        ("active", "missing-pcie", "missing-conventional")
        if args.case == "all"
        else (args.case,)
    )
    image = args.image.resolve()
    kernel = args.kernel.resolve()
    for case in cases:
        run_case(case, image, kernel, output)


if __name__ == "__main__":
    main()
