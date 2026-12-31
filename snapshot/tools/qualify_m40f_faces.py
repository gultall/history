#!/usr/bin/env python3
"""Compare Markdown style pixels against each real face in an installed guest."""

import argparse
import gzip
import json
from pathlib import Path
import subprocess
import time

from gultall import acl_value
from profile_m42b import guest_files
from qualify_m11c import Guest
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m34a import replace_partition
from qualify_m36a import ALICE
from qualify_m39a import capture_png, editor_origin
from qualify_m39b import terminal_focus
from qualify_m40e import Desktop
from qualify_m40f import PAPER, PREVIEW, SIZE, preview_frame, toggle
from report_m42b import kernel_trace

FONTS = '/usr/fonts/JetBrainsMonoNL'
REGULAR_COPY = '/home/alice/Regular.ttf'
PARENT = (130, 115)
INK = bytes.fromhex('edf1f5')
SAMPLE = 'Hamburgefonts'
CONFIGS = {
    'regular-only': {'font': REGULAR_COPY},
    'bold-reference': {'font': f'{FONTS}-Bold.ttf'},
    'italic-reference': {'font': f'{FONTS}-Italic.ttf'},
    'combined-reference': {'font': f'{FONTS}-BoldItalic.ttf'},
    'incompatible': {'font': REGULAR_COPY, 'bold_font': '/usr/fonts/DejaVuSans.ttf'},
    'partial': {
        'font': REGULAR_COPY,
        'bold_font': f'{FONTS}-Bold.ttf',
        'bold_italic_font': '/no-such-font.ttf',
    },
}


def seed(disk, output):
    acl = output / 'readable.acl'
    acl.write_bytes(acl_value(False, 0o644))
    sources = {
        'styles.md': f'{SAMPLE}\n\n**{SAMPLE}**\n\n*{SAMPLE}*\n\n***{SAMPLE}***\n',
        'setup': f'cp {FONTS}-Regular.ttf {REGULAR_COPY}\n'
                 'cp /data/shared/m40f-styles.md ~/styles.md\n'
                 'cp ~/styles.md ~/styles.txt\n',
    }
    sources.update({
        label: f"write ~/etc/editor.jsonc '{json.dumps(settings, separators=(',', ':'))}'\n"
        for label, settings in CONFIGS.items()
    })
    rows = []
    for name, contents in sources.items():
        if name != 'styles.md':
            contents += 'editor ~/styles.txt\n' if name == 'setup' else 'editor ~/styles.md\n'
        source = output / name
        source.write_text(contents)
        target = f'/shared/m40f-{name}'
        rows.extend((f'write "{source}" {target}',
                     f'ea_set -f "{acl}" {target} trusted.gultall.acl'))
    batch = output / 'faces.debugfs'
    batch.write_text('\n'.join(rows) + '\n')
    data = output / 'enrolled.img'
    result = subprocess.run(['debugfs', '-w', '-f', batch, data], check=True,
                            capture_output=True, text=True)
    assert result.stdout.count('Allocated inode:') == len(sources), result
    replace_partition(disk, layout(disk).parts[2], data)


def capture(desktop, label, *, toggle_preview=False):
    screen = desktop.screen
    if toggle_preview:
        im = screen.see('source-only', lambda frame: (
            (point := editor_origin(frame))
            and pixel(frame, point[0] + SIZE[0] // 2 + 2, point[1] + 25) == PAPER
        ))
        x, y = editor_origin(im)
        previews = {}
        for phase in ('first', 'reopened'):
            screen.chord('alt', 'v')
            start = time.monotonic_ns()
            desktop.guest.tap('ret', display=screen.display, delay=0)
            preview_frame(screen, f'{phase}-styled-preview',
                          witness=lambda area: area.count(INK) > 28)
            previews[f'{phase}_ms'] = (time.monotonic_ns() - start) / 1e6
            if phase == 'first':
                toggle(screen)
                screen.see('preview-hidden', lambda frame: (
                    pixel(frame, x + SIZE[0] // 2 + 2, y + 25) == PAPER
                ))
        (desktop.output / 'preview-timing.json').write_text(json.dumps(previews, indent=2) + '\n')
    im = preview_frame(screen, label, witness=lambda area: area.count(INK) > 28)
    x, y = editor_origin(im)
    screen.drag(x + 110, y - 13, PARENT[0] + 110, PARENT[1] - 13)
    screen.move(790, 530)
    im = preview_frame(screen, f'{label}-positioned', parent=PARENT,
                       witness=lambda area: area.count(INK) > 28)
    capture_png(desktop.guest, desktop.output, label)
    x, y = PARENT
    rows = tuple(region(im, x + SIZE[0] // 2 + 8, y + 32 + i * 28, 136, 20)
                 for i in range(4))
    assert all(row.count(INK) >= 5 for row in rows), label
    screen.chord('alt', 'f4')
    screen.see(f'{label}-closed', lambda frame: pixel(frame, x + SIZE[0] // 2 + 2, y + 25) != PREVIEW)
    return rows


def preview_font_events(desktop):
    x, y = desktop.terminal
    desktop.screen.click(x + 98, y + 85)
    terminal_focus(desktop.screen, desktop.terminal)
    raw = guest_files(desktop.guest, desktop.disk, desktop.output, 'klog',
                      'cat /dev/klog | gzip -c', {}, timeout=90)
    (desktop.output / 'klog.txt').rename(desktop.output / 'klog.gz')
    users, _ = kernel_trace(gzip.decompress(raw).decode())
    return [event for event in users if event[2] == 'editor-preview-style-font']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--check-profile', action='store_true',
                        help='require three first-preview style font events on a profiling image')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    seed(disk, output)
    with Guest(4, 'font-faces', root=output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=args.accel, graphics_size=(800, 600)) as guest:
        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)
        try:
            desktop.shell('shell /data/shared/m40f-setup')
            normal, bold, italic, combined = capture(desktop, 'bundled-faces', toggle_preview=True)
            if args.check_profile:
                events = preview_font_events(desktop)
                assert len(events) == 3 and len({event[1] for event in events}) == 1, events
                assert all(event[3] < event[4] for event in events), events
                print('Three style font events observed for the first styled preview and its reopen.')
            samples = {}
            for name in CONFIGS:
                desktop.shell(f'shell /data/shared/m40f-{name}')
                samples[name] = capture(desktop, name)
            assert bold == samples['bold-reference'][0], 'bundled Bold must match the real face'
            assert italic == samples['italic-reference'][0], 'bundled Italic must match the real face'
            assert combined == samples['combined-reference'][0], 'bundled Bold Italic must match the real face'
            regular_only = samples['regular-only']
            assert regular_only[0] == normal, 'regular face did not change'
            assert len(set(regular_only)) == 4, 'all missing styles should be visibly synthesized'
            assert all(a != b for a, b in zip(regular_only[1:], (bold, italic, combined), strict=True))
            assert samples['incompatible'] == regular_only, 'a proportional face must fall back'
            partial = samples['partial']
            assert partial[:3] == (normal, bold, regular_only[2])
            assert partial[3] not in (bold, combined, regular_only[3])
            assert 'USER_FAULT' not in guest.text(raw=True)
        except (AssertionError, ValueError):
            capture_png(guest, output, 'qualification-failure')
            raise
    print('Installed bold, italic and combined rows matched the dedicated face rasters.')
    print('Regular-only font synthesized three distinct styles. Partial family kept real bold and combined it with synthetic slant.')


if __name__ == '__main__':
    main()
