#!/usr/bin/env python3
"""Seed the live account's data partition in a copy of an M44c system image."""
import boot_configuration
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

import disk_layout
from gultall import ROOT, acl_value, set_limine_timeout


def seed_data(data, scratch, attribution, idle_menu, power_menu, io_trace):
    def ext4(command, *, write=False):
        result = subprocess.run(
            ["debugfs", *(["-w"] if write else []), "-R", command, data],
            cwd=scratch, capture_output=True, check=True,
        )
        if len(result.stderr.splitlines()) != 1:
            raise ValueError(result.stderr.decode(errors="replace"))
        return result.stdout

    home = "/home/user"
    metadata = ext4(f"stat {home}")
    uid = re.search(rb"User:\s+(\d+)", metadata)
    if b"Type: directory" not in metadata or uid is None:
        raise ValueError("expected a live user home")
    attr = "trusted.gultall.acl"
    ext4(f"ea_get -f home.acl {home} {attr}")
    home_acl = (scratch / "home.acl").read_bytes()
    if len(home_acl) != 32 or home_acl[:4] != bytes((1, 1, 0, 0)):
        raise ValueError("expected a native live user home ACL")
    owner = home_acl[4:20]

    def set_owner(path, directory):
        mode = 0o700 if directory else 0o600
        kind = 0o040000 if directory else 0o100000
        (scratch / "entry.acl").write_bytes(acl_value(directory, mode, owner))
        ext4(f"set_inode_field {path} uid {int(uid[1])}", write=True)
        ext4(f"set_inode_field {path} mode 0{kind | mode:o}", write=True)
        ext4(f"ea_set -f entry.acl {path} {attr}", write=True)

    guest = f"{home}/m44c"
    ext4(f"mkdir {guest}", write=True)
    set_owner(guest, True)
    fixture = ROOT / "qualification/fixtures/m44c"
    files = {name: fixture / name for name in ("START-HERE.txt", "idle", "light", "snapshot")}
    files["workload"] = ROOT / "qualification/evidence/m44c/baseline/m44c-light"
    if attribution:
        for name in ("ATTRIBUTION.txt", "attribute", "attribute-snapshot"):
            files[name] = fixture / name
    if idle_menu:
        files["IDLE-AB.txt"] = fixture / "IDLE-AB.txt"
    if power_menu:
        for name in ("POWER-BOOT.txt", "power-smoke"):
            files[name] = fixture / name
    if io_trace:
        for name in ("USB-TRACE.txt", "usb-trace"):
            files[name] = fixture / name
    for name, source in files.items():
        shutil.copyfile(source, scratch / "entry")
        target = f"{guest}/{name}"
        ext4(f"write entry {target}", write=True)
        set_owner(target, False)
        if ext4(f"cat {target}") != source.read_bytes():
            raise ValueError(f"readback mismatch for {target}")


def power_options(**overrides):
    options = {
        "mwait": "on",
        "idle-deadline": "on",
        "nvme-apst": "on",
        "pcie-link-reporting": "on",
        "usb-selective-suspend": "off",
        "ext4-cache-mixing": "default",
        "desktop-settings-cache": "default",
    }
    options.update(overrides)
    return " ".join(f"{name}={value}" for name, value in options.items())


POWER_ENTRIES = (
    ("Power saving (USB port active)", power_options()),
    ("Recovery (kernel defaults)", ""),
    ("USB suspend diagnostic (periodic timer)", power_options(**{
        "usb-selective-suspend": "on", "idle-deadline": "off",
    })),
    ("Power saving without MWAIT", power_options(mwait="off")),
    ("Power saving with periodic ticks", power_options(**{"idle-deadline": "off"})),
    ("Power saving without NVMe APST", power_options(**{"nvme-apst": "off"})),
    ("Power saving without PCIe link reporting", power_options(**{"pcie-link-reporting": "off"})),
    ("Power saving with legacy ext4 cache mapping", power_options(**{"ext4-cache-mixing": "off"})),
    ("Power saving with periodic settings reloads", power_options(**{"desktop-settings-cache": "off"})),
    ("USB suspend diagnostic (deadline timer)", power_options(**{"usb-selective-suspend": "on"})),
)


def boot_menu(config, entries, timeout):
    header, marker, normal = config.partition("\n/Gultall\n")
    lines = normal.splitlines()
    cmdline = [index for index, line in enumerate(lines) if line.lstrip().startswith("cmdline:")]
    if not marker or "\n/" in normal or len(cmdline) != 1:
        raise ValueError("expected the one-entry Gultall boot menu")
    [index] = cmdline
    result = [set_limine_timeout(header + "\n", timeout)]
    for title, options in entries:
        entry = lines.copy()
        if options:
            entry[index] = f"{entry[index]} {options}"
        result.extend(("", "/" + title, *entry))
    return "\n".join(result) + "\n"


def add_boot_menu(image, esp, scratch, entries, timeout):
    fat = f"{image}@@{esp.first * disk_layout.SECTOR}"
    path = scratch / "limine.conf"
    boot_configuration.extract_text(fat, path)
    path.write_text(boot_menu(path.read_text(), entries, timeout))
    boot_configuration.store_text(fat, path)


def prepare(source, output, attribution, idle_menu, power_menu, io_trace):
    with source.open("rb") as stream:
        layout = disk_layout.read_layout(stream)
    esp, _ = disk_layout.system_partitions(layout)
    if len(layout.parts) != 3:
        raise ValueError("expected a combined system image with a data partition")
    partition = layout.parts[2]
    with tempfile.TemporaryDirectory(dir=output.parent) as temporary:
        scratch = Path(temporary)
        data = disk_layout.extract_partition(source, partition, scratch / "data.ext4")
        seed_data(data, scratch, attribution, idle_menu, power_menu, io_trace)
        subprocess.run(["e2fsck", "-fn", data], check=True)
        image = scratch / "system.img"
        shutil.copyfile(source, image)
        with image.open("r+b") as target, data.open("rb") as payload:
            target.seek(partition.first * disk_layout.SECTOR)
            shutil.copyfileobj(payload, target)
        if idle_menu:
            add_boot_menu(image, esp, scratch, (
                ("M44c HLT baseline", ""),
                ("M44c MWAIT experiment", "mwait=on"),
            ), 8)
        if power_menu:
            add_boot_menu(image, esp, scratch, POWER_ENTRIES, 12)
        output.hardlink_to(image)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--attribution", action="store_true")
    menus = parser.add_mutually_exclusive_group()
    menus.add_argument("--idle-menu", action="store_true")
    menus.add_argument("--power-menu", action="store_true")
    parser.add_argument("--io-trace", action="store_true")
    args = parser.parse_args()
    prepare(args.system, args.output.resolve(), args.attribution or args.idle_menu or args.power_menu,
            args.idle_menu, args.power_menu, args.io_trace)
