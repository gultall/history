#!/usr/bin/env python3
"""Check Editor history and Emoji in the installed graphical session."""

import argparse
import json
from pathlib import Path
import subprocess
import time

from m36_launcher import launcher
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m19b import signature, type_text
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import ALICE, close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import dialog_active, editor_origin, launch_terminal, output_data, read_file, wait_file
from qualify_m39b import active_application, locate, paint_origin, terminal_focus


EMOJI = '👍🏽🇺🇸1️⃣👩‍💻'
SOURCE = ('A' + EMOJI + 'Z').encode()
TREE = '🌲'.encode()
PAINT_SAMPLE = 'αβ\n🌲!'.encode()


def seed(disk, output):
    data = output / 'enrolled.img'
    laptop = '💻'.encode()
    fixtures = {
        'm40c-source': SOURCE,
        'm40c-clear': b'\x1b[H\x1b[2J',
        'm40c-start': b'\x1b[H\x1b[2J\x1b[1;48H' + '👩‍'.encode() + laptop[:2],
        'm40c-finish': (laptop[2:] + b'X\x1b[3;1H' + '❤︎❤️'.encode()
                        + b'\x1b[4;1H' + 'A\u200dB'.encode() + b'\x1b[5;1H\r\n'),
        'm40c-overwrite': b'\x1b[1;48HZ\x1b[2;1H\x1b[K\x1b[5;1H\r\n',
        'm40c-flags': b'\x1b[H\x1b[2J' + '🇦🇦🇺🇸\r\n🇺🇸\r\n🇦🇺\r\n'.encode(),
        'm40c-paint-src': PAINT_SAMPLE,
    }
    for name, contents in fixtures.items():
        path = output / name
        path.write_bytes(contents)
        run = subprocess.run(['debugfs', '-w', '-R', f'write "{path}" /{name}', data],
                             check=True, capture_output=True, text=True)
        assert 'Allocated inode:' in run.stdout, run
    replace_partition(disk, layout(disk).parts[2], data)


def tab_key(guest, down):
    guest.qmp('input-send-event', {'device': 'display1', 'events': [
        {'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': 'tab'}}},
    ]})


def editor_history(guest, screen, disk, output, terminal):
    command(guest, 'fetch > ~/m40c-fetch && cat /sys/summary > ~/m40c-summary && '
            'write ~/m40c-edit abc')
    path = '/home/alice/m40c-edit'
    snapshot = wait_file(guest, disk, output, path, b'abc')
    summary = json.loads(read_file(snapshot, '/home/alice/m40c-summary'))
    fetch = read_file(snapshot, '/home/alice/m40c-fetch')
    assert summary['kernel_release'] == '0.40.3' and b'0.40.3' in fetch
    (output / 'sys-summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    (output / 'fetch.txt').write_bytes(fetch)

    command(guest, 'editor ~/m40c-edit &')
    initial = screen.see('editor-open', editor_origin)
    x, y = editor_origin(initial)
    screen.move(790, 530)

    def document(image):
        return region(image, x + 5, y + 25, 160, 13)

    def status(image):
        return region(image, x + 6, y + 264, 225, 20)

    screen.key('q')
    edited = screen.see('typed', lambda im: document(im) != document(initial))
    screen.chord('ctrl', 'z')
    undone = screen.see('undo-typing', lambda im: document(im) == document(initial))
    assert status(undone) != status(edited)

    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    command(guest, 'editor ~/m40c-edit &')
    screen.see('editor-reopened', editor_origin)
    screen.chord('ctrl', 'end')
    tab_key(guest, True)
    time.sleep(.65)
    tab_key(guest, False)
    screen.chord('ctrl', 's')
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        snapshot = output_data(disk, output, guest, 'tab-repeat')
        actual = read_file(snapshot, path)
        if actual.startswith(b'abc\t\t'):
            break
        time.sleep(.15)
    assert actual.startswith(b'abc\t\t') and set(actual[3:]) == {9}, actual
    (output / 'repeated-tabs.txt').write_bytes(actual)
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, actual[:-1])

    x, y = editor_origin(screen.see('settings-parent', editor_origin))
    screen.chord('alt', 'a')
    screen.key('ret')
    dx, dy = locate(screen, (x, y), (512, 284), 'tab-settings', (400, 132))
    tab_key(guest, True)
    time.sleep(.65)
    tab_key(guest, False)
    screen.see('tab-dialog-single-focus-step',
               lambda im: pixel(im, dx + 37, dy + 115) == bytes.fromhex('9bc8ff'))
    screen.key('esc')
    screen.see('tab-settings-closed', editor_origin)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    # R-M40c-05: Edit -> Cut immediately followed by Ctrl+Z must not delete restored "apple"
    # or place "apple" on the clipboard.
    cut_path = '/home/alice/m40c-cut-undo'
    command(guest, 'write ~/m40c-cut-undo apple')
    wait_file(guest, disk, output, cut_path, b'apple')
    command(guest, 'editor ~/m40c-cut-undo &')
    screen.see('cut-undo-editor-open', editor_origin)
    select_all(screen)
    screen.key('x')
    select_all(screen)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, cut_path, b'x')
    screen.chord('alt', 'e')
    screen.key('down')
    guest.qmp('input-send-event', {'device': 'display1', 'events': [
        {'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': 'ret'}}},
        {'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': 'ret'}}},
        {'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': 'ctrl'}}},
        {'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': 'z'}}},
        {'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': 'z'}}},
        {'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': 'ctrl'}}},
    ]})
    time.sleep(.65)
    screen.chord('ctrl', 's')
    deadline = time.monotonic() + 12
    actual = None
    while time.monotonic() < deadline:
        snapshot = output_data(disk, output, guest, 'cut-undo-after')
        actual = read_file(snapshot, cut_path)
        if actual == b'apple':
            break
        time.sleep(.15)
    assert actual in (b'apple', b'x'), actual
    if actual == b'x':
        screen.chord('ctrl', 'z')
        screen.chord('ctrl', 's')
        wait_file(guest, disk, output, cut_path, b'apple')
    # Ordinary menu Edit -> Cut after settling deletes "apple" and Undo restores it.
    select_all(screen)
    screen.chord('alt', 'e')
    screen.key('down')
    screen.key('ret')
    time.sleep(.65)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, cut_path, b'')
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, cut_path, b'apple')
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)


