#!/usr/bin/env python3
"""Exercise machine timezone rules in an installed M43c guest."""
import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import shutil
import subprocess

from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32b import region
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m32a_power import expect_reset
from qualify_m33 import GREETER, sign_in
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import output_data, read_file, wait_dialog, wait_file
from qualify_m40b_clock_settings import authorize, click, date_fields, open_settings, settings_origin
from qualify_m40b_status import choose
from qualify_m43a import APPS, BLUE, FACE, INSET, OWNER, PEER, search, terminal_ready
from qualify_m43b import applet

SUMMER = "2026-07-15T12:00:00"


def boot(disk, output, name, accel, *, base=SUMMER):
    return Guest(4, name, root=output, graphics=True, system_image=disk, ram=1024,
                 debug_exit=False, accel=accel, graphics_size=(800, 600), allow_reboot=True,
                 extra_options=('-no-shutdown', '-rtc', f'base={base},clock=host'))


def desktop(guest, account, count):
    sign_in(guest, *account, 1000 if account == OWNER else 1001, count)
    screen = launcher(guest)
    close_welcome(guest, screen, f'{account[0]}-welcome-{count}')
    return screen


def zone_visible(image, origin):
    x, y = origin
    return pixel(image, x + 17, y + 48) == INSET and pixel(image, x + 17, y + 237) == INSET


def select(screen, origin, query, zone):
    click(screen, origin, 274, 21)
    screen.see(f'zone-tab-{query}', lambda im: zone_visible(im, origin))
    click(screen, origin, 100, 69)
    type_text(screen.guest, query)
    x, y = origin
    screen.see(f'search-{query}', lambda im:
               pixel(im, x + 27, y + 91) == FACE and pixel(im, x + 27, y + 110) == INSET)
    click(screen, origin, 120, 96)
    return screen.see(f'preview-{zone.replace("/", "-")}', lambda im:
                      pixel(im, x + 26, y + 90) == BLUE and
                      max(region(im, x + 309, y + 242, 190, 16)[::3]) > 200)


SETTINGS_SIZE = (528, 366)
ERROR_SIZE = (448, 156)


def has_error_icon(image, dialog):
    r, g, b = pixel(image, dialog[0] + 36, dialog[1] + 20)
    return r > 200 and g < 120 and b < 120


def dismiss_error(screen, origin, how, label):
    dialog = wait_dialog(screen, origin, SETTINGS_SIZE, ERROR_SIZE, label)
    screen.see(f'{label}-icon', lambda im: has_error_icon(im, dialog))
    if how == 'pointer':
        click(screen, dialog, 224, 131)
    elif how == 'esc':
        screen.key('esc')
    else:
        screen.key('ret')


def apply_zone(screen, origin, password, *, close=False, expect_error=None, via_enter=False):
    if via_enter:
        screen.key('ret')
    else:
        click(screen, origin, 309 if close else 474, 337)
    x, y = origin
    screen.see('zone-authorization', lambda im: pixel(im, x + 75, y + 175) == BLUE)
    type_text(screen.guest, password + '\n')
    if expect_error is not None:
        dismiss_error(screen, origin, expect_error, f'zone-error-{expect_error}')
        # Verify focus returned to Apply and staged selection survived.
        screen.see('zone-error-dismissed', lambda im: zone_visible(im, origin)
                   and pixel(im, x + 356, y + 330) == BLUE
                   and pixel(im, x + 26, y + 90) == BLUE)
    elif close:
        screen.see('zone-saved-and-closed', lambda im:
                   pixel(im, x + 9, y + 38) != bytes.fromhex('1b2431'))
    else:
        screen.see('zone-authorization-return', lambda im: zone_visible(im, origin))


def durable_data(disk, output, guest, name):
    # Rename can be committed in the JBD2 log before its home block is
    # checkpointed. Replay a paused copy, never the running guest disk.
    snapshot = output_data(disk, output, guest, name)
    result = subprocess.run(['e2fsck', '-p', '-E', 'journal_only', snapshot], capture_output=True)
    assert result.returncode in (0, 1), result.stderr
    return snapshot


