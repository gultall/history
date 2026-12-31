#!/usr/bin/env python3
"""Compare a normal QMP P6 capture with Gultall's font and boot serial text.

Checks the complete boot rows through CPUS online, including black padding.
--check-vm also compares the VM report; SMP character interleaving can make that
strict comparison fail without pixel loss. Does not validate the whole display.
"""
import argparse
import ast
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]


def load_font(path=ROOT / 'core/src/font.rs'):
    font = {}
    for literal, rows in re.findall(r"(b'(?:\\.|[^'\\])*') => (\[[^\]]+\])", path.read_text()):
        font[ast.literal_eval(literal)[0]] = [0] * 7 if rows == '[0; 7]' else ast.literal_eval(rows)
    font[ord('?')] = ast.literal_eval(re.search(r'_ => (\[[^\]]+\])', path.read_text())[1])
    if set(font) != set(range(32, 127)) or any(len(rows) != 7 for rows in font.values()):
        raise ValueError('unsupported font source; update the capture validator')
    return font


def read_ppm(path):
    # QMP emits binary P6 with one whitespace delimiter before the raster.
    data = path.read_bytes()
    header = re.match(rb'P6\s+(\d+)\s+(\d+)\s+255(?:\r\n|\s)', data)
    if header is None:
        raise ValueError('expected a QMP P6 RGB capture (maxval 255)')
    width, height = map(int, header.groups())
    pixels = data[header.end():]
    if width < 12 or height < 16 or len(pixels) != width * height * 3:
        raise ValueError('invalid or truncated PPM raster')
    return width, height, pixels


def expected_rows(transcript, width, check_vm=False):
    marker = 'SPLASH complete: textual console active\n'
    if transcript.count(marker) != 1:
        raise ValueError('expected one splash-to-console transition')
    text = transcript.split(marker)[1]
    online = re.search(r'^CPUS discovered=(\d+) online=\1\n', text, re.MULTILINE)
    if online is None:
        raise ValueError('missing successful CPU-online summary')
    text = marker + text[:online.end()]
    if check_vm:
        tail = transcript.split(marker)[1][online.end():]
        vm = re.search(r'^VM: [^\n]+\n', tail, re.MULTILINE)
        if vm is None:
            raise ValueError('missing VM report after CPU summary')
        # Include committed-memory reports and peer output preceding the VM row.
        text += tail[:vm.end()]
    rows = ['']
    columns = width // 12
    for byte in text.encode('ascii'):
        if byte == 10:
            rows.append('')
        elif byte == 13:
            raise ValueError('CR overwrite is unsupported in this boot summary')
        else:
            if len(rows[-1]) == columns:
                rows.append('')
            rows[-1] += chr(byte)
    return rows[:-1]  # The next empty row may already contain runtime output.


def check(capture, serial, check_vm=False):
    width, height, pixels = read_ppm(capture)
    rows = expected_rows(serial.read_text(), width, check_vm)
    if len(rows) * 16 > height:
        raise ValueError('boot summary wrapped around the display; capture is unsuitable')
    font = load_font()
    mismatch = 0
    first = None
    for y in range(len(rows) * 16):
        line = rows[y // 16]
        for x in range(width):
            col, dx = divmod(x, 12)
            dy = y % 16
            bits = font[ord(line[col])] if col < len(line) else [0] * 7
            white = dy < 14 and dx < 10 and bits[dy // 2] & (1 << (4 - dx // 2))
            expected = b'\xff' * 3 if white else b'\0' * 3
            offset = (y * width + x) * 3
            if pixels[offset:offset + 3] != expected:
                mismatch += 1
                if first is None:
                    first = [x, y]
    return {'capture': str(capture), 'serial': str(serial), 'width': width,
            'height': height, 'rows_checked': len(rows), 'check_vm': check_vm,
            'pixels_checked': len(rows) * 16 * width,
            'mismatched_pixels': mismatch, 'first_mismatch': first,
            'passed': mismatch == 0}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('capture', type=Path)
    parser.add_argument('serial', type=Path)
    parser.add_argument('--check-vm', action='store_true')
    args = parser.parse_args()
    try:
        result = check(args.capture, args.serial, args.check_vm)
    except (ValueError, OSError, UnicodeError) as error:
        parser.exit(2, f'{error}\n')
    print(json.dumps(result, indent=2))
    raise SystemExit(0 if result['passed'] else 1)


if __name__ == '__main__':
    main()
