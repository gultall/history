#!/usr/bin/env python3
"""Prepare M14 shell, unchanged echo, and intentional startup-failure USB images.

Writes only build artifacts. Flashing a chosen disk remains a separate explicit
operation using the existing USB checks, confirmation, and readback verifier.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import gultall


def prepare(root=None):
    root = root or gultall.BUILD/'m14-hardware'
    root = root.resolve()
    root.mkdir(parents=True, exist_ok=True)
    previous = dict(os.environ)
    manifest = dict(source=subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=gultall.ROOT, text=True).strip(),
                    dirty=bool(subprocess.check_output(['git', 'status', '--porcelain'], cwd=gultall.ROOT, text=True).strip()))
    # Do not inherit unrelated test overrides into the physical artifacts.
    for key in list(os.environ):
        if key.startswith('GULTALL_'):
            del os.environ[key]
    os.environ['GULTALL_M14_TESTS'] = '1'
    try:
        for variant in ['echo', 'failure', 'shell']:
            config = root/f'{variant}-config'
            config.mkdir(exist_ok=True)
            for old in config.glob('*.jsonc'):
                old.unlink()
            shutil.copyfile(gultall.ROOT/'config/init/shell.jsonc', config/'shell.jsonc')
            if variant == 'echo':
                path = config/'shell.jsonc'
                entry = json.loads(path.read_text())
                entry.update(path='/bin/keyboard', args=['keyboard'], wait='fatal', grants=[dict(name='default-seat', operations=['consume'])])
                entry.pop('restart_delay_ms', None)
                path.write_text(json.dumps(entry, indent=2)+'\n')
            if variant == 'failure':
                # Keep diagnostics readable: the ordinary demo services log from
                # other CPUs even after init stops on a required-service failure.
                for entry in config.glob('*.jsonc'):
                    if entry.name != 'shell.jsonc':
                        entry.unlink()
                (config/'zz_failure.jsonc').write_text(json.dumps(dict(
                    version=1, startup='completed', path='/bin/false', args=['false'],
                    wait='fatal_nonzero', grants=[]), indent=2)+'\n')
            os.environ['GULTALL_INIT_CONFIG'] = str(config)
            image = gultall.build(diagnostics=True, trackpad_diagnostics=True,
                                    system=True, system_output=root/f'{variant}.img')
            kernel = gultall.ROOT/'target/x86_64-unknown-none/release/gultall'
            shutil.copyfile(kernel, root/f'{variant}.elf')
            manifest[variant] = dict(image=str(image), sha256=hashlib.sha256(image.read_bytes()).hexdigest(),
                                     kernel_sha256=hashlib.sha256(kernel.read_bytes()).hexdigest())
        manifest['physical_validation'] = 'pending'
        (root/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
        print(json.dumps(manifest, indent=2))
    finally:
        os.environ.clear()
        os.environ.update(previous)


if __name__ == '__main__':
    from pathlib import Path
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, help='separate artifact directory for a new candidate')
    args = parser.parse_args()
    prepare(args.output)
