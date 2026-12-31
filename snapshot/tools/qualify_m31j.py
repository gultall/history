#!/usr/bin/env python3
"""Run the scripting workflows through native recovery-shell input."""

import argparse
import hashlib
from pathlib import Path

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m19b import PROMPT
from qualify_m31b import Console, recovery_copy
from qualify_m31e import create_script

VERSION = "Milestone 31j"
FIXTURES = gultall.ROOT / "tools" / "fixtures" / "m31j"
ROOT = "'/tmp/source tree'"
AUDIT = f"/tmp/source-audit.sh {ROOT}"
MANIFEST = f"/tmp/stage-manifest.sh {ROOT}"


def command_output(transcript):
    # The recovery console echoes the command and adds a newline before its prompt.
    return transcript.partition("\n")[2].rpartition("\n")[0]


def fixture(guest, shell):
    for name in ("source-audit.sh", "stage-manifest.sh"):
        create_script(guest, shell, f"/tmp/{name}", (FIXTURES / name).read_text())
    shell.command(f"mkdir {ROOT} {ROOT}/nested")
    shell.status(0)
    shell.command(f"echo 'TODO stage' >{ROOT}/nested/'main file.c'")
    shell.status(0)
    shell.command(f"echo ready >{ROOT}/-flags")
    shell.status(0)


def source_audit(shell):
    shell.command(f"{AUDIT} 'TODO stage' >/tmp/audit.txt")
    shell.status(0)
    output = shell.command("cat /tmp/audit.txt")
    assert command_output(output) == "./nested/main file.c\n", output

    output = shell.command(f"{AUDIT} 'absent phrase'")
    assert command_output(output) == "", output
    shell.status(1)

    output = shell.command(
        "/tmp/source-audit.sh '/tmp/missing tree' 'TODO stage'", "cd: /tmp/missing tree:"
    )
    assert "./nested/main file.c" not in output, output
    shell.status(1)


def stage_manifest(shell):
    args = "'nested/main file.c' -flags"
    shell.command(f"{MANIFEST} {args} >/tmp/manifest")
    shell.status(0)
    output = shell.command("cat /tmp/manifest")
    expected = [
        f"{hashlib.sha256(data).hexdigest()}  {path}\n"
        for data, path in [(b"TODO stage\n", "nested/main file.c"), (b"ready\n", "-flags")]
    ]
    assert command_output(output) == "".join(expected), output
    shell.command(f"cd {ROOT} && sha256sum -c /tmp/manifest", "nested/main file.c: OK")
    shell.status(0)
    shell.command("cd /")
    output = shell.command(
        f"{MANIFEST} 'nested/main file.c' 'missing input' >/tmp/incomplete "
        "&& echo ready-to-stage",
        "sha256sum: missing input:",
    )
    assert "\nready-to-stage\n" not in output, output
    shell.status(1)
    output = shell.command("cat /tmp/incomplete")
    assert command_output(output) == expected[0], output


def native_limits(guest, shell):
    create_script(
        guest, shell, "/tmp/optional-input.sh",
        'if test -n "$1"; then\n    echo "$1"\nelse\n    echo default\nfi\n',
    )
    shell.command("shell /tmp/optional-input.sh ''", "unsupported syntax")
    shell.status(2)
    shell.command("test -n value", "error -2")
    shell.status(127)
    shell.command('echo "$(echo restored | cat)"', "\nrestored\n")
    shell.status(0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    image = recovery_copy(args.image.resolve(), out)
    with Guest(4, "scripts", root=out, system_image=image, text_profile=True,
               accel=args.accel, ram=1024, debug_exit=False) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version"), VERSION, 181)
        guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        shell = Console(guest)
        fixture(guest, shell)
        source_audit(shell)
        stage_manifest(shell)
        native_limits(guest, shell)
    print(f"{args.accel}: version, source audit, staging manifest, native limits and shell regression PASS")


if __name__ == "__main__":
    main()
