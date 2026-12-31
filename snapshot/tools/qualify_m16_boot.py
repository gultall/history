#!/usr/bin/env python3
"""Fault each graphics bootstrap funding and publication boundary on QEMU."""
import argparse
import hashlib
import json
import os
import re
import shutil

import gultall
from qualify_m11c import Guest
from qualify_m16 import PROMPT

SITES = {
    1: 'descriptor ring', 2: 'available ring', 3: 'used ring', 4: 'message frame',
    5: 'pending adapter', 6: 'timer', 7: 'adapter', 8: 'device node',
    9: 'worker', 10: 'namespace registration', 11: 'queue configuration',
    12: 'IRQ vector reservation',
}


def image_for(site):
    os.environ['GULTALL_M16_TESTS'] = '1'
    os.environ['GULTALL_M16_BOOT_FAIL'] = f'{site:02}'
    image = gultall.build()
    snapshot = gultall.BUILD/'m16'/f'boot-failure-{site}.img'
    snapshot.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(image, snapshot)
    return snapshot


def run(cpus, site, image, baseline=None):
    guest = Guest(cpus, f'{cpus}-boot-failure-{site}', root=gultall.BUILD/'m16',
                  image=image, graphics=True, debug_exit=False)
    result = guest.directory/'result.json'
    result.unlink(missing_ok=True)
    try:
        guest.wait(f'GRAPHICS bootstrap fault site={site}\n')
        guest.wait(PROMPT, timeout=60)
        assert 'GRAPHICS registered' not in guest.text()
        early = guest.text().split('STARTUP init', 1)[0]
        resources = re.findall(r'^GRAPHICS bootstrap free-frames=(\d+) live-slots=(\d+)$',
                               early, re.MULTILINE)
        assert len(resources) == 1, early[-2000:]
        guest.type('pointerdemo\n')
        guest.wait('pointerdemo: graphics discovery: error -19')
        guest.wait(PROMPT, count=2)
        stats = tuple(map(int, resources[0]))
        if baseline is None:
            baseline = stats
        deltas = tuple(actual - before for actual, before in zip(stats, baseline))
        assert deltas == (0, 0), (cpus, site, stats, baseline, deltas)
        result.write_text(json.dumps(dict(
            cpus=cpus, site=site, boundary=SITES[site], command=guest.command,
            image_sha256=hashlib.sha256(image.read_bytes()).hexdigest(),
            free_frames=stats[0], live_slots=stats[1], free_frame_delta=deltas[0],
            live_slot_delta=deltas[1], success=True), indent=2)+'\n')
        print(f'{cpus} CPU bootstrap site {site} ({SITES[site]}): {stats}', flush=True)
        return stats
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1,4], action='append')
    parser.add_argument('--site', type=int, choices=SITES, action='append')
    args = parser.parse_args()
    profiles = args.cpus or (1, 4)
    sites = sorted({1, *(args.site or SITES)})
    for site in sites:
        for cpus in profiles:
            (gultall.BUILD/'m16'/f'{cpus}-boot-failure-{site}'/'result.json').unlink(missing_ok=True)
    baselines = {}
    for site in sites:
        image = image_for(site)
        for cpus in profiles:
            stats = run(cpus, site, image, baselines.get(cpus))
            baselines.setdefault(cpus, stats)
