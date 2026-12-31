"""Check persisted File Manager ordering on an installed disposable guest."""
import argparse
from pathlib import Path
import subprocess
import time

import disk_layout
from check_framebuffer import read_ppm
from gultall import acl_value
from qualify_desktop034 import launch
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m39a import wait_dialog
from qualify_m39b import active_application, enter
from qualify_m43a import config, decoded
from qualify_m46f import desktop


def fixtures(disk, out):
    part = layout(disk).parts[2]
    data = out / 'fixture.ext4'
    disk_layout.extract_partition(disk, part, data)
    operations = []
    for path, size, epoch in [('sorted', None, 1700000000), ('sorted/blue', None, 1700000500),
                              ('sorted/ant', 8200, 1700000200), ('sorted/cactus', 4, 1700000300),
                              ('sorted/dune', 22000, 1700000100)]:
        if size is None:
            operations.append('mkdir /' + path)
        else:
            name = Path(path).name
            (out / name).write_bytes(b'x' * size)
            operations.append(f'write {name} /{path}')
        acl = Path(path).name + '.acl'
        (out / acl).write_bytes(acl_value(size is None, 0o755 if size is None else 0o644))
        operations.extend([f'ea_set -f {acl} /{path} trusted.gultall.acl',
                           f'set_inode_field /{path} mtime @{epoch}'])
    subprocess.run(['debugfs', '-w', '-f', '-', data], cwd=out, check=True,
                   input='\n'.join(operations) + '\n', text=True)
    replace_partition(disk, part, data)


def exercise(guest, disk, out):
    size = (704, 424)

    def open_folder(index):
        sign_in(guest, 'user', 'password', 1000, index)
        screen = desktop(guest)
        launch(screen, 'file manager')
        x, y = active_application(screen, size, f'folder-{index}')
        screen.move(13, 521)
        screen.chord('ctrl', 'l')
        enter(screen, '/data/sorted')
        time.sleep(.9)
        return screen, x, y

    screen, x, y = open_folder(1)

    def names(im, grid):
        for i in range(4):
            if grid:
                name = region(im, x + 142 + 106 * i, y + 182, 100, 18)
            else:
                name = region(im, x + 180, y + 127 + 35 * i, 95, 35)
            yield bytes(red > 135 for red in name[::3])

    def capture(label):
        return read_ppm(guest.capture(label, display=1))

    # Learn the four guest-rendered labels in the default order.
    samples = {}
    for grid in (False, True):
        if grid:
            screen.chord('ctrl', '2')
            time.sleep(.6)
        samples[grid] = dict(zip('bacd', names(capture(f'default-{grid}'), grid)))
        assert len(set(samples[grid].values())) == 4

    def matches(im, grid, expected):
        for image, letter in zip(names(im, grid), expected):
            reference = samples[grid][letter]
            if sum(a != b for a, b in zip(image, reference)) > 15:
                return False
        return True

    screen.chord('ctrl', '1')
    screen.chord('ctrl', 't')
    time.sleep(.8)
    folders = True

    def settings(key, descending, grouped, grid):
        nonlocal folders
        screen.chord('ctrl', 'comma')
        a, b = wait_dialog(screen, (x, y), size, (380, 402), 'settings')
        screen.click(a + (246 if grid else 70), b + 70)
        if grouped != folders:
            screen.click(a + 29, b + 183)
            folders = grouped
        screen.click(a + 66 + 114 * key, b + 242)
        screen.click(a + (246 if descending else 70), b + 285)
        time.sleep(.2)
        guest.capture(f'draft-{key}-{grouped}-{descending}', display=1)
        screen.click(a + 210, b + 371)
        screen.move(13, 518)

    for grouped in (True, False):
        for key, ascending in enumerate(('abcd', 'bcad', 'dacb')):
            for descending in (False, True):
                order = ascending[::-1] if descending else ascending
                if grouped:
                    order = 'b' + order.replace('b', '')
                settings(key, descending, grouped, False)
                screen.see('list-' + order, lambda im: matches(im, False, order))
                screen.chord('ctrl', '2')
                screen.see('grid-' + order, lambda im: matches(im, True, order))
    config(guest, disk, out, 'user', 'file-manager', lambda raw:
           decoded(raw).get('sort_key') == 'date' and decoded(raw).get('descending')
           and decoded(raw).get('folders_first') is False)
    screen.chord('ctrl', 'pgup')
    screen.see('other-tab', lambda im: matches(im, True, 'bcad'))
    screen.chord('ctrl', '1')
    screen.see('other-list', lambda im: matches(im, False, 'bcad'))
    screen.key('f5')
    time.sleep(.7)
    screen.see('refreshed', lambda im: matches(im, False, 'bcad'))
    screen.click(x + 248, y + 212)
    settings(0, False, False, False)
    screen.see('remapped', lambda im: matches(im, False, 'abcd')
               and pixel(im, x + 340, y + 144) == bytes.fromhex('22549b'))
    screen.chord('ctrl', '2')
    time.sleep(.5)
    screen.drag(x + 192, y + 149, x + 300, y + 278)
    screen.move(13, 518)
    time.sleep(.6)
    placed = region(capture('manual'), x + 274, y + 262, 44, 28)
    assert len(set(placed)) > 8
    settings(2, True, False, True)
    time.sleep(.8)
    screen.see('manual-after', lambda im: region(im, x + 274, y + 262, 44, 28) == placed)
    time.sleep(.6)
    screen.menu()
    screen.click(70, 532)
    screen.see('logout', lambda im: pixel(im, 236, 164) == bytes.fromhex('1e4d99'))
    screen.key('down')
    screen.key('ret')
    screen, x, y = open_folder(2)
    screen.see('signed-in', lambda im: matches(im, True, 'bcad'))
    screen.chord('ctrl', 't')
    screen.see('new-tab', lambda im: matches(im, True, 'bcad'))
    screen.chord('ctrl', '1')
    screen.see('new-list', lambda im: matches(im, False, 'bcad'))
    print('File Manager sort and persistence passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.image.resolve(), args.image.resolve(), output, installed_mode=True)
    fixtures(disk, output)
    with boot(disk, output, 'guest', args.accel) as machine:
        exercise(machine, disk, output)
