#!/usr/bin/env python3
"""Check the window switcher on an installed Gultall desktop using QEMU input and scanout."""
import argparse
from pathlib import Path

from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import A, PROMPT, type_text
from qualify_m19c import GRAY, bar
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m32b import content_origin, region, welcome
from qualify_m33 import sign_in
from qualify_m34a import CHARCOAL, ICONS, MINIMIZED, Launcher, artwork, screen_guest


BLUE = bytes.fromhex('285292')
SELECTION = bytes.fromhex('7ebdff')
HEADER = bytes.fromhex('152d67')
EDITOR_PAPER = bytes.fromhex('161d28')
KEYBOARD_EXIT = 'compositor: exit requested by keyboard'
DESKTOP_EXIT = 'init service=desktop file=/etc/init/services/desktop.jsonc: exited kind=1 status=0 pid='


def recover(screen, ctrl):
    # The caller keeps Alt held from the switcher gesture.
    guest = screen.guest
    assert KEYBOARD_EXIT not in guest.text()
    assert DESKTOP_EXIT not in guest.text()
    screen.chord(ctrl, 'esc')
    guest.wait(KEYBOARD_EXIT, timeout=10)
    guest.wait(DESKTOP_EXIT, timeout=10)


def recover_after_cancellation(disk, output, accel):
    with screen_guest(disk, output, 'cancelled-switcher', accel) as guest:
        sign_in(guest, *FIXTURE_ACCOUNTS[0], 1000, 1)
        screen = Launcher(guest)
        welcome(guest, 'welcome')
        screen.search('editor', ICONS['editor'])
        screen.key('ret')

        def editor_active(im):
            return pixel(im, 350, screen.top + 22) == BLUE

        screen.see('editor-active', editor_active)
        guest.key('alt_r', True, display=screen.display)
        screen.key('tab')
        screen.see('switcher-open', lambda im: pixel(im, 400, 184) == HEADER and editor_active(im))
        screen.key('esc')
        screen.see('cancelled-editor-still-active',
                   lambda im: pixel(im, 400, 184) != HEADER and editor_active(im))
        recover(screen, 'ctrl_r')
    print(f'M34b {accel}: recovery before Alt release after cancellation passed', flush=True)


