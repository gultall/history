#!/usr/bin/env python3
"""Qualify installed clipboard file transfers and lossless image paste."""
import argparse
from io import BytesIO
from pathlib import Path
import subprocess
import time

from PIL import Image

from m36_launcher import launcher
from m36i_graphics import CANVAS, paint_origin
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import (
    BASE, MENU_SELECTION, CurrentFind, Manager, editor_origin,
    launch_terminal, output_data, read_file, seed, wait_file,
)
from qualify_m39b import active_application, locate, terminal_focus
from qualify_m39c_clipboard import open_viewer


PHOTO = [
    (255, 0, 0, 255), (0, 255, 0, 128), (0, 0, 255, 255),
    (0, 0, 255, 0), (0, 0, 0, 128), (255, 255, 0, 255),
]


def seed_image(disk, output):
    source = output / 'alpha.png'
    photo = Image.new('RGBA', (3, 2))
    photo.putdata(PHOTO)
    photo.save(source)
    data = output / 'enrolled.img'
    result = subprocess.run(
        ['debugfs', '-w', '-R', f'write "{source}" /m39c-alpha.png', data],
        check=True, capture_output=True, text=True,
    )
    assert 'Allocated inode:' in result.stdout, result
    replace_partition(disk, layout(disk).parts[2], data)


def change_directory(screen, path):
    screen.chord('ctrl', 'l')
    type_text(screen.guest, path)
    screen.key('ret')


def files_workflow(screen, terminal, disk, output):
    guest = screen.guest
    command(guest, 'mkdir ~/clip-from && mkdir ~/clip-to && mkdir ~/clip-from/moved && '
            'write ~/clip-from/"has space.txt" data && write ~/clip-to/witness keep')
    wait_file(guest, disk, output, '/home/alice/clip-to/witness', b'keep')
    command(guest, 'file-manager ~/clip-from &')
    manager = Manager(screen, launch=False)
    manager.wait_rows('source-file-and-folder', 2)
    manager.row(1)
    screen.chord('ctrl', 'c')
    time.sleep(.5)
    change_directory(screen, '~/clip-to')
    manager.wait_rows('destination-before-copy', 1)
    screen.chord('ctrl', 'v')
    wait_file(guest, disk, output, '/home/alice/clip-to/has space.txt', b'data')
    screen.chord('ctrl', 'v')
    locate(screen, (manager.x, manager.y), (704, 424), 'copy-collision', (560, 316))
    screen.key('esc')
    change_directory(screen, '~/clip-from')
    manager.wait_rows('copy-kept-original', 2)
    manager.row(0)
    screen.chord('ctrl', 'x')
    time.sleep(.5)
    change_directory(screen, '~/clip-to')
    manager.wait_rows('destination-before-move', 2)
    screen.chord('ctrl', 'v')
    time.sleep(.7)
    screen.key('left')
    screen.key('ret')
    manager.wait_rows('move-appeared-in-destination', 3)
    data = output_data(disk, output, guest, 'after-move')
    assert read_file(data, '/home/alice/clip-from/moved', missing_ok=True) is None
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    command(guest, f"mv {BASE}/records/beta '{BASE}/records/beta space'")
    dialog = CurrentFind(screen)
    dialog.search(BASE + '/records', 'duplicate.txt', 'pattern')
    dialog.wait_rows('duplicate-results', 2)
    x, y = 155, 142
    screen.move(dialog.x + x, dialog.y + y)
    mouse(guest, button(True, 'right'), display=screen.display)
    mouse(guest, button(False, 'right'), display=screen.display)
    screen.see('find-context', lambda im: any(
        pixel(im, dialog.x + x + 180, row) == MENU_SELECTION
        for row in range(dialog.y + 64, min(dialog.y + y + 9, screen.top))
    ))
    for _ in range(7):
        screen.key('down')
    screen.key('ret')
    time.sleep(.5)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    x, y = open_viewer(screen)
    screen.click(x + 60, y + 110)  # The URI representation of Copy Path.
    screen.see('clipboard-unsupported-preview', lambda im: sum(
        pixel(im, u, v) != bytes.fromhex('141c28')
        for u in range(x + 292, x + 450) for v in range(y + 59, y + 77)
    ) > 18 and pixel(im, x + 11, y + 110) == bytes.fromhex('245089'))
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    command(guest, 'write ~/find-path initial')
    wait_file(guest, disk, output, '/home/alice/find-path', b'initial')
    command(guest, 'editor ~/find-path &')
    screen.see('editor-for-clean-path', editor_origin)
    screen.chord('ctrl', 'home')
    screen.chord('ctrl', 'shift', 'end')
    screen.chord('ctrl', 'v')
    time.sleep(.75)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, '/home/alice/find-path',
              (BASE + '/records/beta space/duplicate.txt').encode())


