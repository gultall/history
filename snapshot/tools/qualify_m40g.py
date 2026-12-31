#!/usr/bin/env python3
"""Play both installed native games using QEMU pointer events and scanout."""
import argparse
import json
from pathlib import Path
import struct

from PIL import Image

from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m32a_login import boot_image
from qualify_m34a import ICON_DIR, opaque_points
from qualify_m34d import boot
from qualify_m36a import ALICE
from qualify_m36b import menu
from qualify_m39a import capture_png, dialog_active
from qualify_m40e import Desktop, observed_file, root_window

BACKGROUND = bytes.fromhex('202832')
IVORY = (250, 230, 190)
RED = (216, 86, 88)
CROWN = (186, 120, 35)
CRIMSON_CROWN = (253, 210, 89)
MARK = (255, 230, 152)
ACCENT = bytes.fromhex('f4cb79')
NUMBER = tuple(tuple(bytes.fromhex(color)) for color in (
    'edf1f5', '99c6ff', 'a9e2ac', 'ffad9b', 'd5b6fa', 'ffbd91', '9be6dd', 'ffe097', 'ffffff',
))
CHECKERS = (480, 462)
MINES = (690, 462)


def rgb(raw):
    return raw[0], raw[1], raw[2]


def close(raw, target, tol=16):
    r, g, b = rgb(raw)
    return abs(r - target[0]) <= tol and abs(g - target[1]) <= tol and abs(b - target[2]) <= tol


def is_covered(raw):
    r, g, b = rgb(raw)
    return r + g + b >= 260 and b >= r


def is_detonated(raw):
    r, g, b = rgb(raw)
    return r >= 100 and r - g >= 50


def is_open(raw):
    r, g, b = rgb(raw)
    return r < 85 and g < 90 and b < 100


def has_flag(tile_rgb):
    for offset in range(0, len(tile_rgb), 3):
        r, g, b = tile_rgb[offset], tile_rgb[offset + 1], tile_rgb[offset + 2]
        if r >= 175 and r - g >= 70 and r - b >= 70:
            return True
    return False


def match_number(tile_rgb, tol=12):
    for n in range(1, 9):
        tr, tg, tb = NUMBER[n]
        for offset in range(0, len(tile_rgb), 3):
            r, g, b = tile_rgb[offset], tile_rgb[offset + 1], tile_rgb[offset + 2]
            if abs(r - tr) <= tol and abs(g - tg) <= tol and abs(b - tb) <= tol:
                return n
    return 0


def has_clue_ink(tile_rgb):
    for offset in range(0, len(tile_rgb), 3):
        r, g, b = tile_rgb[offset], tile_rgb[offset + 1], tile_rgb[offset + 2]
        if max(r, g, b) >= 115:
            return True
    return False


def launch(screen, name, size):
    row = screen.search(name, opaque_points(ICON_DIR / f'{name.lower()}.png'), f'{name}-icon')
    screen.click(260, row + 12)
    screen.move(786, screen.top - 12)
    return root_window(screen, size, f'{name}-window', (1, 26), BACKGROUND)


