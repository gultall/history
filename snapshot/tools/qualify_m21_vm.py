#!/usr/bin/env python3
"""Run the production-path VM, demand, and thread qualification fixtures."""
import argparse
import os
from pathlib import Path
import subprocess
from shutil import copyfile

import gultall

ROOT = gultall.BUILD / 'm21-vm'


def run(cpus, ram, image):
    ROOT.mkdir(parents=True, exist_ok=True)
    log = ROOT / f'cpu{cpus}-ram{ram}.log'
    log.write_text('')
    args = gultall.command(cpus, ram, f'file:{log}', fixture_image=image)
    with log.with_suffix('.stderr').open('wb') as errors:
        result = subprocess.run(args, cwd=gultall.ROOT, stdout=errors, stderr=errors,
                                timeout=180, env={**os.environ, 'TMPDIR': str(gultall.BUILD)})
    transcript = log.read_text(errors='replace')
    assert result.returncode == 33 and 'VM_TEST M21 focused qualification PASS' in transcript, log
    gultall.validate_vm_guest(transcript, cpus)
    gultall.validate_demand_guest(transcript, cpus)
    gultall.validate_threads_guest(transcript, cpus)
    assert "VM_TEST M46a image admission rollback PASS" in transcript, log
    assert "VM_TEST M46a disk fill races PASS" in transcript, log
    protection = [line for line in transcript.splitlines()
                  if line.startswith("VM_TEST M46a remote protection PASS")]
    assert len(protection) == (2 if cpus > 1 else 0), log
    if cpus > 1:
        assert {line.rsplit("=", 1)[1] for line in protection} == {"7", "21"}, log
    for line in transcript.splitlines():
        if line.startswith(("VM_TEST M21", "VM_TEST M46a")):
            print(f'{cpus} CPU / {ram} MiB {line}', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    parser.add_argument('--ram', type=int, default=512, help='guest RAM in MiB')
    parser.add_argument('--image', type=Path)
    args = parser.parse_args()
    if args.image:
        image = args.image
    else:
        ROOT.mkdir(parents=True, exist_ok=True)
        image = ROOT / "vm.img"
        copyfile(gultall.build(qualification=True, vm_only=True), image)
    for cpus in args.cpus or (1, 4):
        run(cpus, args.ram, image)
