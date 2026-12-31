#!/usr/bin/env python3
"""Exercise the M41c commands in an installed graphical Terminal."""
import argparse
import json
from pathlib import Path
import re
import subprocess

from PIL import Image

from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import ALICE
from qualify_m37a_administrator import wait_file
from qualify_m39a import read_file
from qualify_m40e import Desktop, observed_file

COMMANDS = ("tee tr cut seq nl fold tree touch readlink realpath xxd diff "
            "whoami id uptime time watch fortune").split()

CASES = {
    "fetch": ("fetch", 0),
    "summary": ("cat /sys/summary", 0),
    "readlink": ("readlink space/link", 0),
    "realpath": ("realpath space/link", 0),
    "missing-link": ("readlink missing", 1),
    "tree": ("tree space", 0),
    "touch": ("touch -r space/inner/a new", 0),
    "empty": ("xxd -p new", 0),
    "hex": ("xxd -p space/inner/a", 0),
    "hex-seek": ("xxd -p -s 2 -l 2 space/inner/a", 0),
    "hex-read-error": ("xxd -p space", 2),
    "pipe-hex-skip": ("echo abcdef | xxd -p -s 2 -l 3", 0),
    "pipe-hex-eof": ("echo abcdef | xxd -p -s 12", 0),
    "diff": ("diff -u space/inner/a b", 1),
    "equal": ("diff b b", 0),
    "missing-diff": ("diff b absent", 2),
    "pipe-diff-equal": ("echo beta | diff - b", 0),
    "pipe-diff-change": ("echo alpha | diff -u b -", 1),
    "pipe-diff-empty": ("cat new | diff - new", 0),
    "pipe-diff-ignore": ("echo alpha | diff -I 'alpha|beta' - b", 0),
    "long-input": ("seq 1 5000", 0),
    "pipe-diff-long": ("cat long-input.out | diff long-input.out -", 0),
    "recursive-equal": ("diff -r left right", 0),
    "scandir-close": ("/tests/mlibc_posix_probe scandir-close left", 0),
    "recursive-error": ("diff -rs broken-left broken-right", 2),
    "recursive-mixed": ("diff -rs broken-left mixed-right", 2),
    "recursive-new-file": ("diff -rN left mixed-right", 2),
    "recursive-absent-file": ("diff -rN left extra-right", 1),
    "touch-no-create": ("touch -c future-link", 0),
    "touch-link-only": ("touch -h -r b future-link", 0),
    "touch-still-dangling": ("realpath future-link", 1),
    "touch-create-target": ("touch -r b chain", 0),
    "touch-read-link": ("readlink future-link", 0),
    "touch-resolve": ("realpath chain", 0),
    "touch-empty-target": ("xxd -p space/future", 0),
    "touch-update-target": ("touch -r b ready-link", 0),
    "touch-preserve-target": ("cat links/ready", 0),
    "touch-loop": ("touch loop", 1),
    "pipeline": ("seq 1 3 | tr '123' 'ABC' | cut -c 1 | nl -w 1 -s ':' | fold -w 3 | tee copied", 0),
    "append": ("echo done | tee -a copied", 0),
    "tee-create-link": ("echo first | tee tee-create-link", 0),
    "tee-create-link-text": ("readlink tee-create-link", 0),
    "tee-created-by-default": ("cat links/tee-default", 0),
    "tee-truncate-link": ("echo new | tee tee-create-link", 0),
    "tee-truncated-target": ("cat links/tee-default", 0),
    "tee-append-create": ("echo first | tee -a tee-append-link", 0),
    "tee-append-link-text": ("readlink tee-append-link", 0),
    "tee-append-referent-text": ("readlink links/tee-absolute", 0),
    "tee-created-by-append": ("cat links/tee-append", 0),
    "tee-append-existing": ("echo second | tee -a tee-append-link", 0),
    "tee-appended-target": ("cat links/tee-append", 0),
    "tee-failed-output": ("echo delivered | tee loop healthy-default", 1),
    "tee-failed-append-output": ("echo delivered | tee -a missing-parent/file healthy-append", 1),
    "tee-denied-target": ("echo delivered | tee tee-denied-link", 1),
    "open-create": ("/tests/mlibc_posix_probe create-through-link", 0),
    "decimal": ("seq -s : 0.1 0.1 0.3", 0),
    "descending": ("seq -1 -1 -3", 0),
    "zero-step": ("seq 1 0 3", 2),
    "identity-abi": ("/tests/mlibc_posix_probe effective-identity", 0),
    "m41b-regression": ("/tests/mlibc_posix_probe m41b-link", 0),
    "whoami": ("USER=untrusted whoami", 0),
    "id": ("id", 0),
    "uptime": ("uptime", 0),
    "time": ("time -p echo timed", 0),
    "time-status": ("time false", 1),
    "cow": ("fortune | cowsay", 0),
    **{f"manual-{command}": (f"man --plain {command}", 0) for command in COMMANDS},
}


