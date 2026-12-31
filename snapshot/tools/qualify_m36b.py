#!/usr/bin/env python3
"""Exercise the installed M36b desktop using QEMU pointer and keyboard input."""
import argparse
from itertools import combinations
from pathlib import Path
import time

from qualify_m16 import pixel, read_ppm
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import BUILT_INS, ICONS, ICON_DIR, Launcher, ROW, artwork, opaque_points
from m36_launcher import (
    ACTIVE, TEAL, ModernLauncher, active_origin,
    launcher as current_launcher,
)
from qualify_m34c import TITLE
from qualify_m34d import boot, data_snapshot, read_file
from qualify_m36a import ALICE, close_welcome
from qualify_m37a_administrator import wait_file

BAR = bytes.fromhex('282f3a')
SELECT = bytes.fromhex('32548a')
BOARD = bytes.fromhex('1c3936')
EDIT_STATUS = bytes.fromhex('262930')
ICONS.update({name: opaque_points(ICON_DIR / f'{name}.png') for name in
              ['pine-pairs', 'scopa', 'summit-stacks']})
NAME_LIST = sorted(BUILT_INS
                   + ['pine-pairs', 'scopa', 'summit-stacks'])
RAW_WIDTH, RAW_HEIGHT = 96, 144
SCOPA_RAIL = bytes.fromhex("24443b")
CARD_EDGE = bytes.fromhex("abb2a4")
FRENCH_EDGE = bytes.fromhex("0d2322")
DIALOG_HEADER = bytes.fromhex("385047")
DECKS = Path(__file__).resolve().parents[1] / "vendor" / "playing-cards"


class MilestoneLauncher(Launcher):
    def menu(self):
        self.key('meta_l')
        self.see('menu', self.is_open)

def art_index(deck, count, width, height, visible=None):
    stride = 768 + RAW_WIDTH * RAW_HEIGHT
    art = (DECKS / f'{deck}.deck').read_bytes()
    assert len(art) == (count + 1) * stride
    addresses = [row * RAW_HEIGHT // height * RAW_WIDTH + col * RAW_WIDTH // width
                 for row in range(height if visible is None else visible) for col in range(width)]
    faces = {}
    for card in range(count):
        base = card * stride
        palette = [art[base + i:base + i + 3] for i in range(0, 768, 3)]
        indices = memoryview(art)[base + 768:base + stride]
        face = b''.join(palette[indices[index]] for index in addresses)
        faces[face] = card
    assert len(faces) == count
    return faces

def active(image):
    return active_origin(image, bytes.fromhex("374b63"))

def launch(screen, name):
    row = screen.search(name.replace('-', ' '), ICONS[name], f'{name}-search')
    screen.click(260, row + 12)
    screen.move(786, screen.top - 14)
    def launched(im):
        origin = active(im)
        if origin is None:
            return False
        x, y = origin
        expected = {'editor': bytes.fromhex('161d28'), 'scopa': SCOPA_RAIL}.get(name, BOARD)
        return pixel(im, x + 1, y + 25) == expected

    origin = active(screen.see(f'{name}-launched', launched))
    x, y = origin
    if origin != (37, 65):
        screen.drag(x + 110, y - 15, 37 + 110, 65 - 15)
        screen.move(786, screen.top - 14)
        screen.see(f'{name}-repositioned', lambda im: active(im) == (37, 65))
    return (37, 65)

def menu(screen, origin, header, item, name):
    x, y = origin
    screen.click(x + header, y + 12)
    screen.move(786, screen.top - 14)
    screen.see(f'{name}-menu', lambda im: pixel(im, x + header - 5, y + 2) == bytes.fromhex('2d5ba0'))
    screen.click(x + header, y + 36 + item * 25)
    screen.move(786, screen.top - 14)