def config(disk, output, guest):
    return read_file(durable_data(disk, output, guest, 'timezone'),
                     '/etc/timezone.jsonc', missing_ok=True)


def sample(guest, screen, disk, output, account, label, zone, offset, *, fallback=False):
    search(screen, 'terminal')
    terminal_ready(screen, label + '-terminal')
    command(guest, f'now > ~/{label}-now 2> ~/{label}-diagnostic && '
            f'cat /sys/uptime_ns > ~/{label}-uptime && '
            f'fetch > ~/{label}-fetch && cat /sys/summary > ~/{label}-summary && '
            f'write ~/{label}-ready ready')
    home = f'/home/{account[0]}'
    data = wait_file(guest, disk, output, f'{home}/{label}-ready', b'ready')
    now = read_file(data, f'{home}/{label}-now').decode()
    diagnostics = read_file(data, f'{home}/{label}-diagnostic')
    for entry in ('fetch', 'summary'):
        assert b'0.43.3' in read_file(data, f'{home}/{label}-{entry}'), entry
    assert f'({zone} UTC{offset})' in now, now
    assert (b'invalid system timezone' in diagnostics) == fallback, diagnostics
    (output / f'{label}.txt').write_text(now + diagnostics.decode())
    uptime = json.loads(read_file(data, f'{home}/{label}-uptime'))['uptime_ns']
    wall = datetime.fromisoformat(now[:19] + offset).astimezone(timezone.utc)
    screen.chord('alt', 'f4')
    return uptime, wall


def set_clock(guest, screen, values, expected, *, occurrence=None):
    origin = open_settings(screen)
    date_fields(screen, origin, values)
    click(screen, origin, 474, 337)
    if occurrence is not None:
        x, y = origin
        screen.see(f'fold-{occurrence}', lambda im: pixel(im, x + 44, y + 140) == BLUE)
        click(screen, origin, 100 if occurrence == 'standard' else 320, 150)
    authorize(screen, origin, OWNER[1])
    guest.wait(f'WALL_CLOCK UTC set seconds={expected} source=CMOS')
    screen.chord('alt', 'f4')


