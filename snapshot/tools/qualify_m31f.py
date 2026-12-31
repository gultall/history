#!/usr/bin/env python3
"""Exercise the POSIX SDK and selected applets through the production recovery shell."""

import argparse
import base64
import os
import shlex
import subprocess
from pathlib import Path

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m19b import PROMPT
from qualify_m31b import Console, recovery_copy

VERSION = "Milestone 31f"


def sdk(shell):
    shell.command("cd /tmp")
    shell.status(0)
    shell.command("echo ab >input")
    shell.command("echo -n >output")
    shell.command("echo -n >diagnostic")
    shell.command("echo -n >rust-output")
    shell.command("/tests/posix_probe", "\nM31F C POSIX PASS\n")
    shell.status(0)
    shell.command("cmp input output")
    shell.status(0)
    shell.command("cat diagnostic", "\ncat: missing: error -2: No such file or directory\n")
    shell.status(0)
    shell.command("cat input | /tests/posix_probe_rust", "\nM31F Rust POSIX PASS\n")
    shell.status(0)
    shell.command("cat rust-output", "\ntwo words\n")
    shell.status(0)


def applets(shell, toybox, directory):
    fixtures = {
        "input": b"ab\n",
        "lines": b"pear\napple\npear\nBanana\nBanana\n",
        "numbers": b"10 z\n-2 y\n3 x\n",
        "encoded": b"YQBi/w==\n",
        "bad-encoded": b"YWJj?\n",
        "doomed": b"delete me\n",
    }
    for name, data in fixtures.items():
        (directory / name).write_bytes(data)
    shell.command("echo pear >line-pear")
    for line in ("apple", "Banana"):
        shell.command(f"echo {line} >line-{line}")
    shell.command("cat line-pear line-apple line-pear line-Banana line-Banana >lines")
    shell.command("echo '10 z' >number-a")
    shell.command("echo '-2 y' >number-b")
    shell.command("echo '3 x' >number-c")
    shell.command("cat number-a number-b number-c >numbers")
    shell.command("echo YQBi/w== >encoded")
    shell.command("echo 'YWJj?' >bad-encoded")
    shell.command("echo 'delete me' >doomed")

    def run_host(argv, data=None):
        return subprocess.run([toybox, *argv], cwd=directory, input=data, capture_output=True,
                              env={**os.environ, "LC_ALL": "C", "PATH": "/bin:/usr/bin"})

    def compare(argv, *, pipeline=None, data=None):
        host = run_host(argv, data)
        assert not host.stderr, (argv, host.stderr)
        command = shlex.join(argv)
        if pipeline:
            command = f"{pipeline} | {command}"
        shell.command(f"{command} >actual")
        shell.status(host.returncode)
        transport = base64.b64encode(host.stdout).decode()
        # Use the encoder only for comparison transport. It has a direct,
        # independent fixture below before any equivalence relies on it.
        captured = shell.command("base64 actual")
        encoded_lines = "\n".join(transport[i:i+76] for i in range(0, len(transport), 76))
        output = captured.partition("\n")[2].partition("\ngultall:")[0]
        assert output.rstrip("\n") == encoded_lines, (argv, host.stdout, captured)
        shell.status(0)

    expected = run_host(["base64", "input"])
    shell.command("base64 input", "\n" + expected.stdout.decode())
    shell.status(expected.returncode)
    compare(["base64", "-w", "2", "input"])
    shell.command("echo -n >empty")
    for options in (["-d", "-w", "8"], ["-w", "0", "-d"]):
        argv = ["base64", *options, "encoded"]
        host = run_host(argv)
        assert host.returncode and host.stderr and not host.stdout, (argv, host)
        shell.command(f"{shlex.join(argv)} >actual", "conflicting explicit options")
        shell.status(2)
        shell.command("cmp actual empty")
        shell.status(0)
    shell.command("man --plain base64", "At most one of -d, -w")
    shell.status(0)
    shell.command("cat /usr/share/licenses/toybox/LICENSE", "Rob Landley")
    shell.status(0)
    for argv in (
        ["cksum", "input", "lines"], ["cksum", "-H", "input"],
        ["crc32", "input"], ["crc32", "input", "lines"],
        ["dirname", "/a/b/", "path", "/"], ["basename", "-s", ".c", "/tmp/test.c", "test.h"],
        ["basename", "name", "name"], ["base64", "-d", "encoded"],
        ["strings", "-n", "2", "-f", "-t", "x", "input"],
        ["rev", "lines"], ["uniq", "-c", "lines"], ["uniq", "-d", "lines"],
        ["sort", "-ru", "lines"], ["sort", "-n", "numbers"], ["sha256sum", "input", "lines"],
    ):
        compare(argv)
    compare(["cksum"], pipeline="cat input", data=fixtures["input"])
    compare(["sha256sum", "-b"], pipeline="cat lines", data=fixtures["lines"])

    host = run_host(["which", "true"])
    assert host.stdout == b"/bin/true\n" and host.returncode == 0, host
    shell.command("PATH=/tmp:/bin which true", "\n/bin/true\n")
    shell.status(0)
    host = run_host(["which", "name-absent"])
    shell.command("which name-absent")
    shell.status(host.returncode)
    shell.command("mkdir first second")
    shell.status(0)
    shell.command("cp /bin/true first/entry")
    shell.status(0)
    shell.command("cp /bin/false second/entry")
    shell.status(0)
    for folder in ("first", "second"):
        (directory / folder).mkdir(exist_ok=True)
        executable = directory / folder / "entry"
        executable.write_text("#!/bin/sh\n")
        executable.chmod(0o755)
    host = subprocess.run([toybox, "which", "-a", "entry"], cwd=directory,
                          env={**os.environ, "PATH": "first:second"}, capture_output=True)
    assert host.returncode == 0 and not host.stderr
    shell.command("PATH=first:second /bin/which -a entry", "\n" + host.stdout.decode())
    shell.status(0)
    shell.command("which ./first")
    shell.status(1)

    host = run_host(["unlink", "doomed"])
    assert host.returncode == 0 and not (directory / "doomed").exists()
    shell.command("unlink doomed")
    shell.status(0)
    host = run_host(["unlink", "doomed"])
    assert b"doomed" in host.stderr
    shell.command("unlink doomed", "unlink: doomed: error -2")
    shell.status(host.returncode)
    shell.command("unlink /bin")
    shell.status(1)

    host = run_host(["cksum", "absent", "input"])
    assert b"absent" in host.stderr
    shell.command("cksum absent input", "cksum: absent: error -2")
    shell.status(host.returncode)
    shell.command("base64 -d bad-encoded", "base64: bad-encoded: error -22")
    shell.status(1)
    shell.command("uniq lines lines", "uniq: lines: error -22")
    shell.status(1)
    shell.command("sort -C lines")
    shell.status(run_host(["sort", "-C", "lines"]).returncode)
    shell.command("uniq -d lines repeated")
    shell.status(0)
    shell.command("cat repeated", "\nBanana\n")
    shell.status(0)
    shell.command("sort -o sorted lines")
    shell.status(0)
    compare(["sort", "-c"], pipeline="cat sorted", data=run_host(["sort", "lines"]).stdout)
    seed = "012345abcdefghijklmnopqrstuvwxyz"
    shell.command(f"echo -n {seed} >wide-a")
    selected, spare = "wide-a", "wide-b"
    for _ in range(8):
        shell.command(f"cat {selected} {selected} >{spare}")
        selected, spare = spare, selected
    wide = seed.encode() * 256
    host = run_host(["rev"], wide)
    assert host.returncode == 0 and host.stdout == wide[::-1] + b"\n"
    compare(["sha256sum", "-b"], pipeline=f"rev {selected}", data=host.stdout)
    shell.command("sha256sum input >manifest")
    shell.status(0)
    (directory / "manifest").write_bytes(run_host(["sha256sum", "input"]).stdout)
    compare(["sha256sum", "-c", "manifest"])
    shell.command("echo changed >input")
    shell.command("sha256sum -c manifest", "input: FAILED")
    shell.status(1)
    shell.command("echo original >'  entry '")
    shell.command("sha256sum '  entry ' >spaced-manifest")
    shell.status(0)
    shell.command("sha256sum -c spaced-manifest", "\n  entry : OK\n")
    shell.status(0)
    shell.command("echo original >'entry '")
    shell.command("echo changed >'  entry '")
    shell.command("sha256sum -c spaced-manifest", "\n  entry : FAILED\n")
    shell.status(1)
    shell.command("man --plain sort", "Sort whole input records")
    shell.status(0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--accel", default="kvm", choices=["kvm", "tcg"])
    parser.add_argument("--splash", action="store_true")
    parser.add_argument("--toybox", type=Path, help="host Toybox 0.8.12 executable")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    if args.splash:
        with Guest(4, "version", root=args.output, system_image=args.image, graphics=True,
                   accel=args.accel, ram=1024, debug_exit=False) as guest:
            guest.wait("BOOT 1: kernel entry", timeout=60)
            label_pixels(guest.capture("splash", display=0), VERSION, 181)
            guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        print(f"{args.accel}: packaged version and splash pixels PASS", flush=True)
        return
    toybox = args.toybox.resolve() if args.toybox else None
    if toybox:
        version = subprocess.check_output([toybox, "--version"], text=True).strip()
        if version != "toybox 0.8.12":
            parser.error(f"expected Toybox 0.8.12, got {version}")
    system = recovery_copy(args.image, args.output)
    with Guest(4, "recovery", root=args.output, system_image=system, text_profile=True,
               accel=args.accel, ram=1024, debug_exit=False) as guest:
        guest.wait("init: starting console recovery shell", timeout=60)
        guest.wait(PROMPT)
        shell = Console(guest)
        shell.command("cat /etc/version.jsonc", VERSION)
        sdk(shell)
        if toybox:
            directory = args.output / "host-fixtures"
            directory.mkdir(exist_ok=True)
            applets(shell, toybox, directory)
            print(f"{args.accel}: selected Toybox applets and host comparison PASS", flush=True)
    print(f"{args.accel}: C and Rust POSIX callers, streams, process/file errors PASS", flush=True)


if __name__ == "__main__":
    main()