def save_png(screen, parent, disk, output, name):
    guest = screen.guest
    screen.chord('ctrl', 'shift', 's')
    locate(screen, parent, (640, 420), 'save-paint-png')
    type_text(guest, name)
    screen.key('ret')
    actual = None
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        data = output_data(disk, output, guest, 'copied-image-data')
        actual = read_file(data, '/home/alice/' + name, missing_ok=True)
        if actual and actual.startswith(b'\x89PNG\r\n\x1a\n'):
            (output / name).write_bytes(actual)
            return Image.open(BytesIO(actual)).convert('RGB')
        time.sleep(.12)
    raise AssertionError((name, actual))


def images_workflow(screen, terminal, disk, output):
    guest = screen.guest
    command(guest, 'image-viewer /data/m39c-alpha.png &')
    time.sleep(.7)
    screen.chord('ctrl', 'c')
    time.sleep(.7)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    x, y = open_viewer(screen)
    screen.click(x + 37, y + 63)
    screen.see('clipboard-png-preview', lambda im: (
        pixel(im, x + 308, y + 135) == bytes.fromhex('ff0000')
        and pixel(im, x + 590, y + 135) == bytes.fromhex('0000ff')
        and pixel(im, x + 308, y + 315) in {bytes.fromhex('a5a5a5'), bytes.fromhex('c4c4c4')}
    ))
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    x, y = terminal
    title = [(i, j) for i in range(x + 108, x + 275) for j in range(y - 22, y - 5)]
    before = screen.see('terminal-before-image-paste', lambda im: True)
    screen.chord('ctrl', 'v')
    screen.see('terminal-rejects-image', lambda im: sum(
        pixel(im, *point) != pixel(before, *point) for point in title
    ) > 40)
    command(guest, 'write ~/after-image-rejection clean')
    wait_file(guest, disk, output, '/home/alice/after-image-rejection', b'clean')
    command(guest, 'paint &')
    parent = paint_origin(screen.see('paint-open', paint_origin))
    screen.chord('ctrl', 'v')
    time.sleep(.7)
    x, y = parent
    cx, cy = CANVAS
    px, py = 20, 24
    screen.click(x + cx + px, y + cy + py)
    screen.key('ret')
    result = save_png(screen, parent, disk, output, 'pasted.png')
    expected = [(255, 0, 0), (127, 255, 127), (0, 0, 255),
                (255, 255, 255), (127, 127, 127), (255, 255, 0)]
    assert [result.getpixel((px + x, py + y)) for y in range(2) for x in range(3)] == expected
    assert result.getpixel((px - 1, py)) == (255, 255, 255)
    screen.chord('ctrl', 'z')
    result = save_png(screen, parent, disk, output, 'undone.png')
    assert result.getextrema() == ((255, 255),) * 3