def checkers(desktop):
    screen = desktop.screen
    x, y = origin = launch(screen, 'Checkers', CHECKERS)
    tile = 48

    def center(square):
        row, col = divmod(square, 8)
        return x + 48 + col * tile + tile // 2, y + 69 + row * tile + tile // 2

    def piece(im, square):
        return pixel(im, *center(square))

    def click(square):
        screen.click(*center(square))
        screen.move(786, screen.top - 12)

    initial = screen.see('checkers-initial', lambda im: close(piece(im, 40), IVORY))
    initial_board = region(initial, x + 48, y + 69, 384, 384)
    route = [
        (40, 33), (44, 37), (42, 28), (33, 19), (46, 39), (28, 21),
        (55, 37), (53, 35), (35, 17), (49, 42), (42, 28), (28, 10),
        (58, 49), (37, 19), (39, 21), (19, 5), (21, 3), (5, 23),
    ]
    for index, (source, dest) in enumerate(route):
        click(source)
        screen.see(f'checkers-legal-{index:02}', lambda im: close(piece(im, dest), MARK))
        if index == 0:
            capture_png(desktop.guest, desktop.output, 'checkers-selection')
        click(dest)
        frame = screen.see(f'checkers-play-{index:02}',
                           lambda im: not close(piece(im, dest), MARK)
                           and not close(piece(im, source), IVORY)
                           and not close(piece(im, source), CROWN))
        if index == 2:
            assert not (close(piece(frame, 35), RED) or close(piece(frame, 35), IVORY)
                        or close(piece(frame, 35), CROWN)), 'capture must remove the jumped checker'
            capture_png(desktop.guest, desktop.output, 'checkers-capture')
        if index == 15:
            assert close(piece(frame, 5), CROWN), 'reach the far rank and promote'
            capture_png(desktop.guest, desktop.output, 'checkers-king')
    expected_scores = struct.pack('<I', (3 << 30) | (((1 << 30) - 1) - 35))
    observed_file(desktop, '/home/alice/.checkers-scores-v1', lambda raw: raw == expected_scores)
    menu(screen, origin, 67, 1, 'checkers-scores')
    screen.see('checkers-scores-displayed', lambda im: pixel(im, x + 19, y + 288)
               == bytes.fromhex('3e5674'))
    capture_png(desktop.guest, desktop.output, 'checkers-scores')
    menu(screen, origin, 67, 0, 'checkers-new-game')
    screen.see('checkers-restarted', lambda im: region(im, x + 48, y + 69, 384, 384)
               == initial_board)
    for index, (source, dest) in enumerate([(44, 37), (51, 44), (42, 28), (40, 33), (58, 51)]):
        click(source)
        screen.see(f'checkers-crimson-legal-{index:02}', lambda im: close(piece(im, dest), MARK))
        click(dest)
        frame = screen.see(f'checkers-crimson-play-{index:02}',
                           lambda im: not close(piece(im, dest), MARK)
                           and not close(piece(im, source), IVORY))
    assert close(piece(frame, 58), CRIMSON_CROWN), 'computer must promote to crimson king'
    capture_png(desktop.guest, desktop.output, 'checkers-crimson-king')
    menu(screen, origin, 20, 0, 'checkers-exit')
    screen.see('terminal-survives-checkers', lambda im: dialog_active(im, desktop.terminal, (512, 288)))
    print('Checkers capture, promotion, win, persisted score, restart and Exit passed.', flush=True)


def neighbors(index, width=9, height=9):
    row, col = divmod(index, width)
    return {y * width + x for y in range(max(0, row - 1), min(row + 2, height))
            for x in range(max(0, col - 1), min(col + 2, width))} - {index}


