#!/usr/bin/env python3
"""Exercise native boot through a hub using disposable QEMU disk images."""

import argparse
from pathlib import Path
import json
import re
import shutil
from uuid import uuid4

import disk_layout
from m36_launcher import launcher
from m45c_usb_fixture import INTERRUPT_EXHAUSTION
from qualify_m11c import Guest
from qualify_m27_usb_root import require_power_event, wait_for_log
from qualify_m30a import digest, layout
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, debugfs, wait_file
from qualify_m43a import terminal_ready
from qualify_m45a_hotplug import media, policy_image
from qualify_m45b_hid import SEAT, select_mouse

BOOT_PATH = "USB: selected boot path "
SHELL_STARTED = "BOOT: starting /bin/init from system root"


def boot(root, name, loader, accel, *, system=None, direct=False, other=None):
    options = ["-no-shutdown", "-vga", "none", "-device", "VGA,id=display1"]
    if not direct:
        options += ["-device", "usb-hub,id=boot-hub,bus=xhci.0,port=3"]
        for identifier, port, path in (("root-media", "3.2", system), ("other", "3.1", other)):
            if path is not None:
                options += ["-drive", f"if=none,id={identifier},format=raw,file={path}",
                            "-device", f"usb-storage,bus=xhci.0,port={port},drive={identifier}"]
    return Guest(4, name, root=root, system_image=loader, ram=1024, accel=accel,
                 debug_exit=False, text_profile=True, system_usb=True, allow_reboot=True,
                 system_usb_port=1, extra_options=options)


def terminal(guest, data, *, hub):
    guest.wait("init: desktop ready", timeout=60)
    serial = guest.text()
    assert "ext4: mounted system root read-only" in serial
    assert f"ext4: mounted /data PARTUUID {data} read-write" in serial
    assert SHELL_STARTED in serial
    if hub:
        path = re.search(re.escape(BOOT_PATH) + r"(\d+\.2)", serial)[1]
    else:
        assert BOOT_PATH not in serial
        assert "USB: selected root port" in serial
        path = None
    guest.qmp("device_add", {"driver": "usb-mouse", "id": "test-mouse",
                             "bus": "xhci.0", "port": "4"})
    guest.wait(SEAT)
    select_mouse(guest)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    screen.menu()
    command(guest, "terminal")
    terminal_ready(screen, "boot-terminal")
    return path


def qualify(image, output, accel, interrupt_tests=False):
    output.mkdir(parents=True)
    disk = policy_image(image, output, None)
    volumes = layout(disk)
    esp, _, data = volumes.parts
    # OVMF in this QEMU setup cannot boot from its emulated full-speed
    # hub. The direct USB disk carries only the EFI loader, kernel and
    # configuration. Gultall must find root and data through the hub.
    loader = disk_layout.extract_partition(disk, esp, output / "loader.fat")
    loader_disk = disk_layout.create_image(
        output / "loader.img", uuid4(), [(disk_layout.ESP, uuid4(), "EFI System", loader)])
    other = media(output, "unrelated")
    with boot(output, "cold", loader_disk, accel, system=disk, other=other) as guest:
        path = terminal(guest, data.identity, hub=True)
        # The sibling must be published by the existing boot hub instance.
        hub = path.split(".")[0]
        if interrupt_tests:
            guest.wait(f"{INTERRUPT_EXHAUSTION} path={hub} channel=0")
        guest.wait(f"USB: published removable disk usb{hub}.1")
        serial = guest.text()
        assert serial.index("USB: system image identity mismatch on hub path") < serial.index(BOOT_PATH)
        command(guest, "cat /sys/usb > ~/hub-inventory")
        command(guest, "write ~/boot-hub proof-of-persistence")
        witness = wait_file(guest, disk, output, "/home/user/boot-hub", b"proof-of-persistence")
        raw, _ = debugfs(witness, "cat /home/user/hub-inventory")
        inventory = {row["path"]: row for row in json.loads(raw)["devices"]}
        assert inventory[hub]["kind"] == "hub", inventory
        assert inventory[path]["kind"] == "storage" and inventory[path]["speed"] == "full-speed", inventory
        command(guest, "shutdown")
        guest.wait("power: services retired and native storage flushed")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
    with boot(output, "power-on", loader_disk, accel, system=disk) as guest:
        terminal(guest, data.identity, hub=True)
        command(guest, "cat ~/boot-hub > ~/hub-readback")
        wait_file(guest, disk, output, "/home/user/hub-readback", b"proof-of-persistence")
    with boot(output, "direct", disk, accel, direct=True) as guest:
        terminal(guest, data.identity, hub=False)
        command(guest, "cat ~/boot-hub > ~/direct-readback")
        wait_file(guest, disk, output, "/home/user/direct-readback", b"proof-of-persistence")

    duplicate = output / "duplicate.img"
    shutil.copyfile(disk, duplicate)
    before = digest(disk)
    with boot(output, "duplicate", loader_disk, accel, system=disk, other=duplicate) as guest:
        wait_for_log(guest, "USB: multiple devices match the system image identity", timeout=20)
        wait_for_log(guest, "system root mount failed", timeout=20)
        assert SHELL_STARTED not in guest.text()

    assert digest(disk) == digest(duplicate) == before

    with boot(output, "absent", loader_disk, accel, other=other) as guest:
        wait_for_log(guest, "USB: no available device matches the system image identity", timeout=20)
        wait_for_log(guest, "system root mount failed", timeout=20)
        assert SHELL_STARTED not in guest.text()
    print("Hub boot, persistence, sibling discovery, direct boot, duplicate and absent root passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--interrupt-tests", action="store_true")
    args = parser.parse_args()
    qualify(args.image.resolve(), args.output.resolve(), args.accel, args.interrupt_tests)


if __name__ == "__main__":
    main()
