#!/usr/bin/env python3
"""Qualify the M31a interactive input paths on a production image in QEMU."""

import argparse
from pathlib import Path
import shutil
import time

from check_framebuffer import read_ppm
from disk_layout import create_image, extract_partition, read_layout, system_partitions
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m16 import pixel
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, cell_origin, read_rows, signature, type_text
from qualify_m19c import BLUE, DARK_RED, GRAY, bar
from qualify_m29a import boot, digest
from qualify_m29c import enter, fixture, snapshot, step

VERSION = "Milestone 31a"
OUTPUT = "/tests/m31a_output"


def shifted(guest, modifier, key, display=0):
    guest.key(modifier, True, display)
    guest.tap(key, display)
    guest.key(modifier, False, display)


def enter_and_first_letter(guest, display=None):
    events = [{"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": code}}}
              for code in ("ret", "e") for down in (True, False)]
    arguments = {"events": events}
    if display is not None:
        arguments["device"] = f"display{display}"
    guest.qmp("input-send-event", arguments)


def foreground_input(guest):
    reset = "\x18\x1b[0m\x1b[?25h"
    before = guest.text()
    console_text(guest, "sleep 3\n")
    guest.wait("sleep 3\n", count=before.count("sleep 3\n") + 1)
    console_text(guest, "echo once\n")
    guest.wait(PROMPT, count=before.count(PROMPT) + 2)
    output = guest.text()[len(before):].replace(reset, "")
    assert output.splitlines().count("once") == 1, output
    assert "input loss" not in output, output

    before = guest.text()
    console_text(guest, "sleep 3")
    guest.tap("caps_lock")
    guest.tap("num_lock")
    guest.tap("ret")
    guest.wait("sleep 3\n", count=before.count("sleep 3\n") + 1)
    # Each full key tap yields four seat records. This exceeds the 64-record
    # FIFO while the ordinary child holds it without reading.
    console_text(guest, "echo 12345678901234567890\n")
    guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    output = guest.text()[len(before):].replace(reset, "")
    loss = output.find("input loss; partial report and line discarded")
    locks = output.find("Caps Lock and Num Lock reset off")
    assert 0 <= loss < locks < output.find(PROMPT), output
    assert "12345678901234567890" not in output, output

    before = guest.text()
    console_text(guest, "echo k")
    guest.tap("kp_1")
    guest.tap("ret")
    guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    output = guest.text()[len(before):].replace(reset, "")
    assert output.splitlines().count("k") == 1, output


def text_evaluator(guest):
    reset = "\x18\x1b[0m\x1b[?25h"

    def command(line, expected):
        before = guest.text()
        console_text(guest, line + "\n")
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
        output = guest.text()[len(before):].replace(reset, "")
        assert expected in output, output

    command("VALUE='two words'", "")
    command(f'{OUTPUT} "$VALUE"', "\ntwo words\n")
    command("echo $?", "\n23\n")
    before = guest.text()
    console_text(guest, "man terminal\n")
    guest.wait("man rows ", count=before.count("man rows ") + 1)
    guest.tap("q")
    guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    command("echo pager-return", "\npager-return\n")

    for mode, word in (("normal", "nextb"), ("fault", "nextc")):
        before = guest.text()
        console_text(guest, f"{OUTPUT} {mode}\n")
        guest.wait("type now\n", count=before.count("type now\n") + 1)
        console_text(guest, f"echo {word}\n")
        guest.wait(f"{word}\n", count=2, expected_fault=mode == "fault")
        guest.wait(PROMPT, count=before.count(PROMPT) + 2, expected_fault=mode == "fault")
        output = guest.text()[len(before):]
        assert output.count(f"echo {word}\n") == 1, output
        assert output.replace(reset, "").splitlines().count(word) == 1, output
        child, _, _ = output.partition(PROMPT)
        unfinished = child.find("unfinished\x1b[")
        assert unfinished >= 0 and child.find(reset, unfinished) >= 0, output