def run(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with screen_guest(disk, output, 'switcher', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 34b', 181)
        sign_in(guest, *FIXTURE_ACCOUNTS[0], 1000, 1)
        screen = Launcher(guest)
        _, (x, y), _ = welcome(guest, 'welcome')
        screen.click(x + 414, y - 13)
        screen.see('welcome-closed', lambda im: content_origin(im) is None)
        assert (screen.width, screen.height) == (800, 600)

        def task(ordinal):
            return 210 + 148 * ordinal

        def states(image, colors):
            return all(pixel(image, task(i) - 8, screen.top + 22) == color
                       for i, color in enumerate(colors))

        def launch(app, ordinal):
            screen.search(app, ICONS[app])
            screen.key('ret')
            return screen.see(f'{app}-{ordinal}-active',
                              lambda im: pixel(im, task(ordinal), screen.top + 22) == BLUE)

        def save_document(name, content):
            type_text(guest, content)
            screen.chord('ctrl', 's')
            type_text(guest, f'/home/root/{name}\n')

        launch('terminal', 0)
        for ordinal, name, content in [
            (1, 'M34a-plan.txt', 'M34a Plan\nWindow switcher preview\nPlan Plan Plan'),
            (2, 'notes.txt', 'Notes\nalt tab and focus\nnotes notes notes'),
        ]:
            before = launch('editor', ordinal)
            save_document(name, content)
            label = (task(ordinal) - 118, screen.top + 8, 112, 14)
            screen.see(f'{name}-saved', lambda im: region(im, *label) != region(before, *label))
        screen.move(760, 480)

        # Frozen MRU order is notes, plan, Terminal. The taskbar remains in
        # connection order. Check artwork and the independently painted clients.
        cards = [94, 298, 502]
        top, label_y = 217, 320

        def held(name, selected, colors, icons=None):
            def frame_matches(im):
                return (pixel(im, 400, 184) == HEADER
                        and states(im, colors)
                        and [pixel(im, x, top) == SELECTION for x in cards]
                        == [selected == i for i in range(3)]
                        and (icons is None or all(artwork(im, x + 8, label_y, ICONS[icon])
                                                  for x, icon in zip(cards, icons, strict=True))))
            return screen.see(name, frame_matches)

        def closed(name, colors):
            return screen.see(name, lambda im: pixel(im, 400, 184) != HEADER and states(im, colors))

        notes = [CHARCOAL, CHARCOAL, BLUE]
        plan = [CHARCOAL, BLUE, CHARCOAL]
        terminal = [BLUE, CHARCOAL, CHARCOAL]

        def alt(down):
            guest.key('alt', down, display=1)

        alt(True)
        screen.key('tab')
        first = held('first-tab-plan-selected-notes-still-active', 1, notes,
                     ['editor', 'editor', 'terminal'])
        preview = [region(first, x + 14, top + 10, 162, 78) for x in cards]
        assert all(EDITOR_PAPER * 8 in thumb for thumb in preview[:2])
        assert preview[0] != preview[1], 'Editor preview contents are identical'
        assert b'\0' * 24 in preview[2] and EDITOR_PAPER * 8 not in preview[2]

        screen.key('tab')
        held('forward-terminal-selected', 2, notes)
        screen.chord('shift', 'tab')
        held('reverse-plan-selected', 1, notes)
        alt(False)
        closed('alt-release-activates-plan', plan)

        screen.chord('alt', 'tab')
        closed('quick-switch-to-notes', notes)
        screen.chord('alt', 'tab')
        closed('quick-switch-back-to-plan', plan)

        # Minimize Terminal with its ordinary task button, then restore plan
        # to the MRU head. Terminal stays minimized while merely highlighted.
        screen.click(task(0), screen.top + 15)
        closed('task-button-activates-terminal', terminal)
        screen.click(task(0), screen.top + 15)
        minimized = [MINIMIZED, BLUE, CHARCOAL]
        closed('task-button-minimizes-terminal', minimized)
        screen.move(760, 480)
        alt(True)
        screen.key('tab')
        held('minimized-terminal-highlighted', 1, minimized,
             ['editor', 'terminal', 'editor'])
        screen.key('tab')
        held('cycle-past-minimized-terminal', 2, minimized)
        screen.key('esc')
        closed('escape-cancels-with-plan-active', minimized)
        screen.key('tab')
        alt(False)
        closed('tab-and-release-after-escape-do-not-restore', minimized)
        alt(True)
        screen.key('tab')
        screen.key('tab')
        alt(False)
        notes_with_terminal_minimized = [MINIMIZED, CHARCOAL, BLUE]
        closed('release-on-notes-keeps-terminal-minimized', notes_with_terminal_minimized)
        alt(True)
        screen.key('tab')
        screen.key('tab')
        held('terminal-selected-for-restore', 2, notes_with_terminal_minimized)
        alt(False)
        closed('alt-release-restores-terminal', terminal)

        # Menu and focused client input still function across the grabbed chord.
        screen.windows_key(focused=True)
        type_text(guest, 'cd /\n')
        origin = (A[0] + 56, A[1] + 56)
        screen.see('terminal-input-after-switch', lambda im: bar(im, origin, len(PROMPT), 3, GRAY))
        print(f'M34b {accel}: version, previews, focus, MRU, cancellation, minimize/restore and input passed',
              flush=True)
        # End this session with the overlay visibly open and Alt still held.
        alt(True)
        screen.key('tab')
        held('switcher-open-before-recovery', 1, terminal)
        recover(screen, 'ctrl')
    print(f'M34b {accel}: recovery during visible switcher passed', flush=True)
    recover_after_cancellation(disk, output, accel)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path, help='M33 data disk with the Bitblast fixture accounts')
    parser.add_argument('output', type=Path, help='new directory for the disposable disk and captures')
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    args = parser.parse_args()
    run(args.system, args.enrolled, args.output, args.accel)


if __name__ == '__main__':
    main()
