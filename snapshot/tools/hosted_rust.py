"""Cross-build Gultall std with the installed rustc. Caller holds build_lock."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from build_cache import build_lock, file_state, prerequisites, write_changed

ROOT = Path(__file__).resolve().parents[1]
PORT = ROOT / "tools/rust_std"
TRIPLE = "x86_64-unknown-gultall"
SPEC = ROOT / f"config/toolchains/{TRIPLE}.json"
WORK = ROOT / "build/rust-std"
LIBS = WORK / "lib/rustlib" / TRIPLE / "lib"
FLAGS = "--cap-lints warn -Zforce-unstable-if-unmarked"


def prepare_library(source, compiler):
    """Patch a disposable rust-src copy. A partial copy never gets a stamp."""
    library = WORK / "library"
    stamp = WORK / "source.json"
    patch = PORT / "library.patch"
    identity = json.dumps([compiler, str(source), hashlib.sha256(patch.read_bytes()).hexdigest()])
    if not (stamp.exists() and stamp.read_text() == identity and (library / "std").is_dir()):
        stamp.unlink(missing_ok=True)
        with tempfile.TemporaryDirectory(dir=WORK) as tmp:
            tree = Path(tmp) / "library"
            shutil.copytree(source, tree)
            shutil.copytree(tree / "vendor/libc-0.2.189", tree / "gultall-libc")
            subprocess.run(["patch", "-s", "-p1", "--fuzz=0", "-i", patch], cwd=tree, check=True)
            if library.exists():
                shutil.rmtree(library)
            tree.rename(library)
        stamp.write_text(identity)
    write_changed(library / "gultall-libc/src/lib.rs", (PORT / "libc.rs").read_bytes())
    for name in ("spawn.rs", "output.rs"):
        write_changed(library / "std/src/sys/process/unix" / name, (PORT / name).read_bytes())
    return library


def environment():
    # Limit unstable Cargo/JSON target support to this compiler invocation.
    env = os.environ.copy()
    for key in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER",
                "RUSTC_WORKSPACE_WRAPPER"):
        env.pop(key, None)
    return dict(env, RUSTC_BOOTSTRAP="1")


def install(artifacts):
    """Only Cargo's current dependency graph belongs in the rustc search path."""
    LIBS.mkdir(parents=True, exist_ok=True)
    selected = {path.name: path for path in artifacts}
    if "libstd.rlib" not in selected:
        raise ValueError("Cargo did not produce a target libstd")
    for path in LIBS.glob("*.rlib"):
        if path.name not in selected:
            path.unlink()
    # Avoid reading two copies of core on every warm image build.
    stamp = WORK / "installed.json"
    try:
        previous = json.loads(stamp.read_text())
    except (OSError, ValueError):
        previous = {}
    installed = {}
    for name, path in selected.items():
        dest = LIBS / name
        origin = [str(path), file_state(path)]
        if (not dest.exists() or not isinstance(previous, dict)
                or previous.get(name) != [origin, file_state(dest)]):
            write_changed(dest, path.read_bytes())
        installed[name] = [origin, file_state(dest)]
    write_changed(stamp, json.dumps(installed, sort_keys=True).encode())


def build_std(jobs):
    WORK.mkdir(parents=True, exist_ok=True)
    host = Path(subprocess.check_output(["rustc", "--print", "sysroot"], cwd=ROOT, text=True).strip())
    compiler = subprocess.check_output([host / "bin/rustc", "-Vv"], text=True)
    if "commit-hash: b940084d7eb6a299eb4bfeb8e34901bc051e7ac4" not in compiler:
        raise ValueError("hosted Rust requires rust-toolchain.toml's Rust 1.99.0 and rust-src")
    library = prepare_library(host / "lib/rustlib/src/rust/library", compiler)
    # Keep Cargo's own artifact graph across port edits. Checksum freshness
    # avoids recompiling core when reapplying a patch to std.
    command = [host / "bin/cargo", "build", "--release", "--offline", "--locked",
               "-Zjson-target-spec", "-Zchecksum-freshness", "--target", SPEC,
               "--target-dir", WORK / "cargo", "-p", "std", "-j", str(jobs),
               "--message-format=json-render-diagnostics"]
    result = subprocess.check_output(command, cwd=library, text=True,
                                     env=dict(environment(), RUSTFLAGS=FLAGS, RUSTC=str(host / "bin/rustc")))
    install(Path(name) for line in result.splitlines()
            for name in json.loads(line).get("filenames", []) if name.endswith(".rlib"))
    return host / "bin/rustc"


