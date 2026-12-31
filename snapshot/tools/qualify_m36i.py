#!/usr/bin/env python3
"""Exercise installed Paint and verify the actual guest PNG files and scanout."""
import argparse
from pathlib import Path
import re
import time

from m36_launcher import ACTIVE, launch_program, launcher
import m36i_graphics
from m36i_graphics import BLUE, CANVAS, PAINT, RED, WHITE, WORKSPACE, paint_origin, rgb
from gultall import ROOT
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import opaque_points
from qualify_m34d import boot, data_snapshot
from qualify_m36a import ALICE, close_welcome
from qualify_m36c import Viewer
from qualify_m36h import extract

ALERT = bytes.fromhex('ffaaaa')
VIEWER = opaque_points(ROOT / 'config/icons/image-viewer.png')


def contains(raw, color):
    return any(raw[i:i + 3] == color for i in range(0, len(raw), 3))


def resize_allocation_refusal(guest, screen, disk, output):
    origin = m36i_graphics.start_paint(screen)
    x, y = origin
    cx, cy = m36i_graphics.canvas_point(origin, (0, 0))
    strokes = ((40, 140, 30, RED), (70, 215, 100, BLUE))
    for index, (left, right, row, color) in enumerate(strokes, 1):
        screen.click(x + 20 + 30 * index, y + 66)
        screen.drag(cx + left, cy + row, cx + right, cy + row)
        m36i_graphics.capture_canvas(screen, f'stroke-{index}', origin, (right, row), color)

    maximized = (5, 29)
    width, height = screen.width - 10, screen.top - 34
    # Award no credit for an application that exited or silently replaced its
    # window. The compositor should keep showing the last acknowledged image.
    screen.click(x + 640 - 51, y - 13)
    m36i_graphics.idle_pointer(screen)
    def retained(im):
        return (pixel(im, 105, 5) == ACTIVE
                and all(m36i_graphics.colored(im, maximized, (left, row), color)
                        for left, _, row, color in strokes))

    screen.see('resize-refused-image-retained', retained)
    time.sleep(5.5)  # Cross the compositor's five-second idle lease.
    screen.see('resize-refused-window-still-live', retained)
    screen.click(maximized[0] + width - 51, maximized[1] - 13)
    m36i_graphics.idle_pointer(screen)

    saved_size = (max(624, width - 128), max(330, height - CANVAS[1] - 8))
    def expected(count):
        w, h = saved_size
        pixels = bytearray(WHITE * (w * h))
        for left, right, row, color in strokes[:count]:
            for py in range(-2, 3):
                radius = (2, 1, 0)[abs(py)]
                start = ((row + py) * w + left - radius) * 3
                span = color * (right - left + 2 * radius + 1)
                pixels[start:start + len(span)] = span
        return pixels

    def visible(pixels):
        w = saved_size[0] * 3
        return b''.join(pixels[i:i + 512 * 3] for i in range(0, 288 * w, w))

    def check_canvas(name, count):
        restored = visible(expected(count))
        screen.see(name, lambda im: paint_origin(im) == origin
                   and m36i_graphics.canvas_pixels(im, origin) == restored)

    def save(name, shortcut):
        screen.chord(*shortcut)
        screen.see('save-path', lambda im: contains(rgb(im, x + 6, y + 81, 580, 17),
                                                    bytes.fromhex('f2f5f9')))
        type_text(guest, '~/' + name)
        screen.key('ret')
        screen.see('saved', lambda im: contains(rgb(im, x + 6, y + 101, 580, 18),
                                                bytes.fromhex('f2f5f9'))
                   and not contains(rgb(im, x + 6, y + 81, 580, 17), bytes.fromhex('f2f5f9')))

    check_canvas('restored-two-strokes', 2)
    save('m36i-resize-restored.png', ('ctrl', 's'))
    screen.chord('ctrl', 'z')
    check_canvas('restored-whole-stroke-undo', 1)
    save('m36i-resize-undone.png', ('ctrl', 'shift', 's'))
    data = data_snapshot(disk, output, 'paint-data.img', guest)
    for count, name in ((2, 'm36i-resize-restored.png'), (1, 'm36i-resize-undone.png')):
        image = extract(data, ALICE[0], name, output / name)
        assert image.size == saved_size, image.size
        assert image.tobytes() == expected(count), name

    trace = m36i_graphics.trace_snapshot(disk, output, guest)
    failures = [int(tick) for tick in re.findall(
        rf'M36i paint presentation refused {width} {height} (\d+)', trace)]
    assert len(failures) >= 2, trace
    assert all(b - a >= 1_000_000_000 for a, b in zip(failures, failures[1:])), trace
    assert trace.count('M36i paint transport ') == 1 and 'paint retire' not in trace, trace


