#!/usr/bin/env python3
"""Verify M39c corrective fixes for R39C-01 (full-budget transfer) and R39C-02 (Paint disabled Copy)."""
import boot_configuration
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

import disk_layout
from m36_launcher import launcher
from qualify_m16 import pixel
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import layout
from qualify_m33 import sign_in
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import editor_origin, launch_terminal, output_data, read_file, wait_file
from qualify_m39b import active_application, paint_origin, terminal_focus

# Exact maximum single-representation UTF-8 text payload under the default
# 64 MiB session budget: 64 MiB - 8 (item ID) - 16 (rep header) - 24 (MIME name).
FULL_BUDGET_TEXT_BYTES = 64 * 1024 * 1024 - 8 - 16 - len(b'text/plain;charset=utf-8')


def build_large_data_boot_image(system: Path, enrolled: Path, output: Path, payload: bytes) -> Path:
    """Assemble an installed boot image with a 256 MiB data partition holding the 64 MiB fixture."""
    system_layout = layout(system)
    efi, root, old_data = system_layout.parts
    data, = [part for part in layout(enrolled).parts if part.name == 'Gultall data']
    parts = (efi, root, data)
    files = [
        disk_layout.extract_partition(source, part, output / name)
        for source, part, name in (
            (system, efi, 'efi.img'),
            (system, root, 'root.img'),
            (enrolled, data, 'enrolled.img'),
        )
    ]
    result = subprocess.run(
        ['debugfs', '-w', '-R', 'rm /gultall.install', files[1]],
        check=True,
        capture_output=True,
        text=True,
    )
    assert len(result.stderr.splitlines()) == 1, result.stderr

    # Expand the disposable data partition to 256 MiB so it holds both the
    # 64 MiB source document and the saved 64 MiB destination document.
    data_img = files[2]
    with data_img.open('r+b') as fh:
        fh.truncate(256 * 1024 * 1024)
    subprocess.run(['e2fsck', '-fy', str(data_img)], check=False, capture_output=True)
    subprocess.run(['resize2fs', str(data_img)], check=True, capture_output=True)

    source_host = output / 'full-budget.txt'
    source_host.write_bytes(payload)

    cmds = f'write {source_host} /full-budget.txt\n'
    script = output / 'seed.debugfs'
    script.write_text(cmds)
    subprocess.run(['debugfs', '-w', '-f', str(script), str(data_img)], check=True, capture_output=True)
    subprocess.run(['e2fsck', '-fy', str(data_img)], check=False, capture_output=True)

    config = output / 'limine.conf'
    config.unlink(missing_ok=True)
    boot_configuration.extract_text(files[0], config)
    raw = config.read_text()
    assert f'data-partuuid={old_data.identity}' in raw
    config.write_text(raw.replace(f'data-partuuid={old_data.identity}', f'data-partuuid={data.identity}'))
    boot_configuration.store_text(files[0], config)

    image = output / 'boot.img'
    disk_layout.create_image(
        image,
        system_layout.identity,
        [(part.kind, part.identity, part.name, path) for part, path in zip(parts, files, strict=True)],
    )
    return image


def select_all(screen):
    screen.chord('ctrl', 'home')
    screen.chord('ctrl', 'shift', 'end')


def status_pixels(image, origin, width=380, y_offset=260, height=26):
    x, y = origin
    return [
        pixel(image, x + dx, y + y_offset + dy)
        for dy in range(height)
        for dx in range(width)
    ]