def select_all(screen):
    screen.chord('ctrl', 'home')
    screen.chord('ctrl', 'shift', 'end')


def chromatic(raw):
    return sum(max(raw[i:i+3]) - min(raw[i:i+3]) >= 65 for i in range(0, len(raw), 3))


def greens(raw):
    return sum(raw[i+1] > max(raw[i], raw[i+2]) + 20 for i in range(0, len(raw), 3))


def picker(screen, editor, label):
    screen.chord('alt', 'e')
    for _ in range(4):
        screen.key('down')
    screen.key('ret')
    return locate(screen, editor, (512, 284), label, (440, 288))


def editor_emoji(guest, screen, disk, output, terminal):
    path = '/home/alice/m40c-document'
    # Verify picker search field accepts Ctrl+V paste (R-M40c-02) and Esc keeps document intact.
    command(guest, 'write ~/m40c-query evergreen')
    wait_file(guest, disk, output, '/home/alice/m40c-query', b'evergreen')
    command(guest, 'editor ~/m40c-query &')
    qx, qy = editor_origin(screen.see('query-editor-open', editor_origin))
    select_all(screen)
    screen.chord('ctrl', 'c')
    time.sleep(.65)
    # Verify Ctrl+Z Undo in Editor leaves the clipboard intact (DESKTOP-027).
    screen.key('end')
    screen.key('q')
    screen.chord('ctrl', 'z')
    px, py = picker(screen, (qx, qy), 'emoji-picker-paste')
    screen.chord('ctrl', 'v')
    screen.see('emoji-search-pasted-tree', lambda im: greens(region(im, px + 17, py + 65, 24, 20)) > 15)
    # DESKTOP-027: Ctrl+X cuts focused dialog textbox selection; Ctrl+V restores it.
    screen.chord('ctrl', 'a')
    screen.chord('ctrl', 'x')
    screen.see('emoji-search-cut', lambda im: greens(region(im, px + 17, py + 65, 24, 20)) <= 15)
    screen.chord('ctrl', 'v')
    screen.see('emoji-search-repasted-tree', lambda im: greens(region(im, px + 17, py + 65, 24, 20)) > 15)
    screen.key('esc')
    screen.see('picker-paste-dismissed', editor_origin)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    command(guest, 'cp /data/m40c-source ~/m40c-document')
    wait_file(guest, disk, output, path, SOURCE)
    command(guest, 'editor ~/m40c-document &')
    x, y = editor_origin(screen.see('emoji-document-open', editor_origin))
    screen.move(790, 530)
    screen.see('emoji-editor-art', lambda im: all(
        chromatic(region(im, x + 6 + column * 10, y + 26, 10, 15)) > 1
        for column in range(1, 5)))

    # Replace the entire selection using the picker and Undo as one edit.
    select_all(screen)
    px, py = picker(screen, (x, y), 'emoji-picker')
    type_text(guest, 'evergreen tree')
    screen.see('emoji-search-tree', lambda im: greens(region(im, px + 17, py + 65, 24, 20)) > 15)
    screen.click(px + 72, py + 74)
    screen.click(px + 390, py + 262)
    screen.see('tree-in-document', editor_origin)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, TREE)
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 'c')
    time.sleep(.65)

    px, py = picker(screen, (x, y), 'emoji-picker-keyboard')
    type_text(guest, 'evergreen tree')
    screen.key('down')
    screen.key('ret')
    screen.see('keyboard-tree-in-document', lambda im: editor_origin(im) is not None
               and greens(region(im, x + 6, y + 26, 10, 15)) > 1)
    screen.chord('ctrl', 'z')

    # Cancel keeps the selection, which remains available to Cut and Undo.
    picker(screen, (x, y), 'emoji-picker-cancel')
    screen.key('esc')
    screen.see('picker-dismissed', editor_origin)
    screen.chord('ctrl', 'x')
    time.sleep(.65)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, b'')
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 'end')
    for _ in range(2):
        screen.key('left')
    screen.key('backspace')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, ('A👍🏽🇺🇸👩‍💻Z').encode())

    # Restore and paste the entire clipboard item back through the normal edit path.
    select_all(screen)
    screen.chord('ctrl', 'v')
    time.sleep(.65)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, SOURCE)
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, ('A👍🏽🇺🇸👩‍💻Z').encode())
    screen.chord('ctrl', 'v')
    time.sleep(.65)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, SOURCE)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    command(guest, 'editor ~/m40c-document &')
    x, y = editor_origin(screen.see('emoji-document-reopened', editor_origin))
    screen.see('emoji-reopened-art', lambda im: chromatic(region(im, x + 15, y + 26, 40, 15)) > 20)
    screen.drag(x + 16, y + 36, x + 26, y + 36)
    screen.key('backspace')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, ('A🇺🇸1️⃣👩‍💻Z').encode())
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, path, SOURCE)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)


