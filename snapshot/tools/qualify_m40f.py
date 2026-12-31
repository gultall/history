#!/usr/bin/env python3
"""Exercise Markdown editing and native save/reopen in an installed guest."""

import argparse
import json
from pathlib import Path
import subprocess
import time

from PIL import Image

from gultall import ROOT, acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m34a import replace_partition
from qualify_m36a import ALICE
from qualify_m39a import Manager, capture_png, editor_origin, read_file, wait_file
from qualify_m39b import locate
from qualify_m40e import Desktop, observed_file

PAPER = bytes.fromhex('161d28')
QUOTE_RAIL = bytes.fromhex('6987ac')
PREVIEW = bytes.fromhex('1d2634')
CODE = bytes.fromhex('121822')
TABLE = bytes.fromhex('2d3d55')
LINK_UNDERLINE = bytes.fromhex('9cc4ff') * 25
FIXTURE = ROOT / 'qualification/fixtures/editor/preview.markdown'
DOCS = '/home/alice/markdown-qualification'
SIZE = (512, 284)


def seed(disk, output):
    acl = output / 'readable.acl'
    acl.write_bytes(acl_value(False, 0o644))
    batch = output / 'fixture.debugfs'
    rows = []
    tabs = output / 'tabs.md'
    tabs.write_text(
        'a\tb\tc\td\te\tf\tg\t[tail-link](https://example.org)\n\n'
        '[tail-link](https://example.org)\n'
    )
    setup = output / 'setup.sh'
    setup.write_text(
        'mkdir ~/markdown-qualification ~/markdown-qualification/docs ~/markdown-qualification/fixtures ~/markdown-qualification/tabs\n'
        'cp /data/shared/m40f-readme ~/markdown-qualification/docs/README.md\n'
        'cp /data/shared/m40f-fixture ~/markdown-qualification/fixtures/preview.markdown\n'
        'cp /data/shared/m40f-tabs ~/markdown-qualification/tabs/tabs.md\n'
        'fetch > ~/m40f-fetch\n'
        'cat /sys/summary > ~/m40f-summary\n'
        'man --plain editor > ~/m40f-editor-man\n'
    )
    for source, name in (
        (ROOT / 'README.md', 'm40f-readme'),
        (FIXTURE, 'm40f-fixture'),
        (tabs, 'm40f-tabs'),
        (setup, 'm40f-setup'),
    ):
        rows.extend((f'write "{source}" /shared/{name}',
                     f'ea_set -f "{acl}" /shared/{name} trusted.gultall.acl'))
    batch.write_text('\n'.join(rows) + '\n')
    image = output / 'enrolled.img'
    result = subprocess.run(['debugfs', '-w', '-f', batch, image], check=True,
                            capture_output=True, text=True)
    assert result.stdout.count('Allocated inode:') == 4, result
    replace_partition(disk, layout(disk).parts[2], image)


