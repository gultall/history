#!/usr/bin/env python3
"""Observe the firmware framebuffer through the normal Gultall desktop and text fallback."""
import argparse
from pathlib import Path

import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m12c import label_pixels
from qualify_m18a import ACTIVE, DESKTOP, INACTIVE, TIP, Desktop, button, mouse, rel
from qualify_m16 import pixel
from qualify_m19b import A, PROMPT, signature, type_text
from qualify_m19c import BLACK, BRIGHT_GREEN, GRAY, bar, styled


class Ps2Desktop(Desktop):
    def move(self, x, y):
        while (self.x, self.y) != (x, y):
            dx = max(-127, min(127, x - self.x))
            dy = max(-127, min(127, y - self.y))
            mouse(self.guest, rel('x', dx), rel('y', dy), display=self.display)
            self.x += dx
            self.y += dy
            self.check('ps2-pointer', (self.x, self.y, TIP))


def check_terminal_borders(d):
    # Drag outward on each border, then drag the moved border back inward.
    # Sample away from the cursor to verify that scanout tracks each edge.
    for name, x, y, dx, dy, sample_x, sample_y in (
        ('left', 34, 169, -24, 0, 20, 220),
        ('right', 551, 169, 24, 0, 564, 220),
        ('bottom', 200, 327, 0, 24, 290, 342),
        ('top', 200, 38, 0, -24, 290, 23),
    ):
        d.check(f'{name}-before-resize', (sample_x, sample_y, DESKTOP))
        d.drag(x, y, x + dx, y + dy)
        d.see(f'{name}-expanded', lambda im: pixel(im, sample_x, sample_y) != DESKTOP)
        d.drag(x + dx, y + dy, x, y)
        d.check(f'{name}-contracted', (sample_x, sample_y, DESKTOP))


def run(cpus, image, root, ssdt=None, usb=False, diagnostics=False, ps2_pointer=False, version='Milestone 20'):
    options = ("-acpitable", f"file={ssdt}") if ssdt else ()
    devices = () if diagnostics or ps2_pointer else ('virtio-mouse-pci,id=mouse,display=display0',)
    g = Guest(cpus, f'{cpus}-gop', keyboards=0, root=root, image=image, ps2=True,
              extra_devices=devices,
              debug_exit=False, ram=1024, extra_options=options, usb=usb)
    try:
        g.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(g.capture('version', display=0), version, 181)
        if ssdt:
            g.wait('AML ELAN0685 controller=0xa800 address=0x15 speed=400000 '
                   'HID register=0x1 interrupt=17 flags=0x3 gpio=0')
            g.wait('ELAN PCI root window=0x4000000000..0x8000000000')
            failure = 'ELAN trackpad probe omitted: Unsupported at PCI identity or bus speed'
        else:
            failure = 'AML trackpad discovery status=0x5 at find ELAN0685'
        g.wait(failure, count=2 if diagnostics else 1)
        assert g.text().count('ACPI AML tables successfully acquired and loaded') == 1
        if ps2_pointer:
            g.wait('INPUT registered /dev/relmouse-ps2 source=2 variant=00 firmware=00')
        else:
            g.wait('I8042 TrackPoint probe omitted: Unsupported')
        if diagnostics:
            g.wait(PROMPT)
            type_text(g, 'echo m20 diagnostic keyboard ready\n', display=0)
            g.wait(PROMPT, count=2)
            lines = framebuffer_lines(g.capture('trackpad-diagnostic', display=0))
            assert any(failure in line for line in lines)
            assert 'init: default seat keyboards=1' in lines
            assert f'init: default seat pointers={int(ps2_pointer)}' in lines
            assert any('m20 diagnostic keyboard ready' in line for line in lines)
            assert 'init: desktop ready' not in g.text()
            if ps2_pointer:
                mouse(g, rel('x', 10), display=0)
                g.wait('I8042 TrackPoint first packet received')
                for name in ('left', 'right', 'middle'):
                    mouse(g, button(True, name), display=0)
                    g.wait(f'I8042 TrackPoint first {name} press received')
                    mouse(g, button(False, name), display=0)
            print(f'M20 visible pointer diagnostics and text keyboard, {cpus} CPU PASS')
            return
        g.wait('GRAPHICS registered /dev/graphics-firmware')
        g.wait('init: default seat keyboards=1')
        g.wait('init: default seat pointers=1')
        g.wait('init: desktop ready', timeout=60)

        desktop = Ps2Desktop if ps2_pointer else Desktop
        d = desktop(g, display=0)
        b = (93, 121)
        for origin in (A, b):
            d.menu()
            d.click(25, d.app_y(0))
            d.see('terminal-' + str(origin[0]), lambda im: (
                bar(im, origin, len(PROMPT), 2, GRAY)
                and styled(im, origin, 0, 2, BLACK, BRIGHT_GREEN)))
            if origin == A:
                check_terminal_borders(d)
        d.check('focused-second', (43, 45, INACTIVE), (99, 101, ACTIVE))
        if ps2_pointer:
            # The right button focuses an inactive window's exposed title bar.
            d.move(52, 67)
            mouse(g, button(True, 'right'), display=0)
            mouse(g, button(False, 'right'), display=0)
        else:
            d.click(52, 67)
        d.check('focused-first', (43, 45, ACTIVE), (560, 97, INACTIVE))

        d.move(550, 430)
        type_text(g, 'ansidemo controls\n', display=0)
        controls = d.see('ansi-controls', lambda im: (
            bar(im, A, len(PROMPT), 5, GRAY)
            and styled(im, A, 0, 5, BLACK, BRIGHT_GREEN)))
        assert signature(controls, A, 9, 0) != signature(controls, A, 8, 0)
        d.click(560, 97)
        d.see('second-session-intact', lambda im: (
            bar(im, b, len(PROMPT), 2, GRAY)
            and signature(im, b, 0, 2) == signature(controls, A, 0, 5)))

        d.chord('ctrl', 'alt', 'esc')
        g.wait('init: desktop ready', count=2)
        d = desktop(g, display=0)
        d.chord('ctrl', 'alt', 'esc')
        g.wait('init: desktop text routing restored')
        g.wait(PROMPT)
        type_text(g, 'echo m20 text recovered\n', display=0)
        g.wait('m20 text recovered\n', count=2)
        g.wait(PROMPT, count=2)
        assert any('m20 text recovered' in line for line in
                   framebuffer_lines(g.capture('text-restored', display=0)))
        print(f'M20 firmware desktop and text fallback, {cpus} CPU PASS')
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--version', default='Milestone 20')
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'gultall-fixture.img')
    parser.add_argument('--diagnostics', action='store_true', help='check the text-only trackpad diagnostic boot')
    parser.add_argument('--ps2-pointer', action='store_true', help='use AUX with a GULTALL_TRACKPOINT_TESTS=1 image')
    parser.add_argument('--usb', action='store_true', help='boot the image through emulated USB')
    parser.add_argument('--ssdt', type=Path, help='optional compiled M20 trackpad fixture')
    parser.add_argument('--cpus', type=int, choices=(1, 4), default=4)
    parser.add_argument('--root', type=Path, default=gultall.BUILD / 'm20')
    args = parser.parse_args()
    run(args.cpus, args.image.resolve(), args.root.resolve(), args.ssdt, args.usb, args.diagnostics, args.ps2_pointer, args.version)