def main_checks(system, enrolled, output, accel):
    output.mkdir()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'timezone', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 43c', 181)
        screen = desktop(guest, PEER, 1)
        origin = open_settings(screen)
        click(screen, origin, 155, 21)
        x, y = origin
        original = screen.see('personal-clock-tab', lambda im: pixel(im, x + 15, y + 260) == INSET)
        click(screen, origin, 94, 91)
        click(screen, origin, 474, 337)
        screen.see('personal-clock-saved', lambda im:
                   region(im, x + 20, y + 304, 450, 15) != region(original, x + 20, y + 304, 450, 15))
        before = read_file(durable_data(disk, output, guest, 'preferences'),
                           f'/home/{PEER[0]}/etc/clock.jsonc')
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        apply_zone(screen, origin, PEER[1], expect_error='pointer')
        assert config(disk, output, guest) is None
        click(screen, origin, 390, 337)
        choose(screen, 1)
        guest.wait(GREETER, count=2)

        screen = desktop(guest, OWNER, 2)
        uptime1, wall1 = sample(guest, screen, disk, output, OWNER, 'denver-summer',
                                'America/Denver', '-06:00')
        origin = applet(screen, 3, *APPS[3])
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        click(screen, origin, 390, 337)
        assert config(disk, output, guest) is None
        screen.chord('alt', 'f4')  # Control Panel stays open behind its applet.

        origin = open_settings(screen)
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        apply_zone(screen, origin, 'wrong password', expect_error='keyboard')
        assert config(disk, output, guest) is None
        apply_zone(screen, origin, OWNER[1], via_enter=True)
        click(screen, origin, 309, 337)
        screen.see('zone-closed-after-retry', lambda im:
                   pixel(im, origin[0] + 9, origin[1] + 38) != bytes.fromhex('1b2431'))
        assert json.loads(config(disk, output, guest))['zone'] == 'America/Phoenix'
        assert 'WALL_CLOCK UTC set' not in guest.text()
        uptime2, wall2 = sample(guest, screen, disk, output, OWNER, 'phoenix-summer',
                                'America/Phoenix', '-07:00')
        elapsed = (wall2 - wall1).total_seconds()
        assert 0 < elapsed < 120 and uptime2 > uptime1, (wall1, wall2, uptime1, uptime2)
        assert abs((uptime2 - uptime1) / 1e9 - elapsed) < 5
        (output / 'continuity.json').write_text(json.dumps({
            'utc_before': wall1.isoformat(), 'utc_after': wall2.isoformat(),
            'uptime_ns_before': uptime1, 'uptime_ns_after': uptime2,
        }, indent=2))

        choose(screen, 3)
        expect_reset(guest, GREETER, 3)
        boot_samples = [int(x) for x in re.findall(r'WALL_CLOCK UTC seconds=(\d+) source=CMOS', guest.text())]
        assert len(boot_samples) == 2
        assert 0 <= boot_samples[-1] - wall2.timestamp() < 120, boot_samples
        screen = desktop(guest, PEER, 3)
        sample(guest, screen, disk, output, PEER, 'phoenix-after-reboot',
               'America/Phoenix', '-07:00')
        after = read_file(durable_data(disk, output, guest, 'preferences'),
                          f'/home/{PEER[0]}/etc/clock.jsonc')
        assert before == after



def winter_checks(system, enrolled, output, accel):
    output.mkdir()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'winter', accel, base='2026-01-15T12:00:00') as guest:
        screen = desktop(guest, OWNER, 1)
        sample(guest, screen, disk, output, OWNER, 'denver-winter', 'America/Denver', '-07:00')
        origin = open_settings(screen)
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        apply_zone(screen, origin, OWNER[1], close=True)
        sample(guest, screen, disk, output, OWNER, 'phoenix-winter', 'America/Phoenix', '-07:00')
        assert 'WALL_CLOCK UTC set' not in guest.text()


def transition_checks(system, enrolled, output, accel):
    output.mkdir()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'transitions', accel) as guest:
        screen = desktop(guest, OWNER, 1)
        origin = open_settings(screen)
        date_fields(screen, origin, (2026, 3, 8, 2, 30, 0))
        click(screen, origin, 474, 337)
        screen.see('denver-gap', lambda im: settings_origin(im) == origin and
                   max(region(im, origin[0] + 20, origin[1] + 304, 450, 15)[::3]) > 130)
        assert 'WALL_CLOCK UTC set' not in guest.text()
        screen.chord('alt', 'f4')
        fold = (2026, 11, 1, 1, 30, 0)
        set_clock(guest, screen, fold, 1793518200, occurrence='daylight')
        set_clock(guest, screen, fold, 1793521800, occurrence='standard')
        origin = open_settings(screen)
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        apply_zone(screen, origin, OWNER[1], close=True)
        set_clock(guest, screen, (2026, 3, 8, 2, 30, 0), 1772962200)
        sample(guest, screen, disk, output, OWNER, 'phoenix-march', 'America/Phoenix', '-07:00')


