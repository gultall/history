#!/usr/bin/env python3
"""Open test images through an installed native Image Viewer and sample scanout."""
import argparse
from pathlib import Path
import subprocess
import time

from PIL import Image

from image_decode_test import fixtures
from gultall import acl_value
from qualify_m16 import button, mouse, pixel, read_ppm
from qualify_m19b import type_text
from qualify_m19c import BRIGHT_GREEN
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import ICONS, ICON_DIR, opaque_points, replace_partition
from m36_launcher import ModernLauncher, active_origin, launcher
from qualify_m34d import boot, data_snapshot, layout
from qualify_m36a import ALICE, close_welcome
from splash_pixels import Splash

WALLPAPERS = Path(__file__).resolve().parents[1] / 'config' / 'wallpapers'
BAR = bytes.fromhex('282f3a')
WORKSPACE = bytes.fromhex('171b24')
VIEWPORT = bytes.fromhex('0e1219')
SELECTED = bytes.fromhex('32548a')
ALERT = bytes.fromhex('ffb6a4')
RED = bytes.fromhex('e84a3f')
BLUE = bytes.fromhex('286dde')
CHECKER = {bytes.fromhex('6b7484'), bytes.fromhex('484f5d')}
FULL = (624, 420)


def seed(disk, output, photo):
    data = data_snapshot(disk, output, 'viewer-fixture.img')
    assets = fixtures()
    photographic = output / 'photo.jpg'
    with Image.open(photo) as source:
        source = source.convert('RGB')
        source.thumbnail((320, 240))
        source.save(photographic, quality=94, progressive=True)
    assets['photo.jpg'] = photographic.read_bytes()
    acl = output / 'image.acl'
    acl.write_bytes(acl_value(False, 0o644))
    commands = []
    for name, payload in assets.items():
        source = output / name
        source.write_bytes(payload)
        target = f'/home/alice/{name}'
        commands.extend((f'rm {target}',
                         f'write "{source}" {target}',
                         f'set_inode_field {target} uid 1001',
                         f'ea_set -f "{acl}" {target} trusted.gultall.acl'))
    script = output / 'images.debugfs'
    script.write_text('\n'.join(commands) + '\n')
    result = subprocess.run(['debugfs', '-w', '-f', script, data],
                            check=True, capture_output=True)
    errors = b'\n'.join(line for line in result.stderr.splitlines()
                        if not line.startswith(b'rm: File not found'))
    assert not any(token in errors for token in (b'File not found', b'not exist',
                                                 b'file already exists', b'Filesystem is read-only')), errors
    replace_partition(disk, layout(disk).parts[-1], data)
    return photographic


def origin(frame):
    at = active_origin(frame, BAR)
    if at is not None and pixel(frame, at[0] + 2, at[1] + 52) == WORKSPACE:
        return at
    return None


def in_range(actual, expected, limit=7):
    return all(abs(a - b) <= limit for a, b in zip(actual, expected))


class Viewer:
    def __init__(self, screen):
        self.screen = screen
        frame = screen.see('viewer-opened', lambda im: origin(im) is not None)
        self.x, self.y = origin(frame)
        self.width, self.height = FULL

    def local(self, image, x, y):
        return pixel(image, self.x + x, self.y + y)

    def see(self, name, predicate):
        return self.screen.see(name, lambda im: origin(im) == (self.x, self.y) and predicate(im))

    def click(self, x, y):
        self.screen.click(self.x + x, self.y + y)
        self.screen.move(790, 535)

    def open(self, guest, path, *, shortcut=False):
        if shortcut:
            self.screen.chord('ctrl', 'o')
        else:
            self.click(45, 39)
        self.see('path-field', lambda im: self.local(im, 10, 59) == SELECTED)
        type_text(guest, path if path.startswith('/') else '/home/alice/' + path)
        self.screen.key('ret')

    def actual_size(self):
        self.screen.chord('alt', 'v')
        self.screen.key('up')
        self.screen.key('ret')

    def sample(self, label, x, y, value):
        return self.see(label, lambda im: self.local(im, x, y) == value)

    def status_is_visible(self, im):
        pixels = (self.local(im, x, y)
                  for x in range(7, 170)
                  for y in range(self.height - 38, self.height - 22))
        return sum(min(p) >= 180 for p in pixels) > 15


