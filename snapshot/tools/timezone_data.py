"""Build the pinned IANA civil-time database without the host's zone rules."""
import hashlib
from pathlib import Path
import subprocess
import tarfile
import tempfile

from build_cache import write_changed

ROOT = Path(__file__).resolve().parents[1]
VERSION = "2026f"
DIGEST = "01b4a91cec5167ed48c11e8ab78f2048cead78ce94b0cafcad0ae8c5a3044d3d"
SOURCES = ("africa", "antarctica", "asia", "australasia", "europe",
           "northamerica", "southamerica", "etcetera", "factory", "backward")


def stage(build):
    source = ROOT / "vendor" / "tzdb" / f"tzdata{VERSION}.tar.gz"
    if hashlib.sha256(source.read_bytes()).hexdigest() != DIGEST:
        raise ValueError("vendored IANA tzdata checksum mismatch")
    with tempfile.TemporaryDirectory(dir=build) as temporary:
        temporary = Path(temporary)
        output = temporary / "zones"
        with tarfile.open(source) as archive:
            for name in (*SOURCES, "LICENSE", "version"):
                (temporary / name).write_bytes(archive.extractfile(name).read())
        subprocess.run(["zic", "-b", "slim", "-d", output, *SOURCES], cwd=temporary, check=True)
        files = {}
        for path in sorted(output.rglob("*")):
            if path.is_file():
                relative = path.relative_to(output)
                destination = build / "tzdb" / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                write_changed(destination, path.read_bytes())
                files[f"/usr/share/zoneinfo/{relative.as_posix()}"] = destination
        for name, target in (("version", "/usr/share/zoneinfo/version"),
                             ("LICENSE", "/usr/share/licenses/tzdb/LICENSE")):
            destination = build / "tzdb" / name
            write_changed(destination, (temporary / name).read_bytes())
            files[target] = destination
    return files
