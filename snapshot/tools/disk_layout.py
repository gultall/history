"""Gultall production GPT images and capacity-dependent table serialization."""
from dataclasses import dataclass
import os
from pathlib import Path
import shutil
import struct
import tempfile
from uuid import UUID
from zlib import crc32

SECTOR = 512
ALIGN = 2048  # One MiB alignment, including the firmware partition.
ESP = UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b")
LINUX = UUID("0fc63daf-8483-4772-8e79-3d69d8477de4")
ENTRY = struct.Struct("<16s16sQQQ72s")
HEADER = struct.Struct("<8sIIIIQQQQ16sQIII")
ENTRY_COUNT = 128
TABLE_SECTORS = ENTRY.size * ENTRY_COUNT // SECTOR


@dataclass(frozen=True)
class Partition:
    kind: UUID
    identity: UUID
    first: int
    blocks: int
    name: str

    @property
    def last(self):
        return self.first + self.blocks - 1


@dataclass(frozen=True)
class Layout:
    identity: UUID
    parts: tuple

    def tables(self, sectors):
        """Return the GPT prefix and final 33-sector suffix for this capacity."""
        if sectors <= max(p.last for p in self.parts) + TABLE_SECTORS + 1:
            raise ValueError("GPT does not fit target capacity")
        mbr = bytearray(SECTOR)
        struct.pack_into("<B3sB3sII", mbr, 446, 0, b"\x00\x02\x00", 0xee,
                         b"\xff\xff\xff", 1, min(sectors - 1, 0xffffffff))
        mbr[510:] = b"\x55\xaa"
        entries = bytearray(ENTRY_COUNT * ENTRY.size)
        for i, p in enumerate(self.parts):
            ENTRY.pack_into(entries, i * ENTRY.size, p.kind.bytes_le, p.identity.bytes_le,
                            p.first, p.last, 0, p.name.encode("utf-16-le"))

        def header(current, other, table):
            raw = bytearray(SECTOR)
            HEADER.pack_into(raw, 0, b"EFI PART", 0x10000, HEADER.size, 0, 0,
                             current, other, 2 + TABLE_SECTORS, sectors - TABLE_SECTORS - 2,
                             self.identity.bytes_le, table, ENTRY_COUNT, ENTRY.size,
                             crc32(entries))
            struct.pack_into("<I", raw, 16, crc32(raw[:HEADER.size]))
            return raw

        last = sectors - 1
        return (mbr + header(1, last, 2) + entries,
                entries + header(last, 1, last - TABLE_SECTORS))


def create_image(output, identity, volumes, *, exclusive=False):
    """Publish a complete aligned GPT image from (type, UUID, name, path) tuples."""
    parts = []
    first = ALIGN
    for kind, part_id, name, source in volumes:
        size = source.stat().st_size
        if not size or size % SECTOR:
            raise ValueError("partition payload must contain whole sectors")
        blocks = size // SECTOR
        parts.append(Partition(kind, part_id, first, blocks, name))
        first += ((blocks + ALIGN - 1) // ALIGN) * ALIGN
    layout = Layout(identity, tuple(parts))
    sectors = first + TABLE_SECTORS + 1
    prefix, suffix = layout.tables(sectors)
    with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as image:
        temporary = Path(image.name)
        try:
            image.write(prefix)
            for part, (_, _, _, source) in zip(parts, volumes, strict=True):
                image.seek(part.first * SECTOR)
                with source.open("rb") as volume:
                    if part.kind == ESP:
                        boot = volume.read(SECTOR)
                        backup = struct.unpack_from("<H", boot, 50)[0]
                        reserved = struct.unpack_from("<H", boot, 14)[0]
                        if (boot[82:90] != b"FAT32   " or boot[510:] != b"\x55\xaa" or
                                struct.unpack_from("<H", boot, 11)[0] != SECTOR or
                                not 0 < backup < reserved < part.blocks):
                            raise ValueError("invalid FAT32 ESP")
                        volume.seek(0)
                    shutil.copyfileobj(volume, image)
                    if part.kind == ESP:
                        for sector in (0, backup):
                            image.seek((part.first + sector) * SECTOR + 28)
                            image.write(struct.pack("<I", part.first))
            image.seek(sectors * SECTOR - len(suffix))
            image.write(suffix)
            image.flush()
            os.fsync(image.fileno())
            if exclusive:
                os.link(temporary, output)
            else:
                os.replace(temporary, output)
        finally:
            temporary.unlink(missing_ok=True)
    return output


def read_layout(image):
    """Validate the exact production GPT profile, including both table copies."""
    sectors, remainder = divmod(os.fstat(image.fileno()).st_size, SECTOR)
    if remainder or sectors < 2 * ALIGN:
        raise ValueError("invalid GPT image size")
    image.seek(0)
    prefix = image.read((2 + TABLE_SECTORS) * SECTOR)
    if len(prefix) != (2 + TABLE_SECTORS) * SECTOR:
        raise ValueError("short GPT read")
    disk = UUID(bytes_le=prefix[SECTOR + 56:SECTOR + 72])
    parts = []
    next_first = ALIGN
    for kind, identity, first, last, flags, name in ENTRY.iter_unpack(prefix[2 * SECTOR:]):
        if kind == bytes(16):
            continue
        if (not any(identity) or (last < first or first < next_first or
                last >= sectors - TABLE_SECTORS - 1) or flags):
            raise ValueError("invalid GPT entry")
        try:
            name = name.decode("utf-16-le").rstrip("\0")
        except UnicodeError as error:
            raise ValueError("invalid GPT name") from error
        parts.append(Partition(UUID(bytes_le=kind), UUID(bytes_le=identity),
                               first, last - first + 1, name))
        next_first = last + 1
    if not disk.int or not parts or len({p.identity for p in parts}) != len(parts):
        raise ValueError("invalid GPT identity")
    layout = Layout(disk, tuple(parts))
    expected_prefix, expected_suffix = layout.tables(sectors)
    image.seek(-len(expected_suffix), os.SEEK_END)
    if prefix != expected_prefix or image.read() != expected_suffix:
        raise ValueError("invalid or inconsistent GPT tables")
    image.seek(0)
    return layout


def system_partitions(layout):
    """Validate the Gultall system-image partition roles and return both boot spans."""
    roles = [(part.kind, part.name) for part in layout.parts]
    boot = [(ESP, "Gultall EFI"), (LINUX, "Gultall system")]
    if roles not in (boot, boot + [(LINUX, "Gultall data")]):
        raise ValueError("invalid Gultall system image partition roles")
    return layout.parts[:2]


def extract_partition(image, partition, destination):
    """Copy exactly the checked partition span from a regular image."""
    with image.open('rb') as source, destination.open('wb') as out:
        source.seek(partition.first * SECTOR)
        bytes_left = partition.blocks * SECTOR
        while bytes_left:
            chunk = source.read(min(bytes_left, 1024 * 1024))
            if not chunk:
                raise ValueError('short partition read')
            out.write(chunk)
            bytes_left -= len(chunk)
    return destination
