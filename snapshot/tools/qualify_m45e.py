#!/usr/bin/env python3
"""Qualify independent storage and DMA modes with disposable QEMU media."""

import argparse
import json
from pathlib import Path
import re
import shutil
import time

from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m27_usb_root import PROMPT, command, require_power_event, wait_for_log
from qualify_m29a import digest
from qualify_m45a_hotplug import media
from qualify_m45a_recovery_mount import installed_recovery


def boot(output, name, image, accel, *, usb, remapper, second_usb=False,
         other_nvme=None, duplicate=None, virtio_input=False, inspect_shutdown=False):
    def configure(args):
        if not virtio_input:
            keyboard = args.index("virtio-keyboard-pci")
            del args[keyboard - 1:keyboard + 1]
        disk = next(index for index, arg in enumerate(args)
                    if arg.startswith("virtio-blk-pci,disable-legacy=on,drive=system,"))
        if usb:
            args[disk:disk + 1] = [
                "qemu-xhci,id=xhci,addr=11.0", "-device",
                "usb-storage,bus=xhci.0,port=1,drive=system,bootindex=1",
            ]
        else:
            args[disk] = "nvme,drive=system,serial=M45E-SYSTEM,addr=0c.0,bootindex=1"
        if second_usb:
            args += ["-device", "qemu-xhci,id=second-usb,addr=12.0"]
        if other_nvme is not None:
            args += ["-drive", f"if=none,id=alternate,format=raw,file={other_nvme}",
                     "-device", "nvme,drive=alternate,serial=M45E-ALTERNATE,addr=0c.0"]
        if duplicate is not None:
            args += ["-drive", f"if=none,id=duplicate,format=raw,file={duplicate}",
                     "-device", "usb-storage,bus=second-usb.0,port=1,drive=duplicate"]
        if remapper:
            args += ["-device", remapper]
        args[args.index("-machine") + 1] += ",sata=off"
        args += ["-nic", "none"]

    return Guest(4, name, root=output, system_image=image, ram=1024, accel=accel,
                 debug_exit=False, text_profile=True,
                 extra_options=["-no-shutdown"] if inspect_shutdown else (),
                 command_transform=configure)


def report(guest, filename):
    text = command(guest, f"cat /sys/{filename}")
    return json.loads(text[text.index("{"):text.rindex("}") + 1])


def check_concise_boot_log(dmesg, serial):
    assert not re.search(r"MEMORY: (?:UEFI physical map|\[(?:mem|gap) )", dmesg)
    assert not re.search(r"ACPI: [A-Z0-9]{4} \[mem ", dmesg)
    assert not re.search(r"ACPI: [A-Z0-9]{4} 0x[0-9A-Fa-f]+ ", serial)


def check_root(guest, controller, mode, reason):
    guest.wait("init: starting console recovery shell")
    guest.wait(PROMPT)
    log = command(guest, "dmesg")
    for label in ("family: ", "ACPI validated MADT", "CLOCK selected", "DMI: SMBIOS",
                  "ext4: mounted system root read-only"):
        assert label in log, label
    check_concise_boot_log(log, guest.text())
    assert report(guest, "summary")["kernel_release"] == "0.45.5"
    status = report(guest, "iommu")
    assert status["mode"] == mode and status["reason"] == reason, status
    assert {"pci": controller, "mode": mode} in status["controllers"], status
    assert "Milestone 45e" in command(guest, "cat /etc/version.jsonc")
    return status


def attach(guest, image, bus, ident, *, uas=False):
    guest.qmp("blockdev-add", {"node-name": ident, "driver": "raw",
                              "file": {"driver": "file", "filename": str(image)}})
    if uas:
        guest.qmp("device_add", {"driver": "usb-uas", "bus": bus, "port": "2",
                                 "id": ident + "-usb", "attached": False})
        guest.qmp("device_add", {"driver": "scsi-hd", "drive": ident,
                                 "bus": ident + "-usb.0", "lun": 0})
        guest.qmp("qom-set", {"path": f"/machine/peripheral/{ident}-usb",
                              "property": "attached", "value": True})
    else:
        guest.qmp("device_add", {"driver": "usb-storage", "drive": ident,
                                 "bus": bus, "port": "2", "id": ident + "-usb"})