def exercise_canvas_resize(guest, screen, origin, green):
    x, y = origin
    screen.drag(x + 110, y - 15, 147, 50)
    normal = (37, 65)
    screen.see('paint-moved-for-resize', lambda im: paint_origin(im) == normal)
    x, y = normal
    cx, cy = x + CANVAS[0], y + CANVAS[1]
    original = (70, 90)
    manual = (110, 342)
    screen.click(cx + original[0], cy + original[1])

    screen.drag(x + 642, y + 422, x + 672, y + 486)
    screen.check('manual-resize-adds-canvas', (cx + manual[0], cy + manual[1], WHITE))
    screen.click(cx + manual[0], cy + manual[1])
    screen.move(780, screen.top - 10)
    screen.check('draw-in-manually-expanded-area', (cx + manual[0], cy + manual[1], green))

    max_x, max_y = 5, 29
    max_width = screen.width - 10
    max_height = screen.top - 34
    ax, ay = max_x + CANVAS[0], max_y + CANVAS[1]
    expanded = (max_width - 128, max_height - CANVAS[1] - 8)
    edge = (expanded[0] - 12, expanded[1] - 12)
    screen.click(x + 670 - 51, y - 13)
    screen.check('maximize-adds-canvas', (ax + edge[0], ay + edge[1], WHITE),
                 (ax + original[0], ay + original[1], green),
                 (ax + manual[0], ay + manual[1], green))
    screen.click(ax + edge[0], ay + edge[1])
    screen.move(780, screen.top - 10)
    screen.check('draw-in-maximized-area', (ax + edge[0], ay + edge[1], green))

    screen.click(max_x + max_width - 51, max_y - 13)
    screen.see('restore-normal-canvas', lambda im: paint_origin(im) == normal
               and pixel(im, cx + manual[0], cy + manual[1]) == green)
    screen.click(x + 670 - 51, y - 13)
    screen.check('restore-keeps-expanded-pixels', (ax + edge[0], ay + edge[1], green))
    screen.chord('ctrl', 's')
    screen.see('expanded-save-field', lambda im: contains(rgb(im, max_x + 6, max_y + 81, 300, 17),
                                                          bytes.fromhex('f2f5f9')))
    type_text(guest, '~/m36i-expanded.png')
    screen.key('ret')
    screen.see('expanded-canvas-saved', lambda im: contains(rgb(im, max_x + 6, max_y + 101, 300, 18),
                                                            bytes.fromhex('f2f5f9'))
               and not contains(rgb(im, max_x + 6, max_y + 81, 300, 17), bytes.fromhex('f2f5f9')))
    screen.click(max_x + max_width - 51, max_y - 13)
    screen.see('restore-after-save', lambda im: paint_origin(im) == normal)
    return expanded, (original, manual, edge)


