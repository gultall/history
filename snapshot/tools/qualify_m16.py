#!/usr/bin/env python3
"""Boot the real graphical program, drive QEMU devices, and verify scanout pixels."""
import argparse
import hashlib
import json
import os
import re
import time

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m15d import PAINT, restored_pixels

PANEL = bytes.fromhex('2f9f9a')
CLICKED = bytes.fromhex('f0a241')
TIP = bytes.fromhex('0c1520')
WHITE = bytes.fromhex('ffffff')
PROMPT = 'gultall:/ $ '


def pixel(image, x, y):
    width, height, rgb = image
    assert 0 <= x < width and 0 <= y < height
    at = (y * width + x) * 3
    return rgb[at:at+3]


def capture_when(guest, name, predicate, display=1):
    end = time.monotonic() + 10
    while time.monotonic() < end:
        image = read_ppm(guest.capture(name, display=display))
        if predicate(image):
            return image
        if 'FATAL' in guest.text() or 'USER_FAULT' in guest.text():
            break
        time.sleep(.03)
    raise ValueError(f'no expected pixels for {name}: {guest.text()[-1600:]}')


def mouse(guest, *events, display=1):
    guest.qmp('input-send-event', {'device': f'display{display}', 'events': events})


def rel(axis, value):
    return {'type': 'rel', 'data': {'axis': axis, 'value': value}}


def button(down, name='left'):
    return {'type': 'btn', 'data': {'button': name, 'down': down}}


def run(cpus, graphics=True, vector_rollback=False):
    profile = 'vector-rollback' if vector_rollback else 'graphics' if graphics else 'text'
    name = f'{cpus}-{profile}'
    with_image = gultall.BUILD / 'gultall-fixture.img'
    extra = ('virtio-keyboard-pci,id=failed-kbd,display=display0',) if vector_rollback else ()
    guest = Guest(cpus, name, root=gultall.BUILD/'m16',
                  graphics=graphics, text_profile=not graphics, debug_exit=False, extra_devices=extra)
    result = guest.directory/'result.json'
    result.unlink(missing_ok=True)
    try:
        guest.wait('BOOT 1: kernel entry')
        label_pixels(guest.capture('version', display=0), 'Milestone 16', 181)
        guest.wait(PROMPT, timeout=60)
        if graphics:
            serial = guest.text()
            if vector_rollback:
                assert serial.count('M16 input registration fault PCI=') == 1, serial
                assert serial.count('INPUT activation failed: Exhausted') == 1, serial
                assert serial.count('GRAPHICS registered /dev/') == 1, serial
                assert 'INPUT registered /dev/keyboard2 ' not in serial, serial
            mouse_id = re.search(r'INPUT registered /dev/relmouse0 source=(\d+)', serial)[1]
            keyboard_id = re.search(r'INPUT registered /dev/keyboard1 source=(\d+)', serial)[1]
            text_keyboard_id = re.search(r'INPUT registered /dev/keyboard0 source=(\d+)', serial)[1]
            assert 'init: default seat keyboards=2' in serial
            assert 'init: default seat pointers=1' in serial
            guest.capture('text-before', display=0)
            # Establish a held button before the foreground loan. Synchronizing
            # the new reader must not turn that held button into a click.
            mouse(guest, button(True))
            guest.type('pointerdemo\n')
            guest.wait('pointerdemo: move or click', timeout=20)
            guest.wait('In GTK, first click inside the scene to capture the mouse.')
            initial = capture_when(guest, 'scene', lambda image: (
                pixel(image, image[0]//2, image[1]//2) == TIP and
                pixel(image, image[0]//4+8, image[1]//4+8) == PANEL))
            width, height, _ = initial
            x, y = width//2, height//2
            card = (width//4+8, height//4+8)
            mouse(guest, rel('x', 41), rel('y', -32))
            guest.wait(f'pointerdemo: pointer source={mouse_id}')
            capture_when(guest, 'motion', lambda image: (
                pixel(image, x+41+2, y-32+10) == WHITE and
                pixel(image, x, y) == PANEL and pixel(image, *card) == PANEL))
            mouse(guest, button(False))
            mouse(guest, button(True))
            capture_when(guest, 'click', lambda image: pixel(image, *card) == CLICKED)
            mouse(guest, button(False), rel('x', 4096), rel('y', 4096))
            capture_when(guest, 'clipped-bottom', lambda image: pixel(image, width-1, height-1) == TIP)
            mouse(guest, rel('x', -4096), rel('y', -4096))
            capture_when(guest, 'clipped-top', lambda image: pixel(image, 0, 0) == TIP)
            guest.tap('esc', display=1)
            guest.wait(f'pointerdemo: exit source={keyboard_id}')
        else:
            guest.type('pointerdemo\n')
            guest.wait('pointerdemo: graphics discovery: error -19')
        prompts = 2
        guest.wait(PROMPT, count=prompts)
        if graphics:
            guest.type('pointerdemo\n')
            guest.wait('pointerdemo: move or click', count=2)
            guest.tap('esc', display=0)
            guest.wait(f'pointerdemo: exit source={text_keyboard_id}')
            prompts += 1
            guest.wait(PROMPT, count=prompts)
        type_text(guest, 'echo shell-finax\bl\n')
        guest.wait('hshell-final\n')
        prompts += 1
        guest.wait(PROMPT, count=prompts)
        guest.type('man man\n')
        guest.wait(PAINT)
        guest.capture('pager', display=0)
        guest.tap('q')
        guest.wait(PROMPT, count=prompts+1)
        restored_pixels(guest.capture('text-restored', display=0))
        type_text(guest, 'man --plain pointerdemo\n')
        guest.wait('click inside the scene once to capture the relative mouse')
        guest.wait(PROMPT, count=prompts+2)
        result.write_text(json.dumps(dict(
            cpus=cpus, graphics=graphics, success=True, command=guest.command,
            mouse_source=mouse_id if graphics else None,
            graphics_keyboard_source=keyboard_id if graphics else None,
            text_keyboard_source=text_keyboard_id if graphics else None,
            vector_rollback=vector_rollback,
            image_sha256=hashlib.sha256(with_image.read_bytes()).hexdigest(),
        ), indent=2)+'\n')
        print(f'{name}: Milestone 16 splash, shell and pager restored'
              + (', scene/motion/click/clipping/exit verified' if graphics else ', no-GPU path verified'))
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--cpus', type=int, choices=[1, 4], action='append')
    profiles = parser.add_mutually_exclusive_group()
    profiles.add_argument('--text-only', action='store_true')
    profiles.add_argument('--vector-rollback', action='store_true')
    args = parser.parse_args()
    if not args.no_build:
        if args.vector_rollback:
            os.environ.update(GULTALL_M16_TESTS='1', GULTALL_M16_VECTOR_TEST='1')
        gultall.build()
    for cpus in args.cpus or [1, 4]:
        run(cpus, not args.text_only, args.vector_rollback)