def dual_host(guest, directory):
    stick = media(directory, "bulk-only")
    disk = media(directory, "uas")
    attach(guest, stick, "xhci.0", "bot")
    attach(guest, disk, "second-usb.0", "uas", uas=True)
    guest.wait("USB: published removable disk usb2")
    guest.wait("USB: published removable disk usb0090-2")
    devices = report(guest, "usb")["devices"]
    assert {d["controller"] for d in devices if d["kind"] == "storage"} == {"00:11.0", "00:12.0"}
    same_port = [d for d in devices if d["path"] == "2"]
    assert {d.get("transport") for d in same_port} == {"Bulk-Only", "UAS"}, devices
    partition = "/dev/usb0090-2p1"
    assert "Mounted /mnt/work" in command(guest, f"disk mount {partition} /mnt/work")
    assert "uas" in command(guest, "cat /mnt/work/note")
    assert "error" not in command(guest, "write /mnt/work/note dual-controller")
    assert "Unmounted" in command(guest, f"disk unmount {partition}")
    guest.qmp("qom-set", {"path": "/machine/peripheral/uas-usb",
                          "property": "attached", "value": False})
    deadline = time.monotonic() + 15
    while True:
        devices = report(guest, "usb")["devices"]
        assert any(d["controller"] == "00:11.0" for d in devices)
        if all(d["controller"] != "00:12.0" for d in devices):
            break
        assert time.monotonic() < deadline, devices
    guest.qmp("qom-set", {"path": "/machine/peripheral/uas-usb",
                          "property": "attached", "value": True})
    guest.wait("USB: published removable disk usb0090-2", count=2)
    assert "Mounted /mnt/work" in command(guest, f"disk mount {partition} /mnt/work")
    assert "dual-controller" in command(guest, "cat /mnt/work/note")
    assert "Milestone 45e" in command(guest, "cat /etc/version.jsonc")


AMD_MMIO = 0xFED80000  # QEMU Q35's fixed synthetic AMD IOMMU base.
AMD_ADDRESS = 0x000F_FFFF_FFFF_F000
AMD_PERMISSIONS = 3 << 61


def guest_words(guest, address, count):
    output = guest.qmp("human-monitor-command",
                       {"command-line": f"xp /{count}gx {address:#x}"})
    values = [int(word, 16) for word in re.findall(r"0x[0-9a-f]+", output)]
    assert len(values) == count, output
    return values


def amd_mapping(guest, physical, level, iova=0):
    for index, word in enumerate(guest_words(guest, physical, 512)):
        if not word:
            continue
        address = word & AMD_ADDRESS
        assert word & 1 and word & AMD_PERMISSIONS and 0 < address < 1 << 46
        assert (word >> 9) & 7 == level - 1
        start = iova + (index << (12 + 9 * (level - 1)))
        if level == 1:
            assert 0 < start < 1 << 32
            yield address, word & AMD_PERMISSIONS
        else:
            yield from amd_mapping(guest, address, level - 1, start)


def check_amd_retirement(guest, controllers):
    base, _, _, control = guest_words(guest, AMD_MMIO, 4)
    assert base & 0x1FF == 0x1FF
    assert control & 0x1005 == 0x1005
    table = base & AMD_ADDRESS
    # A PCI requester is bus:device:function packed as 8:5:3.
    requesters = []
    for controller in controllers:
        bus, device, function = (int(part, 16) for part in re.split(r"[:.]", controller["pci"]))
        requesters.append(bus << 8 | device << 3 | function)
    blocked, _, _, _ = guest_words(guest, table + 32 * 0xFFFF, 4)
    assert blocked & ~AMD_ADDRESS == 0x203
    deny = blocked & AMD_ADDRESS
    assert deny and not any(guest_words(guest, deny, 512))
    frames = set()
    for requester in requesters:
        first, domain, _, _ = guest_words(guest, table + 32 * requester, 4)
        assert first & ~AMD_ADDRESS == AMD_PERMISSIONS | 0x603
        assert domain == requester and first & AMD_ADDRESS != deny
        mapping = list(amd_mapping(guest, first & AMD_ADDRESS, 3))
        assert {1 << 61, 2 << 61} <= {access for _, access in mapping}
        owned = {address for address, _ in mapping}
        assert len(owned) == len(mapping) and frames.isdisjoint(owned)
        frames.update(owned)

    command_head, _, _, _, _ = guest_words(guest, AMD_MMIO + 0x2000, 5)
    type_text(guest, "shutdown\n")
    guest.wait("power: services retired and native storage flushed")
    require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
    head, tail, event_head, event_tail, status = guest_words(guest, AMD_MMIO + 0x2000, 5)
    assert head == tail and head != command_head
    assert event_head == event_tail and status & 1 == 0
    for requester in requesters:
        first, domain, _, _ = guest_words(guest, table + 32 * requester, 4)
        assert first == blocked and domain == requester


