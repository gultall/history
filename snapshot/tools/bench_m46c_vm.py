#!/usr/bin/env python3
"""Compare fixed eager anonymous allocations in Gultall and Linux KVM guests."""
import argparse
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import time

from disk_layout import create_image, extract_partition, read_layout, system_partitions
from gultall import C_FLAGS, ROOT, acl_value
from qualify_m11c import Guest
from qualify_m19b import PROMPT
from qualify_m31b import Console


CPUS, RAM = 4, 2048
RESULT = re.compile(r"M46C VM (\d+) (\d+)")
PANIC = re.compile(r"Kernel panic - not syncing:|M46C VM ERROR \d+")
SOURCE = ROOT / "payloads/qualification/m46c_vm.c"


def parse_linux_log(text, log):
    result = RESULT.search(text)
    if result:
        return tuple(map(int, result.groups()))
    panic = PANIC.search(text)
    if panic:
        raise RuntimeError(f"Linux benchmark failed early ({panic[0]}). See {log}")
    return None


def gultall_disk(image, output):
    with image.open("rb") as stream:
        table = read_layout(stream)
    esp, root = system_partitions(table)
    esp_file = extract_partition(image, esp, output / "esp.part")
    root_file = extract_partition(image, root, output / "root.part")
    entry, obj, elf = (output / name for name in ("entry.o", "probe.o", "probe.elf"))
    for source, dest in ((ROOT / "payloads/entry.c", entry), (SOURCE, obj)):
        subprocess.run([*C_FLAGS, "-I", ROOT / "payloads", source, "-o", dest], check=True)
    subprocess.run(["ld.lld", "-T", ROOT / "payloads/link.ld", "-o", elf, entry, obj], check=True)
    acl = output / "probe.acl"
    acl.write_bytes(acl_value(False, 0o755))
    batch = output / "debugfs.commands"
    batch.write_text(f'write "{elf}" /tests/m46c_vm\n'
                     'sif /tests/m46c_vm mode 0100755\n'
                     f'ea_set -f "{acl}" /tests/m46c_vm trusted.gultall.acl\n')
    subprocess.run(["debugfs", "-w", "-f", batch, root_file], check=True)
    subprocess.run(["e2fsck", "-fn", root_file], check=True)
    return create_image(output / "disk.img", table.identity,
                        [(esp.kind, esp.identity, esp.name, esp_file),
                         (root.kind, root.identity, root.name, root_file)])


def run_gultall(disk, out, index):
    with Guest(CPUS, f"run-{index}", root=out, system_image=disk, text_profile=True,
               accel="kvm", ram=RAM, debug_exit=False, extra_options=("-nic", "none")) as guest:
        guest.wait("Startup stopped: [R]", timeout=60)
        guest.tap("r")
        guest.wait(PROMPT)
        shell = Console(guest)
        result = RESULT.search(shell.command("/tests/m46c_vm", "M46C VM "))
        shell.status(0)
        return tuple(map(int, result.groups()))


def linux_initramfs(out):
    tree = out / "initramfs"
    tree.mkdir()
    init = tree / "init"
    subprocess.run(["clang", "-O2", "-Wall", "-Wextra", "-Werror", SOURCE, "-o", init], check=True)
    # Reuse the host loader and libc from the same toolchain that linked init.
    listing = subprocess.check_output(["ldd", init], text=True)
    for path in re.findall(r"(?<!\S)(/\S+)\s+\(", listing):
        source = Path(path)
        dest = tree / source.relative_to("/")
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, dest)
    archive = out / "initramfs.cpio"
    entries = [str(path.relative_to(tree)) for path in sorted(tree.rglob("*"))]
    with archive.open("wb") as stream:
        subprocess.run(["cpio", "-o", "-H", "newc"], cwd=tree, stdout=stream,
                       input="\n".join(entries) + "\n", text=True, check=True)
    return archive


def run_linux(kernel, initramfs, out, index):
    log = out / f"linux-{index}.log"
    with log.open("wb") as stream:
        command = ["qemu-system-x86_64", "-machine", "q35", "-accel", "kvm",
                   "-cpu", "qemu64,+nx,+fxsr,+sse,+sse2,+rdrand",
                   "-smp", str(CPUS), "-m", str(RAM), "-nic", "none", "-nographic",
                   "-no-reboot", "-kernel", kernel, "-initrd", initramfs,
                   "-append", "console=ttyS0 quiet rdinit=/init transparent_hugepage=never"]
        with subprocess.Popen(command, stdout=stream, stderr=subprocess.STDOUT) as vm:
            try:
                deadline = time.monotonic() + 60
                while time.monotonic() < deadline:
                    parsed = parse_linux_log(log.read_text(errors="replace"), log)
                    if parsed is not None:
                        vm.terminate()
                        return parsed
                    if vm.poll() is not None:
                        parsed = parse_linux_log(log.read_text(errors="replace"), log)
                        if parsed is not None:
                            return parsed
                        break
                    time.sleep(0.05)
                raise RuntimeError(f"Linux benchmark failed. See {log}")
            finally:
                if vm.poll() is None:
                    vm.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--image", type=Path)
    source.add_argument("--linux-kernel", type=Path)
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    out = args.out.resolve()
    out.mkdir(parents=True)
    if args.image:
        disk = gultall_disk(args.image, out)
        values = [run_gultall(disk, out, index) for index in range(args.runs)]
    else:
        archive = linux_initramfs(out)
        values = [run_linux(args.linux_kernel, archive, out, index) for index in range(args.runs)]
    report = "\n".join(f"{a} {r}" for a, r in values)
    medians = " ".join(str(statistics.median(column)) for column in zip(*values))
    report += f"\nmedian allocation/release (ns) {medians}\n"
    (out / "result.txt").write_text(report)
    print(report)


if __name__ == "__main__":
    main()