def paint_reset_workflow(screen, terminal, disk, output):
    """R39C-03: verify Paint clears Select Rectangle and pasted-image pointer drags on focus reset."""
    guest = screen.guest
    command(guest, 'image-viewer /data/m39c-alpha.png &')
    time.sleep(.7)
    screen.chord('ctrl', 'c')
    time.sleep(.7)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    command(guest, 'paint &')
    parent = paint_origin(screen.see('paint-reset-open', paint_origin))
    x, y = parent
    if x + 620 >= screen.width or y + 420 >= screen.top:
        screen.drag(x + 110, y - 15, 147, 50)
        screen.move(screen.width - 10, screen.top - 10)
        parent = paint_origin(screen.see(
            'paint-reset-positioned',
            lambda im: paint_origin(im) == (37, 65),
        ))
        x, y = parent
    cx, cy = CANVAS

    # 1. Select Rectangle drag interrupted by keyboard focus switch and mouse release elsewhere.
    screen.click(x + 608, y + 202)  # Select Rectangle toolbox button (item 5 in 640x420 Paint).
    time.sleep(.2)
    screen.move(x + cx + 20, y + cy + 20)
    mouse(guest, button(True, 'left'), display=screen.display)
    time.sleep(.1)
    screen.move(x + cx + 45, y + cy + 48)
    time.sleep(.2)
    screen.chord('alt', 'tab')
    time.sleep(.3)
    mouse(guest, button(False, 'left'), display=screen.display)
    time.sleep(.2)
    screen.chord('alt', 'tab')
    time.sleep(.3)
    after_return = screen.see('paint-select-after-return', lambda im: True)
    # Move pointer with no button held to two distant canvas positions.
    screen.move(x + cx + 105, y + cy + 90)
    time.sleep(.2)
    screen.move(x + cx + 140, y + cy + 120)
    time.sleep(.2)
    after_hover = screen.see('paint-select-after-hover', lambda im: True)

    white = b'\xff\xff\xff'
    # Selection dashed outline must stay at (20, 20)..(45, 48) and not extend to (105, 90) or (140, 120).
    assert any(pixel(after_return, x + cx + 45, y + cy + row) != white for row in range(20, 49)), (
        'Selection outline missing at right edge x=45 after focus return'
    )
    assert any(pixel(after_hover, x + cx + 45, y + cy + row) != white for row in range(20, 49)), (
        'Selection outline moved away from x=45 after unpressed hover'
    )
    for hx, hy in ((105, 90), (140, 120)):
        assert all(
            pixel(after_hover, x + cx + hx + dx, y + cy + hy + dy) == white
            for dx in range(-4, 5)
            for dy in range(-4, 5)
            if (dx, dy) != (0, 0)
        ) or pixel(after_hover, x + cx + hx, y + cy + 20) == white, (
            f'Selection outline followed unpressed pointer to ({hx}, {hy})'
        )
    # Top edge of selection must not have extended right past x=45.
    assert all(pixel(after_hover, x + cx + col, y + cy + 20) == white for col in range(55, 130)), (
        'Selection top edge extended past x=45 during unpressed hover'
    )

    # 2. Pasted PNG draft drag interrupted by keyboard focus switch and mouse release elsewhere.
    screen.chord('ctrl', 'v')
    time.sleep(.7)
    screen.move(x + cx + 20, y + cy + 20)
    mouse(guest, button(True, 'left'), display=screen.display)
    time.sleep(.1)
    screen.move(x + cx + 45, y + cy + 48)
    time.sleep(.2)
    screen.chord('alt', 'tab')
    time.sleep(.3)
    mouse(guest, button(False, 'left'), display=screen.display)
    time.sleep(.2)
    screen.chord('alt', 'tab')
    time.sleep(.3)
    screen.move(x + cx + 105, y + cy + 90)
    time.sleep(.3)
    screen.see('paint-draft-after-hover', lambda im: True)
    screen.key('ret')
    result = save_png(screen, parent, disk, output, 'reset-commit.png')
    expected = [(255, 0, 0), (127, 255, 127), (0, 0, 255),
                (255, 255, 255), (127, 127, 127), (255, 255, 0)]
    assert [result.getpixel((45 + dx, 48 + dy)) for dy in range(2) for dx in range(3)] == expected, (
        f'Pasted PNG did not commit at last dragged origin (45, 48): '
        f'{[result.getpixel((45 + dx, 48 + dy)) for dy in range(2) for dx in range(3)]}'
    )
    assert result.getpixel((105, 90)) == (255, 255, 255), (
        f'Pasted PNG followed unpressed hover to (105, 90): {result.getpixel((105, 90))}'
    )
    screen.chord('ctrl', 'z')
    undone = save_png(screen, parent, disk, output, 'reset-undo.png')
    assert undone.getextrema() == ((255, 255),) * 3, 'Undo did not restore blank canvas'