def prepare_script(disk, directory):
    """Install only a test script in the disposable system image."""
    script = directory / "qualification.shell"
    commands = [
        "mkdir ~/m41c", "cd ~/m41c", "mkdir space", "mkdir space/inner",
        "echo alpha >space/inner/a", "echo beta >b", "ln -s inner/a space/link",
        "ln -s target m41b-link",
        "mkdir left", "mkdir right", "mkdir broken-left", "mkdir broken-right",
        "mkdir mixed-right", "mkdir extra-right", "echo extra >mixed-right/aaa",
        "echo extra >extra-right/aaa", "ln -s missing broken-left/dangling",
        "ln -s missing broken-right/dangling", "ln -s missing mixed-right/dangling",
        "mkdir links", "ln -s space/future future-link",
        "ln -s /data/home/alice/m41c/future-link links/absolute",
        "ln -s ../links/absolute links/relative",
        "ln -s links/relative chain", "ln -s loop loop",
        "echo preserve >links/ready", "ln -s links/ready ready-link",
        "ln -s links/tee-default tee-create-link",
        "ln -s links/../links/tee-absolute tee-append-link",
        "ln -s /data/home/alice/m41c/links/tee-append links/tee-absolute",
        "ln -s /etc/m41c-tee-missing tee-denied-link",
    ]
    for name, (command, _) in CASES.items():
        commands.extend((f"{command} >{name}.out 2>{name}.err", f"echo $? >{name}.status"))
    script.write_text("\n".join((*commands, "echo finished >complete", "")))
    root = directory / "root.img"
    subprocess.run(["debugfs", "-w", "-R", f'write "{script}" /m41c-qualification',
                    str(root)], check=True, capture_output=True)
    _, system, _ = layout(disk).parts
    replace_partition(disk, system, root)