def text_console(image, output, accel, evaluator=False):
    system = output / "console-system.img"
    shutil.copyfile(image, system)
    disk = output / "console-disk.img"
    fixture(disk)
    original = digest(disk)
    with boot(output, "console", system, (disk,), accel) as guest:
        guest.wait("OS VERSION: " + VERSION, timeout=60)
        guest.wait(PROMPT)
        console_text(guest, "echo ")
        shifted(guest, "shift", "equal")
        shifted(guest, "shift_r", "slash")
        console_text(guest, "a\n")
        guest.wait("+?a\n", count=2)
        guest.wait(PROMPT, count=2)
        enter(guest)
        step(guest, lambda: guest.tap("m"), "GPT name")

        def name():
            shifted(guest, "shift", "a")
            guest.tap("z")
            shifted(guest, "shift_r", "b")
            console_text(guest, "q\n")

        staged = step(guest, name, "Metadata change staged")
        assert "> AzBq" in staged and "Name AzBq" in staged, staged
        step(guest, lambda: guest.tap("r"), "Resize delta")
        resized = step(guest, lambda: console_text(guest, "+1 MB\n"), "Resize staged")
        assert "> +1 mb" in resized, resized
        assert "No changes written." in step(guest, lambda: guest.tap("q"), PROMPT)
        before = guest.text()
        console_text(guest, "true")
        enter_and_first_letter(guest)
        console_text(guest, "cho next\n")
        guest.wait("next\n", count=before.count("next\n") + 2)
        guest.wait(PROMPT, count=before.count(PROMPT) + 2)
        foreground_input(guest)
        if evaluator:
            text_evaluator(guest)
    assert digest(disk) == original


def recovery(image, output, accel):
    # Reuse the production boot and root filesystems with their original IDs.
    # Omitting the configured data partition makes init select its recovery shell.
    with image.open("rb") as source:
        layout = read_layout(source)
    esp, system = system_partitions(layout)
    if len(layout.parts) != 3:
        raise ValueError("recovery qualification needs a production GPT with co-located data")
    data = layout.parts[2]
    volumes = [
        (part.kind, part.identity, part.name,
         extract_partition(image, part, output / f"recovery-{name}.part"))
        for name, part in (("esp", esp), ("system", system))
    ]
    recovery_image = create_image(output / "recovery.img", layout.identity, volumes)
    with boot(output, "recovery", recovery_image, (), accel) as guest:
        guest.wait("OS VERSION: " + VERSION, timeout=60)
        guest.wait(f"Recovery: /data PARTUUID {data.identity}: partition absent")
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        foreground_input(guest)
        text_evaluator(guest)