def preview_area(im, geometry):
    x, y, w, h = geometry
    return region(im, x + w // 2 + 8, y + 32, w // 2 - 28, h - 82)


def underline_rows(pane, size):
    stride = (size[0] // 2 - 28) * 3
    return [
        offset // stride
        for offset in range(0, len(pane), stride)
        if LINK_UNDERLINE in pane[offset:offset + stride]
    ]


def preview_frame(screen, label, *, size=SIZE, parent=None, witness=None):
    def ready(im):
        origin = parent or editor_origin(im)
        if origin is None:
            return False
        x, y = origin
        w, h = size
        if pixel(im, x + w // 2 + 2, y + 25) != PREVIEW:
            return False
        pane = preview_area(im, (x, y, w, h))
        return pane.count(PREVIEW) > 100 and (witness is None or witness(pane))
    return screen.see(label, ready)


def wheel(screen, x, y, steps):
    screen.move(x, y)
    direction = 'wheel-down' if steps > 0 else 'wheel-up'
    for _ in range(abs(steps)):
        mouse(screen.guest, button(True, direction), button(False, direction), display=screen.display)
        # Let the guest consume the wheel report before queuing another.
        time.sleep(.025)
    screen.move(790, 530)


def toggle(screen):
    screen.chord('alt', 'v')
    screen.key('ret')
    screen.move(790, 530)


def snapshot(desktop, path, contents, name):
    image = wait_file(desktop.guest, desktop.disk, desktop.output, path, contents)
    (desktop.output / name).write_bytes(read_file(image, path))
    return image


def exercise(desktop):
    screen, guest, output = desktop.screen, desktop.guest, desktop.output
    desktop.shell('shell /data/shared/m40f-setup')
    path = '/home/alice/m40f-editor-man'
    manual = observed_file(desktop, path, lambda value: value and b'Markdown Preview' in value)
    (output / 'editor-man.txt').write_bytes(manual)
    for name, path in (('fetch.txt', '/home/alice/m40f-fetch'), ('sys-summary.json', '/home/alice/m40f-summary')):
        value = observed_file(desktop, path, lambda value: value and b'0.40.6' in value)
        (output / name).write_bytes(value)
    assert b'Milestone 40f' in (output / 'fetch.txt').read_bytes()
    assert json.loads((output / 'sys-summary.json').read_bytes())['kernel_release'] == '0.40.6'

    manager = Manager(screen)
    manager.go(DOCS + '/docs', 1, 'readme-folder')
    manager.double(0)
    im = preview_frame(screen, 'readme-preview-code', witness=lambda pane: pane.count(CODE) > 300)
    x, y = editor_origin(im)
    capture_png(guest, output, 'readme-code')
    # The real README starts with a heading and shell code. Its first
    # inline link follows several paragraphs in the preview.
    for _ in range(30):
        frame = preview_frame(screen, 'readme-scroll', parent=(x, y))
        if LINK_UNDERLINE in preview_area(frame, (x, y, *SIZE)):
            break
        wheel(screen, x + 300, y + 100, 1)
    else:
        raise AssertionError('README link underline was never visible')
    capture_png(guest, output, 'readme-link')
    status = lambda frame: region(frame, x + 5, y + 248, 490, 34)
    before = status(im)
    readme_path = DOCS + '/docs/README.md'
    original = (ROOT / 'README.md').read_bytes()
    snapshot(desktop, readme_path, original, 'readme-before.md')
    screen.chord('ctrl', 's')
    screen.see('readme-save-status', lambda frame: status(frame) != before)
    snapshot(desktop, readme_path, original, 'readme-after.md')
    screen.chord('alt', 'f4')

    manager.go(DOCS + '/fixtures', 1, 'fixture-folder')
    manager.double(0)
    im = preview_frame(screen, 'fixture-preview',
                       witness=lambda pane: pane.count(QUOTE_RAIL) >= 40)
    x, y = editor_origin(im)
    # The cascade places this instance near the taskbar. Keep its resize
    # border and both scrollbar arrows reachable.
    parent = (130, 115)
    screen.drag(x + 110, y - 13, parent[0] + 110, parent[1] - 13)
    x, y = parent
    screen.move(790, 530)
    im = preview_frame(screen, 'fixture-positioned', parent=parent,
                       witness=lambda pane: pane.count(QUOTE_RAIL) >= 40)
    initial_quote = preview_area(im, (x, y, *SIZE)).count(QUOTE_RAIL)
    capture_png(guest, output, 'nested-tasks-unicode')
    toggle(screen)
    screen.see('preview-hidden', lambda im: pixel(im, x + 258, y + 25) == PAPER)
    toggle(screen)
    preview_frame(screen, 'preview-restored', parent=parent,
                  witness=lambda pane: pane.count(QUOTE_RAIL) >= 40)

    wheel(screen, x + 307, y + 105, 4)
    im = preview_frame(screen, 'wide-table', parent=(x, y),
                       witness=lambda pane: pane.count(TABLE) > 600)
    capture_png(guest, output, 'wide-table-left')
    before = preview_area(im, (x, y, *SIZE))
    screen.click(x + SIZE[0] - 23, y + 232)
    screen.move(790, 530)
    screen.see('table-pans', lambda im: preview_area(im, (x, y, *SIZE)) != before)
    capture_png(guest, output, 'wide-table-panned')

    # Restore both scroll positions and narrow the right pane through the
    # compositor's real resize border.
    wheel(screen, x + 304, y + 110, -20)
    screen.click(x + 262, y + 232)
    screen.drag(x + SIZE[0] + 2, y + SIZE[1] + 2,
                x + SIZE[0] - 162, y + SIZE[1] + 22)
    resized = (SIZE[0] - 164, SIZE[1] + 20)
    preview_frame(screen, 'resized-preview', size=resized, parent=parent,
                  witness=lambda pane: pane.count(QUOTE_RAIL) > initial_quote)
    capture_png(guest, output, 'resized-preview')
    # Return to the original rectangle for the remaining owned-dialog checks.
    screen.drag(x + resized[0] + 2, y + resized[1] + 2,
                x + SIZE[0] + 2, y + SIZE[1] + 2)
    preview_frame(screen, 'restored-width', parent=(x, y))

    screen.chord('ctrl', 'end')
    screen.key('ret')
    type_text(guest, '```')
    screen.key('ret')
    wheel(screen, x + 300, y + 105, 30)
    im = preview_frame(screen, 'open-fence-at-end', parent=(x, y))
    old = preview_area(im, (x, y, *SIZE))
    screen.key('q')
    wheel(screen, x + 300, y + 105, 2)
    im = preview_frame(screen, 'unfinished-fence-live', parent=(x, y),
                       witness=lambda pane: pane != old and pane.count(CODE) > 300)
    with_q = preview_area(im, (x, y, *SIZE))
    capture_png(guest, output, 'unfinished-fence-live')
    screen.chord('ctrl', 'z')
    screen.see('preview-after-undo', lambda im: preview_area(im, (x, y, *SIZE)) != with_q)
    screen.chord('alt', 'f4')
    locate(screen, (x, y), SIZE, 'unsaved-close-prompt', (448, 112))
    capture_png(guest, output, 'unsaved-close-prompt')
    screen.key('esc')
    preview_frame(screen, 'unsaved-close-cancelled', parent=parent,
                  witness=lambda pane: pane.count(CODE) > 300)
    screen.key('z')
    screen.chord('ctrl', 's')
    fixture_path = DOCS + '/fixtures/preview.markdown'
    edited = FIXTURE.read_bytes() + b'\n```\nz'
    snapshot(desktop, fixture_path, edited, 'saved.markdown')
    screen.chord('alt', 'f4')
    manager.double(0)
    im = preview_frame(screen, 'saved-file-reopens', witness=lambda pane: pane.count(QUOTE_RAIL) >= 40)
    reopened_x, reopened_y = editor_origin(im)
    screen.drag(reopened_x + 110, reopened_y - 13, x + 110, y - 13)
    preview_frame(screen, 'reopened-editor-positioned', parent=parent,
                  witness=lambda pane: pane.count(QUOTE_RAIL) >= 40)
    screen.chord('ctrl', 'end')
    wheel(screen, x + 300, y + 100, 16)
    preview_frame(screen, 'reopened-fence', parent=(x, y), witness=lambda pane: pane.count(CODE) > 300)
    capture_png(guest, output, 'saved-file-reopens')
    screen.chord('alt', 'f4')

    # R40F-01 regression: interior tabs must wrap using display columns so
    # trailing prose and links stay visible on open and after resize.
    manager.go(DOCS + '/tabs', 1, 'tabs-folder')
    manager.double(0)
    im = preview_frame(screen, 'tabs-open',
                       witness=lambda pane: len(underline_rows(pane, SIZE)) == 2)
    tab_x, tab_y = editor_origin(im)
    screen.drag(tab_x + 110, tab_y - 13, parent[0] + 110, parent[1] - 13)
    screen.move(790, 530)
    im = preview_frame(screen, 'tabs-positioned', parent=parent,
                       witness=lambda pane: len(underline_rows(pane, SIZE)) == 2)
    initial_underlines = underline_rows(preview_area(im, (*parent, *SIZE)), SIZE)
    capture_png(guest, output, 'tab-paragraph-open')
    screen.drag(parent[0] + SIZE[0] + 2, parent[1] + SIZE[1] + 2,
                parent[0] + SIZE[0] - 162, parent[1] + SIZE[1] + 22)
    screen.move(790, 530)
    preview_frame(
        screen, 'tabs-resized', size=resized, parent=parent,
        witness=lambda pane: (
            len(underline_rows(pane, resized)) == 2
            and underline_rows(pane, resized)[0] > initial_underlines[0]
        ),
    )
    capture_png(guest, output, 'tab-paragraph-resized')
    screen.chord('alt', 'f4')
    assert 'USER_FAULT' not in guest.text(raw=True)
    print('Installed Markdown Open, preview, resize, scroll, undo, save and reopen passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--build-date', help='expected splash date from the image build, YYYY.MM.DD')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    seed(disk, output)
    with Guest(4, 'markdown', root=output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=args.accel, graphics_size=(800, 600)) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        splash = guest.capture('version', display=0)
        label_pixels(splash, 'Milestone 40f', 181, build_date=args.build_date)
        with Image.open(splash) as captured:
            captured.save(output / 'splash-version.png')
        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)
        try:
            exercise(desktop)
        except (AssertionError, ValueError):
            capture_png(guest, output, 'qualification-failure')
            raise


if __name__ == '__main__':
    main()