def validate_batch(snapshot, output, home):
    def read_batch(name):
        raw = read_file(snapshot, f"{home}/m41c/{name}")
        (output / name).write_bytes(raw)
        return raw

    observed = {}
    failures = []
    for name, (_, expected) in CASES.items():
        status = read_batch(name + ".status")
        errors = read_batch(name + ".err")
        observed[name] = read_batch(name + ".out")
        if status != f"{expected}\n".encode():
            failures.append((name, status, errors))
    assert not failures, failures

    assert b"Milestone 41c" in observed["fetch"] and b"0.41.3" in observed["fetch"]
    assert json.loads(observed["summary"])["kernel_release"] == "0.41.3"
    assert observed["readlink"] == b"inner/a\n"
    assert observed["realpath"] == b"/data/home/alice/m41c/space/inner/a\n"
    assert observed["tree"] == b"space\n|-- inner\n|   `-- a\n`-- link\n"
    assert observed["empty"] == b""
    assert observed["hex"] == b"616c7068610a\n"
    assert observed["hex-seek"] == b"7068\n"
    assert observed["hex-read-error"] == b""
    assert b"EISDIR" in read_batch("hex-read-error.err")
    assert observed["pipe-hex-skip"] == b"636465\n"
    assert observed["pipe-hex-eof"] == b""
    assert b"@@ -1 +1 @@\n-alpha\n+beta\n" in observed["diff"], observed["diff"]
    for name in ("pipe-diff-equal", "pipe-diff-empty", "pipe-diff-long", "pipe-diff-ignore"):
        assert observed[name] == read_batch(name + ".err") == b""
    assert len(observed["long-input"]) > 16 * 1024
    assert b"@@ -1 +1 @@\n-beta\n+alpha\n" in observed["pipe-diff-change"]
    assert observed["scandir-close"] == b"M41C SCANDIR CLOSE PASS\n"
    for name in ("recursive-error", "recursive-mixed", "recursive-new-file"):
        assert b"/dangling" in read_batch(name + ".err")
        assert b"identical" not in observed[name]
    assert b"Only in mixed-right: aaa\n" in observed["recursive-mixed"]
    assert b"> extra\n" in observed["recursive-absent-file"]
    assert observed["touch-read-link"] == b"space/future\n"
    assert observed["touch-resolve"] == b"/data/home/alice/m41c/space/future\n"
    assert observed["touch-empty-target"] == b""
    assert observed["touch-preserve-target"] == b"preserve\n"
    pipeline = b"1:A\n2:B\n3:C\n"
    assert observed["pipeline"] == pipeline
    assert read_batch("copied") == pipeline + b"done\n"
    for name in ("tee-create-link", "tee-created-by-default", "tee-append-create",
                 "tee-created-by-append"):
        assert observed[name] == b"first\n"
    assert observed["tee-create-link-text"] == b"links/tee-default\n"
    assert observed["tee-truncate-link"] == observed["tee-truncated-target"] == b"new\n"
    assert observed["tee-append-link-text"] == b"links/../links/tee-absolute\n"
    assert observed["tee-append-referent-text"] == b"/data/home/alice/m41c/links/tee-append\n"
    assert observed["tee-append-existing"] == b"second\n"
    assert observed["tee-appended-target"] == b"first\nsecond\n"
    for name, error in (("tee-failed-output", b"ELOOP"), ("tee-failed-append-output", b"ENOENT"),
                        ("tee-denied-target", b"EACCES")):
        assert observed[name] == b"delivered\n"
        assert error in read_batch(name + ".err")
    assert read_batch("healthy-default") == read_batch("healthy-append") == b"delivered\n"
    assert observed["open-create"] == b"M41C CREATE THROUGH LINK PASS\n"
    assert observed["decimal"] == b"0.1:0.2:0.3\n"
    assert observed["descending"] == b"-1\n-2\n-3\n"
    assert observed["identity-abi"] == b"M41C EFFECTIVE IDENTITY PASS\n"
    assert observed["m41b-regression"] == b"M41B POSIX PRIMITIVES PASS\n"
    assert observed["whoami"] == b"alice\n"
    assert observed["id"].startswith(b"uid=1001(alice) tags=")
    assert re.fullmatch(rb"up [0-9]+d [0-9]{2}:[0-9]{2}:[0-9]{2}\n", observed["uptime"])
    assert observed["time"] == b"timed\n"
    assert re.fullmatch(rb"real [0-9]+\.[0-9]{3}\n", read_batch("time.err"))
    assert b"(oo)" in observed["cow"]
    for command in COMMANDS:
        manual = observed["manual-" + command].lower()
        assert command.encode() in manual and b"usage" in manual, command


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("enrolled", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--build-date", required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)

    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    prepare_script(disk, output)
    with boot(disk, output, "installed", args.accel) as guest:
        guest.wait("SPLASH input window open", timeout=60)
        splash = guest.capture("version", display=0)
        label_pixels(splash, "Milestone 41c", 181, build_date=args.build_date)
        with Image.open(splash) as image:
            image.save(output / "splash-version.png")

        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)

        def read(name, predicate=lambda raw: raw is not None):
            raw = observed_file(desktop, f"{desktop.home}/m41c/{name}", predicate)
            (output / name).write_bytes(raw)
            return raw

        desktop.shell("shell /m41c-qualification")
        snapshot = wait_file(guest, disk, output, f"{desktop.home}/m41c/complete",
                             b"finished", timeout=75)

        validate_batch(snapshot, output, desktop.home)

        desktop.shell("cd ~/m41c && watch -n 0.1 echo repeating >watch.out || echo stopped >watch-stop",
                      focus=False)
        read("watch.out", lambda raw: raw and raw.count(b"repeating\n") >= 2)
        guest.key("ctrl", True)
        guest.tap("c")
        guest.key("ctrl", False)
        read("watch-stop", lambda raw: raw == b"stopped\n")
        desktop.shell("echo returned >after-watch", focus=False)
        read("after-watch", lambda raw: raw == b"returned\n")

        desktop.shell("tee terminal-copy >terminal-tee.out && echo returned >after-tee",
                      focus=False)
        read("terminal-copy")
        type_text(guest, "terminal input\n")
        guest.key("ctrl", True)
        guest.tap("d")
        guest.key("ctrl", False)
        read("terminal-copy", lambda raw: raw == b"terminal input\n")
        read("terminal-tee.out", lambda raw: raw == b"terminal input\n")
        read("after-tee", lambda raw: raw == b"returned\n")

        desktop.shell("xxd -p -s 2 >terminal-xxd.out && echo returned >after-xxd",
                      focus=False)
        read("terminal-xxd.out")
        type_text(guest, "abcdef\n")
        guest.key("ctrl", True)
        guest.tap("d")
        guest.key("ctrl", False)
        read("after-xxd", lambda raw: raw == b"returned\n")
        read("terminal-xxd.out", lambda raw: raw == b"636465660a\n")

    print(f"{args.accel}: M41c commands, manuals and release passed")


if __name__ == "__main__":
    main()