def verify_paint_disabled_copy(screen, terminal):
    """R39C-02: fresh blank Paint ignores Ctrl+C, pointer click, and menu keyboard on disabled Copy."""
    guest = screen.guest
    command(guest, 'paint &')
    origin = paint_origin(screen.see('paint-blank', paint_origin))
    x, y = origin
    before = screen.see('paint-status-before', lambda im: True)

    def paint_status_region(im):
        return [
            pixel(im, x + dx, y + dy)
            for dy in range(95, 125)
            for dx in range(6, 200)
        ]

    expected_status = paint_status_region(before)

    # 1. Shortcut Ctrl+C must leave status and canvas untouched.
    screen.chord('ctrl', 'c')
    time.sleep(0.4)
    after_shortcut = screen.see('paint-after-ctrl-c', lambda im: True)
    assert paint_status_region(after_shortcut) == expected_status, 'Paint status changed after disabled Ctrl+C'

    # 2. Clicking disabled Edit -> Copy row must keep menu open and leave status untouched.
    screen.chord('alt', 'e')
    time.sleep(0.3)
    menu_open = screen.see('paint-edit-menu-open', lambda im: True)
    # Edit menu dropdown: row 0 = Undo, row 1 = Cut, row 2 = Copy (y + 24 + 50..75), row 3 = Paste.
    screen.click(x + 115, y + 85)
    time.sleep(0.4)
    after_click = screen.see('paint-after-disabled-click', lambda im: True)
    # Dropdown border at y + 124 remains drawn because clicking a disabled item keeps the menu open.
    assert pixel(after_click, x + 115, y + 124) == pixel(menu_open, x + 115, y + 124), (
        'Edit menu closed after clicking disabled Copy'
    )
    screen.key('esc')
    time.sleep(0.2)
    after_click_closed = screen.see('paint-after-disabled-click-closed', lambda im: True)
    assert paint_status_region(after_click_closed) == expected_status, (
        'Paint status changed after clicking disabled Copy'
    )

    # 3. Alt+E then Down skips disabled Copy to Paste, never triggering Copy error; Esc dismisses.
    screen.chord('alt', 'e')
    screen.key('down')
    time.sleep(0.2)
    screen.key('esc')
    time.sleep(0.2)
    after_keys = screen.see('paint-after-menu-keys', lambda im: True)
    assert paint_status_region(after_keys) == expected_status, 'Paint status changed after menu navigation'

    # Fresh unmodified Paint closes immediately on Alt+F4.
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)


def ensure_editor_visible(screen, origin, label):
    x, y = origin
    if y + 292 >= screen.top:
        screen.drag(x + 110, y - 15, 147, 50)
        screen.move(screen.width - 10, screen.top - 10)
        screen.see(label, lambda im: editor_origin(im) == (37, 65))
        return 37, 65
    return origin


