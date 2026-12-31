#!/usr/bin/env python3
"""Observe the real userspace line consumer; host supplies QEMU key transitions."""
import argparse
import hashlib
import functools
import json
import os
import re
import socket
import subprocess
import time
import gultall
import check_framebuffer as fb


class Guest:
    def __init__(self, cpus, name, keyboards=2, root=None, debug_exit=True, ps2=False, hpet=True, keyboard_display_offset=0, image=None, resolution=None, graphics=False, frontend="none", graphics_size=None, extra_devices=(), ram=128, text_profile=False, extra_options=(), usb=False, system_image=None,
                 host_share_socket=None, share_tag=None, accel=None, allow_reboot=False, system_blkdebug=None, system_usb=False,
                 system_usb_port=1, system_usb_superspeed_ports=4, data_image=None, data_blkdebug=None,
                 ps2_only=False, command_transform=None):
        self.directory = (root or gultall.BUILD / 'm11c') / name
        self.directory.mkdir(parents=True, exist_ok=True)
        self.log = self.directory / 'serial.log'
        self.path = self.directory / 'qmp'
        self.path.unlink(missing_ok=True)
        self.recovery_choices = 0
        self.text_profile = text_profile
        base = gultall.command(cpus, ram, f'file:{self.log}', ps2=ps2 or ps2_only or text_profile,
                             graphics=graphics, display=frontend, keyboard=text_profile,
                             system_image=system_image, host_share_socket=host_share_socket,
                             share_tag=share_tag, data_image=data_image, fixture_image=image)
        if system_usb:
            if system_image is None or not text_profile or graphics:
                raise ValueError('restricted USB root requires a system image and programmed-I/O console')
            disk = next(i for i, arg in enumerate(base) if arg.startswith('virtio-blk-pci'))
            base[disk:disk + 1] = [f'qemu-xhci,id=xhci,addr=14.0,p3={system_usb_superspeed_ports}', '-device',
                                   f'usb-storage,id=system-usb,bus=xhci.0,port={system_usb_port},'
                                   'drive=system,bootindex=1']
            keyboard = base.index('virtio-keyboard-pci')
            del base[keyboard - 1:keyboard + 1]
            base[base.index('-machine') + 1] += ',sata=off'
            base += ['-device', 'intel-iommu,intremap=off', '-nic', 'none']
        if ps2_only:
            for index in reversed(range(len(base))):
                if base[index].startswith('virtio-keyboard-pci'):
                    del base[index - 1:index + 1]
        if allow_reboot:
            base.remove('-no-reboot')
        for drive_id, drive_image, block_debug in (
                ('system', system_image, system_blkdebug), ('data', data_image, data_blkdebug)):
            if block_debug is None:
                continue
            drive = next(index for index, arg in enumerate(base)
                         if arg.startswith(f'if=none,id={drive_id},'))
            config = str(block_debug).replace(',', ',,')
            image_path = str(drive_image.resolve()).replace(',', ',,')
            base[drive] = (base[drive].split('file=', 1)[0] +
                           f'file.driver=blkdebug,file.align=512,file.config={config},'
                           f'file.image.driver=file,file.image.filename={image_path}')
        if accel is not None:
            base[base.index('-accel') + 1] = accel
        if usb:
            if image is None or system_image is not None:
                raise ValueError("firmware-only USB testing requires a fixture GPT image")
            # Boot firmware from USB while the qualification kernel mounts
            # the same fixture through its explicitly configured virtio port.
            at = next(i for i, arg in enumerate(base) if arg.startswith('virtio-blk-pci,') and 'drive=fixture,' in arg)
            base[at] = base[at].removesuffix(',bootindex=1')
            path = str(image.resolve()).replace(',', ',,')
            base += ['-drive', f'if=none,id=stick,snapshot=on,format=raw,file={path}',
                     '-device', 'qemu-xhci,id=stick-usb',
                     '-device', 'usb-storage,bus=stick-usb.0,drive=stick,bootindex=1']
        if not hpet:
            base[base.index('-machine')+1] += ',hpet=off'
        if not debug_exit:
            position = base.index('isa-debug-exit,iobase=0xf4,iosize=0x04')
            del base[position-1:position+1]
        self.ps2_only = ps2_only
        self.command = base + ['-qmp', f'unix:{self.path},server=on,wait=off']
        if not graphics and not text_profile:
            self.command += ['-vga', 'none', '-device', 'VGA,id=display0',
                             '-device', 'secondary-vga,id=display1']
        if resolution is not None:
            at = self.command.index('VGA,id=display0')
            self.command[at] += f',xres={resolution[0]},yres={resolution[1]},vgamem_mb=64'
        if graphics_size is not None:
            at = self.command.index('virtio-gpu-pci,id=display1')
            self.command[at] += f',xres={graphics_size[0]},yres={graphics_size[1]}'
        for device in extra_devices:
            self.command += ['-device', device]
        for i in range(0 if graphics or text_profile or ps2_only else keyboards):
            self.command += ['-device', f'virtio-keyboard-pci,id=kbd{i},display=display{i+keyboard_display_offset}']
        self.command += extra_options
        if command_transform is not None:
            command_transform(self.command)
        self.stderr = (self.directory / 'stderr.log').open('wb')
        self.proc = self.sock = self.stream = None
        try:
            self.proc = subprocess.Popen(self.command, cwd=gultall.ROOT, stdout=self.stderr,
                                         stderr=self.stderr, env={**os.environ, 'TMPDIR': str(gultall.BUILD)})
            end = time.monotonic() + 10
            while not self.path.exists():
                if self.proc.poll() is not None or time.monotonic() > end:
                    raise ValueError('QMP startup failed')
                time.sleep(.01)
            self.sock = socket.socket(socket.AF_UNIX)
            self.sock.connect(str(self.path))
            self.sock.settimeout(15)
            self.stream = self.sock.makefile('rwb', buffering=0)
            json.loads(self.stream.readline())
            self.power_events = []
            self.qmp('qmp_capabilities')
        except BaseException:
            self.close()
            raise

    def qmp(self, name, arguments=None):
        self.stream.write((json.dumps({'execute': name, 'arguments': arguments or {}}) + '\n').encode())
        while True:
            r = self.qmp_message()
            if 'error' in r:
                raise ValueError(r)
            if 'return' in r:
                return r['return']

    def qmp_message(self):
        message = json.loads(self.stream.readline())
        if message.get('event') in ('RESET', 'SHUTDOWN'):
            data = message['data']
            if data.get('guest'):
                self.power_events.append((message['event'], data['reason']))
        return message

    def text(self, raw=False):
        log = self.log.read_text(errors='replace') if self.log.exists() else ''
        # Preserve historical shell-text checks while leaving other ANSI output
        # visible to tests. Prompt color tests request the original stream.
        return log if raw else log.replace('\x1b[0;92mgultall\x1b[0m:', 'gultall:')

    def wait(self, token, count=1, timeout=35, expected_fault=False):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            text = self.text()
            if 'FATAL' in text or text.count('USER_FAULT') > int(expected_fault):
                raise ValueError(text[-2000:])
            # Existing storage fixtures explicitly wait for a recovery shell
            # or its prompt. Choose R once per failed data mount, never on a
            # different boot failure or when the test drives the choice itself.
            if 'Startup stopped: [R]' in text:
                prompts = text.count('Startup stopped: [R]')
                if token.startswith('Startup stopped:'):
                    self.recovery_choices = prompts
                elif (token in ('init: starting console recovery shell', 'gultall:/ $ ')
                      and text.count(token) < count and prompts > self.recovery_choices
                      and text.rfind('Startup failed: Could not mount the data volume')
                      == text.rfind('Startup failed:') >= 0):
                    self.recovery_choices = prompts
                    self.tap('r')
            if text.count(token) >= count:
                return
            if self.proc.poll() is not None:
                raise ValueError(f'guest stopped waiting for {token}: {text[-2000:]}')
            time.sleep(.01)
        raise ValueError(f'timeout waiting for {token}: {self.text()[-2000:]}')

    def key(self, code, down, display=0, delay=.01):
        arguments = {'events': [
            {'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': code}}}]}
        if not self.text_profile and not self.ps2_only:
            arguments['device'] = f'display{display}'
        self.qmp('input-send-event', arguments)
        if delay:
            time.sleep(delay)

    def tap(self, code, display=0, delay=.01):
        self.key(code, True, display, delay)
        self.key(code, False, display, delay)

    def type(self, text, display=0, delay=.01):
        for ch in text:
            self.tap({'\n': 'ret', ' ': 'spc', '\b': 'backspace'}.get(ch, ch), display, delay)

    def repeated(self, code, count, display=0):
        # Bounded batches fit the existing real transport/report capacity.
        # Each contains real down/up transitions; the guest still translates.
        for start in range(0, count, 8):
            events = []
            for _ in range(min(8, count-start)):
                for down in [True, False]:
                    events.append({"type": "key", "data": {"down": down,
                                   "key": {"type": "qcode", "data": code}}})
            self.qmp("input-send-event", {"device": f"display{display}", "events": events})
            # Leave the emulated consumer time to drain the batch. Overflow is
            # tested separately with an explicit guest barrier, not inferred
            # from host scheduling during this allocation-growth exercise.
            time.sleep(.05)

    def capture(self, name, display=None):
        path = self.directory / f'{name}.ppm'
        arguments = {'filename': str(path)}
        if display is not None and not self.text_profile:
            arguments.update(device=f'display{display}', head=0)
        self.qmp('screendump', arguments)
        return path

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def close(self):
        if self.proc is not None:
            if self.proc.poll() is None:
                self.proc.kill()
            self.proc.wait()
        if self.stream is not None:
            self.stream.close()
        if self.sock is not None:
            self.sock.close()
        self.stderr.close()
        self.path.unlink(missing_ok=True)