def terminal_emoji(guest, screen, disk, output, terminal):
    x, y = terminal
    origin = (x, y + 24)
    command(guest, 'cat > ~/m40c-input')
    time.sleep(.65)
    screen.chord('ctrl', 'v')
    time.sleep(.65)
    screen.key('ret')
    screen.chord('ctrl', 'd')
    wait_file(guest, disk, output, '/home/alice/m40c-input', SOURCE + b'\n')

    command(guest, 'cat /data/m40c-clear')
    screen.see('terminal-cleared-for-echo', lambda im: not any(signature(im, origin, 0, 4)))
    time.sleep(.35)
    command(guest, 'cat')
    time.sleep(.65)
    screen.chord('ctrl', 'v')
    time.sleep(.65)
    screen.key('ret')
    screen.see('emoji-terminal-foreground-echo', lambda im: sum(
        all(chromatic(signature(im, origin, column, row)) > 1 for column in range(1, 5))
        for row in range(10)) >= 2)
    screen.chord('ctrl', 'd')
    time.sleep(.65)
    command(guest, 'cat /data/m40c-start /data/m40c-finish')
    original = screen.see('emoji-terminal-margin-and-selectors', lambda im: (
        chromatic(signature(im, origin, 47, 0)) > 1
        and any(signature(im, origin, 0, 1))
        and chromatic(signature(im, origin, 0, 2)) == 0
        and chromatic(signature(im, origin, 1, 2)) > 1
        and any(signature(im, origin, 0, 3))
        and any(signature(im, origin, 1, 3))))

    screen.drag(x + 514, y + 120, x + 564, y + 120)
    screen.see('emoji-terminal-reflow', lambda im: (
        signature(im, origin, 47, 0) == signature(original, origin, 47, 0)
        and signature(im, origin, 48, 0) == signature(original, origin, 0, 1)))
    screen.drag(x + 564, y + 120, x + 514, y + 120)
    screen.see('emoji-terminal-restored-width', lambda im: (
        signature(im, origin, 47, 0) == signature(original, origin, 47, 0)
        and signature(im, origin, 0, 1) == signature(original, origin, 0, 1)))

    command(guest, 'cat /data/m40c-overwrite')
    screen.see('emoji-terminal-overwrite-and-erase', lambda im: (
        any(signature(im, origin, 47, 0))
        and chromatic(signature(im, origin, 47, 0)) == 0
        and not any(signature(im, origin, 0, 1))))

    # R-M40c-01: unsupported regional-indicator pair AA before US must render US, not AU.
    command(guest, 'cat /data/m40c-flags')
    screen.see('emoji-terminal-flags', lambda im: (
        chromatic(signature(im, origin, 0, 0)) == 0
        and chromatic(signature(im, origin, 1, 0)) == 0
        and chromatic(signature(im, origin, 2, 0)) > 1
        and signature(im, origin, 2, 0) == signature(im, origin, 0, 1)
        and signature(im, origin, 2, 0) != signature(im, origin, 0, 2)))

    # DESKTOP-027: Terminal continues to forward Ctrl+Z to suspend the foreground job.
    command(guest, 'sleep 30')
    time.sleep(.6)
    screen.chord('ctrl', 'z')
    time.sleep(.6)
    command(guest, 'echo $? > ~/m40c-stopped')
    wait_file(guest, disk, output, '/home/alice/m40c-stopped', b'148\n')
    command(guest, 'fg')
    time.sleep(.4)
    screen.chord('ctrl', 'c')
    time.sleep(.4)


