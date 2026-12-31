#!/usr/bin/env python3
"""QEMU smoke of the exact prepared USB files, not physical qualification."""
import argparse
import hashlib
import json
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m12c import wait, has_console_text
from qualify_m13a import type_text
from qualify_m14 import run


def smoke(root=None):
    root = root or gultall.BUILD/'m14-hardware'
    manifest = json.loads((root/'manifest.json').read_text())
    for variant in ['echo', 'failure', 'shell']:
        image = root/f'{variant}.img'
        assert hashlib.sha256(image.read_bytes()).hexdigest() == manifest[variant]['sha256']
        if variant == 'shell':
            run(4, system_image=image)
            continue
        g = Guest(4, f'qemu-{variant}', keyboards=0, root=root, debug_exit=False, ps2=True, hpet=False, system_image=image)
        try:
            if variant == 'failure':
                wait(g, 'INIT_FATAL')
                assert 'init: FATAL startup completion failed' in g.text()
                assert 'gultall:/ $ ' not in g.text()
                assert has_console_text(g.capture('failure'), 'startup completion failed')
            else:
                g.wait('keyboard seat=')
                g.wait('ready (US ASCII; observed state only)')
                type_text(g, 'echo verification\n')
                g.wait('echo verification\n')
                type_text(g, 'Shift!\n')
                g.wait('Shift!\n')
                assert 'Shift!' in '\n'.join(framebuffer_lines(g.capture('echo')))
            (g.directory/'result.json').write_text(json.dumps(dict(passed=True, variant=variant, image_sha256=manifest[variant]['sha256']), indent=2)+'\n')
            print(f'M14 prepared USB {variant}: PASS', flush=True)
        finally:
            g.close()


if __name__ == '__main__':
    from pathlib import Path
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, help='prepared candidate directory')
    args = parser.parse_args()
    smoke(args.root)