@functools.lru_cache(maxsize=1)
def console_glyphs():
    """Exact diagnostic/generated default-color cells, with optional cursor."""
    font = fb.load_font()
    from terminal_pixels import glyph
    glyphs = {}
    for code, rows in font.items():
        key = bytes(channel for y in range(16) for x in range(12)
                    for channel in ([255]*3 if y < 14 and x < 10 and
                        rows[y//2] & (1 << (4-x//2)) else [0]*3))
        glyphs[key] = chr(code)
    for bold in [False, True]:
        for code in range(32,127):
            glyphs[glyph(code,bold)] = chr(code)
    for code in map(ord, 'gultall'):
        glyphs[glyph(code, foreground=10)] = chr(code)
    # The terminal cursor overlays only the final scanline, saving/restoring it.
    for key, value in list(glyphs.items()):
        glyphs[key[:-36]+bytes(b ^ 255 for b in key[-36:])] = value
    return glyphs


def framebuffer_lines(path):
    """Decode actual console cells against pinned fonts, rejecting damage."""
    from terminal_pixels import cell
    width, height, pixels = fb.read_ppm(path)
    glyphs = console_glyphs()
    lines = []
    for row in range(height // 16):
        line = ''
        for col in range(width // 12):
            key = cell(width, pixels, col, row)
            if key not in glyphs:
                raise ValueError(f'damaged/unknown glyph in {path} at {col},{row}')
            line += glyphs[key]
        lines.append(line.rstrip())
    path.with_suffix('.txt').write_text('\n'.join(lines)+'\n')
    return lines


def normal(g, absent=False):
    if absent:
        g.wait('keyboard: ERROR no keyboard found')
        assert 'keyboard: found 0 keyboard device(s)' in g.text()
        g.wait('M9C Rust filesystem PASS')
        path = g.capture('no-keyboard')
        assert any('ERROR no keyboard found' in line for line in framebuffer_lines(path))
        return
    g.wait('ready (US ASCII; observed state only)')
    g.wait('M9C Rust filesystem PASS')
    g.wait('SHARED_SYNC: named mutex/semaphore transactions=100 sum=338350 PASS')
    time.sleep(.2)
    assert 'keyboard: found 2 keyboard device(s)' in g.text()
    assert 'keyboard: selected /dev/keyboard0 source=1' in g.text()
    assert not re.search(r'^[ABC]:|COMMIT:|DEMAND:', g.text(), re.MULTILINE), 'A/B/C ran'
    before = g.capture('before-typing')
    g.type('hello')
    time.sleep(.2)
    pending = g.capture('before-enter')
    assert fb.read_ppm(before) == fb.read_ppm(pending), 'text echoed before newline'
    g.tap('ret')
    g.wait('\nhello\n')
    path = g.capture('completed-line')
    assert 'hello' in framebuffer_lines(path)
    g.key('shift', True)
    g.tap('a'); g.key('shift', False)
    g.tap('caps_lock'); g.tap('b'); g.tap('backspace'); g.tap('c'); g.tap('ret')
    g.wait('\nAC\n')
    assert 'AC' in framebuffer_lines(g.capture('editing'))


def assert_text_pixels(g, name, predicate):
    """Accepted output may still be scrolling in the bounded render worker."""
    deadline = time.monotonic() + 3
    while True:
        try:
            assert predicate(framebuffer_lines(g.capture(name)))
            return
        except (ValueError, AssertionError):
            if time.monotonic() >= deadline:
                raise
            time.sleep(.05)


def focused(g):
    g.wait('M11C READY held')
    for code in ['shift', 'caps_lock', 'num_lock']:
        g.key(code, True)
    g.wait('M11C READY reader source=1')
    g.wait('M11C READY reader source=2')
    assert g.text().count('keyboard: found 2 keyboard device(s)') == 2
    assert 'selected /dev/keyboard0 source=1' in g.text()
    assert 'selected /dev/keyboard1 source=2' in g.text()
    before = g.capture('initial-state')
    g.tap('a')  # Shift was held before this reader opened.
    for code in ['shift', 'caps_lock', 'num_lock']:
        g.key(code, False)
    g.tap('a')  # Held locks at open were not replayed as toggles.
    assert fb.read_ppm(before) == fb.read_ppm(g.capture('held-before-enter'))
    g.tap('ret'); g.wait('\nAa\n')
    assert_text_pixels(g,'held-complete',lambda lines: 'Aa' in lines)
    g.type('b\n', 1); g.wait('\nb\n')
    g.key('caps_lock', True); g.key('caps_lock', True); g.key('caps_lock', False)
    g.type('c\bd\n'); g.wait('\nD\n')
    g.type('a\n', 1); g.wait('\na\n')  # Reader 2 has no Caps history.
    g.tap('ret')  # Empty line, primary line 3.
    time.sleep(.1)
    start = len(g.text())
    g.repeated('a', 4101)
    g.wait('line allocation failed; discarding through Enter')
    assert 'AAAA' not in g.text()[start:], 'failed partial line was echoed'
    assert_text_pixels(g,'allocation-failure',lambda lines: not any('A' * 32 in line for line in lines))
    g.wait('M11C READY allocation-loss')
    # Pause after the actual failed growth; overflow its real subscription before
    # the observed Enter that must end discard. Reader 2 releases the barrier.
    for _ in range(40):
        g.tap('b', delay=.003)
    for code in ['shift', 'caps_lock', 'num_lock']:
        g.key(code, True)
    g.tap('ret', 1)
    g.wait('M11C READY recovered source=1')
    g.tap('b')  # Shift restored but B must remain suppressed.
    for code in ['shift', 'caps_lock', 'num_lock']:
        g.key(code, False)
    g.tap('a')
    discarded = len(g.text())
    g.tap('ret')  # Discarded primary line 4; loss did not cancel the obligation.
    g.wait('M11C READY discarded')
    assert '\nBa\n' not in g.text()[discarded:]
    assert_text_pixels(g,'allocation-loss-boundary',lambda lines: 'Ba' not in lines)
    # Locks reset off by loss; later growth uses the original backing.
    g.repeated('a', 4100); g.tap('ret')
    g.wait('\n' + 'a' * 4100 + '\n')
    assert_text_pixels(g,'grown-line',lambda lines: sum(line.count('a') for line in lines) >= 4000)
    g.wait('M11C READY partial')
    g.type('oldx')
    g.wait('M11C READY loss')  # Partial line retained while source keeps receiving.
    for _ in range(40):
        g.tap('b', delay=.003)
    # Complete lock pairs are lost, then these keys remain held across sync.
    for code in ['caps_lock', 'num_lock']:
        g.tap(code)
    for code in ['shift', 'caps_lock', 'num_lock']:
        g.key(code, True)
    g.type('resume\n', 1)  # Separate real-input reader releases the pause.
    g.wait('M11C READY recovered source=1', count=2)
    g.wait('resynchronized observed state; Caps Lock and Num Lock reset off')
    assert_text_pixels(g,'loss-reset',lambda lines: any('Caps Lock and Num Lock reset off' in line for line in lines))
    # Repeated lock down while already held cannot toggle; Shift is restored.
    g.key('caps_lock', True)
    g.tap('a')
    for code in ['shift', 'caps_lock', 'num_lock']:
        g.key(code, False)
    g.tap('a'); g.tap('caps_lock'); g.tap('a')
    g.tap('kp_7')  # Num is off after loss, so no digit yet.
    g.tap('num_lock'); g.tap('kp_7'); g.tap('ret')
    g.wait('\nAaA7\n')
    assert_text_pixels(g,'recovered-line',lambda lines: 'AaA7' in lines)
    g.type('gone')  # Unterminated text must be discarded on device failure.
    g.type('remove\n', 1)
    g.wait('device disappeared; partial line discarded')
    assert '\ngone' not in g.text() and '\noldx' not in g.text()
    assert_text_pixels(g,'removed',lambda lines: any('device disappeared' in line for line in lines))
    g.type('survivor', 1)
    # The guest exits after this completed line; do not send a release to a
    # QMP connection that the successful four-CPU guest can already have closed.
    g.key('ret', True, 1, 0)
    g.wait('M11C_TEST complete PASS')
    g.proc.wait(timeout=15)
    validate_focused(g.text(), g.proc.returncode)


REQUIRED = ['M11C READY discarded', 'M11C READY allocation-loss', 'M11C READY reader source=1', 'M11C READY reader source=2',
            'line allocation failed; discarding through Enter',
            'input loss; partial report and line discarded',
            'resynchronized observed state; Caps Lock and Num Lock reset off',
            'M11C READY recovered source=1', 'device disappeared; partial line discarded',
            'M11C_TEST cleanup PASS exact=1 removal=1 cancellation=1 readers=2',
            'M11C_TEST complete PASS']


RECOVERY_MARKERS = ['input loss; partial report and line discarded',
                    'resynchronized observed state; Caps Lock and Num Lock reset off',
                    'M11C READY recovered source=1']


def validate_focused(text, returncode):
    if returncode != 33 or 'FATAL' in text or 'USER_FAULT' in text or any(
            text.count(marker) != (2 if marker in RECOVERY_MARKERS else 1) for marker in REQUIRED):
        raise ValueError('guest validation failed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1, 4], default=4)
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--normal', action='store_true')
    parser.add_argument('--no-keyboard', action='store_true')
    args = parser.parse_args()
    if args.no_keyboard and not args.normal:
        parser.error("--no-keyboard requires --normal")
    if not args.no_build:
        gultall.build(qualification=not args.normal, line_only=not args.normal)
    name = f'{"normal" if args.normal else "focused"}-cpu{args.cpus}' + ('-absent' if args.no_keyboard else '')
    g = Guest(args.cpus, name, 0 if args.no_keyboard else 2)
    result = {'status': 'failed', 'command': g.command,
              'commit': subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip(),
              'dirty': bool(subprocess.check_output(['git', 'status', '--porcelain'], text=True)),
              'sha256': {str(p): hashlib.sha256(p.read_bytes()).hexdigest() for p in
                         [gultall.BUILD/'gultall-fixture.img', gultall.BUILD/('keyboard.elf' if args.normal else 'keyboard_line_test.elf'), gultall.FIRMWARE]}}
    started = time.monotonic()
    try:
        if args.normal:
            normal(g, args.no_keyboard)
        else:
            focused(g)
        result['status'] = 'passed'
        result['returncode'] = g.proc.poll()
    except (ValueError, AssertionError, OSError) as error:
        result['error'] = repr(error)
        import traceback
        traceback.print_exc()
    finally:
        g.close()
        result['elapsed_seconds'] = time.monotonic() - started
        result['source_sha256'] = {str(p.relative_to(gultall.ROOT)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in [gultall.ROOT/'payloads/keyboard_line.c', gultall.ROOT/'payloads/keyboard_layout.h',
                      gultall.ROOT/'kernel/src/line_tests.rs', gultall.ROOT/'kernel/src/task.rs',
                      gultall.ROOT/'tools/qualify_m11c.py']}
        (g.directory/'result.json').write_text(json.dumps(result, indent=2)+'\n')
    print(json.dumps(result, indent=2))
    if result['status'] != 'passed':
        raise SystemExit(1)


if __name__ == '__main__':
    main()