def scopa_row(image, x, y, top, width, height, faces):
    cards = []
    begin = None
    for offset in range(609):
        on_edge = offset < 608 and pixel(image, x + offset, y + top) == CARD_EDGE
        if on_edge and begin is None:
            begin = offset
        elif not on_edge and begin is not None:
            if offset - begin == width:
                face = region(image, x + begin + 1, y + top + 1, width - 2, height - 2)
                if face not in faces:
                    return None
                cards.append((faces[face], x + begin + width // 2, y + top + height // 2))
            begin = None
    return cards


def hand(image, x, y, hand_faces):
    return scopa_row(image, x, y, 305, 66, 99, hand_faces)


def table(image, x, y, table_faces):
    large, small = table_faces
    primary = scopa_row(image, x, y, 154, 63, 95, large)
    if primary is None or primary:
        return primary
    upper = scopa_row(image, x, y, 130, 47, 70, small)
    lower = scopa_row(image, x, y, 206, 47, 70, small)
    return None if upper is None or lower is None else upper + lower


def summit_plan(opening):
    """Expose or build an ordered pair using legal single-card setup moves."""
    def fits(card, parent):
        return card // 4 + 1 == parent // 4 and (card % 4 < 2) != (parent % 4 < 2)

    # Holding cells are interchangeable. Foundations are represented in suit
    # order so an ace placement does not create four equivalent search states.
    initial = (opening, 0, (-1, -1, -1, -1))
    frontier = [(*initial, ())]
    seen = {initial}
    for depth in range(6):
        next_frontier = []
        for stacks, parked, foundations, moves in frontier:
            for source, stack in enumerate(stacks):
                if len(stack) < 2:
                    continue
                anchor, end = stack[-2:]
                if not fits(end, anchor):
                    continue
                for dest, target in enumerate(stacks):
                    if dest == source or len(target) > 7:
                        continue
                    capacity = (5 - parked) << sum(not col for i, col in enumerate(stacks) if i != dest)
                    if capacity >= 2 and (not target or fits(anchor, target[-1])):
                        return moves + ((source, len(stack) - 2, dest),)
            if depth == 5:
                continue
            for source, stack in enumerate(stacks):
                if not stack:
                    continue
                card = stack[-1]
                # Prefer direct or foundation moves before occupying a free cell.
                for dest, target in enumerate(stacks + ((), ())):
                    if dest == source:
                        continue
                    new = list(stacks)
                    new[source] = stack[:-1]
                    move_dest, new_parked, new_foundations = dest, parked, foundations
                    if dest == 8:
                        if parked >= 3:
                            continue
                        move_dest, new_parked = 8 + parked, parked + 1
                    elif dest == 9:
                        rank, suit = divmod(card, 4)
                        if foundations[suit] + 1 != rank:
                            continue
                        move_dest = 12 + suit
                        updated = list(foundations)
                        updated[suit] = rank
                        new_foundations = tuple(updated)
                    elif not target or len(target) < 9 and fits(card, target[-1]):
                        if not target and len(stack) == 1:
                            continue
                        new[dest] += (card,)
                    else:
                        continue
                    state = (tuple(new), new_parked, new_foundations)
                    if state in seen:
                        continue
                    seen.add(state)
                    next_frontier.append((*state, moves + ((source, len(stack) - 1, move_dest),)))
        frontier = next_frontier
    raise AssertionError('no legal Summit Stacks run found within five setup moves')


def summit_run(screen, origin, image):
    x, y = origin
    # Even a nine-card column leaves 19 artwork scanlines before the next border.
    faces = art_index("french", 52, 55, 76, 19)
    slot_faces = art_index("french", 52, 56, 77, 19)

    def top(row, length):
        return 163 + row * min(25, 165 // max(1, length - 1))

    def read(im, column, row, length):
        return faces.get(region(im, x + 25 + 71 * column, y + 1 + top(row, length), 55, 19))

    lengths = [7] * 4 + [6] * 4
    stacks = [tuple(read(image, col, row, length) for row in range(length))
              for col, length in enumerate(lengths)]
    assert {card for stack in stacks for card in stack} == set(range(52))
    plan = summit_plan(tuple(stacks))
    print(f'Summit Stacks legal setup: {plan[:-1]}; pair transfer: {plan[-1]}', flush=True)
    foundations = {}
    for number, (source, row, dest) in enumerate(plan):
        moving = stacks[source][row:]
        screen.click(x + 49 + 71 * source, y + 9 + top(row, len(stacks[source])))
        stacks[source] = stacks[source][:row]
        if dest < 8:
            length = len(stacks[dest])
            screen.click(x + 49 + 71 * dest, y + 9 + top(max(0, length - 1), length))
            stacks[dest] += moving
            label = 'summit-stacks-run-moved' if len(moving) == 2 else f'summit-setup-{number}'
            screen.move(786, screen.top - 14)
            screen.see(label, lambda im: tuple(
                read(im, dest, row, len(stacks[dest]))
                for row in range(length, len(stacks[dest]))) == moving)
        else:
            if dest < 12:
                left = 24 + (dest - 8) * 65
            else:
                suit = dest - 12
                left = 324 + foundations.setdefault(suit, len(foundations)) * 65
            screen.click(x + left + 21, y + 95)
            screen.move(786, screen.top - 14)
            screen.see(f'summit-setup-{number}', lambda im:
                       slot_faces.get(region(im, x + left + 1, y + 68, 56, 19)) == moving[0]
                       and (not stacks[source] or read(im, source, len(stacks[source]) - 1,
                                                       len(stacks[source])) == stacks[source][-1]))


def solitaire(screen, name):
    x, y = origin = launch(screen, name)
    game_header = {'pine-pairs': 138, 'summit-stacks': 165}[name]
    board = lambda im: region(im, x + 16, y + 54, 520, 345)
    initial = screen.see(f'{name}-initial-deal', lambda im: active(im) == origin)
    menu(screen, origin, game_header, 0, f'{name}-new-deal')
    started = screen.see(f'{name}-dealt', lambda im: board(im) != board(initial)
                         and pixel(im, x + game_header - 5, y + 2) == bytes.fromhex("364a62"))
    if name == 'pine-pairs':
        for index in (0, 7):
            first = 33 + index * 61
            screen.click(x + first + 17, y + 327)
            screen.click(x + first + 78, y + 327)
            screen.move(786, screen.top - 14)
            time.sleep(.4)
            frame = read_ppm(screen.guest.capture(f'{name}-pair-{index}', display=screen.display))
            if pixel(frame, x + first + 7, y + 347) == BOARD:
                break
        else:
            raise AssertionError('no exposed pair removed')
    else:
        screen.click(x + 49, y + 335)
        screen.click(x + 48, y + 102)
        screen.move(786, screen.top - 14)
        screen.see(f'{name}-move', lambda im: pixel(im, x + 24, y + 127) == FRENCH_EDGE)
    menu(screen, origin, game_header, 1, f'{name}-restart')
    replayed = screen.see(f'{name}-replayed', lambda im: board(im) == board(started))
    if name == 'summit-stacks':
        summit_run(screen, origin, replayed)
    menu(screen, origin, game_header, 2, f'{name}-scores')
    screen.see(f'{name}-score-list', lambda im: pixel(im, x + 170, y + 68) == BAR)
    menu(screen, origin, 20, 1, f'{name}-exit')
    wait_game_exit(screen, origin, f'{name}-exited')


def simultaneous_windows(screen):
    previous = None
    saved = []
    for name in ('pine-pairs', 'summit-stacks', 'scopa'):
        row = screen.search(name.replace('-', ' '), ICONS[name], f'{name}-search')
        screen.click(260, row + 12)
        screen.move(786, screen.top - 14)
        before = screen.see(f'{name}-open', lambda im: active(im) not in (None, previous))
        x, y = previous = active(before)
        if name == 'scopa':
            break
        bounds = (x + 20, y + 70, 340, 250)
        if name == 'pine-pairs':
            screen.click(x + 50, y + 329)
        else:
            screen.click(x + 49, y + 335)
            screen.click(x + 48, y + 102)
        screen.move(786, screen.top - 14)
        after = screen.see(f'{name}-played', lambda im: region(im, *bounds) != region(before, *bounds)
                           and (name == 'pine-pairs'
                                or pixel(im, x + 24, y + 127) == FRENCH_EDGE))
        saved.append((name, previous, bounds, region(after, *bounds)))
    for name, origin, bounds, expected in reversed(saved):
        menu(screen, previous, 20, 1, 'close-current-game')
        screen.see(f'{name}-preserved', lambda im: active(im) == origin
                   and region(im, *bounds) == expected)
        previous = origin
    print('Three game windows coexisted. Closing Scopa and Summit Stacks preserved the other deals.')


def scopa(screen):
    hand_faces = art_index("neapolitan", 40, 64, 97)
    table_faces = (art_index("neapolitan", 40, 61, 93), art_index("neapolitan", 40, 45, 68))
    x, y = origin = launch(screen, 'scopa')
    intro = screen.see('scopa-initial', lambda im: len(hand(im, x, y, hand_faces) or ()) == 3)
    def instruction(im):
        return region(im, x + 23, y + 269, 265, 16)
    ready_line = instruction(intro)

    def dialog_origin(im):
        width, height, rgb = im
        marker = DIALOG_HEADER * 32
        for row in range(29, height):
            start = row * width * 3
            at = rgb.find(marker, start, start + width * 3)
            if at >= start and (at - start) % 3 == 0:
                left = (at - start) // 3
                modern_title = left + 100 < width and pixel(im, left + 100, row - 24) == ACTIVE
                if modern_title or pixel(im, left + 1, row - 21) == TITLE:
                    return (left, row)
        return None

    def positioned_dialog(im):
        # The owned window centers over the 608 × 420 parent.
        return dialog_origin(im) == (x + (608 - 470) // 2, y + (420 - 216) // 2)

    def dialog_button(where, px, py):
        dx, dy = where
        return dx + px * 470 // 608, dy + 24 + (py - 24) * (216 - 24) // (420 - 24)

    def flying(im):
        region_rgb = region(im, x + 245, y + 145, 122, 105)
        return bytes.fromhex('eed274') * 12 in region_rgb

    menu(screen, origin, 93, 0, 'scopa-new-deal')
    screen.see('scopa-computer-flight', flying)
    def first_hand(im):
        cards = hand(im, x, y, hand_faces)
        return (active(im) == origin and pixel(im, x + 88, y + 2) == bytes.fromhex("364a62")
                and cards is not None and len(cards) == 3 and instruction(im) == ready_line
                and table(im, x, y, table_faces) is not None)
    image = screen.see('scopa-first-hand', first_hand)
    def check_stock(frame, has_cards):
        assert pixel(frame, x + 23, y + 61) == (CARD_EDGE if has_cards else SCOPA_RAIL)
        assert region(frame, x + 69, y + 72, 82, 26) == SCOPA_RAIL * (82 * 26)

    check_stock(image, True)
    initial = region(image, x + 16, y + 54, 520, 353)

    human_captures = 0
    chooser_seen = False
    broom_seen = False
    for turn in range(18):
        current = hand(image, x, y, hand_faces)
        available = table(image, x, y, table_faces)
        assert current and available is not None, (turn, current, available)
        plays = []
        for card, hx, hy in current:
            value = card // 4 + 1
            exact = next((entry for entry in available if entry[0] // 4 + 1 == value), None)
            sums = sorted(tuple(sorted(c[0] for c in comb))
                          for size in range(2, min(value, len(available)) + 1)
                          for comb in combinations(available, size)
                          if sum(c[0] // 4 + 1 for c in comb) == value) if exact is None else []
            choices = [(exact[0],)] if exact is not None else sums or [()]
            for index, mask in enumerate(choices):
                plays.append((not chooser_seen and len(choices) > 1, len(mask), card, hx, hy, index,
                              mask, len(choices)))
        _, _, card, hx, hy, index, choice, options = max(plays)

        def play(check_cancel=False):
            screen.click(hx, hy)
            if options > 1:
                if check_cancel:
                    before = screen.see('scopa-capture-dialog', positioned_dialog)
                    screen.click(hx, hy)  # The card is below the dialog frame.
                    time.sleep(.09)
                    screen.see('scopa-parent-blocked', positioned_dialog)
                    screen.click(*dialog_button(dialog_origin(before), 502, 381))
                    screen.see('scopa-capture-cancelled',
                               lambda im: active(im) == origin and hand(im, x, y, hand_faces) == current)
                    screen.click(hx, hy)
                frame = screen.see('scopa-capture-options', positioned_dialog)
                where = dialog_origin(frame)
                for _ in range(index // 3):
                    screen.click(*dialog_button(where, 205, 381))
                screen.click(*dialog_button(where, 128, 109 + index % 3 * 90))
            screen.move(786, screen.top - 14)

        play(check_cancel=not chooser_seen)
        chooser_seen |= options > 1
        if turn == 0:
            screen.see('scopa-player-flight', flying)
        if choice and len(choice) == len(available) and turn < 17 and not broom_seen:
            screen.see('scopa-broom', lambda im: bytes.fromhex('dfbc6b') * 12
                       in region(im, x + 50, y + 155, 490, 106))
            broom_seen = True

        def next_hand(im):
            nonlocal broom_seen
            if not broom_seen and bytes.fromhex('dfbc6b') * 12 in region(im, x + 50, y + 155, 490, 106):
                width, height, rgb = im
                (screen.guest.directory / 'scopa-broom.ppm').write_bytes(
                    f'P6\n{width} {height}\n255\n'.encode() + rgb)
                broom_seen = True
            if turn == 17:
                return positioned_dialog(im)
            new_hand = hand(im, x, y, hand_faces)
            expected = (1 - turn) % 3 + 1
            return (active(im) == origin and instruction(im) == ready_line and new_hand is not None
                    and len(new_hand) == expected and all(c[0] != card for c in new_hand)
                    and table(im, x, y, table_faces) is not None)

        image = screen.see(f'scopa-play-{turn + 1:02}', next_hand)
        if turn < 17:
            # The sixth three-card hand uses the final cards in the stock.
            check_stock(image, turn < 14)
        human_captures += bool(choice)
        if turn == 0:
            menu(screen, origin, 93, 1, 'scopa-restart')
            image = screen.see('scopa-replayed',
                               lambda im: region(im, x + 16, y + 54, 520, 353) == initial)
            play()
            image = screen.see('scopa-repeat-first-play', next_hand)
    assert human_captures
    where = dialog_origin(image)
    continue_button = dialog_button(where, 429, 396)
    continued = pixel(image, *continue_button) == bytes.fromhex('3b5068')
    screen.click(*dialog_button(where, 500, 382))
    completed = screen.see('scopa-score-dismissed', lambda im: active(im) == origin)
    expected_total = region(completed, x + 448, y + 395, 125, 20)
    screen.click(x + 488, y + 350)
    reopened = screen.see('scopa-score-reopened', positioned_dialog)
    where = dialog_origin(reopened)
    if continued:
        screen.click(*dialog_button(where, 273, 382))
        screen.move(786, screen.top - 14)
        screen.see('scopa-match-continued', lambda im: first_hand(im)
                   and region(im, x + 448, y + 395, 125, 20) == expected_total)
    else:
        screen.click(*dialog_button(where, 500, 382))
        screen.see('scopa-win-dismissed', lambda im: active(im) == origin)
    menu(screen, origin, 93, 2, 'scopa-high-scores')
    screen.see('scopa-score-list', lambda im: pixel(im, x + 170, y + 68) == BAR)
    menu(screen, origin, 20, 1, 'scopa-exit')
    wait_game_exit(screen, (x, y), 'scopa-exited')
    print(f'Scopa completed 36 plays with {human_captures} player captures. '
          f'Capture chooser={chooser_seen}, broom={broom_seen}, continued={continued}.', flush=True)


def wait_game_exit(screen, origin, label):
    x, y = origin
    if isinstance(screen, ModernLauncher):
        # A title can lose its active color before the old window and its
        # menu have stopped owning input. Observe the desktop underneath.
        screen.see(label, lambda im: active(im) is None and pixel(im, x + 320, y + 120) == TEAL)
    else:
        screen.see(label, lambda im: active(im) is None)


def editor_and_terminal(guest, screen, disk, out, home="/home/alice"):
    x, y = editor = launch(screen, 'editor')
    blank = screen.see('editor-body', lambda im: pixel(im, x + 1, y + 25) == bytes.fromhex('161d28'))
    from qualify_m39a import dialog_active, wait_dialog
    size = (512, 284)

    def discard(label, parent, cancel=True):
        dialog = wait_dialog(screen, parent, size, (448, 112), label)
        screen.key('esc' if cancel else 'left')
        if not cancel:
            screen.key('ret')
        screen.see(label + '-dismissed', lambda im: not dialog_active(im, dialog, (448, 112)))

    body = lambda im: region(im, x, y + 24, 175, 21)
    def glyph(im, column):
        return any(value > 110 for value in region(im, x + 6 + column * 10, y + 25, 9, 17))
    type_text(guest, 'A')
    screen.key('tab')
    type_text(guest, 'b')
    initial = screen.see('editor-tab-default', lambda im: glyph(im, 4))
    screen.chord('alt', 'f')
    screen.see('editor-file-mnemonic', lambda im: pixel(im, x + 88, y + 2) == bytes.fromhex('2d5ba0'))
    screen.key('ret')
    discard('editor-new-confirmation', editor)
    screen.see('new-cancelled', lambda im: active(im) == editor and body(im) == body(initial))
    menu(screen, editor, 20, 1, 'editor-tab-setting')
    wait_dialog(screen, editor, size, (490, 206), 'editor-tab-prompt')
    screen.chord('ctrl', 'a')
    type_text(guest, '8\n')
    wider = screen.see('editor-tab-wider', lambda im: active(im) == editor and glyph(im, 8) and not glyph(im, 4))
    assert body(wider) != body(blank)
    screen.chord('ctrl', 's')
    px, py = wait_dialog(screen, editor, size, (650, 390), 'editor-save-picker')
    screen.click(px + 180, py + 310)
    screen.chord('ctrl', 'a')
    type_text(guest, f'{home}/m36b-editor.txt\n')
    screen.see('editor-saved', lambda im: region(im, x + 5, y - 18, 110, 14) !=
               region(initial, x + 5, y - 18, 110, 14))
    path = f'{home}/m36b-editor.txt'
    wait_file(guest, disk, out, path, b'A\tb')
    screen.see('editor-focused-after-save', lambda im: active(im) == editor)
    type_text(guest, 'x')
    before = screen.see('editor-before-close', lambda im: body(im) != body(wider))
    edit_bytes = lambda im: region(im, x, y + 24, 91, 21)
    screen.chord('alt', 'f4')
    discard('alt-f4-confirm', editor)
    screen.see('alt-f4-cancelled', lambda im: active(im) == editor and edit_bytes(im) == edit_bytes(before))
    menu(screen, editor, 20, 2, 'editor-app-exit')
    discard('app-exit-confirms', editor)
    screen.see('app-exit-cancelled', lambda im: active(im) == editor and edit_bytes(im) == edit_bytes(before))
    # Move Editor out of the way without disturbing its dirty buffer.
    screen.drag(x + 110, y - 15, 380 + 110, 95 - 15)
    screen.move(786, screen.top - 14)
    row = screen.search('terminal', ICONS['terminal'], 'terminal-search')
    screen.click(260, row + 12)
    screen.move(786, screen.top - 14)
    origin = active(screen.see('terminal-open', lambda im: active(im) is not None))
    x, y = origin
    if origin != (37, 65):
        screen.drag(x + 110, y - 15, 147, 50)
        screen.move(786, screen.top - 14)
        screen.see('terminal-moved', lambda im: active(im) == (37,65))
        x, y = origin = (37,65)
    body = lambda im: region(im, x + 6, y + 53, 260, 178)
    black = bytes(260 * 178 * 3)
    screen.see('terminal-shell-ready', lambda im: sum(byte != 0 for byte in body(im)) > 300)
    type_text(guest, 'export M36B_CHECK=retained\n')
    type_text(guest, f'sleep 12 && write {home}/m36b-foreground survived\n')
    screen.see('terminal-visible-output', lambda im: body(im) != black)
    menu(screen, origin, 172, 0, 'terminal-clear')
    screen.see('terminal-cleared', lambda im: sum(1 for c in body(im) if c != 0) <= 80)
    screen.click(x + 66, y + 12)
    screen.see('terminal-menu-before-outside-click', lambda im: pixel(im, x + 60, y + 2) == bytes.fromhex('2d5ba0'))
    screen.click(715, 175)
    screen.move(786, screen.top - 14)
    screen.see('outside-click-consumed', lambda im: active(im) == origin
               and pixel(im, x + 60, y + 2) == bytes.fromhex('364a62'))
    screen.click(x + 66, y + 12)
    screen.see('terminal-menu-before-switch', lambda im: pixel(im, x + 60, y + 2) == bytes.fromhex('2d5ba0'))
    screen.chord('alt', 'tab')
    editor_text = lambda im: region(im, 380, 95 + 24, 200, 22)
    switched = screen.see('terminal-menu-dismissed-on-switch', lambda im: pixel(im, x + 60, y + 2) == bytes.fromhex('364a62')
                          and active(im) != origin)
    type_text(guest, 'z')
    screen.see('switched-editor-received-key', lambda im: editor_text(im) != editor_text(switched))
    screen.chord('alt', 'tab')
    screen.see('terminal-returned', lambda im: active(im) == origin)
    time.sleep(12)
    type_text(guest, f'printenv M36B_CHECK >{home}/m36b-terminal\n')
    time.sleep(2)
    screen.chord('alt', 'tab')
    screen.see('editor-focused-for-reopen', lambda im: active(im) != origin)
    screen.chord('alt', 'f4')
    discard('close-for-reopen', (380, 95), cancel=False)
    screen.see('editor-closed-for-reopen', lambda im: active(im) == origin)
    x, y = reopened = launch(screen, 'editor')
    menu(screen, reopened, 92, 1, 'editor-file-open')
    px, py = wait_dialog(screen, reopened, size, (650, 390), 'editor-open-picker')
    screen.click(px + 180, py + 310)
    screen.chord('ctrl', 'a')
    type_text(guest, f'{home}/m36b-editor.txt\n')
    screen.see('editor-tab-width-persists', lambda im: glyph(im, 8) and not glyph(im, 4))
    # Click the eighth column, then insert before the b at that tab stop.
    screen.click(x + 88, y + 32)
    type_text(guest, 'c')
    screen.see('editor-caret-at-tab-stop', lambda im: glyph(im, 8) and glyph(im, 9))
    menu(screen, reopened, 20, 1, 'editor-restore-inherited')
    sx, sy = wait_dialog(screen, reopened, size, (490, 206), 'inherit-tab-width')
    screen.click(sx + 385, sy + 25)
    screen.click(sx + 260, sy + 181)
    restored = screen.see('editor-inherited-width-restored', lambda im: active(im) == reopened
                          and glyph(im, 4) and glyph(im, 5) and not glyph(im, 8))
    # Return keyboard focus after the owned settings window has retired.
    screen.click(x + 66, y - 15)
    screen.see('editor-focused-for-save', lambda im: active(im) == reopened)
    screen.chord('ctrl', 's')
    status = lambda im: region(im, x + 6, y + 253, 300, 29)
    screen.see('editor-save-completed', lambda im: active(im) == reopened
               and status(im) != status(restored))
    live = wait_file(guest, disk, out, path, b'A\tcb')
    assert read_file(live, 'm36b-editor.txt') == b'A\tcb'
    print('Editor File menu, tab setting, both unsaved prompts and Terminal clear/switch exercised.', flush=True)


def scopa_menu_keys(guest, screen):
    x, y = launch(screen, 'scopa')
    game_open = lambda im: pixel(im, x + 83, y + 2) == bytes.fromhex('2d5ba0')
    screen.chord('alt', 'g')
    screen.see('scopa-mnemonic-before-deal', game_open)
    screen.key('esc')
    screen.see('scopa-menu-dismissed', lambda im: not game_open(im))

    # The first New Deal alternates the opening player to the computer.
    # Release Ctrl after the request reaches the app and before the
    # minimum 390 ms placement animation ends.
    guest.key('ctrl', True, display=1)
    guest.tap('n', display=1)
    time.sleep(.12)
    guest.key('ctrl', False, display=1)
    time.sleep(2)
    screen.chord('alt', 'g')
    screen.see('scopa-mnemonic-after-animation', game_open)
    print('Scopa accepted Alt+G after releasing Ctrl during the computer turn.', flush=True)


def compact_menus(guest, screen):
    def shrink(x, y, height):
        screen.drag(x + 300, y + height + 2, x + 300, y + 60)
        screen.move(786, screen.top - 14)

    def open_and_scroll(x, y, header, arrow, rows, name):
        screen.click(x + header, y + 12)
        screen.move(786, screen.top - 14)
        screen.see(f'compact-{name}-menu-open',
                   lambda im: pixel(im, x + header - 5, y + 2) == bytes.fromhex('2d5ba0'))
        # Only one 25-pixel row fits below the bar. The pointer can step
        # through each hidden row via the bottom half of the arrow column.
        for _ in range(rows):
            screen.click(x + arrow, y + 43)
        screen.move(786, screen.top - 14)
        screen.see(f'compact-{name}-menu-last-row', lambda im: pixel(im, x + arrow, y + 29)
                   == bytes.fromhex('edf1f5'))
        screen.click(x + header, y + 36)
        screen.move(786, screen.top - 14)

    x, y = launch(screen, 'scopa')
    shrink(x, y, 420)
    open_and_scroll(x, y, 93, 252, 2, 'scopa')
    screen.see('compact-scopa-high-scores', lambda im: pixel(im, x + 400, y + 28) == BAR)
    screen.chord('alt', 'f4')
    screen.see('compact-scopa-exited', lambda im: active(im) is None)

    x, y = launch(screen, 'editor')
    type_text(guest, 'compact menu saved this')
    shrink(x, y, 284)
    open_and_scroll(x, y, 92, 288, 3, 'editor')
    title = lambda im: region(im, x + 5, y - 18, 140, 14)
    prompt = screen.see('compact-editor-save-prompt',
                        lambda im: pixel(im, x + 58, y + 5) != SELECT)
    type_text(guest, '/home/alice/m36b-compact-menu.txt\n')
    screen.see('compact-editor-saved', lambda im: title(im) != title(prompt))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--windows-only', action='store_true', help='verify simultaneous game windows')
    mode.add_argument('--summit-only', action='store_true', help='play a legal Summit Stacks pair transfer')
    mode.add_argument('--scopa-only', action='store_true', help='play and score a Scopa deal')
    mode.add_argument('--menu-regression', choices=('scopa-keys', 'compact'),
                      help='exercise one corrected menu path')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    disk = boot_image(args.system, args.enrolled, out, installed_mode=True)
    with boot(disk, out, 'desktop', args.accel) as vm:
        vm.wait('SPLASH input window open', timeout=60)
        vm.capture('version', display=0)
        sign_in(vm, *ALICE, 1001, 1)
        launcher = current_launcher(vm, legacy=MilestoneLauncher)
        close_welcome(vm, launcher, 'welcome')
        if args.windows_only:
            simultaneous_windows(launcher)
            return
        if args.summit_only:
            solitaire(launcher, 'summit-stacks')
            return
        if args.scopa_only:
            scopa(launcher)
            return
        if args.menu_regression == 'scopa-keys':
            scopa_menu_keys(vm, launcher)
            return
        if args.menu_regression == 'compact':
            compact_menus(vm, launcher)
            data = data_snapshot(disk, out, 'compact-data.img', vm)
            assert read_file(data, 'm36b-compact-menu.txt') == b'compact menu saved this'
            print('Pointer scrolling opened Scopa High Scores and saved the exact Editor bytes.',
                  flush=True)
            return
        if isinstance(launcher, ModernLauncher):
            for ordinal, name in enumerate(('pine-pairs', 'summit-stacks', 'scopa')):
                launcher.search(name.replace('-', ' '), ICONS[name], f'{name}-pin-search')
                launcher.key('down')
                launcher.chord('ctrl', 'ret')
                x = 115 + ordinal * 34
                launcher.see(f'{name}-quick-launch-icon', lambda im: any(
                    artwork(im, left, top, ICONS[name]) for left in range(x - 4, x + 9)
                    for top in range(launcher.top + 4, launcher.top + 18)))
                launcher.key('esc')
                launcher.see(f'{name}-pin-menu-closed', lambda im: not launcher.menu_open(im))
        else:
            launcher.menu()
            launcher.move(40, launcher.main + ROW + 14)
            y = launcher.list_y(len(NAME_LIST), programs=True)
            launcher.see('programs-custom-icons', lambda im: all(
                artwork(im, 227, y + 3 + row * ROW, ICONS[name])
                for row, name in enumerate(NAME_LIST)))
            launcher.close_menu()
            pending = []
            for name in ('pine-pairs', 'summit-stacks', 'scopa'):
                row = launcher.search(name.replace('-', ' '), ICONS[name], f'{name}-pin-search')
                launcher.click(428, row + 14)
                pending.append(ICONS[name])
                launcher.quick(pending, f'{name}-quick-launch-icon')
                launcher.close_menu()
        scopa(launcher)
        solitaire(launcher, 'pine-pairs')
        solitaire(launcher, 'summit-stacks')
        editor_and_terminal(vm, launcher, disk, out)

    data = data_snapshot(disk, out, 'final-data.img')
    assert len(read_file(data, '.scopa-scores-v1')) == 4
    assert read_file(data, 'm36b-editor.txt') == b'A\tcb'
    assert read_file(data, 'm36b-foreground') == b'survived'
    assert read_file(data, 'm36b-terminal') == b'retained\n'
    print('Guest disk contains the Scopa score, literal Editor tab, and Terminal session markers.')


if __name__ == '__main__':
    main()