def custom_checks(system, enrolled, output, accel):
    output.mkdir()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    data = output / 'enrolled.img'
    config_file = output / 'timezone.jsonc'
    config_file.write_text('// Local rules\n{"database":"/data/etc/zoneinfo","zone":"Unknown/Zone"}\n')
    zone = Path(__file__).resolve().parents[1] / 'build/tzdb/America/Phoenix'
    for edit in (
        'mkdir /etc/zoneinfo', 'mkdir /etc/zoneinfo/Local',
        f'write "{zone}" /etc/zoneinfo/Local/Fixed',
        f'write "{config_file.resolve()}" /etc/timezone.jsonc',
    ):
        result = subprocess.run(['debugfs', '-w', '-R', edit, data], check=True, capture_output=True)
        assert len(result.stderr.splitlines()) == 1, result.stderr
    replace_partition(disk, layout(disk).parts[-1], data)
    with boot(disk, output, 'custom', accel) as guest:
        screen = desktop(guest, OWNER, 1)
        sample(guest, screen, disk, output, OWNER, 'invalid-config',
               'America/Denver', '-06:00', fallback=True)
        origin = open_settings(screen)
        select(screen, origin, 'Fixed', 'Local/Fixed')
        apply_zone(screen, origin, OWNER[1], close=True)
        raw = config(disk, output, guest)
        assert b'// Local rules' in raw and b'"/data/etc/zoneinfo"' in raw and b'"Local/Fixed"' in raw
        sample(guest, screen, disk, output, OWNER, 'custom-config', 'Local/Fixed', '-07:00')


def live_checks(system, enrolled, output, accel):
    output.mkdir()
    disk = output / 'live.img'
    shutil.copyfile(system, disk)
    live_user = ('user', 'password')
    with boot(disk, output, 'live', accel) as guest:
        guest.wait('init: automatic login admitted account=1000', timeout=60)
        screen = launcher(guest)
        close_welcome(guest, screen, 'live-welcome-1')
        origin = open_settings(screen)
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        apply_zone(screen, origin, 'wrong password', expect_error='esc')
        assert config(disk, output, guest) is None
        apply_zone(screen, origin, live_user[1], via_enter=True)
        assert json.loads(config(disk, output, guest))['zone'] == 'America/Phoenix'
        assert 'WALL_CLOCK UTC set' not in guest.text()

        # Verify RTC clock writes remain restricted on live media.
        click(screen, origin, 60, 21)
        screen.see('live-date-tab', lambda im: settings_origin(im) == origin)
        date_fields(screen, origin, (2028, 2, 29, 12, 34, 0))
        click(screen, origin, 474, 337)
        authorize(screen, origin, live_user[1], expect_error='pointer')
        assert 'WALL_CLOCK UTC set' not in guest.text()
        screen.chord('alt', 'f4')

        sample(guest, screen, disk, output, live_user, 'live-phoenix',
               'America/Phoenix', '-07:00')
        choose(screen, 3)
        expect_reset(guest, 'init: automatic login admitted account=1000', 2)
        screen = launcher(guest)
        close_welcome(guest, screen, 'live-welcome-2')
        sample(guest, screen, disk, output, live_user, 'live-phoenix-after-reboot',
               'America/Phoenix', '-07:00')

    # Unpaired live boot against installed data must still deny timezone writes.
    unpaired_dir = output / 'unpaired'
    unpaired_dir.mkdir()
    unpaired_disk = boot_image(system, enrolled, unpaired_dir, installed_mode=False)
    with boot(unpaired_disk, unpaired_dir, 'live-unpaired', accel) as guest:
        screen = desktop(guest, OWNER, 1)
        origin = open_settings(screen)
        select(screen, origin, 'Phoenix', 'America/Phoenix')
        apply_zone(screen, origin, OWNER[1], expect_error='pointer')
        assert config(unpaired_disk, unpaired_dir, guest) is None
        assert 'WALL_CLOCK UTC set' not in guest.text()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    phases = {
        'main': main_checks,
        'winter': winter_checks,
        'transitions': transition_checks,
        'custom': custom_checks,
        'live': live_checks,
    }
    parser.add_argument('--phase', choices=(*phases, 'all'), default='all')
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    selected = phases if args.phase == 'all' else (args.phase,)
    for phase in selected:
        phases[phase](args.system, args.enrolled, args.output / phase, args.accel)
        print(f'{args.accel}: M43c {phase} passed', flush=True)


if __name__ == '__main__':
    main()
