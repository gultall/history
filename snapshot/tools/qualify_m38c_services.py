#!/usr/bin/env python3
"""Verify scoped init policy on installed KVM guests using identical binaries."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import shutil
import time

import disk_layout
from qualify_m11c import Guest
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m31b import Console
from qualify_m32a_greeter import credentials, focus, wait_screen
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import click_action, open_actions
from qualify_m37a_administrator import Desktop, command, wait_file

SERVICES = '/etc/init/services'
TARGETS = '/etc/init/targets'
READY = 'init: graphical sign-in ready'


def change_records(image, output, records):
    commands = []
    for path, record in records.items():
        source = output / (image.stem + '-' + path.rsplit('/', 1)[-1] + '.new')
        source.write_text(json.dumps(record))
        commands += [f'rm {path}', f'write {source} {path}']
    batch = output / f'{image.stem}.debugfs'
    batch.write_text('\n'.join(commands) + '\n')
    subprocess.run(['debugfs', '-w', '-f', batch, image], check=True)
    subprocess.run(['e2fsck', '-fn', image], check=True)


def replace_native(image, output, path, *objcopy_options):
    name = path.rsplit('/', 1)[-1]
    original = output / f'{name}-original.elf'
    replacement = output / f'{name}-replacement.elf'
    acl = output / f'{name}.acl'
    for operation in (f'dump {path} {original}',
                      f'ea_get -f {acl} {path} trusted.gultall.acl'):
        subprocess.run(['debugfs', '-R', operation, image], check=True)
    subprocess.run(['llvm-objcopy', *objcopy_options, original, replacement], check=True)
    assert sha256(original) != sha256(replacement)
    (output / f'{name}-executables.sha256').write_text(
        f'{sha256(original)}  {original.name}\n{sha256(replacement)}  {replacement.name}\n')
    batch = output / f'replace-{name}.debugfs'
    batch.write_text(f'rm {path}\nwrite {replacement} {path}\n'
                     f'sif {path} mode 0100755\n'
                     f'ea_set -f {acl} {path} trusted.gultall.acl\n')
    subprocess.run(['debugfs', '-w', '-f', batch, image], check=True)
    subprocess.run(['e2fsck', '-fn', image], check=True)


def service(name, *args, policy='once', operations=None):
    return {
        'version': 2, 'scope': 'login', 'start': 'login', 'wait': policy,
        'path': '/tests/service_probe', 'args': ['service_probe', name, *args],
        'grants': [] if operations is None else [
            {'name': 'session', 'operations': operations},
        ],
    }


def sha256(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def setup(source, output, case, retained):
    output.mkdir()
    table = layout(source)
    efi, root, data = [
        disk_layout.extract_partition(source, p, output / f'{name}.img')
        for p, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
    ]
    standby = {
        'version': 2, 'scope': 'login', 'desktop': 'compositor',
        'start': 'after-startup', 'wait': 'once', 'path': '/bin/compositor',
        'args': ['compositor'], 'grants': [], 'enabled': case == 'duplicate',
    }
    inherited_rights = ['lookup', 'publish'] if case == 'respawn' else ['lookup']
    records = {
        f'{SERVICES}/standby.jsonc': standby,
        f'{SERVICES}/request-companion.jsonc': {
            **service('request-companion', 'request_guard'),
            'scope': 'request', 'start': 'greeter-request',
        },
        f'{TARGETS}/greeter-request.jsonc': {
            'version': 2, 'scope': 'request', 'members': ['greeter', 'request-companion'],
        },
        f'{SERVICES}/pulse.jsonc': service('pulse', 'exit', '0', policy=case if case != 'duplicate' else 'once'),
        f'{SERVICES}/shared.jsonc': service('shared', 'hold', policy='respawn'),
        f'{SERVICES}/transient.jsonc': service('transient', 'hold', policy='respawn'),
        f'{SERVICES}/startup-ordered.jsonc': {
            **service('startup-ordered', 'hold'),
            'after': [{'target': 'graphical-startup'}],
        },
        f'{SERVICES}/startup-bound.jsonc': {
            **service('startup-bound', 'hold', policy='respawn'),
            'binds_to': [{'target': 'graphical-startup'}],
        },
        f'{SERVICES}/lookup.jsonc': service('lookup', 'publish_check',
                                           str(3 if case == 'respawn' else 1),
                                           operations=inherited_rights),
        f'{SERVICES}/publish.jsonc': service('publish', 'publish_check', '3', operations=['lookup']),
        f'{SERVICES}/ship-suppressed.jsonc': {
            'version': 1, 'path': '/bin/echo', 'args': ['echo', 'M38C_DISABLED_LEAK'],
            'wait': 'once', 'grants': [],
        },
        f'{SERVICES}/bad-operation.jsonc': service('invalid', 'exit', '0', operations=['consume']),
        f'{SERVICES}/redirect.jsonc': {
            **service('redirect', 'publish_check', '3', operations=['lookup', 'publish']),
            'path': '/home/alice/untrusted-service',
        },
    }
    target = {
        'version': 2, 'scope': 'login',
        'members': ['runasd', 'desktop', 'desktop-shell', 'login-actions',
                    'standby', 'pulse', 'shared', 'lookup', 'publish', 'redirect',
                    'startup-ordered', 'startup-bound'],
        'ready_after': [{'service': 'desktop', 'ready': 'public-desktop'}],
    }
    records[f'{TARGETS}/graphical-session.jsonc'] = target
    change_records(root, output, records)
    claim = output / 'service-role'
    claim.write_bytes(b'storage-fixture\0')
    replace_native(root, output, '/tests/service_probe',
                   '--add-section', f'.gultall.service={claim}')
    if retained is None:
        batch = output / 'directory.debugfs'
        batch.write_text('mkdir /etc/init/targets\nmkdir /etc/init/services\n')
        subprocess.run(['debugfs', '-w', '-f', batch, data], check=True)
        change_records(data, output, {
            f'{TARGETS}/graphical-startup.jsonc': {
                'version': 2, 'scope': 'login', 'members': ['shared', 'transient'],
            },
            f'{SERVICES}/m38c-machine.jsonc': {
                'version': 1, 'path': '/bin/echo', 'args': ['echo', 'M38C_MACHINE_SERVICE'],
                'wait': 'once', 'grants': [],
            },
            f'{SERVICES}/lookup.jsonc': {'override': True},
            f'{SERVICES}/publish.jsonc': {
                'override': True,
                'grants': [{'name': 'session', 'operations': ['lookup', 'publish']}],
            },
            f'{SERVICES}/ship-suppressed.jsonc': {'override': True, 'enabled': False},
            f'{SERVICES}/orphan.jsonc': {'override': True, 'enabled': False},
            '/etc/init/shell.jsonc': {'enabled': False},
        })
        copied = output / 'untrusted-service.elf'
        subprocess.run(['debugfs', '-R', f'dump /tests/service_probe {copied}', root], check=True)
        batch = output / 'untrusted-service.debugfs'
        batch.write_text(f'write {copied} /home/alice/untrusted-service\n'
                         'set_inode_field /home/alice/untrusted-service mode 0100755\n')
        subprocess.run(['debugfs', '-w', '-f', batch, data], check=True)
        subprocess.run(['e2fsck', '-fn', data], check=True)
    else:
        shutil.copyfile(retained, data)
    image = output / 'boot.img'
    disk_layout.create_image(image, table.identity, [
        (p.kind, p.identity, p.name, part)
        for p, part in zip(table.parts, (efi, root, data), strict=True)
    ])
    binaries = {}
    kernel = output / 'boot-kernel.elf'
    subprocess.run(['mcopy', '-i', efi, '::/gultall', kernel], check=True)
    binaries['kernel'] = sha256(kernel)
    for path in ('/bin/init', '/tests/service_probe'):
        executable = output / (path.rsplit('/', 1)[-1] + '.elf')
        subprocess.run(['debugfs', '-R', f'dump {path} {executable}', root], check=True)
        binaries[path] = sha256(executable)
    (output / 'input.json').write_text(json.dumps({
        'image': sha256(image), 'retained_data': sha256(data), 'binaries': binaries,
    }, indent=2) + '\n')
    return image


def check(image, output, case, accel, lifecycle_witness, rollback_witness):
    with Guest(4, 'service-scope', root=output, system_image=image, graphics=True,
               graphics_size=(800, 600), accel=accel, ram=1024, debug_exit=False) as guest:
        if case == 'duplicate':
            guest.wait('init: target resolution failed errno=-17')
            assert READY not in guest.text()
            return
        guest.wait('file=/etc/init/services/standby.jsonc: disabled')
        guest.wait('file=/data/etc/init/shell.jsonc: collision requires "override": true')
        guest.wait('M38C_MACHINE_SERVICE')
        guest.wait('file=/data/etc/init/services/ship-suppressed.jsonc: disabled')
        guest.wait('file=/data/etc/init/services/orphan.jsonc: override has no matching OS service')
        assert 'M38C_DISABLED_LEAK' not in guest.text()
        guest.wait('init service=bad-operation file=/etc/init/services/bad-operation.jsonc: ERROR')
        guest.wait('SERVICE_TEST request auxiliary has no power authority')
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        guest.wait('init: started runasd')
        if rollback_witness:
            guest.wait('M38C protected broker spawn rollback: handles stable')
        if lifecycle_witness:
            guest.wait('M38C duplicate public readiness sent')
            guest.wait('init service=login-actions file=/etc/init/services/login-actions.jsonc: exited kind=1 status=0')
            transcript = guest.text()
            startup_complete = transcript.index('event=1: Graphical desktop ready')
            for service in ('crashd', 'runasd'):
                assert transcript.index(f'M38C {service} boot report denied') < startup_complete
            assert transcript.count('init service=login-actions file=/etc/init/services/login-actions.jsonc: launched') == 1
        for marker in (
            'SERVICE_TEST production fixture provisioning denied',
            'SERVICE_TEST native directory permissions validated lookup',
            'SERVICE_TEST native directory permissions validated publish',
            'SERVICE_TEST name=shared start_ns=',
            'SERVICE_TEST name=transient start_ns=',
            'init service=transient file=/etc/init/services/transient.jsonc: retiring',
            'init service=transient file=/etc/init/services/transient.jsonc: exited kind=4',
            'SERVICE_TEST name=startup-ordered start_ns=',
            'SERVICE_TEST name=startup-bound start_ns=',
            'init service=startup-bound file=/etc/init/services/startup-bound.jsonc: exited kind=4',
            'init service=redirect file=/etc/init/services/redirect.jsonc: launch failed errno=-13',
        ):
            guest.wait(marker)
        pulse = 'SERVICE_TEST name=pulse start_ns='
        guest.wait(pulse, count=3 if case == 'respawn' else 1)
        assert guest.text().count('SERVICE_TEST name=shared start_ns=') == 1
        assert 'init service=shared file=/etc/init/services/shared.jsonc: retiring' not in guest.text()
        assert 'init service=startup-ordered file=/etc/init/services/startup-ordered.jsonc: retiring' not in guest.text()
        screen = Desktop(guest)
        if case == 'once':
            screen.chord('ctrl', 'alt', 'shift', 'esc')
            guest.wait('desktop-shell: started', count=2)
            assert guest.text().count('compositor: published') == 1
            assert guest.text().count('init: desktop shell retired pid=') == 1
            open_actions(screen)
            click_action(screen, 0)
            guest.wait('init: session lock screen ready')
            guest.wait('SERVICE_TEST request auxiliary has no power authority', count=2)
            type_text(guest, FIXTURE_ACCOUNTS[1][1] + '\n')
            guest.wait('init: current graphical session unlocked')
            screen.chord('ctrl', 'alt', 'esc')
        else:
            screen.logout()
        guest.wait(READY, count=2)
        if rollback_witness:
            guest.wait('M38C retired compositor readiness rejected')
        assert guest.text().count('compositor: published') == 1
        count = guest.text().count(pulse)
        assert count >= 3 if case == 'respawn' else count == 1
        # The fresh greeter may stay up indefinitely with no former login admissions.
        time.sleep(1.2)
        assert guest.text().count(pulse) == count


def maintenance(source, output, accel):
    output.mkdir()
    table = layout(source)
    efi, root, data = [
        disk_layout.extract_partition(source, p, output / f'{name}.img')
        for p, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
    ]
    change_records(root, output, {
        f'{SERVICES}/maintenance-companion.jsonc': {
            **service('maintenance-companion', 'request_guard'),
            'scope': 'maintenance', 'start': 'maintenance',
        },
        f'{TARGETS}/maintenance.jsonc': {
            'version': 2, 'scope': 'maintenance',
            'members': ['maintenance-shell', 'maintenance-companion'],
        },
    })
    change_records(data, output, {
        '/etc/greeter.jsonc': {'version': 1, 'device': '/dev/graphics-ffffff'},
    })
    image = output / 'boot.img'
    disk_layout.create_image(image, table.identity, [
        (p.kind, p.identity, p.name, part)
        for p, part in zip(table.parts, (efi, root, data), strict=True)
    ])
    with Guest(4, 'maintenance-scope', root=output, system_image=image, graphics=True,
               ps2=True, accel=accel, ram=1024, debug_exit=False, allow_reboot=True) as guest:
        guest.wait('init: local maintenance shell active')
        guest.wait('SERVICE_TEST request auxiliary has no power authority')
        guest.wait('gultall:/ $ ')
        assert guest.text().count('init: desktop greeter launch failed') == 3
        console = Console(guest)
        console.command('printenv USER', '\nmaintenance\n')
        console.command('cat /data/state/accounts', 'error -13')
        console.command('reboot', 'error -13')


def prompt_retry(source, output, accel):
    """Compare the same failing greeter with and without configured backoff."""
    fingerprints = []
    for policy in ('once', 'respawn'):
        folder = output / policy
        folder.mkdir()
        table = layout(source)
        efi, root, data = [
            disk_layout.extract_partition(source, part, folder / f'{name}.img')
            for part, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
        ]
        record = {
            'version': 2, 'path': '/bin/greeter', 'args': ['greeter'],
            'scope': 'request', 'start': 'greeter-request', 'wait': policy,
            'grants': [{'name': 'greeter-request'}],
        }
        if policy == 'respawn':
            record['restart_delay_ms'] = 2500
        change_records(root, folder, {f'{SERVICES}/greeter.jsonc': record})
        fingerprint = {}
        for name in ('init', 'greeter'):
            payload = folder / f'{name}.elf'
            subprocess.run(['debugfs', '-R', f'dump /bin/{name} {payload}', root], check=True)
            fingerprint[name] = sha256(payload)
        fingerprint['esp'] = sha256(efi)
        fingerprints.append(fingerprint)
        image = folder / 'boot.img'
        disk_layout.create_image(image, table.identity, [
            (part.kind, part.identity, part.name, backing)
            for part, backing in zip(table.parts, (efi, root, data), strict=True)
        ])
        timings = {}
        with Guest(4, 'retry', root=folder, system_image=image, graphics=True,
                   graphics_size=(800, 600), accel=accel, ram=1024, debug_exit=False) as guest:
            guest.wait(READY)
            for label, marker, occurrence in (('sign_in', READY, 2),
                                               ('unlock', 'init: session lock screen ready', 2)):
                if label == 'unlock':
                    wait_screen(guest, 'replacement-greeter', focus)
                    credentials(guest, *FIXTURE_ACCOUNTS[0])
                    guest.wait('init: manual login admitted account=1000')
                    guest.wait('init: desktop ready')
                    screen = Desktop(guest)
                    screen.terminal()
                    open_actions(screen)
                    click_action(screen, 0)
                    guest.wait(marker)
                guest.tap('f12', display=1)
                guest.wait('init: greeter exited kind=1 status=1',
                           count=1 if label == 'sign_in' else 2)
                start = time.monotonic()
                guest.wait(marker, count=occurrence)
                timings[label] = round(time.monotonic() - start, 3)
            owner, password = FIXTURE_ACCOUNTS[0]
            type_text(guest, password + '\n')
            guest.wait('init: current graphical session unlocked')
            command(guest, 'runas --forget && runas Administrator /bin/write m38c-canceled bad '
                    '|| write ~/m38c-greeter-denied yes')
            credential = 'init: trusted runas prompt ready'
            guest.wait(credential)
            guest.tap('f12', display=1)
            guest.wait('init: greeter exited kind=1 status=1', count=3)
            allowed_count = 1
            if policy == 'respawn':
                start = time.monotonic()
                guest.wait(credential, count=2)
                timings['credentials'] = round(time.monotonic() - start, 3)
                assert timings['credentials'] >= 2.1
                allowed_count = 2
                guest.tap('esc', display=1)
            wait_file(guest, image, folder, f'/home/{owner}/m38c-greeter-denied', b'yes')
            time.sleep(2.7)
            assert guest.text().count(credential) == allowed_count
        witness = {'sha256': fingerprint, 'policy': record, 'seconds_after_exit': timings}
        (folder / 'result.json').write_text(json.dumps(witness, indent=2) + '\n')
        if policy == 'once':
            baseline = timings
        else:
            assert fingerprints[0] == fingerprints[1]
            assert all(timings[mode] >= 2.1 and timings[mode] > baseline[mode] + 1.3
                       for mode in baseline), (baseline, timings)
        print(f'{accel} {policy} greeter: {timings}', flush=True)


def system_desktop(image, output, accel):
    """Compare the shipped replacement policy with a one-shot record."""
    table = layout(image)
    efi, root = [
        disk_layout.extract_partition(image, part, output / f'{name}.img')
        for part, name in zip(table.parts, ('efi', 'root'), strict=True)
    ]
    path = f'{SERVICES}/desktop.jsonc'
    record = json.loads(subprocess.check_output(['debugfs', '-R', f'cat {path}', root]))
    record['wait'] = 'once'
    change_records(root, output, {path: record})
    once = output / 'once.img'
    disk_layout.create_image(once, table.identity, [
        (part.kind, part.identity, part.name, backing)
        for part, backing in zip(table.parts, (efi, root), strict=True)
    ])
    for label, candidate, expected in (('replacement', image, 2), ('once', once, 1)):
        with Guest(4, label, root=output, image=candidate, graphics=True,
                   graphics_size=(800, 600), accel=accel, ram=512, debug_exit=False) as guest:
            guest.wait('init: desktop ready')
            desktop = Desktop(guest)
            for count in range(2, expected + 1):
                desktop.chord('ctrl', 'alt', 'esc')
                guest.wait('init: desktop ready', count=count)
            desktop.chord('ctrl', 'alt', 'esc')
            guest.wait('init: desktop text routing restored')
            time.sleep(1.2)
            assert guest.text().count('compositor: published') == expected
        print(f'{accel}: system desktop {label} published {expected} time(s) and restored text', flush=True)


def compositor_dependencies(image, output, accel):
    """Release startup membership in a real login with identical binaries."""
    table = layout(image)
    path = f'{SERVICES}/desktop.jsonc'
    for case in ('shared', 'ordered', 'bound', 'startup-only', 'unready'):
        directory = output / case
        directory.mkdir()
        efi, root, data = [
            disk_layout.extract_partition(image, part, directory / f'{name}.img')
            for part, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
        ]
        desktop = json.loads(subprocess.check_output(['debugfs', '-R', f'cat {path}', root]))
        if case in ('ordered', 'bound', 'unready'):
            desktop['binds_to' if case == 'bound' else 'after'] = [
                {'target': 'graphical-startup'},
            ]
        records = {
            path: desktop,
            f'{TARGETS}/graphical-startup.jsonc': {
                'version': 2, 'scope': 'login', 'members': ['desktop'],
            },
        }
        if case == 'startup-only':
            target = f'{TARGETS}/graphical-session.jsonc'
            session = json.loads(subprocess.check_output(['debugfs', '-R', f'cat {target}', root]))
            session['members'].remove('desktop')
            session['ready_after'] = []
            records[target] = session
        if case == 'unready':
            records[f'{SERVICES}/standby.jsonc'] = {
                **desktop, 'enabled': False, 'after': [],
            }
            startup = records[f'{TARGETS}/graphical-startup.jsonc']
            startup['members'].append('standby')
            startup['ready_after'] = [{'service': 'standby', 'ready': 'public-desktop'}]
        change_records(root, directory, records)
        candidate = directory / 'boot.img'
        disk_layout.create_image(candidate, table.identity, [
            (part.kind, part.identity, part.name, backing)
            for part, backing in zip(table.parts, (efi, root, data), strict=True)
        ])
        (directory / 'sha256').write_text(sha256(candidate) + '\n')
        with Guest(4, 'guest', root=directory, system_image=candidate, graphics=True,
                   graphics_size=(800, 600), accel=accel, ram=1024, debug_exit=False) as guest:
            if case == 'unready':
                guest.wait(READY)
                wait_screen(guest, 'sign-in', focus)
                credentials(guest, *FIXTURE_ACCOUNTS[1])
                guest.wait('init: manual login admitted account=1001')
                guest.wait('init: desktop dependencies not ready errno=-110')
                guest.wait(READY, count=2)
                assert 'compositor: published' not in guest.text()
                print(f'{accel}: compositor {case} PASS', flush=True)
                continue
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            guest.wait('init: desktop ready')
            if case in ('bound', 'startup-only'):
                guest.wait(READY, count=2, timeout=10)
                assert guest.text().count('init: desktop ready') == 1
                guest.capture('sign-in-after-release', display=1)
            else:
                guest.wait('desktop-shell: started')
                assert guest.text().count(READY) == 1
                guest.capture('desktop-after-release', display=1)
        print(f'{accel}: compositor {case} PASS', flush=True)


def prompt_preemption(image, output, accel):
    """Verify a compatible greeter replacement and an in-flight credential lock."""
    table = layout(image)
    efi, root, data = [
        disk_layout.extract_partition(image, part, output / f'{name}.img')
        for part, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
    ]
    path = f'{SERVICES}/desktop.jsonc'
    desktop = json.loads(subprocess.check_output(['debugfs', '-R', f'cat {path}', root]))
    desktop['args'].append('m38c-preempt')
    change_records(root, output, {path: desktop})
    replace_native(root, output, '/bin/greeter', '--strip-debug')
    candidate = output / 'boot.img'
    disk_layout.create_image(candidate, table.identity, [
        (part.kind, part.identity, part.name, backing)
        for part, backing in zip(table.parts, (efi, root, data), strict=True)
    ])
    (output / 'sha256').write_text(sha256(candidate) + '\n')
    with Guest(4, 'guest', root=output, system_image=candidate, graphics=True,
               graphics_size=(800, 600), accel=accel, ram=1024, debug_exit=False) as guest:
        owner, password = FIXTURE_ACCOUNTS[0]
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'runas --forget && runas Administrator /bin/write m38c-preempted bad '
                '&& write ~/m38c-preempt-result ran || write ~/m38c-preempt-result canceled')
        guest.wait('init: trusted runas prompt ready')
        guest.wait('init: session lock screen ready')
        type_text(guest, password + '\n')
        wait_file(guest, candidate, output, f'/home/{owner}/m38c-preempt-result', b'canceled')
        assert guest.text().count('init: manual login admitted') == 1
        assert guest.text().count('init: desktop ready') == 1
    print(f'{accel}: protected replacement greeter admitted login and unlocked after preemption',
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('installed', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    parser.add_argument('--lifecycle-witness', action='store_true',
                        help='require the opt-in daemon boot reporting and duplicate readiness witnesses')
    parser.add_argument('--rollback-witness', action='store_true',
                        help='require opt-in spawn rollback and retired readiness witnesses')
    parser.add_argument('--system-desktop', action='store_true',
                        help='exercise the shipped replacement limit on a GPT fixture image')
    parser.add_argument('--compositor-dependencies', action='store_true',
                        help='verify startup target release with the signed-in compositor')
    parser.add_argument('--prompt-retry', action='store_true',
                        help='exercise F12 failure and configured backoff in opt-in greeter builds')
    parser.add_argument('--prompt-preemption', action='store_true',
                        help='request a lock from the opt-in compositor during a credential prompt')
    parser.add_argument('--maintenance', action='store_true',
                        help='run the isolated restricted-maintenance session witness')
    args = parser.parse_args()
    args.output.mkdir()
    if args.compositor_dependencies:
        compositor_dependencies(args.installed.resolve(), args.output.resolve(), args.accel)
        return
    if args.system_desktop:
        system_desktop(args.installed.resolve(), args.output.resolve(), args.accel)
        return
    if args.prompt_retry:
        prompt_retry(args.installed.resolve(), args.output.resolve(), args.accel)
        return
    if args.prompt_preemption:
        prompt_preemption(args.installed.resolve(), args.output.resolve(), args.accel)
        return
    if args.maintenance:
        maintenance(args.installed.resolve(), (args.output / 'maintenance').resolve(), args.accel)
        print(f'{args.accel} maintenance: PASS', flush=True)
        return
    retained = None
    before_update = args.output.resolve() / "before-update.img"
    fingerprints = None
    for case in ('once', 'respawn', 'duplicate'):
        output = (args.output / case).resolve()
        image = setup(args.installed.resolve(), output, case, retained)
        witness = json.loads((output / 'input.json').read_text())
        identity = (witness['retained_data'], witness['binaries'])
        if retained is None:
            retained = output / 'data.img'
            fingerprints = identity
            print(f'Retained data SHA-256 {identity[0]}')
            shutil.copyfile(image, before_update)
        else:
            assert fingerprints == identity
        if case == 'respawn':
            updated = output / 'updated.img'
            shutil.copyfile(before_update, updated)
            subprocess.run(['python3', str(Path(__file__).with_name('gultall.py')),
                            'replace-system', '--system-image', updated,
                            '--replacement', image], check=True)
            installed = layout(updated)
            data = disk_layout.extract_partition(updated, installed.parts[2], output / 'updated-data.img')
            assert installed == layout(before_update) and sha256(data) == identity[0]
            witness['image'] = sha256(updated)
            witness['update'] = 'gultall.py replace-system'
            (output / 'input.json').write_text(json.dumps(witness, indent=2) + '\n')
            image = updated
        check(image, output, case, args.accel, args.lifecycle_witness, args.rollback_witness)
        print(f'{args.accel} {case}: PASS', flush=True)


if __name__ == '__main__':
    main()
