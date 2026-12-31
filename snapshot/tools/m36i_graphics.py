"""Installed Paint graphics qualification and guest-clock accounting."""
import boot_configuration
import argparse
from itertools import combinations
import json
from pathlib import Path
import re
import subprocess
import time

from PIL import Image, ImageDraw

from m36_launcher import ACTIVE, active_origin, launch_program
from gultall import ROOT, acl_value
from qualify_m11c import Guest
from qualify_m16 import button, mouse, pixel, rel
from qualify_m30a import layout
from qualify_m34a import opaque_points, replace_partition
from qualify_m34d import USER, data_snapshot, read_file
from qualify_m36b import ICONS, art_index, hand, menu, table
BAR = bytes.fromhex('282f3a')
WORKSPACE = bytes.fromhex('171b24')
WHITE = bytes.fromhex('ffffff')
RED = bytes.fromhex('bf2328')
BLUE = bytes.fromhex('1765c2')
PAINT = opaque_points(ROOT / 'config/icons/paint.png')
CANVAS = (8, 124)
VISIBLE_WIDTH = 512


def paint_origin(im):
    at = active_origin(im, BAR)
    if at and pixel(im, at[0] + 3, at[1] + 83) == WORKSPACE:
        return at


def rgb(im, x, y, w, h):
    stride = im[0] * 3
    start = y * stride + x * 3
    return b''.join(im[2][i:i + w * 3] for i in range(start, start + h * stride, stride))


BLACK = bytes(3)


def firmware_guest(disk, output, accel):
    config = output / 'limine.conf'
    text = config.read_text().replace('cmdline: ', 'cmdline: firmware-desktop ')
    config.write_text(text.replace('1920x1080x32', '800x600x32'))
    esp = output / 'efi.img'
    boot_configuration.store_text(esp, config)
    replace_partition(disk, layout(disk).parts[0], esp)
    guest = Guest(4, 'desktop', root=output, system_image=disk, ram=1024, debug_exit=False,
                  accel=accel, ps2=True, keyboards=0,
                  extra_devices=('virtio-mouse-pci,id=mouse,display=display0',))
    request = guest.qmp

    def primary_display(command, arguments=None):
        if arguments and arguments.get('device') == 'display1':
            arguments = {**arguments, 'device': 'display0'}
        return request(command, arguments)

    guest.qmp = primary_display
    return guest


def start_paint(screen, exclude=None):
    row = screen.search('paint', PAINT, 'paint-in-search')
    screen.click(263, row + 12)
    return paint_origin(screen.see('paint-open', lambda im:
                                   (at := paint_origin(im)) is not None and at != exclude))


def canvas_point(origin, at):
    return origin[0] + CANVAS[0] + at[0], origin[1] + CANVAS[1] + at[1]


def canvas_pixels(im, origin):
    x, y = canvas_point(origin, (0, 0))
    return rgb(im, x, y, VISIBLE_WIDTH, 288)


