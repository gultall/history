#!/usr/bin/env python3
"""Validate native desktop captures and home isolation using an installed guest."""
import argparse
from pathlib import Path
import re
import subprocess

from PIL import Image
from gultall import ROOT, acl_value
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import GREETER, sign_in
from qualify_m34a import ICONS, opaque_points, replace_partition
from m36_launcher import BLUE as MODERN_BLUE, ModernLauncher, TEAL, active_origin, launch_program, launcher
from qualify_m34d import boot, click_action, data_snapshot, open_actions
from qualify_m36a import ALICE, OWNER, close_welcome

BAR = bytes.fromhex('282f3a')
BLUE = bytes.fromhex('285292')
RED = bytes.fromhex('a82e3b')
PAPER = bytes.fromhex('007273')
VIEWER = bytes.fromhex('171b24')
CAPTURE_ICON = opaque_points(ROOT / 'config/icons/screenshot.png')
NAME = re.compile(r'Screenshot-[0-9a-z-]+\.png')


def add_viewer(output, image, elf):
    """Stage only the separately built native M36c executable in disposable root media."""
    root = output / 'root.img'
    policy = output / 'image-viewer.acl'
    policy.write_bytes(acl_value(False, 0o755))
    script = output / 'stage-viewer.debugfs'
    script.write_text(f'write "{elf}" /bin/image-viewer\n'
                      'set_inode_field /bin/image-viewer mode 0100755\n'
                      f'ea_set -f "{policy}" /bin/image-viewer trusted.gultall.acl\n')
    log = subprocess.run(['debugfs', '-w', '-f', script, root],
                         check=True, capture_output=True, text=True)
    assert log.stderr.count('\n') == 1, log.stderr
    replace_partition(image, layout(image).parts[1], root)


def names(data, account):
    output = subprocess.run(['debugfs', '-R', f'ls -p /home/{account}', data],
                            check=True, capture_output=True, text=True)
    assert output.stderr.count('\n') == 1, output.stderr
    return set(NAME.findall(output.stdout))


def extract(data, account, name, target):
    result = subprocess.run(['debugfs', '-R', f'dump /home/{account}/{name} "{target}"', data],
                            check=True, capture_output=True, text=True)
    assert result.stderr.count('\n') == 1, result.stderr
    return Image.open(target).convert('RGB')


def notice(screen, label, previous=None, color=BLUE):
    if color == BLUE and isinstance(screen, ModernLauncher):
        color = MODERN_BLUE

    def signature(im):
        return region(im, screen.width - 400, 0, 400, 40)

    return signature(screen.see(label, lambda im: pixel(im, screen.width - 399, 2) == color
                                and signature(im) != previous))


def programs_screenshot(screen):
    launch_program(screen, CAPTURE_ICON, 'screenshot-in-programs')


def search_screenshot(screen):
    row = screen.search('screenshot', CAPTURE_ICON, 'screenshot-in-search')
    screen.click(263, row + 14)


def launch(screen, app, previous=None):
    row = screen.search(app, ICONS[app], f'{app}-search')
    screen.click(266, row + 14)
    screen.move(790, screen.top - 15)
    im = screen.see(f'{app}-window', lambda im: active_origin(im, BAR) not in (None, previous))
    return active_origin(im, BAR)


def screenshot_pixels(snapshot, reference):
    assert snapshot.size == reference[:2] == (800, 600)
    actual = snapshot.tobytes()
    expected = reference[2]
    # The user moves the pointer into the launcher and back. Caret blink
    # can change a small cell. Menu, banner or window loss changes far more.
    delta = sum(actual[i:i+3] != expected[i:i+3] for i in range(0, len(expected), 3))
    assert delta < 1400, f'{delta} pixels differ from the two-window desktop'
    for x, y in [(12, 9), (700, 20), (10, 590), (220, 581), (530, 590)]:
        assert snapshot.getpixel((x, y)) == tuple(pixel(reference, x, y))


