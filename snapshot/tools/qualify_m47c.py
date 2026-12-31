"""Exercise the production Hex Editor through Menu, shared dialogs and Terminal."""
import argparse
from pathlib import Path
import shutil
import time

from m36_launcher import launcher, launch_program
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m34a import opaque_points
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38b import verify_version
from qualify_m39a import dialog_active, launch_terminal
from qualify_m39b import active_application, enter, locate, open_path, terminal_focus

SIZE = (690, 400)


def exercise(guest, disk, out):
    guest.wait('BOOT 1: kernel entry', timeout=90)
    label_pixels(guest.capture('version', display=0), 'Milestone 47c', 181)
    guest.wait('init: automatic login admitted account=1000', timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    launch_terminal(screen)
    terminal = active_application(screen, (512, 312), 'terminal')
    verify_version(guest, disk, out, '/home/user', 'Milestone 47c', '0.47.3')
    command(guest, 'cd ~')
    command(guest, 'write original.bin abcd && cat /bin/cat >> original.bin && cp original.bin input.bin')
    command(guest, 'write expected.bin AZcA && cat /bin/cat >> expected.bin && write ready yes')
    wait_file(guest, disk, out, '/home/user/ready', b'yes')
    launch_program(screen, opaque_points(Path('config/icons/hex-editor.png')), 'hex-in-programs')
    parent = active_application(screen, SIZE, 'hex-open')
    x, y = parent

    def selected(name, index, ascii_mode=False):
        row, col = divmod(index, 16)
        left = 483 + col * 11 if ascii_mode else 89 + col * 24
        screen.see(name, lambda im: pixel(im, x + left, y + 76 + row * 21) == bytes.fromhex('89c7ff'))

    def query(keys, text):
        screen.chord('ctrl', *keys)
        enter(screen, text)

    screen.chord('ctrl', 'o')
    open_path(screen, parent, SIZE, 'open-elf', '/bin/cat')
    selected('header', 0)
    query(['shift', 'f'], 'ELF')
    selected('ascii-search', 1)
    query(['f'], '7f 45 4c 46')
    selected('hex-search', 0)
    query(['g'], '0x21')
    selected('offset', 33)
    type_text(guest, 'ff')
    screen.chord('ctrl', 's')
    locate(screen, parent, SIZE, 'denied', (448, 112))
    screen.key('ret')
    screen.chord('ctrl', 'z')
    screen.chord('ctrl', 'o')
    open_path(screen, parent, SIZE, 'open-fixture', '~/input.bin')
    selected('fixture', 0)
    type_text(guest, '41')
    selected('hex-edit', 1)
    screen.click(x + 498, y + 85)
    screen.move(20, 20)
    selected('ascii-click', 1, True)
    type_text(guest, 'Zx')
    screen.chord('ctrl', 'z')
    selected('undo', 2, True)
    screen.chord('ctrl', 'home')
    screen.chord('ctrl', 'c')
    time.sleep(.5)
    screen.key('right')
    screen.key('right')
    screen.key('right')
    screen.chord('ctrl', 'v')
    selected('paste', 4, True)
    screen.chord('alt', 'f4')
    locate(screen, parent, SIZE, 'unsaved', (448, 112))
    screen.key('esc')
    screen.chord('ctrl', 'shift', 's')
    locate(screen, parent, SIZE, 'cancel-save')
    screen.key('esc')
    screen.chord('ctrl', 'shift', 's')
    locate(screen, parent, SIZE, 'save-as')
    screen.chord('ctrl', 'a')
    enter(screen, '~/output.bin')
    time.sleep(.6)
    guest.capture('saved', display=1)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    command(guest, 'cmp output.bin expected.bin && cmp input.bin original.bin && write passed yes')
    wait_file(guest, disk, out, '/home/user/passed', b'yes')
    guest.capture('cmp', display=1)
    # Exercise both publication and a conflict after opening the same path.
    command(guest, 'write stale.bin ABCD && write fixture yes')
    wait_file(guest, disk, out, '/home/user/fixture', b'yes')
    launch_program(screen, opaque_points(Path('config/icons/hex-editor.png')), 'relaunch')
    parent = active_application(screen, SIZE, 'second-window')
    x, y = parent
    screen.chord('ctrl', 'o')
    open_path(screen, parent, SIZE, 'open-stale', '~/stale.bin')
    selected('before-save', 0)
    screen.chord('shift', 'right')
    type_text(guest, 'f')
    selected('preview', 1)
    type_text(guest, 'f')
    screen.chord('ctrl', 's')
    wait_file(guest, disk, out, '/home/user/stale.bin', b'A\xffCD')
    type_text(guest, 'ee')
    selected('before-conflict', 3)
    screen.click(terminal[0] + 30, terminal[1] - 12)
    terminal_focus(screen, terminal)
    command(guest, 'write stale.bin external')
    wait_file(guest, disk, out, '/home/user/stale.bin', b'external')
    screen.click(x + 550, y + 36)
    screen.see('editor-refocused', lambda im: dialog_active(im, parent, SIZE))
    screen.chord('ctrl', 's')
    locate(screen, parent, SIZE, 'conflict', (448, 112))
    screen.key('ret')
    screen.chord('alt', 'f4')
    locate(screen, parent, SIZE, 'still-dirty', (448, 112))
    screen.key('d')
    terminal_focus(screen, terminal)
    wait_file(guest, disk, out, '/home/user/stale.bin', b'external')
    print('M47c ELF navigation, clipboard, cancellation, guest comparisons and stale save passed.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / 'live.img'
    shutil.copyfile(args.image, disk)
    with Guest(4, 'editor', root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(1024, 768), debug_exit=False) as guest:
        exercise(guest, disk, out)


if __name__ == '__main__':
    main()
