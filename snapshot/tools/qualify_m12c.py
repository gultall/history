#!/usr/bin/env python3
"""Observe real startup stages, version pixels, failures and native ABI callers."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import time
import gultall
import check_framebuffer as fb
from qualify_m11c import Guest


def wait(guest, token, timeout=60, *, expected_fatal=False):
    """Wait for a serial marker, allowing a split panic message when expected."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        text = guest.text()
        if token in text:
            return
        if guest.proc.poll() is not None:
            break
        if 'FATAL' in text and not expected_fatal and token != 'INIT_FATAL':
            break
        time.sleep(.01)
    raise ValueError(f'missing {token}: {guest.text()[-2000:]}')


def label_pixels(path, text, y, *, build_date=None):
    width, _, pixels = fb.read_ppm(path)
    if pixels[2] > pixels[0] + 20:  # Both full-color splash designs use a blue background.
        from splash_pixels import Splash
        splash = Splash(path)
        if y == 181:
            if build_date is None:
                splash.version_label(text)
            else:
                splash.version(text, build_date)
        elif y == 222:
            splash.label(text, 836, 629, 30)
        else:
            raise ValueError(f'Unexpected historical splash field at row {y}')
        return
    font = fb.load_font()
    left = (width - 320) // 2
    start = (320 - len(text) * 6) // 2
    for dy in range(7):
        for x in range(320):
            col, dx = divmod(x - start, 6)
            ink = (0 <= col < len(text) and dx < 5
                   and font[ord(text[col])][dy] & (1 << (4-dx)))
            expected = bytes([24, 24, 32] if ink else [200, 200, 200])
            at = ((y + dy) * width + left + x) * 3
            if pixels[at:at+3] != expected:
                raise ValueError(f'label pixel mismatch {text!r} at {x},{y+dy}')


def has_console_text(path, text):
    # Startup artwork need not decode as console text. Search complete, exact
    # cells while recognizing both original diagnostics and M15a default glyphs.
    from qualify_m11c import console_glyphs
    from terminal_pixels import cell
    width, height, pixels = fb.read_ppm(path)
    glyphs = console_glyphs()
    for row in range(height // 16):
        line = ''.join(glyphs.get(cell(width,pixels,col,row),'\ufffd')
                       for col in range(width // 12))
        if text in line:
            return True
    return False


def service(path, args, completed=False):
    result = dict(version=1, path=path, args=args, wait='once' if completed else 'fatal', grants=[])
    if completed:
        result['startup'] = 'completed'
    return result


def scenario(root, cpus, name, version=None, failure=False):
    config = root / f'{name}-config'
    config.mkdir(parents=True, exist_ok=True)
    entries = {
        'a_work': service('/tests/startup_probe', ['startup_probe', 'fail' if failure else 'delay'], True),
        'b_rust': service('/tests/startup_rust', ['startup_rust'], True),
        'z_hold': service('/tests/startup_probe', ['startup_probe', 'hold']),
    }
    for key, value in entries.items():
        (config / f'{key}.jsonc').write_text(json.dumps(value))
    os.environ['GULTALL_INIT_CONFIG'] = str(config)
    os.environ['GULTALL_SERVICE_TESTS'] = '1'
    if version is not None:
        os.environ['GULTALL_VERSION_CONFIG'] = str(version)
    else:
        os.environ.pop('GULTALL_VERSION_CONFIG', None)
    gultall.build()
    label = gultall.BUILD.joinpath('version.rs').read_text()
    expected = 'Version unknown' if 'None' in label else json.loads(re.search(r'Some\((.*)\)', label)[1])
    build_date = re.search(r'BUILD_DATE: &str = "([^"]+)"', label)[1]
    packaged = gultall.BUILD.joinpath('version.jsonc').read_bytes()
    if version is None:
        assert packaged == gultall.ROOT.joinpath('config/version.jsonc').read_bytes()
    elif version.exists():
        assert packaged == version.read_bytes()
    else:
        assert packaged == b''
    guest = Guest(cpus, name, root=root, debug_exit=False, ram=512)
    try:
        wait(guest, 'M12C C startup ABI PASS')
        wait(guest, 'M12C Rust startup ABI PASS')
        wait(guest, 'Init waiting for startup work')
        # Reports render in preemptible cells and then emit diagnostics. QMP can
        # stop between these steps; retry until a fully committed stage is sampled.
        for attempt in range(30):
            guest.qmp('stop')
            transcript = guest.text()
            assert 'SPLASH complete:' not in transcript
            assert 'M12C descendant authority PASS' in transcript
            assert 'STARTUP kernel: Starting processors...' in transcript
            capture = guest.capture('waiting')
            label_pixels(capture, expected, 181, build_date=build_date)
            stages = re.findall(r'^STARTUP (?:init|service).*?: (.*)$', transcript, re.M)
            try:
                label_pixels(capture, stages[-1], 222)
                break
            except (AssertionError, ValueError):
                if attempt == 29:
                    raise
                guest.qmp('cont')
                time.sleep(.02)
        guest.qmp('cont')
        if failure:
            wait(guest, 'Startup stopped: [R]')
            from splash_pixels import Splash
            capture = Splash(guest.capture('failure'))
            capture.label("startup completion failed", 836, 563, 30)
            assert 'M12C service failure reported' in guest.text()
            guest.tap('r')
            wait(guest, 'init: emergency shell active')
        else:
            wait(guest, 'SPLASH complete: textual console active')
            wait(guest, 'M12C terminal reports PASS')
            guest.qmp('stop')
            capture = guest.capture('complete')
            assert 'M12C delayed work completed' in guest.text()
            assert 'FATAL' not in guest.text()
            assert has_console_text(capture, 'SPLASH complete:')
        expected_hash = 14695981039346656037
        for byte in packaged:
            expected_hash = ((expected_hash ^ byte) * 1099511628211) & ((1 << 64)-1)
        assert f'M12C packaged version fnv={expected_hash:016x}' in guest.text()
        if expected == 'Version unknown':
            assert 'VERSION ERROR:' in guest.text()
        (guest.directory / 'result.json').write_text(json.dumps(dict(
            passed=True, cpus=cpus, version=expected, failure=failure,
            image_sha256=hashlib.sha256(gultall.BUILD.joinpath('gultall-fixture.img').read_bytes()).hexdigest(),
            packaged_sha256=hashlib.sha256(packaged).hexdigest(), command=guest.command), indent=2)+'\n')
        print(f'{name}: PASS version={expected} failure={failure}', flush=True)
    finally:
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, default=1)
    args = parser.parse_args()
    root = (gultall.BUILD / f'm12c-cpu{args.cpus}').resolve()
    root.mkdir(parents=True, exist_ok=True)
    keys = ['GULTALL_INIT_CONFIG', 'GULTALL_SERVICE_TESTS', 'GULTALL_VERSION_CONFIG']
    saved = {key: os.environ.get(key) for key in keys}
    try:
        scenario(root, args.cpus, 'delayed')
        scenario(root, args.cpus, 'failure', failure=True)
        alternate = root / 'alternate.jsonc'
        alternate.write_text('{"version":1,"label":"Milestone 12c version probe"}')
        scenario(root, args.cpus, 'alternate', alternate)
        invalid = root / 'invalid.jsonc'
        invalid.write_text('{"version":1,"label":"bad\\nlabel"}')
        scenario(root, args.cpus, 'invalid', invalid)
        scenario(root, args.cpus, 'missing', root / 'missing.jsonc')
    finally:
        for key, value in saved.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        gultall.build()


if __name__ == '__main__':
    main()