def canvas_under_pointer(im, origin, expected, at):
    actual = canvas_pixels(im, origin)
    if actual == expected:
        return True
    # The renderer can finish the pointer-move frame before the click pauses
    # it. Accept the exact normal cursor shape over the expected old canvas.
    shown = bytearray(expected)
    x, y = at
    for dy in range(20):
        for dx in range(dy // 2 + 1):
            offset = ((y + dy) * VISIBLE_WIDTH + x + dx) * 3
            edge = dx == 0 or dx == dy // 2 or dy == 19
            shown[offset:offset + 3] = bytes.fromhex('0c1520') if edge else WHITE
    return actual == shown


def idle_pointer(screen):
    screen.move(screen.width - 10, screen.top - 10)


def colored(im, origin, at, color):
    return pixel(im, *canvas_point(origin, at)) == color


def capture_canvas(screen, name, origin, at, color):
    idle_pointer(screen)
    im = screen.see(name, lambda frame: colored(frame, origin, at, color))
    return canvas_pixels(im, origin)


def edit_point(screen, origin, at, keep_held=False):
    screen.move(*canvas_point(origin, at))
    mouse(screen.guest, button(True))
    if not keep_held:
        mouse(screen.guest, button(False))


def loss(screen, origin, close, disk, output, expect_refusal, expect_admission_refusal,
         expect_send_refusal):
    guest = screen.guest
    screen.click(origin[0] + 50, origin[1] + 66)
    first = (40, 30)
    edit_point(screen, origin, first)
    before = capture_canvas(screen, 'before-lost-reply', origin, first, RED)
    screen.click(origin[0] + 80, origin[1] + 66)
    point = (140, 100)
    edit_point(screen, origin, point, keep_held=True)
    guest.wait('M36i lost publication reply held')
    mouse(guest, button(False))
    published = capture_canvas(screen, 'published-before-reply', origin, point, BLUE)
    if close:
        screen.chord('alt', 'f4')
    if expect_admission_refusal:
        guest.wait('M36i admission refused bulk')
        guest.wait('M36i admission refused copied')
    if expect_send_refusal:
        guest.wait('M36i replacement open refused')
    guest.wait('M36i Paint window opened', count=2)
    if expect_send_refusal:
        attempts = re.findall(r'M36i replacement ([a-z]+ [a-z]+) (\d+)', guest.text())
        assert [event for event, _ in attempts] == [
            'open refused', 'open retried', 'staging refused', 'open resumed'], attempts
        open_failure, open_retry, staging_failure, staging_retry = (
            int(tick) for _, tick in attempts)
        assert open_retry - open_failure >= 1_000_000_000, attempts
        assert staging_retry - staging_failure >= 1_000_000_000, attempts
    if expect_admission_refusal:
        admissions = re.findall(r'M36i admission (refused|allowed) (bulk|copied) (\d+)',
                                guest.text())
        assert [entry[:2] for entry in admissions] == [
            ('refused', 'bulk'), ('refused', 'copied'), ('allowed', 'bulk')], admissions
        assert int(admissions[2][2]) - int(admissions[1][2]) >= 1_000_000_000, admissions
    trace = trace_snapshot(disk, output, guest)
    assert re.search(r'M36i paint retire \d+ \d+ Uncertain\(-110\)', trace), trace
    replacement = paint_origin(screen.see('paint-replacement', paint_origin))
    if replacement != origin:
        screen.drag(replacement[0] + 110, replacement[1] - 15,
                    origin[0] + 110, origin[1] - 15)
    idle_pointer(screen)
    screen.see('recovered-image', lambda im: paint_origin(im) == origin
               and canvas_pixels(im, origin) == published)
    if expect_refusal:
        # Scanout can show the image before Paint receives its reply or
        # flushes its trace. Require the replacement's acknowledged upload.
        deadline = time.monotonic() + 5
        while True:
            trace = trace_snapshot(disk, output, guest)
            recovery = trace.rsplit('M36i paint transport ', 1)[-1]
            submit = re.search(r'M36i paint submit (\d+) (\d+)\n', recovery)
            if submit and re.search(rf'M36i paint ack {submit[1]} \d+\n',
                                    recovery[submit.end():]):
                if not expect_send_refusal or 'StagingLost(-12)' in trace:
                    break
            if time.monotonic() >= deadline:
                raise AssertionError(f'replacement did not record an acknowledgment: {trace}')
            time.sleep(.05)
        failures = [int(tick) for tick in re.findall(
            r'M36i paint presentation refused 640 420 (\d+)', recovery)]
        assert len(failures) == 2 and failures[1] - failures[0] >= 1_000_000_000, trace
        assert int(submit[2]) - failures[1] >= 1_000_000_000, trace
    if close:
        screen.key('ret')
        screen.see('close-request-honored', lambda im: paint_origin(im) is None)
    else:
        screen.chord('ctrl', 'z')
        screen.see('recovery-undo', lambda im: paint_origin(im) == origin
                   and canvas_pixels(im, origin) == before)


def reject(screen, origin, configured=False):
    point = (65, 50)
    edit_point(screen, origin, point)
    prefix = 'M36j' if configured else 'M36i'
    screen.guest.wait(f'{prefix} reject retained image and pending damage')
    capture_canvas(screen, 'original-damage-repainted', origin, point, BLACK)
    if not configured:
        screen.guest.wait(' empty 0')
    screen.chord('ctrl', 'z')
    screen.see('undo-after-reject', lambda im: colored(im, origin, point, WHITE))


def spare(screen, origin):
    guest = screen.guest
    first, second = (65, 50), (180, 125)
    expected = bytearray(WHITE * (VISIBLE_WIDTH * 288))

    def record(at):
        x, y = at
        for dy in range(-2, 3):
            for dx in range(-2, 3):
                if dx * dx + dy * dy <= 4:
                    offset = ((y + dy) * VISIBLE_WIDTH + x + dx) * 3
                    expected[offset:offset + 3] = BLACK

    edit_point(screen, origin, first)
    capture_canvas(screen, 'spare-baseline', origin, first, BLACK)
    guest.wait('M36j rejected the abandoned spare')
    record(first)
    assert capture_canvas(screen, 'rejected-spare-old-image', origin, first, BLACK) == expected
    edit_point(screen, origin, second)
    capture_canvas(screen, 'repaired-spare-second-edit', origin, second, BLACK)
    record(second)

    # Moving the frame exposes the entire repaired image, well beyond the
    # second edit's damage. Compare it to the independently stamped canvas.
    screen.drag(origin[0] + 110, origin[1] - 15, 147, 50)
    moved = (37, 65)
    idle_pointer(screen)
    im = screen.see('spare-full-exposure', lambda im: paint_origin(im) == moved
                    and colored(im, moved, second, BLACK))
    assert canvas_pixels(im, moved) == expected


def stale_configure(screen, origin, legacy=False):
    guest = screen.guest
    x, y = origin
    first, second = (40, 30), (140, 100)
    screen.click(x + 50, y + 66)
    edit_point(screen, origin, first)
    before = capture_canvas(screen, 'pre-resize-image', origin, first, RED)
    screen.click(x + 80, y + 66)
    edit_point(screen, origin, second)
    guest.wait('M36j holding publication across configure round trip')
    screen.click(x + 640 - 51, y - 13)
    maximized = (5, 29)
    screen.see('maximized-old-image', lambda im: pixel(im, 105, 5) == ACTIVE
               and canvas_pixels(im, maximized) == before)
    screen.click(maximized[0] + screen.width - 10 - 51, maximized[1] - 13)
    guest.wait('M36j configure round trip retained old image')
    screen.see('re-exposed-old-image', lambda im: paint_origin(im) == origin
               and canvas_pixels(im, origin) == before)
    guest.wait('M36j legacy publication accepted after resize round trip' if legacy
               else 'M36j configure round trip rejected stale publication')
    capture_canvas(screen, 'newest-configure-replacement', origin, second, BLUE)
    screen.chord('ctrl', 'z')
    screen.see('undo-after-configure-round-trip', lambda im: paint_origin(im) == origin
               and canvas_pixels(im, origin) == before)


def isolated_blank_window(screen, label):
    x, y = start_paint(screen)
    # Later cascade positions can put the lower canvas behind the taskbar.
    normal = (37, 65)
    if (x, y) != normal:
        screen.drag(x + 110, y - 15, normal[0] + 110, normal[1] - 15)
    idle_pointer(screen)
    empty = WHITE * (VISIBLE_WIDTH * 288)
    screen.see(label, lambda im: paint_origin(im) == normal and canvas_pixels(im, normal) == empty)
    return normal


def writer_revocation(screen, origin):
    guest = screen.guest
    first, second = (40, 36), (150, 102)
    screen.click(origin[0] + 50, origin[1] + 66)
    edit_point(screen, origin, first)
    previous = capture_canvas(screen, 'writer-before-handoff', origin, first, RED)
    screen.click(origin[0] + 80, origin[1] + 66)
    edit_point(screen, origin, second)
    guest.wait('M36j holding a remote writer TLB acknowledgement')
    # The scanout can still service normal compositor frames while the producer
    # is in seal. Sample the existing pixels before the acknowledgement.
    screen.see('writer-ack-held-old-pixels', lambda im: canvas_under_pointer(im, origin, previous, second))
    guest.wait('M36j writer root switched away and reentered before TLB acknowledgement')
    capture_canvas(screen, 'new-image-after-revocation', origin, second, BLUE)


def renderer_retirement(screen, origin):
    guest = screen.guest
    first, second = (40, 36), (150, 102)
    screen.click(origin[0] + 50, origin[1] + 66)
    edit_point(screen, origin, first)
    previous = capture_canvas(screen, 'renderer-before-pin', origin, first, RED)
    other = start_paint(screen, exclude=origin)
    screen.see('second-window-independent', lambda im: colored(im, other, first, WHITE))
    edit_point(screen, other, first)
    capture_canvas(screen, 'second-window-edit', other, first, BLACK)
    screen.chord('alt', 'f4')
    time.sleep(.2)
    screen.key('ret')
    screen.see('first-window-retains-own-image', lambda im: paint_origin(im) == origin
               and canvas_pixels(im, origin) == previous)
    screen.click(origin[0] + 80, origin[1] + 66)
    edit_point(screen, origin, second)
    guest.wait('M36j renderer sleeping with a published read pin')
    # The renderer is paused before composition of the new snapshot. It still
    # shows the previous canvas while input and update workers can retire Paint.
    screen.see('scanout-before-pinned-read', lambda im: canvas_under_pointer(im, origin, previous, second))
    screen.chord('alt', 'f4')
    time.sleep(.2)
    screen.key('ret')
    guest.wait('M36j renderer read and reclaimed the sole shared backing')
    screen.see('retired-paint', lambda im: paint_origin(im) is None)
    replacement = isolated_blank_window(screen, 'replacement-window-isolated')
    edit_point(screen, replacement, second)
    capture_canvas(screen, 'replacement-publishes', replacement, second, BLACK)


def session_retirement(screen, origin):
    from m36_launcher import launcher
    from qualify_m30a import FIXTURE_ACCOUNTS
    from qualify_m33 import GREETER, sign_in
    from qualify_m34d import click_action, open_actions
    from qualify_m36a import close_welcome

    guest = screen.guest
    first, second = (40, 36), (150, 102)
    screen.click(origin[0] + 50, origin[1] + 66)
    edit_point(screen, origin, first)
    previous = capture_canvas(screen, 'session-first-window', origin, first, RED)
    screen.click(origin[0] + 80, origin[1] + 66)
    edit_point(screen, origin, second)
    guest.wait('M36j holding an unpublished grant during logout')
    screen.see('old-scene-with-pending-grant', lambda im: canvas_under_pointer(im, origin, previous, second))
    open_actions(screen)
    click_action(screen, 1)
    guest.wait('M36j watched surface backing returned')
    guest.wait(GREETER, count=2)
    log = guest.text()
    record, = re.findall(r'M36j watched surface backing returned frames=(\d+) charge=(\d+)', log)
    assert record[0] == record[1] and int(record[0]) > 0
    assert log.index('holding an unpublished grant') < log.index('watched surface backing returned')
    sign_in(guest, *FIXTURE_ACCOUNTS[0], 1000, 2)
    screen = launcher(guest)
    close_welcome(guest, screen, 'replacement-welcome')
    replacement = isolated_blank_window(screen, 'next-login-owns-a-blank-canvas')
    edit_point(screen, replacement, second)
    capture_canvas(screen, 'next-login-publishes', replacement, second, BLACK)


def interrupt(screen, origin):
    guest = screen.guest
    first, second = (38, 40), (190, 125)
    edit_point(screen, origin, first, keep_held=True)
    guest.wait('M36i mode reacquired awaiting concurrent Paint edit')
    mouse(guest, button(False))
    x, y = canvas_point(origin, second)
    # The new output is held until the edit commits, so there is no pointer
    # scanout to await before clicking.
    mouse(guest, rel('x', x - screen.x), rel('y', y - screen.y))
    screen.x, screen.y = x, y
    mouse(guest, button(True))
    mouse(guest, button(False))
    guest.wait('M36i concurrent Paint edit committed before recovery snapshot')
    guest.wait('compositor: display refreshed')
    actual = capture_canvas(screen, 'full-mode-repaint', origin, second, BLACK)
    expected = bytearray(WHITE * (VISIBLE_WIDTH * 288))
    for x, y in (first, second):
        for dy in range(-2, 3):
            for dx in range(-2, 3):
                if dx * dx + dy * dy <= 4:
                    offset = ((y + dy) * VISIBLE_WIDTH + x + dx) * 3
                    expected[offset:offset + 3] = BLACK
    assert actual == expected
    time.sleep(.5)
    records = output_records(guest.text())
    failed, = [item for item in records if item[2] == 'interrupted']
    assert failed[3:6] == ['1', '2', '-11'], failed
    generation, batch = map(int, failed[:2])
    assert not any(int(r[1]) == batch and r[2] == 'complete' for r in records)
    recovered = [r for r in records if int(r[0]) > generation and r[2] == 'complete']
    assert recovered and recovered[0][3] == '1' and int(recovered[0][5]) > int(failed[6])


def trace_snapshot(disk, output, guest):
    data = data_snapshot(disk, output, 'trace-data.img', guest)
    trace = read_file(data, '.gultall-m36i-paint-trace')
    (output / 'paint-trace.log').write_bytes(trace)
    return trace.decode('ascii')


def export_output_trace(screen):
    guest = screen.guest
    marker = 'M36j output trace exported'
    count = guest.text().count(marker)
    screen.chord('ctrl', 'alt', 'f12')
    guest.wait(marker, count=count + 1)


def comparison_snapshot(disk, output, guest):
    data = data_snapshot(disk, output, 'comparison-data.img', guest)
    traces = []
    for prefix, name in (('paint', '.gultall-m36i-paint-trace'),
                         ('output', '.gultall-m36j-output-trace')):
        trace = read_file(data, name, missing_ok=True)
        if trace is None:
            raise AssertionError(f'Missing {name} actual guest export')
        (output / f'{prefix}-trace.log').write_bytes(trace)
        # A disk snapshot can catch an in-progress batch. Only consume full lines.
        traces.append(trace.decode('ascii').rpartition('\n')[0])
    return traces


def comparison_stats(trace, log, backend, path):
    boundary = re.search(r'^M36i paint timing boundary (\d+)$', trace, re.MULTILINE)
    assert boundary, 'the timed brush must precede the first replacement, Undo, or New action'
    timed_trace = trace[:boundary.start()]
    stats = timing_stats(timed_trace, log, backend, ends_before=int(boundary[1]))
    client = re.findall(r'M36i paint memory (\w+) (\d+) (\d+) (\d+) (\d+) (\d+)', trace)
    server = [tuple(map(int, record)) for record in re.findall(
        r'M36i compositor memory (\d+) (\d+) (\d+) (\d+) (\d+)', log)]
    assert len(client) > 1 and len(server) > 1, (client, server)
    actual = {row[0] for row in client}
    assert actual == {path}, f'expected {path}, actually published {sorted(actual)}'
    measurements = [tuple(map(int, row[1:])) for row in client]
    canvas_copy, packet_copy, _, _, _ = measurements[-1]
    _, server_copy, _, _, _ = server[-1]
    assert (packet_copy > 0) == (path == 'copied')
    assert (server_copy == 0) == (path == 'direct')
    assert any(row[2] > 0 for row in measurements) == (path != 'copied')
    assert any(row[3] > 0 for row in server) == (path == 'direct')
    stats.update({
        'paint_transport': path,
        'client_canvas_to_surface_or_scratch_bytes': canvas_copy,
        'client_scratch_to_packet_bytes': packet_copy,
        'compositor_ingest_and_snapshot_clone_bytes': server_copy,
        'max_sampled_client_spare_bytes': max(row[2] for row in measurements),
        'max_sampled_client_scratch_bytes': max(row[3] for row in measurements),
        'max_sampled_client_packet_mapping_bytes': max(row[4] for row in measurements),
        'max_sampled_compositor_published_private_bytes': max(row[2] for row in server),
        'max_sampled_compositor_published_shared_bytes': max(row[3] for row in server),
        'max_sampled_compositor_packet_mapping_bytes': max(row[4] for row in server),
    })
    return stats


COMPARISON_PNG = 'm36j-workload.png'
COMPARISON_TEXT = 'm36j-workload.txt'
BANDS = (bytes.fromhex('987430'), bytes.fromhex('406c9a'))


def comparison_inputs(output):
    png, text = (output / name for name in (COMPARISON_PNG, COMPARISON_TEXT))
    image = Image.new('RGB', (1200, 900))
    draw = ImageDraw.Draw(image)
    for y in range(0, 900, 32):
        draw.rectangle((0, y, 1199, y + 31), fill=tuple(BANDS[y // 32 % 2]))
    image.save(png)
    text.write_text(''.join(f'{i:03} {("Gultall" if i % 2 else "Scrolling")} workload row\n'
                           for i in range(180)))
    return png, text


def seed_comparison(disk, output):
    data = data_snapshot(disk, output, 'comparison-fixture.img')
    acl = output / 'comparison.acl'
    acl.write_bytes(acl_value(False, 0o644))
    script = output / 'comparison.debugfs'
    commands = []
    for source in comparison_inputs(output):
        target = f'/home/{USER}/{source.name}'
        commands.extend((f'write "{source}" {target}',
                         f'ea_set -f "{acl}" {target} trusted.gultall.acl'))
    script.write_text('\n'.join(commands) + '\n')
    result = subprocess.run(['debugfs', '-w', '-f', script, data],
                            check=True, capture_output=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    replace_partition(disk, layout(disk).parts[-1], data)


def comparison_edit(screen, origin):
    from qualify_m19b import type_text

    x, y = origin
    field = lambda im: rgb(im, x + 8, y + 82, 560, 16)
    screen.chord('ctrl', 'o')
    discard = field(screen.see('discard-timed-stroke', lambda im: bytes.fromhex('f2f5f9') in field(im)))
    screen.key('ret')
    screen.see('comparison-png-path-prompt', lambda im: field(im) != discard
               and bytes.fromhex('f2f5f9') in field(im))
    type_text(screen.guest, f'~/{COMPARISON_PNG}')
    screen.key('ret')
    at = (145, 50)
    capture_canvas(screen, 'large-image-opened', origin, at, BANDS[1])
    for step in range(1, 7):
        screen.key('down')
        screen.see(f'paint-scroll-{step}',
                   lambda im: colored(im, origin, at, BANDS[(1 + step) % 2]))
    previous = capture_canvas(screen, 'scrolled-before-edit', origin, at, BANDS[1])
    edit_point(screen, origin, at)
    capture_canvas(screen, 'sparse-edit-after-scroll', origin, at, BLACK)
    screen.chord('ctrl', 'z')
    screen.see('whole-edit-undo', lambda im: canvas_pixels(im, origin) == previous)
    moved = (37, 65) if origin != (37, 65) else (93, 121)
    screen.drag(x + 110, y - 15, moved[0] + 110, moved[1] - 15)
    shown = screen.see('moved-and-exposed', lambda im: paint_origin(im) == moved
                       and canvas_pixels(im, moved) == previous)
    assert canvas_pixels(shown, moved) == previous


def editor_caret_and_scroll(screen):
    from qualify_m19b import type_text

    row = screen.search('editor', ICONS['editor'], 'editor-search')
    screen.click(263, row + 12)

    def editor_origin(im):
        at = active_origin(im, BAR)
        if at and pixel(im, at[0] + 1, at[1] + 25) == bytes.fromhex('161d28'):
            return at

    x, y = editor_origin(screen.see('editor-launched', editor_origin))
    origin = (37, 65)
    if (x, y) != origin:
        screen.drag(x + 110, y - 15, origin[0] + 110, origin[1] - 15)
        screen.see('editor-repositioned', lambda im: editor_origin(im) == origin)
    menu(screen, origin, 63, 1, 'comparison-editor-open')
    type_text(screen.guest, f'/home/{USER}/{COMPARISON_TEXT}\n')
    x, y = origin
    screen.see('editor-document-loaded', lambda im:
               sum(value > 110 for value in rgb(im, x + 9, y + 25, 230, 36)) > 100)
    # Double-click the title to maximize without depending on the normal width.
    screen.click(x + 170, y - 13)
    screen.click(x + 170, y - 13)
    screen.see('editor-maximized', lambda im: pixel(im, 105, 5) == ACTIVE)
    area = lambda im: rgb(im, 12, 53, 340, 105)
    before = area(screen.see('editor-before-scroll', lambda im: pixel(im, 105, 5) == ACTIVE))
    screen.key('pgdn')
    screen.see('maximized-editor-page-scroll', lambda im: area(im) != before)
    screen.chord('ctrl', 'home')
    screen.key('right')
    screen.key('right')
    screen.chord('alt', 'f4')


def output_records(log):
    return [line.split() for line in re.findall(r'M36i output ([^\r\n]+)', log)]


def timing_stats(trace, log, backend, *, ends_before=None):
    inputs = {int(index): int(tick) for index, tick in re.findall(r'M36i paint input (\d+) (\d+)', trace)}
    assert inputs and set(inputs) == set(range(1, len(inputs) + 1))
    uploads = []
    pending = None
    for action, index, time_ns in re.findall(r'M36i paint (submit|ack|retire) (\d+) (\d+)', trace):
        index, tick = int(index), int(time_ns)
        if action == 'submit':
            pending = (index, tick)
        else:
            assert pending and index == pending[0]
            uploads.append((*pending, tick))
            pending = None
    frames = output_records(log)
    if ends_before is not None:
        frames = [frame for frame in frames if int(frame[1]) < ends_before
                  and (frame[2] != 'complete' or int(frame[4]) < ends_before)]
    matches = {}
    sampled = set()
    for generation, batch, kind, *data in frames:
        if kind != 'complete':
            continue
        _, complete, seen, _scopa = map(int, data)
        for index, sent, acknowledged in uploads:
            if seen == 0 or not sent <= seen <= acknowledged:
                continue
            sampled.add(sent)
            for delivered, began in inputs.items():
                if delivered <= index and delivered not in matches:
                    assert complete >= began
                    matches[delivered] = ((generation, batch), complete, complete - began)
            break
    values = sorted(elapsed / 1e6 for _batch, _done, elapsed in matches.values())
    first = min(inputs.values())
    # Once every edit is visible the stroke has drained. Otherwise count
    # output through replacement, or through the available live snapshot.
    stop = ends_before
    if len(matches) == len(inputs):
        stop = max(done for _batch, done, _elapsed in matches.values()) + 1

    def during_stroke(tick):
        return first <= tick and (stop is None or tick < stop)

    workload = [frame for frame in frames if during_stroke(int(frame[1]))]
    completions = [(frame[0], int(frame[4])) for frame in workload if frame[2] == 'complete']
    frame_gaps = [(b - a) / 1e6 for (gen_a, a), (gen_b, b) in zip(completions, completions[1:])
                  if gen_a == gen_b]
    return {
        'backend_timing_source': backend,
        'delivered': len(inputs),
        'matched': len(matches),
        'unmatched': sorted(set(inputs) - matches.keys()),
        'distinct_completed_frames': len({batch for batch, _, _ in matches.values()}),
        'p50_ms': values[(len(values) + 1) // 2 - 1] if values else None,
        'p95_ms': values[(len(values) * 95 + 99) // 100 - 1] if values else None,
        'idle_first_motion_ms': matches[1][2] / 1e6 if 1 in matches else None,
        'superseded_paint_uploads': sum(index > 0 and sent not in sampled for index, sent, _ in uploads),
        'frame_gaps_ms': frame_gaps,
        'idle_wakes_during_stroke': sum(during_stroke(int(wake)) for wake in
                                        re.findall(r'M36i idle wake (\d+)', log)),
        'empty': sum(r[2] == 'empty' for r in workload),
        'interrupted': sum(r[2] == 'interrupted' for r in workload),
    }


def brush(screen, origin, backend, disk, output, comparison=False):
    guest = screen.guest
    start = (45, 50)
    screen.move(*canvas_point(origin, start))
    time.sleep(.5)
    mouse(guest, button(True))
    x, y = start
    for step in range(160):
        dy = 1 if (step // 20) % 2 == 0 else -1
        mouse(guest, rel('x', 2), rel('y', dy))
        x += 2
        y += dy
        screen.x += 2
        screen.y += dy
        time.sleep(.004)
    mouse(guest, button(False))
    capture_canvas(screen, 'cumulative-paint-stroke', origin, (x, y), BLACK)
    deadline = time.monotonic() + 5
    stats = None
    while time.monotonic() < deadline:
        if comparison:
            export_output_trace(screen)
            trace, log = comparison_snapshot(disk, output, guest)
        else:
            trace = trace_snapshot(disk, output, guest).rpartition('\n')[0]
            log = guest.text()
        end = re.search(r'^M36i paint stroke end (\d+)$', trace, re.MULTILINE)
        if end and any(r[2] == 'complete' and int(r[5]) != 0 for r in output_records(log)):
            stats = timing_stats(trace, log, backend)
            assert stats['delivered'] == int(end[1]) > 0, stats
            if stats['matched'] == stats['delivered']:
                stats['injected_motion_reports'] = 160
                return stats
        time.sleep(.05)
    raise AssertionError(f'Paint stroke trace did not drain: {stats}')


def scopa_foreground(screen, disk, output, comparison=False):
    guest = screen.guest
    launch_program(screen, ICONS['terminal'], 'terminal-in-programs')
    terminal = active_origin(screen.see('terminal-active', lambda im: active_origin(im, BAR)), BAR)
    screen.drag(terminal[0] + 120, terminal[1] - 15, terminal[0] + 120, 410 - 15)
    terminal = (terminal[0], 410)
    idle_pointer(screen)
    def shell_area(im):
        return rgb(im, terminal[0] + 7, terminal[1] + 27, 220, 52)

    baseline = shell_area(screen.see('terminal-ready', lambda im: any(shell_area(im))))
    launch_program(screen, ICONS['scopa'], 'scopa-in-programs')
    opened = screen.see('scopa-active', lambda im: active_origin(im, BAR) is not None)
    sx, sy = active_origin(opened, BAR)
    screen.drag(sx + 110, sy - 15, 147, 50)
    idle_pointer(screen)
    hands = art_index('neapolitan', 40, 64, 97)
    table_faces = (art_index('neapolitan', 40, 61, 93), art_index('neapolitan', 40, 45, 68))

    def ready(im):
        loc = active_origin(im, BAR)
        return loc == (37, 65) and hand(im, *loc, hands) and table(im, *loc, table_faces)

    im = screen.see('scopa-dealt', ready)
    x, y = active_origin(im, BAR)
    # Choose a legal single-click play with no capture-choice dialog.
    ranks = [card // 4 + 1 for card, _, _ in table(im, x, y, table_faces)]
    candidates = []
    for card, hx, hy in hand(im, x, y, hands):
        value = card // 4 + 1
        choices = ranks.count(value) or sum(
            sum(group) == value for size in range(2, len(ranks) + 1)
            for group in combinations(ranks, size)
        )
        if choices <= 1:
            candidates.append((hx, hy))
    assert candidates
    # Compose Scopa concurrently with the now foreground Terminal.
    screen.click(*candidates[0])
    screen.chord('alt', 'tab')
    for key in 'echo':
        guest.tap(key, display=1, delay=.002)
    guest.tap('spc', display=1, delay=.002)
    for key in 'pace':
        guest.tap(key, display=1, delay=.002)
    guest.tap('ret', display=1, delay=.002)
    def concurrent(im):
        return (pixel(im, terminal[0] + 100, terminal[1] - 24) == ACTIVE
                and shell_area(im) != baseline
                and bytes.fromhex('eed274') * 12 in rgb(im, x + 245, y + 145, 122, 105))
    screen.see('foreground-terminal-with-scopa-animation', concurrent)
    from qualify_m19b import type_text
    type_text(guest, 'write ~/m36i-foreground pacing\n')
    # Verify the actual foreground shell executed both input sequences.
    deadline = time.monotonic() + 4
    while time.monotonic() < deadline:
        snapshot = Path(output) / 'foreground.img'
        snapshot.unlink(missing_ok=True)
        data = data_snapshot(disk, output, snapshot.name, guest)
        if read_file(data, 'm36i-foreground', missing_ok=True) == b'pacing':
            break
        time.sleep(.12)
    else:
        raise AssertionError('foreground shell did not receive and execute input')
    time.sleep(.5)
    if comparison:
        export_output_trace(screen)
    log = comparison_snapshot(disk, output, guest)[1] if comparison else guest.text()
    stats = scopa_stats(log)
    assert stats['distinct_scopa_revisions'] >= 5, stats
    return {**stats, 'foreground_shell_write': 'pacing'}


def scopa_stats(log):
    sampled = {}
    for gen, _batch, kind, *data in output_records(log):
        if kind == 'complete' and int(data[3]) != 0:
            sampled.setdefault(gen, {}).setdefault(int(data[3]), int(data[1]))
    series = list(max(sampled.values(), key=len, default={}).values())
    gaps = [(b - a) / 1e6 for a, b in zip(series, series[1:])]
    return {'distinct_scopa_revisions': len(series), 'scopa_frame_gaps_ms': gaps}


def exercise(screen, disk, output, case, firmware, expect_recovery_refusal,
             expect_admission_refusal, expect_send_refusal, comparison=None):
    guest = screen.guest
    origin = start_paint(screen)
    if case in ('reject', 'reject-configured'):
        reject(screen, origin, case == 'reject-configured')
    elif case in ('lost', 'lost-close'):
        loss(screen, origin, case == 'lost-close', disk, output, expect_recovery_refusal,
             expect_admission_refusal, expect_send_refusal)
    elif case == 'spare':
        spare(screen, origin)
    elif case in ('stale-configure', 'legacy-resize'):
        stale_configure(screen, origin, case == 'legacy-resize')
    elif case == 'writer-revocation':
        writer_revocation(screen, origin)
    elif case == 'renderer-retirement':
        renderer_retirement(screen, origin)
    elif case == 'session-retirement':
        session_retirement(screen, origin)
    elif case == 'interrupt':
        interrupt(screen, origin)
    elif case in ('timing', 'comparison'):
        device = 'firmware' if firmware else '001800'
        assert f'GRAPHICS registered /dev/graphics-{device}' in guest.text()
        source = 'GOP framebuffer writes' if firmware else 'virtio fenced transfer and flush'
        stats = brush(screen, origin, source, disk, output, comparison is not None)
        if comparison:
            comparison_edit(screen, origin)
            export_output_trace(screen)
            trace, log = comparison_snapshot(disk, output, guest)
            stats.update(comparison_stats(trace, log, source, comparison))
            stats['display_resolution'] = [screen.width, screen.height]
        screen.chord('alt', 'f4')
        time.sleep(.15)
        screen.key('ret')
        screen.see('paint-closed-for-scopa', lambda im: paint_origin(im) is None)
        if comparison:
            editor_caret_and_scroll(screen)
        stats.update(scopa_foreground(screen, disk, output, comparison is not None))
        (output / 'timing.json').write_text(json.dumps(stats, indent=2) + '\n')
        print(json.dumps({k: v for k, v in stats.items() if k != 'scopa_frame_gaps_ms'}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest='command', required=True)
    inputs = subcommands.add_parser('inputs', help='generate the common PNG and scrollable text')
    inputs.add_argument('directory', type=Path)
    analyze = subcommands.add_parser('analyze', help='analyze retrieved native trace files')
    analyze.add_argument('paint', type=Path)
    analyze.add_argument('compositor', type=Path)
    analyze.add_argument('--backend', required=True)
    analyze.add_argument('--path', choices=('copied', 'staging', 'direct'), required=True)
    args = parser.parse_args()
    if args.command == 'inputs':
        args.directory.mkdir(parents=True, exist_ok=True)
        comparison_inputs(args.directory)
    else:
        log = args.compositor.read_text()
        stats = comparison_stats(args.paint.read_text(), log, args.backend, args.path)
        print(json.dumps({**stats, **scopa_stats(log)}, indent=2))
