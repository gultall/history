#!/usr/bin/env python3
"""Drive the installed Font Viewer with guest input and examine its scanout."""
import argparse
from functools import lru_cache
from pathlib import Path
import subprocess

from PIL import Image, ImageDraw, ImageFont

import disk_layout
from gultall import acl_value
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m19c import BRIGHT_GREEN
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import ICON_DIR, ICONS, opaque_points, replace_partition
from m36_launcher import ModernLauncher, TEAL, active_origin, launch_program, launcher
from qualify_m34d import boot
from qualify_m36a import ALICE, close_welcome
from qualify_m36b import MilestoneLauncher

ROOT = Path(__file__).resolve().parents[1]
BAR = bytes.fromhex("282f3a")
PANEL = bytes.fromhex("242e3d")
SANS = "LiberationSans-Regular.ttf"
MONO = "JetBrainsMonoNL-Regular.ttf"
FONTS = 8
BLOCKS = 210
GLYPHS = 398
PATH_Y = 41
SAMPLE_Y = 66
JUMP_Y = 195
LIST_Y = 184
GRID_Y = 210
STATUS_BASELINE = 444
SAMPLE_WIDTH = 655

@lru_cache
def label_mask(text, modern):
    # Match the shipped 13 px UI face with independent rasterization.
    path = "source-sans-3/SourceSans3-Regular.ttf" if modern else "jetbrains-mono/JetBrainsMonoNL-Regular.ttf"
    font = ImageFont.truetype(ROOT / "vendor" / path, 13)
    width = (max(1, round(sum(font.getlength(ch) for ch in text))) if modern
             else (len(text) - 1) * 8 + 7)
    image = Image.new("L", (width, 18))
    draw = ImageDraw.Draw(image)
    pen = 0
    for char in text:
        draw.text((int(pen), 13), char, font=font, fill=255, anchor="ls")
        pen += font.getlength(char)
    return width, {i for i, alpha in enumerate(image.tobytes()) if alpha > 78}


def label_score(image, x, baseline, expected, threshold):
    modern = pixel(image, 12, 12) == TEAL
    width, mask = label_mask(expected, modern)
    rgb = region(image, x, baseline - 13, width, 18)
    found = {i for i, red in enumerate(rgb[::3]) if red > threshold}
    return len(found & mask) / max(1, len(found | mask))


def reads(image, x, baseline, expected, *, threshold=88, overlap=0.68):
    return label_score(image, x, baseline, expected, threshold) > overlap


def specimen(image, origin):
    x, y = origin
    return region(image, x + 16, y + 101, SAMPLE_WIDTH, 51)


def ink_height(sample):
    width = SAMPLE_WIDTH
    return sum(
        max(sample[i:i + 3 * width:3]) > 105
        for i in range(0, len(sample), 3 * width)
    )


def face(image, origin, name):
    x, y = origin
    return reads(image, x + 13, y + 95, name, threshold=66, overlap=0.58)


def status(im, origin, expected):
    x, y = origin
    return reads(im, x + 13, y + STATUS_BASELINE, expected, threshold=66, overlap=0.57)


def viewer_origin(image):
    origin = active_origin(image, BAR)
    if origin is None:
        return None
    x, y = origin
    return origin if pixel(image, x + 9, y + 103) == PANEL else None


def select_installed(screen, origin, name):
    x, y = origin

    def visible_row(im):
        target = name.removesuffix(".ttf")[:21]
        scores = [label_score(im, x + FONTS + 5, y + LIST_Y + 16 + 22 * row, target, 88)
                  for row in range(11)]
        best = scores.index(max(scores))
        return best if scores[best] > .65 else None

    frame = screen.see("installed-catalog", lambda im: visible_row(im) is not None)
    row = visible_row(frame)
    screen.click(x + 100, y + LIST_Y + 11 + 22 * row)
    screen.move(790, screen.top - 10)
    return screen.see(f"preview-{name}", lambda im: face(im, origin, name))


def field(screen, origin, offset, value):
    x, y = origin
    screen.click(x + (440 if offset == JUMP_Y else 150), y + offset)
    screen.chord("ctrl", "a")
    type_text(screen.guest, value)