def verify_full_budget_transfers(screen, terminal, disk: Path, output: Path, payload: bytes, rounds: int):
    """R39C-01: repeat full 64 MiB Copy and Paste, measuring elapsed times and checking exact bytes."""
    guest = screen.guest
    expected_sha = hashlib.sha256(payload).hexdigest()
    timings = []

    # Copy the 64 MiB source into ramfs once so repeated Editor opens and
    # byte-for-byte cmp checks run at memory speed.
    command(guest, 'cp /data/full-budget.txt /tmp/full-budget.txt && write ~/full-ready.txt ok')
    ready_deadline = time.monotonic() + 60
    ready = None
    while time.monotonic() < ready_deadline:
        time.sleep(1.0)
        data = output_data(disk, output, guest, 'full-ready')
        try:
            ready = read_file(data, '/home/alice/full-ready.txt', missing_ok=True)
        except AssertionError:
            continue
        if ready == b'ok':
            break
    assert ready == b'ok', f'staging /tmp/full-budget.txt did not finish: {ready!r}'

    for index in range(1, rounds + 1):
        command(guest, 'write /tmp/full-target.txt sentinel')
        time.sleep(0.2)

        # Open source Editor with the 67,108,816-byte document.
        command(guest, 'editor /tmp/full-budget.txt &')
        src = None
        open_deadline = time.monotonic() + 30
        while time.monotonic() < open_deadline:
            try:
                src = editor_origin(screen.see(f'full-src-open-{index}', editor_origin))
                break
            except ValueError:
                if time.monotonic() >= open_deadline:
                    raise
        assert src is not None
        src = ensure_editor_visible(screen, src, f'full-src-positioned-{index}')
        time.sleep(0.4)
        select_all(screen)
        time.sleep(0.2)

        before_copy = screen.see(f'full-before-copy-{index}', lambda im: True)
        base_copy_status = status_pixels(before_copy, src)
        t0 = time.monotonic()
        screen.chord('ctrl', 'c')
        # Wait for Editor's status strip to update ("Copied").
        screen.see(
            f'full-after-copy-{index}',
            lambda im: status_pixels(im, src) != base_copy_status,
        )
        copy_ms = round((time.monotonic() - t0) * 1000.0, 1)
        screen.chord('alt', 'f4')
        terminal_focus(screen, terminal)

        # Open destination Editor on /tmp/full-target.txt containing 'sentinel'.
        command(guest, 'editor /tmp/full-target.txt &')
        dst = editor_origin(screen.see(f'full-dst-open-{index}', editor_origin))
        dst = ensure_editor_visible(screen, dst, f'full-dst-positioned-{index}')
        time.sleep(0.3)
        select_all(screen)
        time.sleep(0.2)

        before_paste = screen.see(f'full-before-paste-{index}', lambda im: True)
        base_paste_status = status_pixels(before_paste, dst)
        t1 = time.monotonic()
        screen.chord('ctrl', 'v')
        pasted_img = screen.see(
            f'full-after-paste-{index}',
            lambda im: status_pixels(im, dst) != base_paste_status,
        )
        paste_ms = round((time.monotonic() - t1) * 1000.0, 1)
        print(f'Round {index} transfer complete: copy={copy_ms} ms, paste={paste_ms} ms', flush=True)

        # Save the 64 MiB pasted file to /tmp (ramfs), wait for Editor's status
        # strip to change from "Pasted" to "Saved", then byte-compare every byte
        # against /tmp/full-budget.txt with cmp and record wc -c to persistent storage.
        pasted_status = status_pixels(pasted_img, dst)
        screen.chord('ctrl', 's')
        screen.see(
            f'full-after-save-{index}',
            lambda im: status_pixels(im, dst) != pasted_status,
        )
        screen.chord('alt', 'f4')
        terminal_focus(screen, terminal)

        witness = f'/home/alice/full-verify-{index}.txt'
        command(guest, f'cmp /tmp/full-budget.txt /tmp/full-target.txt && wc -c /tmp/full-target.txt > {witness}')
        deadline = time.monotonic() + 45
        actual = None
        while time.monotonic() < deadline:
            time.sleep(1.0)
            data = output_data(disk, output, guest, f'full-verify-{index}')
            try:
                actual = read_file(data, witness, missing_ok=True)
            except AssertionError:
                continue
            if actual is not None and str(len(payload)).encode() in actual:
                break
        assert actual is not None and str(len(payload)).encode() in actual, (
            f'round {index}: byte comparison witness missing or mismatched: {actual!r}'
        )

        timings.append({
            'round': index,
            'payload_bytes': len(payload),
            'copy_ms': copy_ms,
            'paste_ms': paste_ms,
            'source_sha256': expected_sha,
            'cmp_witness': actual.decode(errors='replace').strip(),
        })
        print(f'Round {index} verified: {actual.decode(errors="replace").strip()}', flush=True)

    return timings


def make_full_budget_payload() -> bytes:
    """Build an exact 67,108,816-byte multiline UTF-8 document starting with HEAD and ending with TAIL."""
    prefix = b'HEAD\n'
    suffix = b'TAIL'
    body_len = FULL_BUDGET_TEXT_BYTES - len(prefix) - len(suffix)
    line = b'a' * 127 + b'\n'
    full_lines, rem = divmod(body_len, len(line))
    tail_line = (b'a' * (rem - 1) + b'\n') if rem else b''
    payload = prefix + (line * full_lines) + tail_line + suffix
    assert len(payload) == FULL_BUDGET_TEXT_BYTES
    return payload


def run(args):
    output = args.output.resolve()
    output.mkdir(parents=True)
    payload = make_full_budget_payload()
    disk = build_large_data_boot_image(args.system, args.enrolled, output, payload)
    with boot(disk, output, 'desktop', args.accel) as guest:
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, (512, 288), 'terminal-active')
        try:
            verify_paint_disabled_copy(screen, terminal)
            timings = verify_full_budget_transfers(screen, terminal, disk, output, payload, args.rounds)
        except (AssertionError, ValueError):
            guest.capture('fixup-failure', display=1)
            raise
    summary = {
        'accel': args.accel,
        'paint_disabled_copy': 'passed',
        'full_budget_text_bytes': FULL_BUDGET_TEXT_BYTES,
        'rounds': timings,
    }
    (output / 'fixup-summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(f'M39c fixup regression passed ({args.accel})')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--rounds', type=int, default=3)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    run(parser.parse_args())