def graphical(image, output, accel, evaluator=False):
    system = output / "desktop-system.img"
    shutil.copyfile(image, system)
    disk = output / "desktop-disk.img"
    fixture(disk)
    options = (
        "-drive", f"if=none,id=spare,format=raw,file={str(disk).replace(',', ',,')}",
        "-device", "virtio-blk-pci,disable-legacy=on,drive=spare,addr=08.0",
    )
    with Guest(4, "desktop", root=output, system_image=system, accel=accel,
               graphics=True, ram=1024, debug_exit=False, extra_options=options) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), VERSION, 181)
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        desktop.see("initial-shell", lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        desktop.move(550, 560)

        # Teach the reader the default-color glyphs from ordinary shell echo.
        # The active cursor bar is excluded from the signature.
        specimen = "echo abcdx+?gultall:/ $<>AzBqtwrs23"
        type_text(guest, specimen)
        trained = desktop.see("glyphs", lambda im: bar(im, A, len(PROMPT + specimen), 2, GRAY))
        letters = {signature(trained, A, len(PROMPT) + i, 2): ch for i, ch in enumerate(specimen)}
        letters[signature(trained, A, 47, 2)] = " "
        # The shipped prompt has a colored gultall prefix.
        letters.update({signature(trained, A, i, 2): ch for i, ch in enumerate("gultall")})

        def rows(im):
            return read_rows(im, letters, A, 48, 11)

        def shown(name, line, position):
            desktop.see(name, lambda im: any(
                r == (PROMPT + line).rstrip() and bar(im, A, len(PROMPT) + position, i, GRAY)
                for i, r in enumerate(rows(im))))

        desktop.key("esc")
        type_text(guest, "echo ac")
        shown("edit-at-end", "echo ac", 7)
        desktop.key("left")
        shown("edit-left", "echo ac", 6)
        type_text(guest, "b")
        shown("edit-insert", "echo abc", 7)
        desktop.key("right")
        desktop.key("right")
        shown("edit-right-end", "echo abc", 8)
        type_text(guest, "d\n")
        desktop.see("edited-result-abcd", lambda im: "abcd" in rows(im))
        shown("prompt-after-abcd", "", 0)

        desktop.key("up")
        shown("recalled", "echo abcd", 9)
        desktop.key("left")
        desktop.key("backspace")
        type_text(guest, "x")
        shown("recalled-insert", "echo abxd", 8)
        desktop.key("ret")
        desktop.see("edited-result-abxd", lambda im: "abxd" in rows(im))
        shown("prompt-after-abxd", "", 0)

        desktop.key("up")
        for _ in range(11):
            desktop.key("left")
        shown("edit-left-end", "echo abxd", 0)
        desktop.key("down")
        shown("history-down", "", 0)

        type_text(guest, "echo " + "a" * 43 + "cd")
        desktop.key("left")
        type_text(guest, "b")
        desktop.see("wrapped-edit", lambda im: any(
            row.startswith("<") and row.endswith("cb>") and bar(im, A, 46, i, GRAY)
            for i, row in enumerate(rows(im))))
        desktop.key("esc")
        shown("prompt-after-wrapped-escape", "", 0)

        type_text(guest, "echo ")
        shifted(guest, "shift", "equal", 1)
        shifted(guest, "shift_r", "slash", 1)
        type_text(guest, "a\n")
        desktop.see("shifted-punctuation", lambda im: "+?a" in rows(im))
        shown("prompt-after-punctuation", "", 0)

        def selected(im, row):
            x, y = cell_origin(A, 1, row)
            return pixel(im, x + 4, y + 5) == BLUE

        type_text(guest, "disk edit /dev/vd1\n")
        desktop.see("disk-editor", lambda im: selected(im, 4))
        desktop.key("m")
        desktop.see("disk-name-field", lambda im: ">" in rows(im))
        shifted(guest, "shift", "a", 1)
        desktop.key("z")
        shifted(guest, "shift_r", "b", 1)
        desktop.key("q")
        desktop.see("disk-name-typed", lambda im: any("> AzBq" in row for row in rows(im)))
        desktop.key("ret")
        desktop.key("w")
        desktop.see("disk-name-review", lambda im: selected(im, 3))
        desktop.key("y")
        shown("prompt-after-disk-edit", "", 0)
        type_text(guest, "true")
        shown("true-ready", "true", 4)
        enter_and_first_letter(guest, 1)
        type_text(guest, "cho next\n")
        desktop.see("immediate-first-letter", lambda im: "next" in rows(im))
        shown("prompt-after-typeahead", "", 0)
        if evaluator:
            graphical_evaluator(guest, desktop, rows, shown)
        assert guest.text().count("USER_FAULT") == int(evaluator)
    assert snapshot(disk)[2][56:128].decode("utf-16le").rstrip("\0") == "AzBq"


def graphical_evaluator(guest, desktop, rows, shown):
    def red_text(im):
        for row in range(11):
            glyph = signature(im, A, 0, row)
            if any(glyph[i:i+3] == DARK_RED for i in range(0, len(glyph), 3)):
                return True
        return False

    type_text(guest, "VALUE='two words'\n")
    shown("prompt-after-value", "", 0)
    type_text(guest, f'{OUTPUT} "$VALUE"\n')
    desktop.see("one-argument", lambda im: "two words" in rows(im))
    shown("prompt-after-argument", "", 0)
    type_text(guest, "echo $?\n")
    desktop.see("rust-exit-status", lambda im: "23" in rows(im))
    shown("prompt-after-status", "", 0)
    type_text(guest, "man terminal\n")
    desktop.see("interactive-pager", lambda im: bar(im, A, 0, 10, BLUE))
    desktop.key("q")
    shown("prompt-after-pager", "", 0)

    for mode, word in (("normal", "nextb"), ("fault", "nextc")):
        type_text(guest, f"{OUTPUT} {mode}\n")
        desktop.see(f"{mode}-hidden-red-child", lambda im: red_text(im) and not any(
            bar(im, A, column, row, GRAY) for column in (0, len(PROMPT)) for row in range(11)))
        type_text(guest, f"echo {word}\n")
        if mode == "fault":
            guest.wait("USER_FAULT", expected_fault=True)
        # This check permits the deliberate user fault. The regular glyphs,
        # prompt and cursor bar prove the renderer used the restored state.
        end = time.monotonic() + 10
        while time.monotonic() < end:
            im = read_ppm(guest.capture(f"{mode}-restored", display=1))
            contents = rows(im)
            if red_text(im) and contents.count(word) == 1 and any(
                row == PROMPT.rstrip() and bar(im, A, len(PROMPT), i, GRAY)
                for i, row in enumerate(contents)
            ):
                break
            time.sleep(.03)
        else:
            raise AssertionError(f"{mode} presentation recovery: {contents!r}")


def launch_boundary(image, output, accel):
    with Guest(4, "boundary", root=output, image=image, accel=accel,
               text_profile=True, ram=1024, debug_exit=False) as guest:
        guest.wait(PROMPT, timeout=60)
        console_text(guest, "/tests/terminal_probe launch-boundary\n")
        guest.wait("NATIVE CONSOLE LAUNCH BOUNDARY PASS")
        guest.wait(PROMPT, count=2)
        console_text(guest, "/tests/terminal_probe typeahead\n")
        guest.wait("FOREGROUND LOSS GENERATION PASS")
        guest.wait("SHARED TYPEAHEAD SESSION RECOVERY PASS")
        guest.wait(PROMPT, count=3)
        console_text(guest, "/tests/terminal_probe partial-sync\n")
        guest.wait(PROMPT, count=4)
        assert "PARTIAL REPORT SYNC PRESERVATION PASS" in guest.text(), guest.text()[-2400:]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--probe-image", type=Path,
                        help="qualification fixture built with GULTALL_M19B_TESTS=1 and GULTALL_M31A_TESTS=1")
    parser.add_argument("--rust-evaluator", action="store_true",
                        help="test a staged Rust image in Terminal, boot console and init recovery")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    image = args.image.resolve()
    text_console(image, output, args.accel, args.rust_evaluator)
    print(f"{args.accel}: boot console Shift, disk edit, coherent typeahead and loss recovery passed", flush=True)
    graphical(image, output, args.accel, args.rust_evaluator)
    print(f"{args.accel}: splash pixels, Terminal line editing, Shift and GPT rename passed", flush=True)
    print(f"{args.accel}: immediate post-Enter typeahead passed in both consoles", flush=True)
    if args.rust_evaluator:
        recovery(image, output, args.accel)
        print(f"{args.accel}: Rust evaluator, pager return and normal/fault presentation recovery "
              "passed in Terminal, boot console and init recovery", flush=True)
    if args.probe_image:
        launch_boundary(args.probe_image.resolve(), output, args.accel)
        print(f"{args.accel}: console admission, loss generation, partial-report SYNC and rollback, full FIFO reset "
              "and host-close cancellation passed", flush=True)


if __name__ == "__main__":
    main()