def verify_photo(view, photo):
    with Image.open(photo) as image:
        source = image.convert('RGB')
    width, height = source.size
    top = 58 + (view.height - 100 - height) // 2
    left = (view.width - width) // 2
    samples = [(width // 4, height // 4), (width // 2, height // 2),
               (3 * width // 4, 3 * height // 4)]
    view.see('progressive-jpeg-from-command-line', lambda im: (
        view.status_is_visible(im)
        and all(in_range(view.local(im, left + x, top + y), source.getpixel((x, y)))
                for x, y in samples)))


def verify_wallpaper(view, name, source):
    with Image.open(source) as image:
        width, height = image.size
        # All shipped samples fit by height in the initial viewport.
        dh = view.height - 100
        dw = dh * width // height
        left = (view.width - dw) // 2
        samples = [(left + x, 58 + y, image.getpixel((x * width // dw, y * height // dh)))
                   for x, y in ((62, 61), (301, 137), (371, 248))]
    view.see(name, lambda im: all(in_range(view.local(im, x, y), rgb) for x, y, rgb in samples))


def verify_animation(view, guest):
    x, y = 312, 218
    start = time.monotonic()
    last = None
    changes = []
    for i in range(55):
        image = read_ppm(guest.capture(f'gif-observation-{i}', display=1))
        color = view.local(image, x, y)
        if color in (RED, BLUE) and color != last:
            changes.append((color, time.monotonic() - start))
            last = color
            if len(changes) >= 5:
                break
        time.sleep(.045)
    assert len(changes) >= 5, changes
    # Drop the initial interval, whose frame may have begun before sampling.
    elapsed = [(color, end - begin)
               for (color, begin), (_, end) in zip(changes, changes[1:])]
    for color, duration in elapsed[1:]:
        low, high = (.06, .40) if color == RED else (.42, .96)
        assert low <= duration <= high, elapsed
    print(f'Observed animated GIF color changes and unequal delays: {elapsed}', flush=True)


def run(system, enrolled, photo, output, accel, build_date, version_label):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    photographic = seed(disk, output, photo)
    with boot(disk, output, 'viewer', accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        Splash(guest.capture('version', display=0)).version(version_label, build_date)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        row = screen.search('image viewer', opaque_points(ICON_DIR / 'image-viewer.png'))
        screen.click(260, row + 12)
        viewer = Viewer(screen)

        viewer.open(guest, 'icon.webp')
        viewer.see('transparent-webp-fit', lambda im: (viewer.local(im, 312, 218) != VIEWPORT
                                                       and viewer.local(im, 109, 59) in CHECKER))
        viewer.actual_size()
        viewer.see('transparent-webp-actual-size', lambda im: (
            viewer.status_is_visible(im) and viewer.local(im, 296, 207) in CHECKER
            and viewer.local(im, 298, 204) == VIEWPORT
            and viewer.local(im, 304, 212) == bytes.fromhex('e83749')))
        viewer.open(guest, 'bad.png', shortcut=True)
        viewer.see('malformed-error-retains-image', lambda im: (
            viewer.local(im, 304, 226) == bytes.fromhex('e83749')
            and any(viewer.local(im, x, y) == ALERT
                    for x in range(7, 355) for y in range(401, 415))))
        viewer.open(guest, 'sample.bmp', shortcut=True)
        viewer.sample('bmp-recovery', 312, 218, RED)

        viewer.open(guest, 'wall.png')
        viewer.sample('wallpaper-actual-size', 15, 218, bytes.fromhex('5a9586'))
        x, y = viewer.x, viewer.y
        screen.chord('alt', 'equal')
        viewer.sample('wallpaper-fit-margin', 65, 218, VIEWPORT)
        viewer.sample('wallpaper-fit', 92, 218, bytes.fromhex('5a9586'))
        viewer.sample('no-zoom-toolbar-buttons', 145, 38, WORKSPACE)
        screen.chord('alt', 'v')
        screen.key('ret')
        viewer.sample('zoom-in-from-menu', 65, 218, bytes.fromhex('5a9586'))
        screen.chord('alt', 'minus')
        viewer.sample('zoom-out-shortcut', 65, 218, VIEWPORT)
        screen.chord('alt', 'shift', 'equal')
        viewer.sample('zoom-in-shortcut', 65, 218, bytes.fromhex('5a9586'))
        screen.chord('alt', 'equal')
        viewer.sample('fit-shortcut', 65, 218, VIEWPORT)
        screen.move(x + 300, y + 218)
        mouse(guest, button(True, 'wheel-up'), button(False, 'wheel-up'))
        viewer.sample('wheel-zoom-in', 65, 218, bytes.fromhex('5a9586'))
        mouse(guest, button(True, 'wheel-down'), button(False, 'wheel-down'))
        viewer.sample('wheel-zoom-out', 65, 218, VIEWPORT)
        screen.chord('alt', 'equal')
        screen.move(x + 100, y + 200)
        for _ in range(2):
            mouse(guest, button(True, 'wheel-up'), button(False, 'wheel-up'))
        viewer.sample('wheel-zoom-past-viewport', 250, 218, bytes.fromhex('6268a4'))
        viewer.sample('wheel-zoom-anchored-off-center', 220, 218, bytes.fromhex('5a9586'))
        screen.drag(x + 250, y + 200, x + 150, y + 200)
        viewer.sample('drag-zoomed-image', 220, 218, bytes.fromhex('6268a4'))
        screen.chord('alt', 'equal')
        samples = {name: WALLPAPERS / name for name in ('granite-lake.jpg', 'painted-desert.jpg')}
        if isinstance(screen, ModernLauncher):
            samples['mountain-lake-sunset.png'] = (WALLPAPERS.parents[1] / 'gui_mockups'
                                                    / 'Cinematic Sunset Over a Mountain Lake.png')
        for name, source in samples.items():
            viewer.open(guest, '/usr/share/wallpapers/' + name)
            verify_wallpaper(viewer, name, source)
        viewer.open(guest, 'wall.png')
        viewer.sample('wallpaper-fit-before-resize', 92, 218, bytes.fromhex('5a9586'))
        screen.drag(x + 626, y + 422, x + 536, y + 372)
        screen.move(790, 535)
        viewer.width -= 90
        viewer.height -= 50
        viewer.sample('resized-wallpaper-fit', 72, 190, bytes.fromhex('5a9586'))
        viewer.open(guest, 'icon.png')
        viewer.see('png-fit-after-resize', lambda im: viewer.status_is_visible(im)
                   and viewer.local(im, 108, 60) in CHECKER)
        viewer.open(guest, 'moving.gif', shortcut=True)
        verify_animation(viewer, guest)
        screen.chord('alt', 'f4')
        screen.see('viewer-exited', lambda im: origin(im) is None)

        screen.search('terminal', ICONS['terminal'])
        screen.key('ret')
        screen.see('terminal-prompt', lambda im: (at := active_origin(im, BAR)) is not None
                   and region(im, at[0] + 6, at[1] + 29, 300, 110).count(BRIGHT_GREEN) > 16)
        type_text(guest, 'image-viewer /home/alice/photo.jpg\n')
        viewer = Viewer(screen)
        if (viewer.x, viewer.y) != (37, 65):
            screen.drag(viewer.x + 90, viewer.y - 15, 127, 50)
            screen.move(790, 535)
            viewer.x, viewer.y = 37, 65
        viewer.actual_size()
        verify_photo(viewer, photographic)
        assert 'FATAL' not in guest.text()
    print(f'{accel}: all five formats, malformed-image recovery, zoom menu, shortcuts, wheel, '
          f'dragging and {len(samples)} bundled wallpapers verified.', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('photo', type=Path, help='A local photograph to convert into the progressive JPEG fixture')
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--build-date', default='2026.11.27', help='Expected UTC build date, YYYY.MM.DD')
    parser.add_argument('--version-label', default='Milestone 36c')
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.photo.resolve(),
        args.output.resolve(), args.accel, args.build_date, args.version_label)
