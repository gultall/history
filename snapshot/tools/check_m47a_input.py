#!/usr/bin/env python3
"""Check Terminal repaint, modal paste, and compact submenu gestures."""
import argparse
from pathlib import Path

from m36_launcher import launcher
from qualify_m16 import read_ppm
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import launch_terminal, wait_file
from qualify_m39b import active_application, terminal_focus


def capture(screen, name):
    return read_ppm(screen.guest.capture(name, display=screen.display))


def completion(screen, terminal):
    x, y = terminal

    def bottom_ink(image):
        # The console rows below the tab strip have a black background.
        # Ignore dark scrollbar, border and background pixels.
        return max((row for row in range(y + 58, y + 285)
                    if sum(channel > 160 for channel in region(image, x + 6, row, 400, 1)) > 12),
                   default=-1)

    def unique(label):
        before = capture(screen, label + '-empty')
        type_text(screen.guest, 'fet')
        prefix = screen.see(label + '-prefix', lambda im:
                            region(im, x + 6, y + 58, 400, 227)
                            != region(before, x + 6, y + 58, 400, 227))
        row = bottom_ink(prefix)
        assert row >= y + 58
        screen.key('tab')
        result = screen.see(label, lambda im:
                            bottom_ink(im) == row
                            and region(im, x + 6, row - 10, 400, 11)
                            != region(prefix, x + 6, row - 10, 400, 11))
        assert bottom_ink(result) == row
        screen.chord('ctrl', 'c')
        screen.see(label + '-prompt', lambda im: bottom_ink(im) > row)

    unique('base')
    screen.drag(x + 514, y + 178, x + 581, y + 178)
    active_application(screen, (579, 312), 'widened')
    unique('wide-first')
    unique('wide-second')
    screen.drag(x + 581, y + 178, x + 478, y + 178)
    active_application(screen, (476, 312), 'narrowed')
    unique('narrow-first')
    unique('narrow-second')
    before = capture(screen, 'ambiguous-empty')
    type_text(screen.guest, 'c')
    prefix = screen.see('ambiguous-prefix', lambda im:
                        region(im, x + 6, y + 58, 400, 227)
                        != region(before, x + 6, y + 58, 400, 227))
    screen.key('tab')
    screen.see('ambiguous-candidates', lambda im: bottom_ink(im) > bottom_ink(prefix) + 20)
    screen.chord('ctrl', 'c')
    screen.drag(x + 478, y + 178, x + 514, y + 178)
    active_application(screen, (512, 312), 'original-width')


def modal_paste(screen, terminal, disk, output):
    guest = screen.guest
    command(guest, 'greeting')
    active_application(screen, (320, 192), 'greeting')
    type_text(guest, 'maple')
    screen.chord('ctrl', 'a')
    screen.chord('ctrl', 'c')
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    x, y = terminal

    def center(image):
        return region(image, x + 90, y + 75, 300, 50)

    type_text(guest, 'write ~/modal-proof plain')
    before = capture(screen, 'about-before')
    screen.chord('alt', 'a')
    screen.key('ret')
    about = screen.see('about-terminal', lambda im: center(im) != center(before))
    screen.chord('ctrl', 'shift', 'v')
    screen.chord('ctrl', 'alt', 'shift', 'v')
    screen.key('esc')
    screen.see('about-dismissed', lambda im: center(im) != center(about))
    screen.key('ret')
    wait_file(guest, disk, output, '/home/user/modal-proof', b'plain')
    def grid(image):
        return region(image, x + 6, y + 60, 410, 240)

    before = capture(screen, 'paste-empty')
    type_text(guest, 'write ~/paste-proof ')
    first = screen.see('paste-prefix', lambda im: grid(im) != grid(before))
    screen.chord('ctrl', 'shift', 'v')
    screen.see('normal-paste', lambda im: grid(im) != grid(first))
    screen.key('ret')
    wait_file(guest, disk, output, '/home/user/paste-proof', b'maple')


def compact_submenu(screen):
    command(screen.guest, 'controls')
    x, y = active_application(screen, (384, 260), 'controls')
    def status(im):
        return region(im, x + 16, y + 222, 300, 25)

    before = capture(screen, 'control-status')
    screen.chord('ctrl', 'u')
    summer = screen.see('summer', lambda im: status(im) != status(before))
    screen.drag(x + 386, y + 262, x + 151, y + 155)
    active_application(screen, (149, 153), 'compact-controls')
    def cascade(im):
        return region(im, x + 6, y + 25, 70, 76)

    before = capture(screen, 'compact-before-menu')
    screen.chord('alt', 'v')
    view = screen.see('compact-view', lambda im: cascade(im) != cascade(before))
    screen.move(x + 95, y + 61)
    opened = screen.see('compact-open', lambda im: cascade(im) != cascade(view))
    screen.click(x + 95, y + 61)
    screen.see('compact-stationary-click', lambda im: cascade(im) == cascade(opened))
    screen.key('esc')
    screen.key('esc')
    screen.drag(x + 151, y + 155, x + 386, y + 262)
    active_application(screen, (384, 260), 'restored-controls')
    screen.see('summer-preserved', lambda im: status(im) == status(summer))
    screen.chord('alt', 'v')
    screen.key('down')
    screen.key('right')
    screen.key('ret')
    screen.see('deliberate-selection', lambda im: status(im) != status(summer))


def run(system, enrolled, output, accel):
    output.mkdir(parents=True, exist_ok=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'input', accel) as guest:
        sign_in(guest, 'user', 'password', 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, (512, 312), 'terminal')
        completion(screen, terminal)
        modal_paste(screen, terminal, disk, output)
        compact_submenu(screen)
    print(f'{accel}: in-place completion, modal paste, and compact submenu checks passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    run(args.system, args.enrolled, args.output, args.accel)


if __name__ == '__main__':
    main()
