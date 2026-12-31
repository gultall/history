#!/usr/bin/env python3
"""Exercise live Run As on a USB image using firmware scanout and trusted input."""

import argparse
from pathlib import Path
import shutil
import time

import boot_configuration
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m32a_accounts import read
from qualify_m34c import origins
from qualify_m36a import close_welcome
from m36_launcher import launcher
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import dialog_active
from qualify_m39b import active_application, terminal_focus
from qualify_m45b_hid import attach, boot, select_mouse


PROMPT = 'init: trusted runas prompt ready'
TERMINAL_SIZE = (512, 312)
EDITOR_SIZE = (512, 284)


def launch(screen, name):
    screen.menu()
    type_text(screen.guest, name)
    time.sleep(.25)
    screen.key('ret')


def qualify(image, output, accel):
    output.mkdir(parents=True)
    disk = output / 'live.img'
    shutil.copyfile(image, disk)
    esp = f'{disk}@@{layout(disk).parts[0].first * 512}'
    configuration = boot_configuration.read_text(esp)
    assert 'firmware-desktop' in configuration, 'build the image with --firmware-desktop'
    boot_config = output / 'boot.txt'
    boot_config.write_text(configuration.replace('1920x1080x32', '800x600x32'))
    boot_configuration.store_text(esp, boot_config)

    with boot(disk, output, 'guest', accel) as guest:
        guest.wait('BOOT: starting /bin/init from system root')
        attach(guest, 'mouse', 4)
        select_mouse(guest)
        guest.wait('init: automatic login admitted account=1000')
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch(screen, 'resource monitor')
        monitor = active_application(screen, (632, 368), 'resource-monitor')
        mx, my = monitor
        screen.drag(mx + 94, my - 14, 103, 22)
        launch(screen, 'editor')
        editor = active_application(screen, EDITOR_SIZE, 'editor-before')
        editor_x, editor_y = editor
        initial = screen.see('editor-empty', lambda im: dialog_active(im, editor, EDITOR_SIZE))
        draft_area = (editor_x + 20, editor_y + 28, 118, 18)
        blank = region(initial, *draft_area)
        type_text(guest, 'Keep this unsaved draft through Run As.')
        edited = screen.see('editor-with-draft', lambda im: region(im, *draft_area) != blank)
        draft = region(edited, *draft_area)

        launch(screen, 'terminal')
        def terminal_origin(image):
            return next((origin for origin in origins()
                         if origin != editor and dialog_active(image, origin, TERMINAL_SIZE)), None)

        frame = screen.see('terminal-before', lambda im: terminal_origin(im) is not None)
        terminal = terminal_origin(frame)
        terminal_focus(screen, terminal)
        command(guest, 'cat /etc/version.jsonc >~/desktop034-expected && write ~/desktop034-ready yes')
        snapshot = wait_file(guest, disk, output, '/home/user/desktop034-ready', b'yes')
        expected = read(snapshot, '/home/user/desktop034-expected')
        assert expected

        command(guest, 'sleep 180 &')
        # The exposed Overview strip shows live CPU and memory readings.
        activity = (18, 100, 610, 45)
        sample = region(screen.see('active-monitor', lambda im:
                        dialog_active(im, terminal, TERMINAL_SIZE)), *activity)
        for index, success in enumerate((True, False, True, False), 1):
            if not success:
                command(guest, f'runas --forget && write ~/forgot{index} yes')
                wait_file(guest, disk, output, f'/home/user/forgot{index}', b'yes')
            op = '&&' if success else '||'
            type_text(guest, f'runas Administrator /bin/cat /etc/version.jsonc >~/out{index} '
                      f'{op} write ~/done{index} yes')
            start = time.monotonic()
            guest.tap('ret')
            guest.wait(PROMPT, count=index, timeout=60)
            ready = time.monotonic()
            prompt = guest.capture(f'prompt-{index}', display=1).read_bytes()
            if success:
                type_text(guest, 'password')
            time.sleep(.2)
            feedback = guest.capture(f'feedback-{index}', display=1).read_bytes()
            if success:
                assert prompt != feedback, 'no visible password mask feedback'
            decision = time.monotonic()
            guest.tap('ret' if success else 'esc')
            screen.see(f'restored-{index}', lambda im: dialog_active(im, terminal, TERMINAL_SIZE))
            restored = time.monotonic()
            screen.move(440 + index, 410)
            responsive = time.monotonic()
            snapshot = wait_file(guest, disk, output, f'/home/user/done{index}', b'yes', timeout=45)
            done = time.monotonic()
            assert read(snapshot, f'/home/user/out{index}') == (expected if success else b'')
            sample = region(screen.see(f'activity-{index}', lambda im:
                            region(im, *activity) != sample), *activity)
            print(f'{index} success={success} prompt={ready-start:.3f} '
                  f'repaint={restored-decision:.3f} pointer={responsive-decision:.3f} '
                  f'completion_observed={done-decision:.3f}', flush=True)
        # Only the original shell can select its background job. A job that
        # already exited cannot report interruption by the foreground Ctrl+C.
        command(guest, 'fg %1')
        time.sleep(1)
        screen.chord('ctrl', 'c')
        time.sleep(.5)
        command(guest, 'echo $? >~/desktop034-job-status')
        wait_file(guest, disk, output, '/home/user/desktop034-job-status', b'130')

        screen.click(editor_x + 110, editor_y - 14)
        screen.see('editor-draft-preserved', lambda im: dialog_active(im, editor, EDITOR_SIZE)
                   and region(im, *draft_area) == draft)
        assert guest.text().count('init: desktop ready') == 1

    print(f'Live USB firmware desktop on {accel}: Run As succeeded and canceled; '
          'Terminal, Editor draft, and background job survived.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.image.resolve(), args.output.resolve(), args.accel)