def coverage_navigation(guest, screen, origin):
    x, y = origin

    def visible(im, left, row, label):
        return reads(im, x + left + 5, y + LIST_Y + 16 + row * 22, label)

    def wheel(direction):
        code = f"wheel-{direction}"
        mouse(guest, button(True, code), button(False, code))

    dejavu = select_installed(screen, origin, "DejaVuSans.ttf")
    screen.key("down")
    bold = screen.see("font-arrow-down", lambda im: face(im, origin, "DejaVuSansMono-Bold.ttf"))
    assert specimen(bold, origin) != specimen(dejavu, origin)
    screen.key("up")
    screen.see("font-arrow-up", lambda im: face(im, origin, "DejaVuSans.ttf")
               and specimen(im, origin) == specimen(dejavu, origin))
    screen.see("alphabetical-blocks", lambda im: visible(im, BLOCKS, 0, "Adlam")
               and visible(im, BLOCKS, 1, "Aegean Numbers"))
    screen.click(x + BLOCKS + 45, y + LIST_Y + 10)
    screen.see("block-jump-adlam", lambda im: reads(im, x + GLYPHS + 5, y + 177,
                                                  "Glyphs   U+1E900", overlap=.53))
    screen.key("down")
    screen.see("block-arrow-down", lambda im: reads(im, x + GLYPHS + 5, y + 177,
                                                   "Glyphs   U+10100", overlap=.53))
    screen.key("up")
    screen.see("block-arrow-up", lambda im: reads(im, x + GLYPHS + 5, y + 177,
                                                 "Glyphs   U+1E900", overlap=.53))
    wheel("down")
    screen.see("middle-wheel", lambda im: visible(im, BLOCKS, 0, "Aegean Numbers")
               and reads(im, x + GLYPHS + 5, y + 177, "Glyphs   U+1E900", overlap=.53))
    screen.key("pgdn")
    screen.see("middle-page-down", lambda im: not visible(im, BLOCKS, 0, "Aegean Numbers")
               and not visible(im, BLOCKS, 0, "Adlam"))
    screen.key("pgup")
    screen.see("middle-page-up", lambda im: visible(im, BLOCKS, 0, "Aegean Numbers"))
    screen.key("end")
    screen.see("middle-end", lambda im: visible(im, BLOCKS, 10, "Znamenny Musical"))
    screen.key("home")
    screen.see("middle-home", lambda im: visible(im, BLOCKS, 0, "Adlam"))
    screen.drag(x + 384, y + 207, x + 384, y + 425)
    screen.see("middle-scrollbar", lambda im: visible(im, BLOCKS, 10, "Znamenny Musical"))
    screen.key("home")

    field(screen, origin, JUMP_Y, "Emoticons")
    screen.key("ret")
    screen.move(790, screen.top - 10)
    screen.see("dejavu-grinning-face", lambda im: status(im, origin, "U+1F600  Mapped"))
    screen.click(x + GLYPHS + 8, y + GRID_Y + 8)
    wheel("down")
    screen.see("glyph-wheel", lambda im: status(im, origin, "U+1F630"))
    screen.key("pgdn")
    screen.see("glyph-page-down", lambda im: status(im, origin, "U+1F6D0"))
    screen.key("pgup")
    screen.see("glyph-page-up", lambda im: status(im, origin, "U+1F630"))
    screen.key("end")
    screen.see("glyph-end", lambda im: status(im, origin, "U+10FFFF"))
    screen.key("home")
    screen.see("glyph-home", lambda im: status(im, origin, "U+0000"))
    screen.drag(x + 688, y + 233, x + 688, y + 425)
    screen.see("glyph-scrollbar", lambda im: status(im, origin, "U+10FF60"))

    # Make the installed-font list taller than its viewport.
    screen.drag(x + 130, y + 457, x + 130, y + 342)
    screen.click(x + FONTS + 45, y + LIST_Y + 10)
    wheel("down")
    screen.see("font-wheel", lambda im: visible(im, FONTS, 0, "DejaVuSansMono-B"))
    screen.key("home")
    screen.see("font-home", lambda im: visible(im, FONTS, 1, "DejaVuSansMono-B"))
    last_face = "SourceSans3" if isinstance(screen, ModernLauncher) else "LiberationSans"
    screen.key("pgdn")
    screen.see("font-page-down", lambda im: visible(im, FONTS, 4, last_face))
    screen.key("pgup")
    screen.see("font-page-up", lambda im: visible(im, FONTS, 1, "DejaVuSansMono-B"))
    screen.key("end")
    screen.see("font-end", lambda im: visible(im, FONTS, 4, last_face))
    screen.key("home")
    screen.see("font-home-before-drag", lambda im: visible(im, FONTS, 1, "DejaVuSansMono-B"))
    screen.drag(x + 196, y + 205, x + 196, y + 312)
    screen.see("font-scrollbar", lambda im: visible(im, FONTS, 4, last_face))
    screen.drag(x + 130, y + 342, x + 130, y + 457)
    screen.see("viewer-height-restored", lambda im: status(im, origin, "U+10FF60"))