AMD_REMAPPER = "amd-iommu,dma-translation=on,dma-remap=on,intremap=off"
DUAL_HOST_CASES = ("dual-usb", "dual-usb-amd")

CASES = {
    "nvme-vtd": (False, "intel-iommu,intremap=off", "intel-vtd", "device-isolation"),
    "usb-vtd": (True, "intel-iommu,intremap=off", "intel-vtd", "device-isolation"),
    "usb-direct": (True, None, "direct", "absent"),
    "nvme-unusable": (False, "intel-iommu,intremap=off,aw-bits=39", "direct", "unusable"),
    "dual-usb": (True, "intel-iommu,intremap=off", "intel-vtd", "device-isolation"),
    "mixed": (True, "intel-iommu,intremap=off", "intel-vtd", "device-isolation"),
    "duplicate": (True, "intel-iommu,intremap=off", "intel-vtd", "device-isolation"),
    "nvme-amd": (False, AMD_REMAPPER, "amd-vi", "device-isolation"),
    "dual-usb-amd": (True, AMD_REMAPPER, "amd-vi", "device-isolation"),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("tcg", "kvm"), default="kvm")
    parser.add_argument("--case", choices=CASES, action="append")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    system = installed_recovery(args.image.resolve(), output)
    for case in args.case or CASES:
        usb, remapper, mode, reason = CASES[case]
        working = output / (case + ".img")
        shutil.copyfile(system, working)
        second = case in DUAL_HOST_CASES or case == "duplicate"
        duplicate = None
        if case == "duplicate":
            duplicate = output / "duplicate-copy.img"
            shutil.copyfile(working, duplicate)
            original = digest(working)
        other_nvme = media(output, "mixed-nvme") if case == "mixed" else None
        with boot(output, case, working, args.accel, usb=usb, remapper=remapper,
                  second_usb=second, other_nvme=other_nvme, duplicate=duplicate,
                  virtio_input=case == "nvme-vtd", inspect_shutdown=mode == "amd-vi") as guest:
            if duplicate is not None:
                wait_for_log(guest, "USB: multiple devices match the system image identity")
                wait_for_log(guest, "system root mount failed")
                assert "ext4: mounted system root" not in guest.text()
            else:
                wait_for_log(guest, "ext4: mounted system root read-only")
                status = check_root(guest, "00:11.0" if usb else "00:0c.0", mode, reason)
                assert len(status["controllers"]) == (2 if second or other_nvme else 1), status
                if case in DUAL_HOST_CASES:
                    media_directory = output / f"{case}-media"
                    media_directory.mkdir()
                    dual_host(guest, media_directory)
                if other_nvme is not None:
                    assert {"pci": "00:0c.0", "mode": mode} in status["controllers"], status
                    assert "Mounted /mnt/nvme" in command(guest, "disk mount /dev/nvme0p1 /mnt/nvme")
                    assert "mixed-nvme" in command(guest, "cat /mnt/nvme/note")
                if case == "nvme-vtd":
                    assert "INPUT registered /dev/keyboard0" in guest.text(), guest.text()[-2500:]
                if mode == "amd-vi":
                    assert "AMD-Vi: IVRS control function" in guest.text()
                    check_amd_retirement(guest, status["controllers"])
        if duplicate is not None:
            assert digest(working) == digest(duplicate) == original
        print(f"{case}: PASS", flush=True)


if __name__ == "__main__":
    main()