def cached_compile(args, output, inputs):
    """Track source modules via rustc dep-info and binary inputs explicitly."""
    stamp = WORK / f"{output.name}.json"
    depfile = stamp.with_suffix(".d")
    key = list(map(str, args))

    def state(files):
        return {str(p): file_state(ROOT / p) for p in files}

    try:
        old = json.loads(stamp.read_text())
        if (old["args"] == key and old["output"] == file_state(output)
                and old["inputs"] == state(inputs)
                and old["sources"] == state(old["sources"])):
            return
    except (OSError, TypeError, ValueError, KeyError):
        pass
    stamp.unlink(missing_ok=True)
    depfile.unlink(missing_ok=True)
    before = state(inputs)
    started = time.time_ns()
    try:
        subprocess.run([*args, "--emit", f"link,dep-info={depfile}"], cwd=ROOT,
                       env=environment(), check=True)
        try:
            sources = state(prerequisites(depfile))
        except (OSError, ValueError, IndexError):
            return
        if sources and all(info[-1] < started for info in sources.values()):
            stamp.write_text(json.dumps(dict(args=key, output=file_state(output),
                                             inputs=before, sources=sources)))
    finally:
        depfile.unlink(missing_ok=True)


def rust_args(compiler):
    return [compiler, "--edition=2024", "-Zunstable-options", "--target", SPEC,
            "--sysroot", WORK, "-O"]


def rust_inputs(compiler):
    return [compiler, SPEC, *sorted(LIBS.glob("*.rlib"))]


def syscall_library(compiler):
    """Build the native ABI bindings for the hosted target, separate from unknown-none."""
    output = WORK / "libgultall_syscall.rlib"
    args = [*rust_args(compiler), "--crate-type=rlib", "--crate-name=gultall_syscall",
            ROOT / "payloads/lib/gultall.rs", "-o", output]
    cached_compile(args, output, rust_inputs(compiler))
    return output


def compile_program(compiler, sysroot, source, output, *, cached=False, syscall=None, objects=(),
                    stack_bytes=2097152, strip=False):
    lib = sysroot / "lib"
    linker = Path(shutil.which("ld.lld"))
    script = ROOT / "payloads/mlibc.ld"
    args = [*rust_args(compiler), f"-Clinker={linker}", f"-Clink-arg=-T{script}",
            f"-Clink-arg={lib}/crt1.o", f"-Clink-arg={lib}/libc.a"]
    inputs = [*rust_inputs(compiler), linker, script, lib / "crt1.o", lib / "libc.a"]
    if syscall:
        args.extend(["--extern", f"gultall_syscall={syscall}"])
        inputs.append(syscall)
    args.extend(f"-Clink-arg={obj}" for obj in objects)
    inputs.extend(objects)
    if strip:
        args.append("-Clink-arg=--strip-all")
    args.append(f"-Clink-arg=--defsym=__gultall_mlibc_stack_bytes={stack_bytes}")
    args.extend([source, "-o", output])
    if cached:
        cached_compile(args, output, inputs)
    else:
        subprocess.run(args, cwd=ROOT, env=environment(), check=True)


def main():
    from gultall import BUILD, build_jobs, build_mlibc

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("-o", "--output", required=True, type=Path)
    args = parser.parse_args()
    with build_lock(BUILD):
        jobs = build_jobs()
        compile_program(build_std(jobs), build_mlibc(jobs), args.source.resolve(), args.output.resolve())


if __name__ == "__main__":
    main()
