"""Run the Stickers editor in a disposable installed Gultall guest."""
import argparse
from pathlib import Path
import time

from PIL import Image

from m36_launcher import launcher
from gultall import ROOT
from qualify_m11c import Guest
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import opaque_points
from qualify_m36a import ALICE, close_welcome
from qualify_m39a import output_data, read_file
from qualify_m39b import locate
from qualify_m40e import picker_name


def exercise(guest, disk, output):
    sign_in(guest, *ALICE, 1001, 1)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    row = screen.search('terminal', opaque_points(ROOT / 'config/icons/terminal.png'))
    screen.click(268, row + 12)
    screen.see('terminal', lambda im: bytes(300) in im[2])
    time.sleep(.5)
    type_text(guest, 'mkdir ~/Stickers ~/Stickers/Zoo\n')
    type_text(guest, 'cp /usr/share/stickers/Animals/bear.png ~/Stickers/Zoo/bear.png\n')
    type_text(guest, 'write ~/Stickers/Zoo/broken.png bad\n')
    type_text(guest, 'exit\n')
    time.sleep(.5)
    row = screen.search('stickers', opaque_points(ROOT / 'config/icons/stickers.png'))
    screen.click(268, row + 12)
    bar = bytes.fromhex('425475') * 752
    w, _, data = screen.see('blank', lambda im: bar in im[2])
    y, x = divmod(data.index(bar) // 3, w)
    y -= 24

    def click(u, v):
        screen.click(x + u, y + v)

    # Cycle through sky and snow, then choose the road.
    click(650, 467)
    click(710, 467)
    click(580, 467)
    click(46, 180)
    click(337, 194)
    click(420, 53)
    click(515, 53)
    screen.drag(x + 140, y + 180, x + 400, y + 380)
    screen.drag(x + 400, y + 380, x + 473, y + 375)
    screen.key('right')
    click(610, 53)
    click(140, 53)
    screen.drag(x + 46, y + 280, x + 290, y + 370)
    click(235, 53)
    click(46, 467)
    type_text(guest, 'Eric')
    screen.key('ret')
    click(490, 165)
    click(420, 53)
    click(420, 53)
    click(17, 106)
    click(375, 269)
    click(16, 467)
    screen.drag(x + 140, y + 180, x + 475, y + 301)
    click(17, 106)
    click(17, 106)
    screen.drag(x + 46, y + 180, x + 624, y + 278)
    click(17, 106)
    click(375, 269)
    # Copy the enlarged, flipped airplane and drag the pasted copy away.
    click(337, 194)
    screen.chord('ctrl', 'c')
    screen.chord('ctrl', 'v')
    screen.drag(x + 351, y + 208, x + 400, y + 300)
    time.sleep(.4)
    guest.capture('picture', display=1)
    click(624, 278)
    click(700, 53)
    picker = locate(screen, (x, y), (752, 490), 'save')
    picker_name(screen, picker, '~/picture')
    time.sleep(1)
    guest.capture('saved', display=1)
    snapshot = output_data(disk, output, guest, 'saved')
    path = output / 'picture.png'
    path.write_bytes(read_file(snapshot, '/home/alice/picture.png'))
    with Image.open(path) as image:
        assert image.size == (960, 600)
        assert image.getpixel((5, 446))[:3] == (73, 84, 105)

        def count(box, color):
            return dict((rgb, n) for n, rgb in image.crop(box).getcolors(100000)).get(color, 0)

        assert count((110, 60, 370, 270), (255, 72, 94)) > 500  # airplane
        assert count((250, 285, 445, 425), (255, 72, 94)) > 500  # pasted airplane
        assert count((400, 440, 570, 555), (255, 72, 94)) > 500  # car after Undo
        assert count((390, 40, 650, 190), (220, 37, 68)) > 300  # typed caption
        assert count((420, 325, 555, 395), (38, 48, 79)) > 80  # word sticker
        assert count((660, 230, 850, 420), (191, 119, 69)) > 500  # personal bear
        assert count((0, 0, 960, 600), (22, 133, 234)) == 0  # selection
    click(475, 375)
    screen.key('left')
    screen.chord('ctrl', 'n')
    locate(screen, (x, y), (752, 490), 'discard', (448, 112))
    screen.key('esc')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    with Guest(4, 'stickers', root=output, graphics=True, system_image=disk,
               ram=1024, debug_exit=False, accel='kvm', graphics_size=(800, 600)) as guest:
        try:
            exercise(guest, disk, output)
        finally:
            guest.capture('final', display=1)


if __name__ == '__main__':
    main()
