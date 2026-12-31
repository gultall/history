#!/usr/bin/env python3
"""Exercise directory cp and operation-scoped File Manager conflicts on USB media."""
import argparse
from pathlib import Path
import subprocess
import time

from qualify_m45a_cut_confirm import key_combo, key_tap, launch_search, save_png, type_keys
from qualify_m45a_followup import format_volume
from qualify_m45a_hotplug import PROMPT, boot, expect, insert, installed_recovery, policy_image


def check_cp(guest, line, *, status=0, tokens=()):
    expect(guest, line, *tokens)
    expect(guest, "echo $?", f"\n{status}\n")


def shell(image, out, accel):
    disk = installed_recovery(image, out)
    fat = out / "copy.fat"
    format_volume(fat, "fat32")
    with boot(out, "shell", disk, (), accel) as guest:
        guest.wait(PROMPT)
        part = insert(guest, fat, "tree")
        expect(guest, f"disk mount --read-write {part} /mnt/u", "Mounted /mnt/u")
        for line in ("mkdir /mnt/u/tree /mnt/u/tree/src /mnt/u/tree/src/sub /mnt/u/tree/src/empty",
                     "write /mnt/u/tree/src/sub/note witness", "write /mnt/u/tree/src/.hidden abc"):
            check_cp(guest, line)
        check_cp(guest, "cp /mnt/u/tree/src /mnt/u/new", status=1, tokens=("-r", "directory"))
        expect(guest, "stat /mnt/u/new", "error -2")
        check_cp(guest, "cp -r /mnt/u/tree/src /mnt/u/new")
        expect(guest, "stat /mnt/u/new/empty", ": directory")
        expect(guest, "cat /mnt/u/new/.hidden", "abc")
        check_cp(guest, "cp -R /mnt/u/tree/src/ /mnt/u")
        check_cp(guest, "write /mnt/u/src/sub/note stale")
        check_cp(guest, "write /mnt/u/src/keep survivor")
        check_cp(guest, "cp -r /mnt/u/tree/src /mnt/u")
        expect(guest, "cat /mnt/u/src/keep", "survivor")
        check_cp(guest, "cp -r /mnt/u/src /mnt/u/tree/return")
        expect(guest, "cat /mnt/u/tree/return/sub/note", "witness")
        check_cp(guest, "cp -r /mnt/u/tree/src /mnt/u/tree/src/sub/cycle", status=1)
        check_cp(guest, "cp /mnt/u/tree/src/.hidden /mnt/u/tree/src/.hidden", status=1)
        expect(guest, "cat /mnt/u/tree/src/.hidden", "abc")
        expect(guest, f"disk unmount {part}", f"Unmounted {part}")
    for name in ("src/sub/note", "new/sub/note"):
        assert contents(fat, name) == b"witness"
    print("Directory cp checks passed, including round-trip and merge", flush=True)


def contents(fat, name):
    return subprocess.check_output(["mtype", "-i", fat, "::/" + name])


def seed(fat, out, suffix):
    format_volume(fat, "fat32")
    for folder in ("src", "dst"):
        subprocess.run(["mmd", "-i", fat, "::/" + folder], check=True)
        prefix = folder
        if suffix:
            folder += suffix
            subprocess.run(["mmd", "-i", fat, "::/" + folder], check=True)
        for name in ("a", "b", "c"):
            if prefix == "dst" and name == "c":
                continue
            file = out / name
            file.write_bytes((prefix + name).encode())
            subprocess.run(["mcopy", "-i", fat, file, f"::/{folder}/{name}"], check=True)


def navigate(guest, path):
    key_combo(guest, "ctrl", "l")
    type_keys(guest, path + "\n")
    time.sleep(.8)


def clipboard(image, out, accel, suffix="", move=False):
    disk = policy_image(image, out, None)
    fat = out / "conflicts.fat"
    seed(fat, out, suffix)
    with boot(out, "desktop", disk, (), accel) as guest:
        guest.wait("init: desktop ready", timeout=90)
        path = "/mnt/" + Path(insert(guest, fat, "conflicts")).name
        guest.wait(f"mountd: mounted {path} read-write", timeout=45)
        time.sleep(.5)
        key_tap(guest, "esc")
        launch_search(guest, "file manager")
        navigate(guest, path + "/src")
        key_combo(guest, "ctrl", "a")
        key_combo(guest, "ctrl", "x" if move else "c")
        time.sleep(.5)
        navigate(guest, path + "/dst")
        actions = ("overwrite",) if move else ("cancel", "skip", "overwrite")
        for action in actions:
            key_combo(guest, "ctrl", "v")
            time.sleep(1)
            if move:
                save_png(guest, out, "confirm-cut")
                key_tap(guest, "tab")
                key_tap(guest, "ret")
                time.sleep(1)
            save_png(guest, out, action + "-first")
            if action == "cancel":
                key_tap(guest, "ret")  # Skip once, then cancel at second conflict.
                time.sleep(.8)
                save_png(guest, out, "cancel-second")
                key_tap(guest, "esc")
            else:
                for _ in range(3):
                    key_tap(guest, "tab")
                key_tap(guest, "spc")
                key_tap(guest, "tab")
                if action == "overwrite":
                    key_tap(guest, "tab")
                save_png(guest, out, action + "-all")
                key_tap(guest, "ret")
            time.sleep(2)
            save_png(guest, out, action + "-done")
            # Check each outcome on the actual FAT backing. A fresh paste after
            # Skip All must prompt again, allowing Overwrite All to take effect.
            listing = subprocess.check_output(["mdir", "-b", "-i", fat, "::/dst" + suffix], text=True)
            names = sorted(Path(line).name.lower() for line in listing.splitlines())
            assert names == list("ab" if action == "cancel" else "abc"), (action, names)
            if move:
                assert not subprocess.check_output(["mdir", "-b", "-i", fat, "::/src"])
            else:
                for name in "abc":
                    assert contents(fat, "src" + suffix + "/" + name) == ("src" + name).encode()
            for name in names:
                original = "src" if action == "overwrite" or name == "c" else "dst"
                assert contents(fat, "dst" + suffix + "/" + name) == (original + name).encode(), action
    if move:
        print("FAT same-volume move overwrote both conflicts and removed all sources")
    else:
        print("Cancel, Skip All, fresh paste, Overwrite All and source preservation passed")


def move(image, out, accel):
    clipboard(image, out, accel, move=True)


def nested(image, out, accel):
    clipboard(image, out, accel, "/sub")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True, help="normal shell system image")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("tcg", "kvm"), default="kvm")
    parser.add_argument("--case", choices=("shell", "clipboard", "nested", "move"))
    args = parser.parse_args()
    for case in (shell, clipboard, nested, move):
        if args.case in (None, case.__name__):
            out = args.output.resolve() / case.__name__
            out.mkdir(parents=True)
            case(args.image, out, args.accel)


if __name__ == "__main__":
    main()
