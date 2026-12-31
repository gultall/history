"""Taskbar previews and window commands on a disposable production image."""
import argparse
from pathlib import Path
import shutil
import time

from check_framebuffer import read_ppm
from m36_launcher import launcher, PANEL_RIM
from qualify_desktop034 import launch
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m34d import LOCKED, UNLOCKED, lock_visible, open_actions
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m38b import verify_version
from qualify_m39a import dialog_active, wait_dialog
from qualify_m39b import active_application

EDITOR = (512, 284)
ACTIVE = bytes.fromhex("4675c1")
INACTIVE = bytes.fromhex("5a6c87")
MINIMIZED = bytes.fromhex("384558")
CARD = bytes.fromhex("343840")
BORDER = bytes.fromhex("65768e")
FIRST, SECOND = 192, 340
TOP = 556


def task(im, x):
    return pixel(im, x, TOP + 6)


def card(im, x):
    return (pixel(im, x, TOP - 234) == BORDER
            and pixel(im, x, TOP - 231) == CARD
            and pixel(im, x - 144, TOP - 16) == CARD)


def menu(im, x):
    return pixel(im, x + 40, TOP - 121) == PANEL_RIM


def exercise(guest, disk, out, tabs):
    guest.wait("BOOT 1: kernel entry", timeout=90)
    label_pixels(guest.capture("version", display=0), "Milestone 47f", 181)
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")

    def capture(name):
        return read_ppm(guest.capture(name, display=1))

    def click(x, which):
        screen.move(x, TOP + 20)
        mouse(guest, button(True, which))
        mouse(guest, button(False, which))

    def context(x, name):
        click(x, "right")
        screen.see(name, lambda im: menu(im, x) and not card(im, x))

    def select(x, index):
        screen.click(x + 60, TOP - 121 + 18 + 26 * index + (7 if index == 3 else 0))

    launch(screen, "terminal")
    active_application(screen, (512, 312), "terminal")
    time.sleep(.5)
    verify_version(guest, disk, out, "/home/user", "Milestone 47f", "0.47.6")
    print("Splash, summary and fetch agree.", flush=True)
    command(guest, "sleep 6 && exit")
    launch(screen, "editor")
    screen.see("second-button", lambda im: task(im, SECOND) == ACTIVE)
    first = active_application(screen, EDITOR, "first-editor")
    context(FIRST, "retiring-terminal")
    screen.move(FIRST + 60, TOP - 18)
    mouse(guest, button(True))
    screen.see("stale-dismissed", lambda im: not menu(im, FIRST) and task(im, FIRST) == ACTIVE)
    mouse(guest, button(False))
    time.sleep(.5)
    assert dialog_active(capture("release-reached-no-window"), first, EDITOR)
    print("Window exit during menu selection preserved its replacement.", flush=True)

    if tabs:
        type_text(guest, "background tab")
        screen.chord("ctrl", "t")
        time.sleep(.5)
    type_text(guest, "first document\n" * 4)
    launch(screen, "editor")
    # Terminal's slot may be reused by the newer Editor.
    pair = screen.see("second-active", lambda im:
                      {task(im, FIRST), task(im, SECOND)} == {ACTIVE, INACTIVE})
    covered, front = (FIRST, SECOND) if task(pair, SECOND) == ACTIVE else (SECOND, FIRST)
    second = active_application(screen, EDITOR, "second-editor")
    def document(im):
        return region(im, *second, 180, 120)

    empty = document(capture("empty-second"))
    type_text(guest, "short draft")
    time.sleep(.4)

    draft = document(capture("second-draft"))
    # Allow a blinking caret while requiring the typed text to survive.
    def difference(a, b):
        return sum(x != y for x, y in zip(a, b))

    assert difference(empty, draft) > 300
    start = time.monotonic()
    screen.move(covered, TOP + 20)
    time.sleep(.15)
    assert not card(capture("brief-hover"), covered)
    one = screen.see("covered", lambda im: card(im, covered))
    cold = time.monotonic() - start
    assert cold >= .45 and task(one, front) == ACTIVE and dialog_active(one, second, EDITOR)
    start = time.monotonic()
    screen.move(front, TOP + 20)
    two = screen.see("warm", lambda im: card(im, front) and not card(im, covered))
    warm = time.monotonic() - start
    assert warm < cold and task(two, front) == ACTIVE and dialog_active(two, second, EDITOR)

    def sample(im, x):
        return region(im, x - 140, TOP - 183, 235, 76)

    assert sample(one, covered) != sample(two, front)
    print(f"Preview delay {cold:.3f}s, direct handoff {warm:.3f}s.", flush=True)
    screen.move(20, 180)
    screen.see("left-buttons", lambda im: not card(im, front))

    screen.click(covered, TOP + 20)
    screen.see("switched", lambda im: task(im, covered) == ACTIVE and dialog_active(im, first, EDITOR))
    for state in ("minimized", "covered"):
        if state == "minimized":
            context(front, "minimize-draft")
            select(front, 1)
            screen.see("hidden-draft", lambda im: task(im, front) == MINIMIZED)
        else:
            screen.see("covered-draft", lambda im: task(im, front) == INACTIVE)
        context(front, f"{state}-close")
        if state == "minimized":
            screen.key("up")
            screen.key("ret")
        else:
            select(front, 3)
        wait_dialog(screen, second, EDITOR, (448, 112), f"{state}-confirm")
        screen.key("esc")
        kept = screen.see(f"{state}-kept", lambda im:
                          task(im, front) == ACTIVE and dialog_active(im, second, EDITOR))
        assert difference(document(kept), draft) < 150
        screen.click(covered, TOP + 20)
        screen.see(f"{state}-return", lambda im: task(im, covered) == ACTIVE)
    print("Minimized and covered Close exposed prompts and preserved edits.", flush=True)
    if tabs:
        screen.chord("ctrl", "pgup")
        screen.move(covered + 4, TOP + 20)
        other = screen.see("previous-tab", lambda im: card(im, covered))
        assert sample(one, covered) != sample(other, covered)
        screen.chord("ctrl", "pgdn")
        screen.move(20, 180)
        time.sleep(.4)
    context(covered, "normal")
    select(covered, 0)
    screen.see("disabled-restore", lambda im: menu(im, covered))
    screen.key("esc")
    screen.see("escape", lambda im: not menu(im, covered))
    context(covered, "outside")
    screen.click(40, 350)
    screen.see("outside-dismiss", lambda im: not menu(im, covered))
    context(covered, "maximize")
    select(covered, 2)
    screen.see("maximized", lambda im: dialog_active(im, (5, 29), (790, 522)))
    context(covered, "maximized-menu")
    select(covered, 1)
    screen.see("minimized", lambda im: task(im, covered) == MINIMIZED and task(im, front) == ACTIVE)
    screen.move(covered, TOP + 20)
    screen.see("minimized-preview", lambda im: card(im, covered) and task(im, covered) == MINIMIZED
               and task(im, front) == ACTIVE)
    context(covered, "minimized-menu")
    select(covered, 0)
    screen.see("restored-maximized", lambda im: dialog_active(im, (5, 29), (790, 522)))
    context(covered, "unmaximize")
    select(covered, 0)
    screen.see("normal-again", lambda im: dialog_active(im, first, EDITOR))

    for middle in (False, True):
        if middle:
            click(covered, "middle")
        else:
            context(covered, "request-close")
            select(covered, 3)
        wait_dialog(screen, first, EDITOR, (448, 112), f"confirm-{middle}")
        screen.key("esc")
        screen.see(f"kept-{middle}", lambda im: dialog_active(im, first, EDITOR))
    print("Menu enablement, geometry, outside/Escape and dirty Close passed.", flush=True)

    screen.move(front, TOP + 20)
    screen.see("before-switcher", lambda im: card(im, front))
    guest.key("alt", True, display=1)
    screen.key("tab")
    time.sleep(.3)
    screen.key("esc")
    guest.key("alt", False, display=1)
    time.sleep(.65)
    assert not card(capture("switcher-dismissed"), front)
    for count, x in enumerate((covered, front), 1):
        screen.move(x, TOP + 20)
        if count == 1:
            screen.see("before-lock", lambda im: card(im, x))
        else:
            assert not card(capture("pending"), x)
        open_actions(screen)
        screen.key("ret")
        guest.wait(LOCKED, count=count)
        screen.see(f"locked-{count}", lock_visible)
        type_text(guest, "password\n")
        guest.wait(UNLOCKED, count=count)
        screen.see(f"unlocked-{count}", lambda im: dialog_active(im, first, EDITOR))
        time.sleep(.7)
        assert not card(capture(f"after-unlock-{count}"), x)
    # Fill the 572-pixel task strip so both end cards require clamping.
    def task_count(im):
        previous = False
        count = 0
        for x in range(118, 690):
            button = task(im, x) in (ACTIVE, INACTIVE, MINIMIZED)
            count += button and not previous
            previous = button
        return count

    for count in range(3, 11):
        launch(screen, "editor")
        screen.see(f"crowded-{count}", lambda im: task_count(im) == count)
    for x, center in [(146, 148), (661, 652)]:
        screen.move(x, TOP + 20)
        screen.see(f"edge-{x}", lambda im: card(im, center))
    print("Ten crowded tasks, left and right edge cards clamped.", flush=True)
    assert "USER_FAULT" not in guest.text() and "FATAL" not in guest.text()
    assert guest.text().count("desktop-shell: started") == 1
    print("Switcher and lock cancelled previews. No guest faults.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--pre-tabs", action="store_true", help="parallel build before M47e integration")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / "live.img"
    shutil.copyfile(args.image, disk)
    with Guest(4, "taskbar", root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(800, 600), debug_exit=False) as guest:
        exercise(guest, disk, out, not args.pre_tabs)


if __name__ == "__main__":
    main()