def move_confirm_workflow(screen, terminal, disk, output):
    """R39C-04 regression: distinguish long shared-prefix replacement moves,
    preserve cancel and one-use claim semantics, and scroll very long paths."""
    guest = screen.guest
    first = 'autumn-field-notes-autumn-field-notes-autumn-field-notes-first'
    second = 'autumn-field-notes-autumn-field-notes-autumn-field-notes-second'
    very_long = 'very-long-archive-record-' + ('0123456789' * 18) + '-tail-alpha'
    command(
        guest,
        f'mkdir ~/harvest && mkdir ~/archive && '
        f'write ~/harvest/{first} src-first && '
        f'write ~/harvest/{second} src-second && '
        f'write ~/harvest/{very_long} src-long && '
        f'write ~/archive/{first} dst-first && '
        f'write ~/archive/{second} dst-second && '
        f'write ~/archive/{very_long} dst-long',
    )
    wait_file(guest, disk, output, f'/home/alice/archive/{very_long}', b'dst-long')

    command(guest, 'file-manager ~/harvest &')
    manager = Manager(screen, launch=False)
    manager.wait_rows('harvest-three-files', 3)

    # 1. Cut first long-prefix file, open move confirmation in ~/archive, capture, cancel.
    manager.row(0)
    screen.chord('ctrl', 'x')
    time.sleep(.5)
    change_directory(screen, '~/archive')
    manager.wait_rows('archive-before-first', 3)
    screen.move(10, 10)
    screen.chord('ctrl', 'v')
    origin_first = locate(screen, (manager.x, manager.y), (704, 424), 'move-confirm-first', (560, 296))
    screen.key('esc')
    time.sleep(.4)
    data = output_data(disk, output, guest, 'after-cancel-first')
    assert read_file(data, f'/home/alice/harvest/{first}') == b'src-first'
    assert read_file(data, f'/home/alice/archive/{first}') == b'dst-first'

    # Cancellation preserved the Cut offer: pasting again opens confirmation again.
    screen.chord('ctrl', 'v')
    locate(screen, (manager.x, manager.y), (704, 424), 'move-confirm-first-retry', (560, 296))
    screen.key('esc')
    time.sleep(.4)

    # 2. Cut second long-prefix file, open move confirmation in ~/archive, compare pixels, accept.
    change_directory(screen, '~/harvest')
    manager.wait_rows('harvest-before-second', 3)
    manager.row(1)
    screen.chord('ctrl', 'x')
    time.sleep(.5)
    change_directory(screen, '~/archive')
    manager.wait_rows('archive-before-second', 3)
    screen.move(10, 10)
    screen.chord('ctrl', 'v')
    origin_second = locate(screen, (manager.x, manager.y), (704, 424), 'move-confirm-second', (560, 296))

    crop_first = Image.open(output / 'desktop' / 'move-confirm-first.ppm').crop((
        origin_first[0], origin_first[1], origin_first[0] + 560, origin_first[1] + 296,
    ))
    crop_second = Image.open(output / 'desktop' / 'move-confirm-second.ppm').crop((
        origin_second[0], origin_second[1], origin_second[0] + 560, origin_second[1] + 296,
    ))
    crop_first.save(output / 'move-confirm-first-dialog.png')
    crop_second.save(output / 'move-confirm-second-dialog.png')
    assert crop_first.tobytes() != crop_second.tobytes(), (
        'Distinct replacement confirmations rendered pixel-identical dialogs'
    )

    screen.key('left')
    screen.key('ret')
    wait_file(guest, disk, output, f'/home/alice/archive/{second}', b'src-second')
    data = output_data(disk, output, guest, 'after-accept-second')
    assert read_file(data, f'/home/alice/harvest/{second}', missing_ok=True) is None
    assert read_file(data, f'/home/alice/harvest/{first}') == b'src-first'
    assert read_file(data, f'/home/alice/archive/{first}') == b'dst-first'

    # 3. Very long (>200-byte) legal native name scrolls to reveal full tail.
    change_directory(screen, '~/harvest')
    manager.wait_rows('harvest-before-long', 2)
    manager.row(1)
    screen.chord('ctrl', 'x')
    time.sleep(.5)
    change_directory(screen, '~/archive')
    manager.wait_rows('archive-before-long', 3)
    screen.move(10, 10)
    screen.chord('ctrl', 'v')
    origin_long = locate(screen, (manager.x, manager.y), (704, 424), 'move-confirm-long-top', (560, 296))
    screen.key('end')
    time.sleep(.4)
    screen.see('move-confirm-long-bottom', lambda im: True)
    crop_top = Image.open(output / 'desktop' / 'move-confirm-long-top.ppm').crop((
        origin_long[0], origin_long[1], origin_long[0] + 560, origin_long[1] + 296,
    ))
    crop_bottom = Image.open(output / 'desktop' / 'move-confirm-long-bottom.ppm').crop((
        origin_long[0], origin_long[1], origin_long[0] + 560, origin_long[1] + 296,
    ))
    crop_top.save(output / 'move-confirm-long-top-dialog.png')
    crop_bottom.save(output / 'move-confirm-long-bottom-dialog.png')
    assert crop_top.tobytes() != crop_bottom.tobytes(), (
        'Scrolling long path confirmation with End produced no visual change'
    )
    screen.key('esc')
    time.sleep(.4)
    data = output_data(disk, output, guest, 'after-cancel-long')
    assert read_file(data, f'/home/alice/harvest/{very_long}') == b'src-long'
    assert read_file(data, f'/home/alice/archive/{very_long}') == b'dst-long'
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)


