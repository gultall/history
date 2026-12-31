#!/usr/bin/env python3
"""Exercise owner-managed automatic login and installed sign-in repair."""

import argparse
from pathlib import Path
import shutil
import subprocess

from disk_layout import extract_partition
from qualify_m11c import Guest
from qualify_m19b import A, PROMPT, type_text
from qualify_m19c import GRAY, bar
from qualify_m25b import shell_observer
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m31b import Console
from qualify_m32a_greeter import credentials, logout, rejected, terminal, wait_screen
from qualify_m32a_power import DESKTOP, GREETER, boot, expect_reset, select


def graphical_shell(guest, username):
    screen = terminal(guest, username)
    type_text(guest, 'cd /\nclear\n')
    screen.see('clear-for-settings', lambda im: bar(im, A, len(PROMPT), 1, GRAY))
    return screen, shell_observer(guest, screen)


def automatic_login(output, args):
    owner, other = FIXTURE_ACCOUNTS
    with boot(output, 'settings', args) as guest:
        guest.wait(GREETER)
        credentials(guest, *other)
        guest.wait(DESKTOP)
        screen, expect = graphical_shell(guest, other[0])
        expect('nonowner-denied', 'automatic-login set alice', 'error -13')
        expect('repair-denied', 'repair-sign-in', 'error -13')
        logout(screen)
        guest.wait(GREETER, count=2)
        credentials(guest, *owner)
        guest.wait(DESKTOP, count=2)
        screen, expect = graphical_shell(guest, owner[0])
        expect('owner-remount-denied', 'remount-root', 'error -13')
        expect('unknown-account-denied', 'automatic-login set absent', 'error -2')
        expect('owner-enabled', 'automatic-login set alice', 'Sign-in settings updated.')
        assert 'init: automatic login admitted' not in guest.text()
        select(screen, 'reboot')
        expect_reset(guest, DESKTOP, 3)
        guest.wait('init: automatic login admitted account=1001')
        logout(terminal(guest, other[0]))
        guest.wait(GREETER, count=3)
        credentials(guest, *owner)
        guest.wait(DESKTOP, count=4)
        screen, expect = graphical_shell(guest, owner[0])
        expect('owner-disabled', 'automatic-login off', 'Sign-in settings updated.')
        select(screen, 'reboot')
        expect_reset(guest, GREETER, 4)
        assert guest.text().count('init: automatic login admitted') == 1
    print('installed owner can enable and disable automatic login; nonowner denied', flush=True)


def fixture(data, folder, files):
    partition, = [part for part in layout(data).parts if part.name == 'Gultall data']
    ext4 = extract_partition(data, partition, folder / 'data.ext4')
    for path, content in files.items():
        source = folder / Path(path).name
        source.write_text(content)
        subprocess.run(['debugfs', '-w', '-R', f'rm {path}', ext4], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        process = subprocess.run(['debugfs', '-w', '-R', f'write "{source}" {path}', ext4],
                                 check=True, capture_output=True, text=True)
        assert 'Allocated inode:' in process.stdout, process
    with data.open('r+b') as disk, ext4.open('rb') as source:
        disk.seek(partition.first * 512)
        shutil.copyfileobj(source, disk)


def maintenance(output, args):
    folder = output / 'repair'
    folder.mkdir()
    system, data = folder / 'boot.img', folder / 'data.img'
    shutil.copyfile(args.system, system)
    shutil.copyfile(args.data, data)
    fixture(data, folder, {'/etc/greeter.jsonc': '{"version":1,"device":"/dev/graphics-ffffff"}\n'})
    with Guest(4, 'guest', root=folder, system_image=system, data_image=data, graphics=True,
               ps2=True, accel=args.accel, ram=1024, debug_exit=False, allow_reboot=True) as guest:
        guest.wait('init: local maintenance shell active', timeout=60)
        guest.wait(PROMPT)
        assert GREETER not in guest.text()
        assert guest.text().count('init: desktop greeter launch failed') == 3
        console = Console(guest)
        console.command('printenv USER', '\nmaintenance\n')
        console.command('pwd', '\n/\n')
        console.command('cat /data/state/accounts', 'error -13')
        console.command('automatic-login off', 'error -13')
        console.command('remount-root', 'error -13')
        console.command('reboot', 'error -13')
        console.command('repair-sign-in', 'Sign-in settings updated.')
        # An operator resets the workstation after the maintenance command returns.
        guest.qmp('system_reset')
        guest.wait(GREETER, timeout=60)
        credentials(guest, *FIXTURE_ACCOUNTS[0])
        guest.wait(DESKTOP)
        assert guest.text().count('init: local maintenance shell active') == 1
    print('maintenance repaired the protected override and the next boot signed in', flush=True)


def ineligible(output, args):
    folder = output / 'ineligible'
    folder.mkdir()
    data = folder / 'data.img'
    shutil.copyfile(args.data, data)
    fixture(data, folder, {'/state/automatic-login.json': '{"version":1,"account_id":1}\n'})
    args = argparse.Namespace(system=args.system, data=data, accel=args.accel)
    with boot(folder, 'guest', args) as guest:
        guest.wait(GREETER)
        assert 'init: automatic login admitted' not in guest.text()
        credentials(guest, *FIXTURE_ACCOUNTS[0])
        guest.wait(DESKTOP)
    print('disabled Administrator selection fell back to manual sign-in', flush=True)


def recovery_boot(output, name, args, files):
    folder = output / name
    folder.mkdir()
    data = folder / 'fixture.img'
    shutil.copyfile(args.data, data)
    fixture(data, folder, files)
    return boot(folder, 'case', argparse.Namespace(system=args.system, data=data, accel=args.accel))


def lost_verification(output, args):
    with recovery_boot(output, 'lost-verifier', args,
                       {'/etc/m32a-verification-test': '\n'}) as guest:
        guest.wait(GREETER)
        credentials(guest, *FIXTURE_ACCOUNTS[0])
        guest.wait('M32a greeter verification in flight')
        guest.wait('M32a retired greeter verification discarded')
        guest.wait(GREETER, count=2)
        assert 'init: manual login admitted' not in guest.text()
        assert 'init: local maintenance shell active' not in guest.text()
        credentials(guest, *FIXTURE_ACCOUNTS[0])
        guest.wait(DESKTOP)
    print('retired greeter could not finish authentication; next greeter owned the input', flush=True)


def desktop_timeout(output, args):
    files = {'/etc/m32a-desktop-stall-test': '\n',
             '/state/automatic-login.json': '{"version":1,"account_id":1001}\n'}
    with recovery_boot(output, 'desktop-timeout', args, files) as guest:
        guest.wait('M32a compositor holding seat before readiness')
        guest.wait('init: desktop readiness timeout')
        guest.wait(GREETER)
        credentials(guest, FIXTURE_ACCOUNTS[0][0], 'invalid')
        wait_screen(guest, 'ready-after-desktop-stall', rejected)
        assert DESKTOP not in guest.text()
        assert 'init: local maintenance shell active' not in guest.text()
        assert guest.text().count('init: automatic login admitted') == 1
    print('a compositor stalled with a seat returned input to the greeter without auto-login retry', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('data', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    cases = {'automatic': automatic_login, 'maintenance': maintenance, 'ineligible': ineligible,
             'lost-verifier': lost_verification, 'desktop-timeout': desktop_timeout}
    parser.add_argument('--case', choices=cases, action='append')
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    for case in args.case or ('automatic', 'maintenance', 'ineligible'):
        cases[case](args.output, args)


if __name__ == '__main__':
    main()