def read_preference(root):
    result = subprocess.run(["debugfs", "-R", "cat /etc/fonts.jsonc", root],
                            check=True, capture_output=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    return result.stdout


def add_malformed_font(disk, output):
    # An SFNT signature with an impossible table count exercises the native
    # TrueType open path. Install only into the disposable qualification root.
    fixture = output / "malformed-font.ttf"
    fixture.write_bytes(b"\x00\x01\x00\x00\xff\xff" + bytes(6))
    acl = output / "malformed-font.acl"
    acl.write_bytes(acl_value(False, 0o644))
    root = output / "root.img"
    script = output / "install-fixture.debugfs"
    script.write_text(
        f'write "{fixture}" /malformed-font.ttf\n'
        'set_inode_field /malformed-font.ttf mode 0100644\n'
        f'ea_set -f "{acl}" /malformed-font.ttf trusted.gultall.acl\n')
    result = subprocess.run(["debugfs", "-w", "-f", script, root], check=True,
                            capture_output=True, text=True)
    assert "Allocated inode:" in result.stdout and len(result.stderr.splitlines()) == 1
    replace_partition(disk, layout(disk).parts[1], root)


def run(system, enrolled, output, accel, version_label, emoji):
    output.mkdir(parents=True, exist_ok=False)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    add_malformed_font(disk, output)
    original = read_preference(output / "root.img")
    icon = opaque_points(ICON_DIR / "font-viewer.png")
    with boot(disk, output, "desktop", accel) as guest:
        guest.wait("SPLASH input window open", timeout=60)
        label_pixels(guest.capture("version", display=0), version_label, 181)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest, MilestoneLauncher)
        close_welcome(guest, screen, "welcome")

        launch_program(screen, icon, "programs-font-viewer-icon")
        screen.move(790, screen.top - 10)
        frame = screen.see("viewer-started", viewer_origin)
        origin = viewer_origin(frame)
        if origin != (37, 65):
            x, y = origin
            screen.drag(x + 110, y - 15, 147, 50)
            screen.move(790, screen.top - 10)
            frame = screen.see("viewer-positioned", lambda im: viewer_origin(im) == (37, 65))
            origin = (37, 65)
        x, y = origin

        if emoji:
            coverage_navigation(guest, screen, origin)

        field(screen, origin, SAMPLE_Y, "Test 0O 1Il Agjp")
        screen.move(790, screen.top - 10)
        screen.see("sample-edited", lambda im: specimen(im, origin) != specimen(frame, origin))
        sans = select_installed(screen, origin, SANS)
        mono = select_installed(screen, origin, MONO)
        assert specimen(sans, origin) != specimen(mono, origin)
        assert min(ink_height(specimen(im, origin)) for im in (sans, mono)) >= 16

        screen.click(x + 675, y + SAMPLE_Y)
        screen.move(790, screen.top - 10)
        changed = screen.see("sample-32px", lambda im: reads(
            im, x + 602, y + 71, "32 px"))
        assert ink_height(specimen(changed, origin)) > ink_height(specimen(mono, origin))

        field(screen, origin, JUMP_Y, "U+10FFFF")
        screen.key("ret")
        screen.move(790, screen.top - 10)
        screen.see("coverage-missing", lambda im: status(
            im, origin, "U+10FFFF  Missing"))
        field(screen, origin, JUMP_Y, "U+0041")
        screen.key("ret")
        screen.move(790, screen.top - 10)
        screen.see("coverage-A-mapped", lambda im: status(
            im, origin, "U+0041  Mapped"))
        screen.click(x + GLYPHS + 46, y + GRID_Y + 8)
        screen.move(790, screen.top - 10)
        screen.see("coverage-B-selected", lambda im: (
            status(im, origin, "U+0042  Mapped")
            and pixel(im, x + GLYPHS + 37, y + GRID_Y + 2) == bytes.fromhex("2f5796")))

        field(screen, origin, PATH_Y, "/malformed-font.ttf")
        screen.click(x + 650, y + PATH_Y)
        screen.move(790, screen.top - 10)
        failed = screen.see("malformed-font-error", lambda im: reads(
            im, x + 13, y + STATUS_BASELINE, "Cannot open font (malformed or unsupported TrueType)"))
        assert face(failed, origin, MONO)
        assert specimen(failed, origin) == specimen(changed, origin)
        field(screen, origin, PATH_Y, f"/usr/fonts/{SANS}")
        screen.key("ret")
        screen.move(790, screen.top - 10)
        screen.see("path-recovered", lambda im: face(im, origin, SANS))

        screen.chord("alt", "f4")
        screen.see("viewer-closed", lambda im: viewer_origin(im) is None)
        row = screen.search("terminal", ICONS["terminal"], "terminal-search")
        screen.click(260, row + 12)
        def terminal_ready(im):
            origin = active_origin(im, BAR)
            if origin is None:
                return False
            tx, ty = origin
            return region(im, tx + 6, ty + 29, 300, 110).count(BRIGHT_GREEN) > 16

        screen.see("terminal-shell-prompt", terminal_ready)
        type_text(guest, f"font-viewer /usr/fonts/{MONO} &")
        screen.key("ret")
        screen.move(790, screen.top - 10)
        screen.see("command-line-font", lambda im: (
            (position := viewer_origin(im)) is not None and face(im, position, MONO)))
        assert "USER_FAULT" not in guest.text()

    final = disk_layout.extract_partition(disk, layout(disk).parts[1], output / "root-after.img")
    assert read_preference(final) == original == (ROOT / "config/fonts.jsonc").read_bytes()
    if emoji:
        print(f"{accel}: three panes, named jumps, wheel, scrollbar and page navigation passed.")
    print(f"{accel}: Font Viewer launcher, both faces, editing, size, Unicode, recovery, "
          "command-line open, version and installed preference verified.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--version-label", default="Milestone 36d")
    parser.add_argument("--emoji", action="store_true", help="also exercise Unicode block and grid navigation with bundled DejaVu Sans")
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel,
        args.version_label, args.emoji)


if __name__ == "__main__":
    main()
