"""Build the private PDF raster process against Gultall std and mlibc."""
from pathlib import Path
import shutil
import subprocess

import hosted_rust as rust


def build(sysroot, jobs):
    root = rust.ROOT
    target = root / "build/pdf-render"
    lib = sysroot / "lib"
    # The renderer spans the legacy 6 and 8 MiB task reservations at the default base.
    flags = ["-Clink-arg=--defsym=image_start=0x1000000", "--sysroot", str(rust.WORK), f"-Clink-arg=-T{root}/payloads/mlibc.ld",
             f"-Clink-arg={lib}/crt1.o", f"-Clink-arg={lib}/libc.a",
             "-Clink-arg=--defsym=__gultall_mlibc_stack_bytes=4194304"]
    subprocess.run(["cargo", "build", "--locked", "--release", "-Zjson-target-spec",
                    "--target", rust.SPEC, "--target-dir", target, "-j", str(jobs)],
                   cwd=root / "payloads/pdf_render", check=True,
                   env=dict(rust.environment(), PDF_MLIBC=str(lib), CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags)))
    shutil.copyfile(target / rust.TRIPLE / "release/pdf-render", root / "build/pdf_render.elf")
    notices()


def notices():
    """Include upstream font, profile, CMap and library notices in the image."""
    import json
    packages = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version=1"],
        cwd=rust.ROOT / "payloads/pdf_render"))["packages"]
    roots = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    texts = {}
    for package in packages:
        if not package["source"]:
            continue
        name = package["name"]
        root = Path(package["manifest_path"]).parent
        # alloc-stdlib is a subcrate covered by the parent BSD license.
        if name == "alloc-stdlib":
            root = roots["alloc-no-stdlib"]
        files = [p for p in root.iterdir() if p.name.lower().startswith(("license", "notice", "copying"))]
        if not files:
            raise ValueError(f"missing license for {name}")
        for path in sorted(files + list(root.glob("assets/*LICENSE*"))):
            texts.setdefault(path.read_bytes(), []).append(f'{name} {package["version"]} {path.name}')
    with (rust.ROOT / "build/pdf-licenses.txt").open("wb") as dest:
        for body, titles in texts.items():
            dest.write(("\n".join(titles) + "\n\n").encode() + body + b"\n\n")
