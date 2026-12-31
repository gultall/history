"""Generate the shared read-only PCI database from the pinned snapshot."""
import gzip
import hashlib
from pathlib import Path
import re
import struct

from build_cache import build_lock, write_changed

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "vendor/pci-ids/pci.ids.gz"
SHA256 = "6537dd81c73e63a39897a50be13ba2b177ba25b3e49c71ac92e667bbda179f39"


def crc32c(data):
    # Match core/src/crc32c.rs with seed 0xffffffff and no final inversion.
    table = []
    for value in range(256):
        for _ in range(8):
            value = (value >> 1) ^ (0x82f63b78 if value & 1 else 0)
        table.append(value)
    value = 0xffffffff
    for byte in data:
        value = (value >> 8) ^ table[(value ^ byte) & 255]
    return value


def generate(build):
    raw = gzip.decompress(SOURCE.read_bytes())
    if hashlib.sha256(raw).hexdigest() != SHA256:
        raise ValueError("vendored pci.ids checksum mismatch")
    vendors = {}
    devices = {}
    vendor = None
    for line in raw.decode("utf-8").splitlines():
        if line.startswith("C "):  # Class definitions follow the device table.
            break
        if not line.strip() or line.startswith(("#", "\t\t")):  # Skip subsystem IDs.
            continue
        row = re.fullmatch(r"(\t?)([0-9a-fA-F]{4})  ([^\0]+)", line)
        if not row:
            raise ValueError(f"invalid pci.ids entry {line!r}")
        indent, code, name = row.groups()
        key = int(code, 16)
        if indent:
            if vendor is None:
                raise ValueError("PCI device without a vendor")
            table = devices
            key |= vendor << 16
        else:
            table = vendors
            vendor = key
        if key in table:
            raise ValueError(f"duplicate pci.ids entry {line!r}")
        table[key] = name

    # Each sorted index maps a numeric key to a byte offset in a shared
    # pool. Intern repeated labels such as OEM variants of one device.
    strings = bytearray()
    offsets = {}
    database = bytearray(struct.pack("<4sIII", b"PCID", 1, len(vendors), len(devices)))
    for table in (vendors, devices):
        for key, name in sorted(table.items()):
            if name not in offsets:
                offsets[name] = len(strings)
                strings.extend(name.encode("utf-8") + b"\0")
            database.extend(struct.pack("<II", key, offsets[name]))
    database.extend(strings)
    database.extend(struct.pack("<I", crc32c(database)))
    write_changed(build / "pci.bin", database)


if __name__ == "__main__":
    with build_lock(ROOT / "build"):
        generate(ROOT / "build")
