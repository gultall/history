#!/usr/bin/env python3
"""Real native output and bottom-row scrolling at the physical panel dimensions."""
import boot_configuration
import argparse
import hashlib
import json
import time
import shutil
import subprocess
from pathlib import Path
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m13a import type_text


def run(image):
    directory=gultall.BUILD/'m14'/'scroll-3840'
    directory.mkdir(parents=True,exist_ok=True)
    selected=directory/'scroll-volume.img'
    shutil.copyfile(image,selected)
    config=directory/'limine.conf'
    esp = gultall.esp_volume(selected)
    boot_configuration.extract_text(esp, config)
    config.write_text(config.read_text().replace(
        '    resolution: 1920x1080x32\n', '    resolution: 3840x2160x32\n'))
    boot_configuration.store_text(esp, str(config))
    g = Guest(4, 'scroll-3840', keyboards=0, root=gultall.BUILD/'m14', debug_exit=False,
              ps2=True, system_image=selected, resolution=(3840,2160))
    try:
        g.wait('gultall:/ $ ',timeout=90)
        assert 'width=3840 height=2160 stride=15360' in g.text()
        assert 'FRAMEBUFFER RAM shadow bytes=33177600' in g.text()
        count = g.text().count('gultall:/ $ ')
        type_text(g,'clear\n')
        g.wait('gultall:/ $ ',count=count+1,timeout=60)
        count += 1
        start = time.monotonic()
        type_text(g, '/tests/scroll_probe 140\n')
        g.wait('gultall:/ $ ',count=count+1,timeout=90)
        elapsed = time.monotonic()-start
        assert elapsed < 45, elapsed
        lines = framebuffer_lines(g.capture('scrolled'))
        visible = [line for line in lines if line]
        assert visible[-1] == 'gultall:/ $',visible[-5:]
        assert 'M14 scroll row=139' in visible and 'M14 scroll complete' in visible
        # All retained output rows must remain complete, ordered native glyphs.
        rows = [int(line.split('=')[1]) for line in visible if line.startswith('M14 scroll row=')]
        assert rows == list(range(rows[0],140)), rows
        type_text(g,'echo after-scroll\n')
        g.wait('gultall:/ $ ',count=count+2)
        assert '\nafter-scroll\n' in g.text()
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,width=3840,height=2160,
            scroll_seconds=elapsed,retained_rows=len(rows),source_volume_sha256=hashlib.sha256(image.read_bytes()).hexdigest(),image_sha256=hashlib.sha256(selected.read_bytes()).hexdigest()),indent=2)+'\n')
        print(f'M14 native 3840x2160 scroll: PASS seconds={elapsed:.3f}',flush=True)
    finally:g.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('image',type=Path);args=parser.parse_args();run(args.image)
