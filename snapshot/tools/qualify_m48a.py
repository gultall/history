#!/usr/bin/env python3
"""Exercise installed runtimes and the registered format handler on a live image."""

import argparse
from pathlib import Path
import shutil
import subprocess
import time

import disk_layout
import gultall
from m36_launcher import launcher
from qualify_desktop034 import launch
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m19b import type_text
from qualify_m32a_accounts import debugfs, read
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m37a_corrections import account_ids
from qualify_m38b import verify_version
from qualify_m39b import active_application
from qualify_m46d import check_lua_terminal, terminal_session
from qualify_m46e import KEYWORD

HOME = "/home/user"
CASES = {"lua": b"M48a Lua PASS", "quickjs": b"M48a QuickJS PASS",
         "micropython": b"M48a MicroPython PASS", "format": b"format_probe: PASS"}


def stage(disk, out, cases):
    with disk.open("rb") as stream:
        part = disk_layout.read_layout(stream).parts[2]
    data = disk_layout.extract_partition(disk, part, out / "data.ext4")
    accounts = account_ids(data)
    files = {}
    commands = []
    for case in cases:
        if case == "format":
            sample = out / "format-test"
            sample.write_bytes(b"M48a sample\n")
            sources = [sample]
            owner = "Administrator"
            mode = 0o700
        else:
            sources = sorted((gultall.ROOT / "qualification/m48a" / case).iterdir())
            owner = "user"
            mode = 0o644
        acl = out / f"{owner}.acl"
        acl.write_bytes(gultall.acl_value(False, mode, owner=accounts[owner].bytes))
        for source in sources:
            if not source.is_file():
                continue
            path = f"/home/{owner}/{source.name}"
            assert path not in files, path
            files[path] = source
            commands += [f'write "{source}" {path}',
                         f'set_inode_field {path} mode 0100{mode:o}',
                         f'ea_set -f "{acl}" {path} trusted.gultall.acl']
    subprocess.run(["debugfs", "-w", "-f", "-", data], check=True,
                   input="\n".join(commands) + "\n", text=True, capture_output=True)
    for path, source in files.items():
        assert read(data, path) == source.read_bytes(), path
    replace_partition(disk, part, data)


def edit_script(guest, screen, disk, out):
    command(guest, "cd ~ && echo 'return 47' > edited.lua && editor edited.lua")
    active_application(screen, (512, 284), "editing")
    # Wait for Editor to actually read and highlight the source before typing.
    screen.see("lua-ready", lambda im: im[2].count(KEYWORD) >= 3)
    screen.chord("ctrl", "a")
    type_text(guest, "return 48")
    screen.chord("ctrl", "s")
    wait_file(guest, disk, out, f"{HOME}/edited.lua", b"return 48")
    guest.capture("saved", display=1)
    screen.chord("alt", "f4")
    active_application(screen, (512, 308), "terminal-again")
    time.sleep(.5)  # Allow shell to resume after the foreground job exits.
    command(guest, "lua -e 'print(dofile(\"edited.lua\"))' > edited-result")
    wait_file(guest, disk, out, f"{HOME}/edited-result", b"48")


def exercise(guest, disk, out, cases):
    guest.wait("BOOT 1: kernel entry", timeout=90)
    label_pixels(guest.capture("version", display=0), "Milestone 48a", 181)
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    launch(screen, "terminal")
    active_application(screen, (512, 308), "terminal")
    time.sleep(.5)  # Terminal creates its window before the shell starts.
    verify_version(guest, disk, out, HOME, "Milestone 48a", "0.48.1")

    def check(name, invocation, marker, *, admin=False):
        command(guest, f"cd ~ && {invocation} > {name}.log 2> {name}.err "
                       f"|| write {name}.failed yes && write {name}.done yes")
        if admin:
            guest.wait("init: trusted runas prompt ready", timeout=30)
            command(guest, "password")
        snapshot = wait_file(guest, disk, out, f"{HOME}/{name}.done", b"yes", timeout=180)
        log = read(snapshot, f"{HOME}/{name}.log")
        errors = read(snapshot, f"{HOME}/{name}.err")
        (out / f"{name}.log").write_bytes(log)
        (out / f"{name}.err").write_bytes(errors)
        failed, _ = debugfs(snapshot, f"cat {HOME}/{name}.failed")
        assert not failed and marker in log.splitlines(), (name, log, errors)
        print(log.decode(), flush=True)

    for case in cases:
        if case == "format":
            check("denied", "/bin/format_probe denied", b"format_probe: denied PASS")
            check(case, "runas Administrator /bin/format_probe", CASES[case], admin=True)
        else:
            if case == "lua":
                edit_script(guest, screen, disk, out)
            check(case, f"shell run-{case}.sh", CASES[case])
            if case == "lua":
                check_lua_terminal(guest, disk, out)
            elif case == "quickjs":
                repl = terminal_session(guest, disk, out, "qjs-repl", "qjs", "6*8x\b")
                assert repl == b"qjs> 48\nqjs> \n", repl
            elif case == "micropython":
                repl = terminal_session(guest, disk, out, "mpy-repl", "micropython",
                                        "6*8x\b", "input()", "second")
                assert repl.startswith(b"MicroPython ") and repl.endswith(b">>> 48\n>>> 'second'\n>>> "), repl
                mixed = terminal_session(guest, disk, out, "mpy-mixed", "micropython mpy_stdin.py",
                                         "onex\b", "twox\b", "threex\b")
                assert mixed == b"Mixed stdin OK\n", mixed
    assert "USER_FAULT" not in guest.text()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path,
                        help="defaults to build/m48a-probe.img for format checks, otherwise the standard image")
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "m48a-qualification")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--only", choices=CASES, action="append")
    args = parser.parse_args()
    cases = args.only or CASES
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / "live.img"
    image = args.image
    if image is None and "format" in cases:
        image = gultall.BUILD / "m48a-probe.img"
        if not image.is_file():
            parser.error("build the test launcher first with GULTALL_M48A_TESTS=1 "
                         "python3 tools/gultall.py build --system --system-image build/m48a-probe.img")
    shutil.copyfile(image or gultall.SYSTEM_IMAGE, disk)
    stage(disk, out, cases)
    with Guest(4, "runtimes", root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(1024, 768), debug_exit=False) as guest:
        exercise(guest, disk, out, cases)
    print(f"{args.accel} M48a passed for {', '.join(cases)}")


if __name__ == "__main__":
    main()