def seed_partial_copy(disk, output):
    note = output / 'note.txt'
    note.write_bytes(b'source-record')
    data = output / 'enrolled.img'
    script = '\n'.join([
        'mkdir /home/alice/source',
        'set_inode_field /home/alice/source uid 1001',
        'set_inode_field /home/alice/source gid 1001',
        'mkdir /home/alice/source/records',
        'set_inode_field /home/alice/source/records uid 1001',
        'set_inode_field /home/alice/source/records gid 1001',
        f'write "{note}" /home/alice/source/records/note.txt',
        'set_inode_field /home/alice/source/records/note.txt uid 1001',
        'set_inode_field /home/alice/source/records/note.txt gid 1001',
        'symlink /home/alice/source/records/link note.txt',
    ]) + '\n'
    commands = output / 'seed-partial.debugfs'
    commands.write_text(script)
    subprocess.run(
        ['debugfs', '-w', '-f', str(commands), str(data)],
        check=True, capture_output=True, text=True,
    )
    replace_partition(disk, layout(disk).parts[2], data)


def partial_copy_workflow(screen, terminal, disk, output):
    """R39C-05 regression: distinguish long shared-prefix partial-copy error
    destinations (including the partial child) and preserve folder usability."""
    guest = screen.guest
    prefix = 'incoming-backup-for-december-' * 3
    west = prefix + 'west'
    east = prefix + 'east'
    command(guest, f'mkdir ~/{west} && mkdir ~/{east} && write ~/{west}/ready ok && write ~/{east}/ready ok')
    wait_file(guest, disk, output, f'/home/alice/{east}/ready', b'ok')

    command(guest, 'file-manager ~/source &')
    manager = Manager(screen, launch=False)
    manager.wait_rows('source-has-records', 1)
    manager.row(0)
    screen.chord('ctrl', 'c')
    time.sleep(.5)

    # First partial copy into ...-west.
    change_directory(screen, f'~/{west}')
    manager.wait_rows('west-before-paste', 1)
    screen.move(10, 10)
    screen.chord('ctrl', 'v')
    origin_west = locate(screen, (manager.x, manager.y), (704, 424), 'partial-copy-west', (560, 316))
    screen.key('esc')
    time.sleep(.4)
    data = output_data(disk, output, guest, 'after-partial-west')
    stat_west = subprocess.run(
        ['debugfs', '-R', f'stat /home/alice/{west}/records', str(data)],
        check=True, capture_output=True, text=True,
    ).stdout
    assert 'Type: directory' in stat_west, stat_west

    # Second partial copy into ...-east using the same retained clipboard offer.
    change_directory(screen, f'~/{east}')
    manager.wait_rows('east-before-paste', 1)
    screen.move(10, 10)
    screen.chord('ctrl', 'v')
    origin_east = locate(screen, (manager.x, manager.y), (704, 424), 'partial-copy-east', (560, 316))

    crop_west = Image.open(output / 'desktop' / 'partial-copy-west.ppm').crop((
        origin_west[0], origin_west[1], origin_west[0] + 560, origin_west[1] + 316,
    ))
    crop_east = Image.open(output / 'desktop' / 'partial-copy-east.ppm').crop((
        origin_east[0], origin_east[1], origin_east[0] + 560, origin_east[1] + 316,
    ))
    crop_west.save(output / 'partial-copy-west-dialog.png')
    crop_east.save(output / 'partial-copy-east-dialog.png')
    assert crop_west.tobytes() != crop_east.tobytes(), (
        'Distinct partial-copy error dialogs rendered pixel-identical bodies'
    )

    screen.key('esc')
    time.sleep(.4)
    data = output_data(disk, output, guest, 'after-partial-east')
    stat_east = subprocess.run(
        ['debugfs', '-R', f'stat /home/alice/{east}/records', str(data)],
        check=True, capture_output=True, text=True,
    ).stdout
    assert 'Type: directory' in stat_east, stat_east
    assert read_file(data, '/home/alice/source/records/note.txt') == b'source-record'

    # Folder remains usable after dismissing the partial-copy error dialog.
    change_directory(screen, '~/source')
    manager.wait_rows('source-still-usable', 1)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)


def run(args):
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    if args.workflow in ('files', 'move-confirm'):
        seed(disk, output, False)
    elif args.workflow == 'partial-copy':
        seed_partial_copy(disk, output)
    else:
        seed_image(disk, output)
    with boot(disk, output, 'desktop', args.accel) as guest:
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, (512, 288), 'terminal-active')
        try:
            workflow = {
                'files': files_workflow,
                'images': images_workflow,
                'paint-reset': paint_reset_workflow,
                'move-confirm': move_confirm_workflow,
                'partial-copy': partial_copy_workflow,
            }[args.workflow]
            workflow(screen, terminal, disk, output)
        except (AssertionError, ValueError):
            guest.capture('workflow-failure', display=1)
            raise
    print(f'M39c {args.workflow} passed ({args.accel})')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument(
        '--workflow',
        choices=('files', 'images', 'paint-reset', 'move-confirm', 'partial-copy'),
        required=True,
    )
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    run(parser.parse_args())