def exercise(guest, screen, disk, output):
    launch_program(screen, PAINT, 'paint-in-programs')
    im = screen.see('blank', paint_origin)
    x, y = paint_origin(im)
    cx, cy = x + CANVAS[0], y + CANVAS[1]

    def check(name, *points):
        screen.move(screen.width - 12, screen.top - 10)
        return screen.check(name, *((cx + a, cy + b, c) for a, b, c in points))

    def drag(start, end):
        screen.drag(cx + start[0], cy + start[1], cx + end[0], cy + end[1])

    def tool(index):
        screen.click(x + 555 + index % 2 * 52, y + 142 + index // 2 * 30)

    def color(index):
        screen.click(x + 20 + index * 30, y + 66)

    def field(path, shortcut):
        screen.chord(*shortcut)
        screen.see('path-entry-ready', lambda im: contains(rgb(im, x + 6, y + 81, 580, 17),
                                                          bytes.fromhex('f2f5f9')))
        type_text(guest, path)
        screen.key('ret')

    color(1)
    drag((20, 25), (130, 25))
    color(2)
    drag((20, 65), (130, 65))
    check('colored-strokes', (70, 25, RED), (70, 65, BLUE))
    tool(1)
    drag((60, 25), (80, 25))
    check('erased', (70, 25, WHITE))
    screen.chord('ctrl', 'z')
    check('erasure-undone', (70, 25, RED))

    tool(2)
    drag((190, 80), (221, 80))
    tool(3)
    for _ in range(2):
        screen.click(x + 620, y + 254)
    screen.move(cx + 260, cy + 30)
    mouse(guest, button(True))
    screen.check('rectangle-first-press', (cx + 258, cy + 30, BLUE))
    screen.move(cx + 410, cy + 125)
    screen.check('rectangle-first-drag-preview', (cx + 335, cy + 28, BLUE),
                 (cx + 335, cy + 27, WHITE))
    mouse(guest, button(False))
    outlines = check('outlines', (190, 49, BLUE), (221, 80, BLUE),
                     (260, 50, BLUE), (410, 100, BLUE), (300, 87, WHITE),
                     (335, 28, BLUE), (335, 27, WHITE))

    def label(text):
        tool(4)
        screen.click(cx + 275, cy + 57)
        type_text(guest, text)
        screen.key('ret')
        screen.move(screen.width - 12, screen.top - 10)

    def text_pixels(im):
        return rgb(im, cx + 270, cy + 50, 120, 35)

    label('First label')
    first = text_pixels(screen.see('first-label', lambda im: contains(text_pixels(im), BLUE)))
    screen.chord('ctrl', 'z')
    screen.see('label-undone', lambda im: text_pixels(im) == text_pixels(outlines))
    screen.click(cx + 275, cy + 52)
    type_text(guest, 'Draft')
    screen.move(screen.width - 12, screen.top - 10)
    screen.see('live-text-before-confirmation', lambda im: contains(text_pixels(im), BLUE))
    screen.key('esc')
    screen.see('esc-removes-live-text', lambda im: text_pixels(im) == text_pixels(outlines))

    screen.click(cx + 275, cy + 52)
    type_text(guest, 'Paint 36i')
    screen.move(screen.width - 12, screen.top - 10)
    preview = text_pixels(screen.see('replacement-label', lambda im: contains(text_pixels(im), BLUE)
                                    and text_pixels(im) != first))
    screen.click(x + 580, y + 252)  # Choose another face while editing.
    screen.move(screen.width - 12, screen.top - 10)
    face = text_pixels(screen.see('font-live-preview', lambda im: contains(text_pixels(im), BLUE)
                                 and text_pixels(im) != preview))
    screen.click(x + 620, y + 280)  # Increase the label size.
    screen.move(screen.width - 12, screen.top - 10)
    screen.see('size-live-preview', lambda im: contains(text_pixels(im), BLUE)
               and text_pixels(im) != face)
    screen.chord('shift', 'ret')
    type_text(guest, 'Second line')
    live_second = lambda im: rgb(im, cx + 275, cy + 88, 110, 30)
    screen.see('second-line-live', lambda im: contains(live_second(im), BLUE))
    screen.key('ret')
    screen.see('multiline-confirmed', lambda im: contains(live_second(im), BLUE))

    status = lambda im: rgb(im, x + 6, y + 81, 580, 38)
    prompt = lambda im: rgb(im, x + 6, y + 81, 580, 17)
    def finished(im):
        return contains(status(im), bytes.fromhex('f2f5f9')) and not any(
            prompt(im)[i:i+3] != WORKSPACE for i in range(0, len(prompt(im)), 3))

    field('/etc/m36i-denied.png', ('ctrl', 's'))
    screen.see('denied-save', lambda im: contains(status(im), ALERT))
    screen.chord('ctrl', 'a')
    type_text(guest, '~/m36i-first.png')
    screen.key('ret')
    screen.see('first-saved', finished)
    field('~/m36i-first.png', ('ctrl', 'o'))
    screen.see('open-confirmed', finished)
    check('reopened', (70, 25, RED), (190, 49, BLUE), (410, 100, BLUE))
    tool(0)
    drag((40, 180), (150, 180))
    check('extra-stroke', (85, 180, BLUE))
    field('~/m36i-second.png', ('ctrl', 'shift', 's'))
    screen.see('second-saved', finished)
    color(3)
    drag((170, 185), (207, 185))
    green = bytes.fromhex('138c46')
    check('regular-save-edit', (200, 185, green))
    screen.chord('ctrl', 's')
    screen.see('regular-save-finished', finished)

    # File New uses a real owned dialog even on the just-saved canvas.
    dialog_x, dialog_y = x + (640 - 398) // 2, y + (420 - 116) // 2
    dialog = lambda im: pixel(im, dialog_x + 305, dialog_y + 84) == bytes.fromhex('346aa7')
    screen.chord('alt', 'f')
    screen.key('ret')
    screen.see('new-owned-dialog', lambda im: dialog(im)
               and pixel(im, x + 54, y + 29) == WORKSPACE
               and all(pixel(im, dialog_x + offset, dialog_y - 11)
                       == pixel(im, dialog_x + 250, dialog_y - 11)
                       for offset in (315, 347, 379)))
    screen.click(dialog_x + 379, dialog_y - 11)
    screen.see('new-title-has-no-close-control', dialog)
    screen.click(dialog_x + 325, dialog_y + 92)
    screen.see('new-cancelled', lambda im: paint_origin(im) == (x, y)
               and pixel(im, cx + 200, cy + 185) == green)
    screen.chord('ctrl', 'n')
    screen.see('new-dialog-reopened', dialog)
    screen.key('esc')
    screen.see('new-escape-keeps-drawing', lambda im: paint_origin(im) == (x, y)
               and pixel(im, cx + 200, cy + 185) == green)
    screen.chord('ctrl', 'n')
    screen.see('new-dialog-for-discard', dialog)
    screen.click(dialog_x + 231, dialog_y + 92)
    check('new-discard-confirmed', (200, 185, WHITE), (70, 25, WHITE))
    expanded, marks = exercise_canvas_resize(guest, screen, (x, y), green)
    screen.chord('alt', 'f4')
    screen.see('paint-closed', lambda im: paint_origin(im) is None)

    # Search exercises the separate launch route.
    row = screen.search('image viewer', VIEWER, 'image-viewer-search')
    screen.click(263, row + 12)
    viewer = Viewer(screen)
    w, h = viewer.width, viewer.height - 100
    fitted_width = 624 * h // 330
    left = (w - fitted_width) // 2
    for name, extra in (('m36i-first.png', WHITE), ('m36i-second.png', BLUE)):
        viewer.open(guest, name, shortcut=True)
        viewer.see(f'viewer-{name}', lambda im: all(
            viewer.local(im, left + px * fitted_width // 624, 58 + py * h // 330) == tint
            for px, py, tint in ((70, 25, RED), (70, 65, BLUE), (85, 180, extra))))

    data = data_snapshot(disk, output, 'paint-data.img', guest)
    first, second = (extract(data, ALICE[0], name, output / name)
                     for name in ('m36i-first.png', 'm36i-second.png'))
    enlarged = extract(data, ALICE[0], 'm36i-expanded.png', output / 'm36i-expanded.png')
    assert enlarged.size == expanded
    assert all(enlarged.getpixel(at) == tuple(green) for at in marks)
    assert first.size == second.size == (624, 330)
    assert first.getpixel((70, 25)) == tuple(RED)
    assert first.getpixel((70, 65)) == tuple(BLUE)
    assert first.getpixel((190, 49)) == tuple(BLUE)
    assert first.getpixel((410, 100)) == tuple(BLUE)
    assert first.getpixel((85, 180)) == tuple(WHITE)
    assert second.getpixel((85, 180)) == tuple(BLUE)
    assert second.getpixel((200, 185)) == tuple(green)
    assert first.crop((0, 0, 624, 177)).tobytes() == second.crop((0, 0, 624, 177)).tobytes()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--case', choices=('paint', 'reject', 'reject-configured', 'spare', 'stale-configure', 'legacy-resize', 'renderer-retirement', 'writer-revocation', 'session-retirement', 'lost', 'lost-close', 'interrupt', 'timing', 'comparison',
                                          'resize-alloc'),
                        default='paint')
    parser.add_argument('--firmware', action='store_true')
    parser.add_argument('--version-label', default='Milestone 36i')
    parser.add_argument('--comparison-path', choices=('copied', 'staging', 'direct'))
    parser.add_argument('--expect-shared', choices=('staging', 'direct'))
    parser.add_argument('--expect-copied', action='store_true', help='assert ordinary copied negotiation')
    parser.add_argument('--expect-recovery-refusal', action='store_true',
                        help='assert two allocation refusals before the replacement publishes')
    parser.add_argument('--expect-admission-refusal', action='store_true',
                        help='assert bulk and ordinary replacement admission refusals and retry delay')
    parser.add_argument('--expect-send-refusal', action='store_true',
                        help='assert replacement OPEN and full-upload staging refusals and backoff')
    args = parser.parse_args()
    if (args.case == 'comparison') != (args.comparison_path is not None):
        parser.error('--comparison-path is required exactly for --case comparison')
    if any((args.expect_recovery_refusal, args.expect_admission_refusal,
            args.expect_send_refusal)) and args.case not in ('lost', 'lost-close'):
        parser.error('refusal checks require --case lost or lost-close')
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    if args.comparison_path:
        m36i_graphics.seed_comparison(disk, output)
    vm = (m36i_graphics.firmware_guest(disk, output, args.accel) if args.firmware
          else boot(disk, output, 'desktop', args.accel))
    with vm as guest:
        guest.wait('SPLASH input window open', timeout=60)
        label_pixels(guest.capture('version', display=0), args.version_label, 181)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        if args.case == 'paint':
            exercise(guest, screen, disk, output)
        elif args.case == 'resize-alloc':
            resize_allocation_refusal(guest, screen, disk, output)
        else:
            m36i_graphics.exercise(screen, disk, output, args.case, args.firmware,
                                   args.expect_recovery_refusal, args.expect_admission_refusal,
                                   args.expect_send_refusal, args.comparison_path)
        if args.expect_shared:
            marker = {
                'staging': 'M36j shared staging published',
                'direct': 'M36j direct shared surface published',
            }[args.expect_shared]
            assert guest.text().count(marker) >= 2, guest.text()
            assert 'M36j shared release delivered' in guest.text(), guest.text()
        if args.expect_copied:
            trace = m36i_graphics.trace_snapshot(disk, output, guest)
            assert 'M36i paint transport copied' in trace, trace
    print(f'{args.accel}: M36i {args.case} passed.')


if __name__ == '__main__':
    main()