class MineWindow:
    def __init__(self, desktop, origin):
        self.desktop, self.screen = desktop, desktop.screen
        self.origin = origin
        self.x, self.y = origin

    def cell(self, index, cols=9, rows=9, width=MINES[0], height=MINES[1]):
        tile = min(30, (width - 24) // cols, (height - 78) // rows)
        row, col = divmod(index, cols)
        return self.x + (width - tile * cols) // 2 + col * tile, self.y + 69 + row * tile, tile

    def click(self, index, name='left', cols=9, rows=9, width=MINES[0], height=MINES[1]):
        x, y, tile = self.cell(index, cols, rows, width, height)
        self.screen.move(x + tile // 2, y + tile // 2)
        mouse(self.desktop.guest, button(True, name))
        mouse(self.desktop.guest, button(False, name))

    def readout(self, im, cols=9, rows=9, width=MINES[0], height=MINES[1]):
        board = []
        for index in range(cols * rows):
            x, y, tile = self.cell(index, cols, rows, width, height)
            bevel = pixel(im, x + 1, y + 1)
            inner = pixel(im, x + 2, y + 2)
            if is_detonated(inner):
                board.append('!')
            elif is_covered(bevel):
                tile_rgb = region(im, x + 2, y + 2, tile - 4, tile - 4)
                board.append('F' if has_flag(tile_rgb) else '?')
            else:
                assert is_open(inner), (index, rgb(bevel), rgb(inner))
                pad = max(2, tile // 7)
                colors = region(im, x + pad, y + pad, tile - 2 * pad, tile - 2 * pad)
                board.append(match_number(colors))
        return board

    def read(self, label, previous=None, cols=9, rows=9, width=MINES[0], height=MINES[1]):
        self.screen.move(786, self.screen.top - 12)
        frame = self.screen.see(
            label,
            lambda im: (previous is None or self.readout(im, cols, rows, width, height) != previous),
        )
        return self.readout(frame, cols, rows, width, height)

    def menu(self, index, label):
        menu(self.screen, self.origin, 67, index, label)


def solve_mines(game, board, attempt):
    """Use exposed numbers and flags only. Restart when a guess hits a mine."""
    saw_flag = saw_chord = False
    moves = 0
    while '?' in board and '!' not in board:
        covered = {i for i, cell in enumerate(board) if cell == '?'}
        flagged = {i for i, cell in enumerate(board) if cell == 'F'}
        hints = {}
        for i, cell in enumerate(board):
            if isinstance(cell, int):
                nearby = neighbors(i)
                hidden = frozenset(nearby & covered)
                if hidden:
                    hints[hidden] = (cell - len(nearby & flagged), i)
        label = f'mines-{attempt}-{moves:02}'
        before = board
        if (chord := next((i for count, i in hints.values() if count == 0), None)) is not None:
            game.click(chord)
            board = game.read(f'{label}-chord', before)
            assert isinstance(board[chord], int)
            if not saw_chord:
                capture_png(game.desktop.guest, game.desktop.output, 'mines-chord')
            saw_chord = True
        elif (certain := next((cells for cells, (count, _) in hints.items() if count == len(cells)), None)):
            mark = min(certain)
            game.click(mark, 'right')
            board = game.read(f'{label}-flag', before)
            assert board[mark] == 'F'
            if not saw_flag:
                capture_png(game.desktop.guest, game.desktop.output, 'mines-flag')
            saw_flag = True
        else:
            safe = set()
            for left, (count, _) in hints.items():
                for right, (other, _) in hints.items():
                    if left < right and count == other:
                        safe.update(right - left)
            # If deduction is exhausted, choose a cell with the lowest local
            # mine density. The observer never reads the hidden board.
            pick = min(safe) if safe else min(covered, key=lambda i: (
                max((count / len(cells) for cells, (count, _) in hints.items()
                     if i in cells), default=(10 - len(flagged)) / len(covered)), i))
            game.click(pick)
            board = game.read(f'{label}-reveal', before)
        moves += 1
    return '?' not in board and '!' not in board, saw_flag, saw_chord


def verify_expert_resize(desktop, game):
    """Exercise R40G-01 across both sides of the Expert playable width boundary."""
    screen = desktop.screen
    cols, rows = 30, 16
    x, y = game.origin
    game.click(0, 'right', cols, rows)
    flagged = game.read('expert-pregame-flag', cols=cols, rows=rows)
    assert flagged[0] == 'F'
    game.click(1, 'left', cols, rows)
    full_board = game.read('expert-first-reveal', flagged, cols=cols, rows=rows)
    clues = [i for i, cell in enumerate(full_board) if isinstance(cell, int) and cell > 0]
    assert full_board[0] == 'F' and clues, 'Expert reveal must keep the flag and expose clues'
    capture_png(desktop.guest, desktop.output, 'mines-expert-full')

    # Narrow via the normal right border to 446 px (tile = 14, minimum playable).
    min_w = 446
    drag_y = y + 200
    screen.drag(x + MINES[0] + 2, drag_y, x + min_w + 2, drag_y)
    screen.move(786, screen.top - 12)

    def min_playable_ok(im):
        if pixel(im, x + min_w + 20, drag_y) == BACKGROUND:
            return False
        visible_clues = 0
        for index in clues:
            cx, cy, tile = game.cell(index, cols, rows, width=min_w)
            pad = max(2, tile // 7)
            if has_clue_ink(region(im, cx + pad, cy + pad, tile - 2 * pad, tile - 2 * pad)):
                visible_clues += 1
        return visible_clues == len(clues)

    screen.see('expert-min-playable', min_playable_ok)
    capture_png(desktop.guest, desktop.output, 'mines-expert-min-playable')

    # Narrow further to 294 px (tile = 9 < 14): resize notice must replace the grid
    # and suspend board input while preserving game state.
    narrow_w = 294
    screen.drag(x + min_w + 2, drag_y, x + narrow_w + 2, drag_y)
    screen.move(786, screen.top - 12)
    screen.see(
        'expert-narrow-notice',
        lambda im: region(im, x + 20, y + 70, narrow_w - 40, 220).count(ACCENT) >= 12,
    )
    capture_png(desktop.guest, desktop.output, 'mines-expert-narrow-notice')

    # Click inside the suspended playfield area; board state must remain untouched.
    screen.click(x + narrow_w // 2, y + 160)
    screen.move(786, screen.top - 12)

    # Restore full width and verify every clue and the flag survived intact.
    screen.drag(x + narrow_w + 2, drag_y, x + MINES[0] + 2, drag_y)
    screen.move(786, screen.top - 12)
    restored = game.read('expert-restored', cols=cols, rows=rows)
    assert restored == full_board, 'restored Expert board must preserve every clue and flag'


def mines(desktop):
    screen = desktop.screen
    game = MineWindow(desktop, launch(screen, 'Minesweeper', MINES))
    for index, cols, rows, label in [(2, 16, 16, 'intermediate'), (3, 30, 16, 'expert')]:
        game.menu(index, label)
        x, y, _ = game.cell(rows * cols - 1, cols, rows)
        screen.see(f'{label}-grid', lambda im: is_covered(pixel(im, x + 1, y + 1)))

    verify_expert_resize(desktop, game)

    game.menu(1, 'beginner')
    bx, by, _ = game.cell(80, 9, 9)
    screen.see('beginner-grid', lambda im: is_covered(pixel(im, bx + 1, by + 1)))

    saw_flag = saw_chord = False
    for attempt in range(6):
        if attempt:
            game.menu(0, f'mines-new-{attempt}')
        initial = game.read(f'mines-covered-{attempt}')
        assert initial == ['?'] * 81
        game.click(40)
        board = game.read(f'mines-first-safe-{attempt}', initial)
        assert board[40] == 0 and all(isinstance(board[cell], int) for cell in neighbors(40))
        if attempt == 0:
            capture_png(desktop.guest, desktop.output, 'mines-first-reveal')
            top = lambda im: region(im, game.x + 18, game.y + 34, 300, 16)
            first = screen.see('mines-timer-initial', lambda im: True)
            screen.see('mines-timer-advanced', lambda im: top(im) != top(first))
        won, flagged, chorded = solve_mines(game, board, attempt)
        saw_flag |= flagged
        saw_chord |= chorded
        if won:
            break
    else:
        raise AssertionError('no Beginner win in six observed games')
    assert saw_flag and saw_chord
    raw = observed_file(desktop, '/home/alice/.minesweeper-beginner-v1',
                        lambda data: data is not None and len(data) == 4)
    seconds, = struct.unpack('<I', raw)
    assert seconds > 0
    capture_png(desktop.guest, desktop.output, 'mines-won')
    menu(screen, game.origin, 20, 0, 'mines-exit')
    screen.see('terminal-survives-mines', lambda im: dialog_active(im, desktop.terminal, (512, 288)))

    game = MineWindow(desktop, launch(screen, 'Minesweeper', MINES))
    game.menu(4, 'mines-best-times')
    x, y = game.origin
    check = screen.see('mines-best-times-relaunched', lambda im: pixel(im, x + 19, y + 288)
                       == bytes.fromhex('3e5674'))
    best_row = region(check, x + 134, y + 75, 75, 20)
    bright_ink = sum(
        1 for off in range(0, len(best_row), 3)
        if best_row[off] >= 200 and best_row[off + 1] >= 200 and best_row[off + 2] >= 200
    )
    assert bright_ink > 10, f'expected relaunched Best Times value in INK, got {bright_ink} pixels'
    capture_png(desktop.guest, desktop.output, 'mines-best-times-relaunched')

    # Trigger an ordinary Expert mine hit to capture authored mine & wrong-flag artwork.
    game.menu(3, 'mines-expert-loss-setup')
    ex, ey, _ = game.cell(30 * 16 - 1, 30, 16)
    screen.see('expert-loss-grid', lambda im: is_covered(pixel(im, ex + 1, ey + 1)))
    game.click(0, 'right', 30, 16)
    board = game.read('expert-loss-flag', cols=30, rows=16)
    for target in range(1, 30 * 16):
        if board[target] != '?':
            continue
        game.click(target, 'left', 30, 16)
        board = game.read(f'expert-loss-{target}', board, cols=30, rows=16)
        if '!' in board:
            capture_png(desktop.guest, desktop.output, 'mines-mine-revealed')
            break
    else:
        raise AssertionError('expected an Expert mine hit to capture revealed mines')

    menu(screen, game.origin, 20, 0, 'mines-final-exit')
    screen.see('terminal-survives-final-exit', lambda im: dialog_active(im, desktop.terminal, (512, 288)))
    print(f'Minesweeper difficulties, resize boundary, reveal, flag, chord, mine loss, timer, win and persisted {seconds} s passed.', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--build-date')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    with boot(disk, output, 'games', args.accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        splash = guest.capture('version', display=0)
        label_pixels(splash, 'Milestone 40g', 181, build_date=args.build_date)
        with Image.open(splash) as image:
            image.save(output / 'splash-version.png')
        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)
        desktop.shell('fetch > ~/m40g-fetch && cat /sys/summary > ~/m40g-summary')
        for filename, guest_name in [('fetch.txt', 'fetch'), ('sys-summary.json', 'summary')]:
            raw = observed_file(desktop, f'/home/alice/m40g-{guest_name}', lambda data: data and b'0.40.7' in data)
            (output / filename).write_bytes(raw)
        assert b'Milestone 40g' in (output / 'fetch.txt').read_bytes()
        assert json.loads((output / 'sys-summary.json').read_bytes())['kernel_release'] == '0.40.7'
        try:
            checkers(desktop)
            mines(desktop)
        except (AssertionError, ValueError):
            capture_png(guest, output, 'qualification-failure')
            raise


if __name__ == '__main__':
    main()