def reopen(guest, screen, term, images, label):
    tx, ty = term
    # Viewer fit area for the actual M36c default layout. Compare several
    # pixels directly to the desktop PNG after its native decode and scaling.
    left, top, width, height = 99, 58, 426, 320
    points = [(8, 8), (120, 76), (160, 90), (180, 250), (10, 310),
              (80, 306), (395, 311), (80, 314), (414, 290)]

    def viewer_origin(im):
        origin = active_origin(im, BAR)
        if origin and pixel(im, origin[0] + 1, origin[1] + 25) == VIEWER:
            return origin
        return None

    for index, (name, screenshot) in enumerate(images, 1):
        screen.click(tx + 80, ty - 14)
        type_text(guest, f'/bin/image-viewer $HOME/{name} &')
        screen.key('ret')
        im = screen.see(f'{label}-native-viewer-{index}-open', viewer_origin)
        x, y = viewer_origin(im)
        # Cascade can clip the bottom of the new viewer on an 800×600 screen.
        screen.drag(x + 80, y - 14, 37 + 80, 65 - 14)
        screen.move(790, screen.top - 15)

        def decoded(im):
            return viewer_origin(im) == (37, 65) and all(
                tuple(pixel(im, 37 + left + dx, 65 + top + dy))
                == screenshot.getpixel((dx * 800 // width, dy * 600 // height))
                for dx, dy in points)

        screen.see(f'{label}-native-viewer-{index}', decoded)
        screen.chord('alt', 'f4')
        screen.see(f'{label}-native-viewer-{index}-closed', lambda im: viewer_origin(im) is None)


def overlapping_windows(guest, screen, label):
    term = launch(screen, 'terminal')
    type_text(guest, 'echo M36h terminal behind editor')
    screen.key('ret')
    ex, ey = launch(screen, 'editor', term)
    original = region(screen.see('editor-active', lambda im: active_origin(im, BAR) == (ex, ey)),
                      ex + 4, ey + 25, 235, 22)
    type_text(guest, f'M36h foreground Editor for {label}')
    screen.move(790, screen.top - 15)
    reference = screen.see(f'two-window-reference-{label}', lambda im: (
        region(im, ex + 4, ey + 25, 235, 22) != original
        and pixel(im, 12, 9) == (TEAL if isinstance(screen, ModernLauncher) else PAPER)))
    return term, reference


def exercise(guest, disk, output, has_viewer):
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome-alice')
    baseline = data_snapshot(disk, output, 'original-data.img', guest)
    before = names(baseline, ALICE[0])
    owner_before = names(baseline, OWNER[0])
    baseline.unlink()
    term, reference = overlapping_windows(guest, screen, 'Alice')

    programs_screenshot(screen)
    shown = notice(screen, 'programs-saved')
    first_data = data_snapshot(disk, output, 'first-capture-data.img', guest)
    first, = names(first_data, ALICE[0]) - before
    first_data.unlink()
    search_screenshot(screen)
    shown = notice(screen, 'search-saved', shown)
    second_data = data_snapshot(disk, output, 'second-capture-data.img', guest)
    second, = names(second_data, ALICE[0]) - (before | {first})
    outputs = []
    for index, name in enumerate([first, second], 1):
        native = extract(second_data, ALICE[0], name, output / f'alice-{index}.png')
        screenshot_pixels(native, reference)
        outputs.append((name, native))
    assert names(second_data, OWNER[0]) == owner_before
    second_data.unlink()

    screen.key('print')
    screen.key('print')
    last = notice(screen, 'print-screen-saved', shown)
    # The second receipt may arrive before capture of the first one.
    for attempt in range(4):
        state = data_snapshot(disk, output, f'print-screen-{attempt}.img', guest)
        pair = names(state, ALICE[0]) - (before | {first, second})
        if len(pair) == 2:
            break
        state.unlink()
        last = notice(screen, f'print-screen-receipt-{attempt}', last)
    assert len(pair) == 2
    for index, name in enumerate(sorted(pair), 1):
        native = extract(state, ALICE[0], name, output / f'alice-print-{index}.png')
        screenshot_pixels(native, reference)

    state.unlink()
    if has_viewer:
        reopen(guest, screen, term, outputs, 'alice')
    # Editor contains unsaved text. Session retirement must retire it as part
    # of the normal secure logout independent of whether a viewer was used.
    open_actions(screen)
    click_action(screen, 1)
    guest.wait(GREETER, count=2)
    sign_in(guest, *OWNER, 1000, 2)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome-owner')
    term, reference = overlapping_windows(guest, screen, 'root')
    search_screenshot(screen)
    shown = notice(screen, 'owner-search-saved')
    screen.key('print')
    notice(screen, 'owner-print-saved', shown)
    final = data_snapshot(disk, output, 'both-homes.img', guest)
    owner_captures = names(final, OWNER[0]) - owner_before
    assert len(owner_captures) == 2
    assert names(final, ALICE[0]) == before | {first, second} | pair
    owner_outputs = []
    for index, name in enumerate(sorted(owner_captures), 1):
        capture = extract(final, OWNER[0], name, output / f'owner-{index}.png')
        screenshot_pixels(capture, reference)
        owner_outputs.append((name, capture))
    final.unlink()
    if has_viewer:
        reopen(guest, screen, term, owner_outputs, 'owner')

    print('Programs, search, overlapping windows, popup-free images, distinct Print Screen files '
          'and signed-in home destinations passed.')
    if has_viewer:
        print('Both accounts reopened their captures with matching pixels in native M36c Image Viewer.')


def deny_home(image, output, account):
    data = output / 'enrolled.img'
    path = f'/home/{account}'
    policy_file = output / 'read-only-home.acl'
    attribute = 'trusted.gultall.acl'
    subprocess.run(['debugfs', '-R', f'ea_get -f "{policy_file}" {path} {attribute}', data],
                   check=True, capture_output=True)
    policy = bytearray(policy_file.read_bytes())
    assert len(policy) == 32 and policy[0:2] == b'\x01\x01'
    # Keep the enrolled directory's identity and lookup/read rights.
    policy[20] &= ~2
    policy[21] &= ~2
    policy_file.write_bytes(policy)
    result = subprocess.run(['debugfs', '-w', '-R', f'ea_set -f "{policy_file}" {path} {attribute}', data],
                            check=True, capture_output=True, text=True)
    assert result.stderr.count('\n') == 1, result.stderr
    replace_partition(image, layout(image).parts[-1], data)


def denied(guest, disk, output):
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome-alice')
    before = data_snapshot(disk, output, 'before-denied.img', guest)
    search_screenshot(screen)
    notice(screen, 'denied-save', color=RED)
    after = data_snapshot(disk, output, 'after-denied.img', guest)
    assert names(after, ALICE[0]) == names(before, ALICE[0])
    before.unlink()
    after.unlink()
    print('Denied home write showed a failure and created no screenshot.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    viewer = parser.add_mutually_exclusive_group()
    viewer.add_argument('--viewer-elf', type=Path)
    viewer.add_argument('--bundled-viewer', action='store_true')
    parser.add_argument('--deny-home', action='store_true', help='exercise a read-only home ACL')
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    parser.add_argument('--version-label', default='Milestone 36h')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    image = boot_image(args.system, args.enrolled, output, installed_mode=True)
    if args.viewer_elf:
        add_viewer(output, image, args.viewer_elf.resolve())
    if args.deny_home:
        deny_home(image, output, ALICE[0])
    with boot(image, output, 'desktop', args.accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        label_pixels(guest.capture('version', display=0), args.version_label, 181)
        sign_in(guest, *ALICE, 1001, 1)
        if args.deny_home:
            denied(guest, image, output)
        else:
            exercise(guest, image, output, args.bundled_viewer or args.viewer_elf is not None)
    print(f'{args.accel}: M36h screenshot demonstration passed.')


if __name__ == '__main__':
    main()