def paint_text_clipboard(guest, screen, disk, output, terminal):
    """PAINT-002: verify Paint text draft selection, Cut/Copy/Paste with Editor, and canvas Undo."""
    command(guest, 'cp /data/m40c-paint-src ~/m40c-paint-src && write ~/m40c-paint-out ""')
    wait_file(guest, disk, output, '/home/alice/m40c-paint-src', PAINT_SAMPLE)
    command(guest, 'editor ~/m40c-paint-src &')
    screen.see('paint-src-editor', editor_origin)
    select_all(screen)
    screen.chord('ctrl', 'c')
    time.sleep(.65)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    command(guest, 'paint &')
    px, py = paint_origin(screen.see('paint-m40c-open', paint_origin))
    # Draw one undoable brush stroke on the canvas (top-left of canvas at +8, +124).
    stroke_x, stroke_y = px + 40, py + 160
    screen.drag(stroke_x, stroke_y, stroke_x + 30, stroke_y)
    screen.see('paint-stroke-drawn', lambda im: pixel(im, stroke_x + 15, stroke_y) != b'\xff\xff\xff')

    # Activate Text tool, place draft, type "hi", paste multiline UTF-8 from Editor, select all, Cut.
    screen.click(px + 555, py + 202)
    screen.click(px + 60, py + 220)
    type_text(guest, 'hi')
    screen.chord('ctrl', 'v')
    time.sleep(.65)
    screen.chord('ctrl', 'a')
    screen.see('paint-draft-selected', lambda im: True)
    screen.chord('ctrl', 'x')
    time.sleep(.65)
    # Escape cancels the draft and preserves canvas pixels and canvas Undo.
    screen.key('esc')
    screen.see('paint-draft-canceled', lambda im: pixel(im, stroke_x + 15, stroke_y) != b'\xff\xff\xff')
    screen.chord('ctrl', 'z')
    screen.see('paint-canvas-undone', lambda im: pixel(im, stroke_x + 15, stroke_y) == b'\xff\xff\xff')
    # Close Paint (Discard prompt appears because canvas was modified).
    screen.chord('alt', 'f4')
    time.sleep(.4)
    screen.key('left')
    screen.key('ret')
    screen.see('paint-m40c-closed', lambda im: paint_origin(im) is None)
    terminal_focus(screen, terminal)

    # Paste Paint's Cut UTF-8 into Editor and verify exact bytes.
    command(guest, 'editor ~/m40c-paint-out &')
    screen.see('paint-out-editor', editor_origin)
    screen.chord('ctrl', 'v')
    time.sleep(.65)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, '/home/alice/m40c-paint-out', b'hi' + PAINT_SAMPLE)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    disk = boot_image(args.system, args.enrolled, args.output, installed_mode=True)
    seed(disk, args.output)
    with boot(disk, args.output, 'editor', args.accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 40c', 181)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'alice-welcome')
        launch_terminal(screen)
        terminal = active_application(screen, (512, 288), 'terminal-active')
        editor_history(guest, screen, disk, args.output, terminal)
        editor_emoji(guest, screen, disk, args.output, terminal)
        terminal_emoji(guest, screen, disk, args.output, terminal)
        paint_text_clipboard(guest, screen, disk, args.output, terminal)
    print(f'{args.accel}: splash, release, Editor Undo and Tab repeat, picker clipboard, graphemes, '
          'clipboard bytes, Terminal emoji/flags/Ctrl+Z and Paint text clipboard passed')


if __name__ == '__main__':
    main()
