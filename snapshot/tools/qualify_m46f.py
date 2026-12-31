#!/usr/bin/env python3
"""Drive M46f shell scripts, native diagnostics and prompt rendering in the guest."""

import argparse
import json
from pathlib import Path
import shlex
import subprocess

from check_framebuffer import read_ppm
from m36_launcher import launcher
from gultall import acl_value
from qualify_m12c import label_pixels
from qualify_m19b import signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m30a import layout
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_login import boot_image
from qualify_m32b import content_origin
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m37a_corrections import account_ids
from qualify_m39a import launch_terminal, logout
from qualify_m39b import active_application

HOME = "/home/user"
BUILD = b"""if test -d "$1"; then
    cd "$1" && shift || exit $?
    if test -f input.c && test "$#" -eq 2
    then
        clang input.c -o staged && ./staged "$@" || exit $?
    else
        write ~/wrong-inner yes
        exit 5
    fi
else
    echo "missing build directory: $1"
    exit 4
fi
"""
SOURCE = b"""#include <stdio.h>
int main(int argc, char **argv) {
    for (int i = 1; i < argc; ++i)
        printf("[%s]\\n", argv[i]);
    return argc == 3 ? 0 : 6;
}
"""
PREDICATES = b"""shift 0 || exit 10
shift 9 && exit 11
test "$?" -eq 2 && test "$#" -eq 3 && test "$1" = skip || exit 12
shift wrong && exit 13
shift -1 && exit 14
shift 184467440737095516160 && exit 15
test "$#" -eq 3 && test "$1" = skip || exit 16
shift 1 || exit 17
test "$0" = /home/user/m46f-check && test "$1" = "two words" && test -z "$2" || exit 18
test "$(echo "$#")" -eq 2 && test "$(shift && echo "$#")" -eq 1 || exit 19
test "$#" -eq 2 && test -n "$1" && test "$1" != "$2" || exit 20
test 9223372036854775808 -eq 0 && exit 21
test "$?" -eq 2 && test -9223372036854775808 -lt +1 && test +01 -le 1 || exit 22
test 2 -gt 1 && test 2 -ge 2 && test 1 -ne 2 && test ! -n "" || exit 23
test e && test ! "" && test "!" = "!" || exit 24
test -e /etc/version.jsonc && test -f /etc/version.jsonc && test -s /etc/version.jsonc || exit 25
test -r /etc/version.jsonc && test ! -w /etc/version.jsonc && test -x /bin/test || exit 26
test ! -e /tmp/m46f-absent && test -d /tmp && test ! -f /tmp && test ! -d /bin/test || exit 27
ln -s does-not-exist ~/m46f-link && test -L ~/m46f-link && test ! -e ~/m46f-link || exit 28
if false; then
    echo "$(write ~/wrong-substitution yes)" > ~/wrong-redirection
fi
test "$?" -eq 0 || exit 29
if true; then
    if false; then
        exit 30
    else
        false
    fi
else
    exit 31
fi
test "$?" -eq 1 || exit 32
if test "a;b" = "a;b"; then # the quoted semicolons are ordinary bytes
    shift 2
fi
test "$#" -eq 0 || exit 33
if true; then
    m46f_assignment=kept
    test "$m46f_assignment" = kept || exit 34
fi
echo done
"""
BAD_BLOCK = b"""if write ~/wrong-condition yes; then
    write ~/wrong-malformed yes
else
    echo 'unclosed
fi
"""
OPEN_BLOCK = b"""if true
then
    write ~/wrong-incomplete yes
"""
CONDITIONAL_OK = b"""cd ~ || exit $?
if < then cat; then
    if A=x < if cat; then
        echo "nested: $(echo "$(echo captured)")"
        echo "$(false)"
        test "$?" -eq 1 || exit 41
        echo "$(exit 2)"
        test "$?" -eq 2 || exit 42
    else
        exit 43
    fi
else
    echo "$(write ~/wrong-skipped-capture yes)"
    exit 44
fi
echo continued
"""
CONDITIONAL_ERRORS = (
    (b"if cat < ''; then\ntrue\nfi", 1, 9, b"redirection requires one nonempty path"),
    (b"    if cat < ''; then\ntrue\nfi", 1, 13, b"redirection requires one nonempty path"),
    (b"if true; then\n    if true && echo ok | cat < ''; then\n    true\n    fi\nfi",
     2, 31, b"redirection requires one nonempty path"),
    (b"  if 1bad=x true; then\nwrite ~/wrong-assignment-branch yes\nfi",
     1, 5, b"unsupported syntax"),
    (b"if write ~/wrong-assignment-condition yes; then\n"
     b"    1bad=$(write ~/wrong-assignment-substitution yes) true\nfi",
     2, 4, b"unsupported syntax"),
    (b"if write ~/wrong-assignment-condition yes; then\n"
     b"    write ~/wrong-assignment-branch yes\nelse\n"
     b"    true || echo ok | 1bad=x cat\nfi",
     4, 22, b"unsupported syntax"),
    (b"if write ~/wrong-assignment-condition yes && 1bad=x true; then\ntrue\nfi",
     1, 45, b"unsupported syntax"),
    (b"alias c=cat\n    if c < \"\"; then\ntrue\nfi",
     2, 11, b"redirection requires one nonempty path"),
    (b"alias longcommand=c\nalias c=cat\n    if longcommand < \"\"; then\ntrue\nfi",
     3, 21, b"redirection requires one nonempty path"),
    (b"if write ~/wrong-stage-condition yes; then\n"
     b"    A=$(write ~/wrong-stage-substitution yes) | cat\nelse\nfalse\nfi",
     2, 4, b"pipeline or redirection requires an external command"),
    (b"if write ~/wrong-stage-condition yes; then\n"
     b"    write ~/wrong-stage-branch yes\nelse\n"
     b"    true || echo ok | A=1\nfi",
     4, 22, b"pipeline or redirection requires an external command"),
    (b"if write ~/wrong-stage-condition yes; then\n"
     b"    write ~/wrong-stage-branch yes\nelse\n"
     b"    > ~/wrong-stage-redirect A=1\nfi",
     4, 29, b"pipeline or redirection requires an external command"),
    (b"if write ~/wrong-capture-condition yes; then\n"
     b'    echo "$(echo $(cat |))"\nfi\necho continued',
     2, 24, b"expected a command"),
    (b"if write ~/wrong-capture-condition yes; then\n"
     b'    write ~/wrong-capture-branch yes\nelse\n    echo "$(true &&)"\nfi',
     4, 19, b"expected a command"),
    (b"if write ~/wrong-capture-condition yes; then\n"
     b'    echo "$(write ~/wrong-capture-inner yes && cat | A=1)"\nfi',
     2, 53, b"pipeline or redirection requires an external command"),
    (b'  if echo "$(cat |)"; then\nwrite ~/wrong-capture-branch yes\nfi',
     1, 18, b"expected a command"),
    (b"if < then A=x else; then\nwrite ~/wrong-keyword yes\nfi",
     1, 14, b"expected a command after if"),
)
PROMPT = '{"version":1,"prompt":[{"text":"{{{user}{cwd}}} $ ","bold":true,"foreground":"bright-cyan"}]}'
PLAIN = '{"version":1,"prompt":[{"text":"plain:{cwd} $ "}]}'


def script_modes(path):
    yield f"shell {path}", f"{path}-file", path
    yield f'shell -c "$(cat {path})" probe', f"{path}-string", "probe"


def conditional_invocations():
    for i, (_, line, at, reason) in enumerate(CONDITIONAL_ERRORS):
        for invocation, result, label in script_modes(f"{HOME}/m46f-syntax-{i}"):
            diagnostic = f"shell: {label}:{line}: ".encode() + reason + f" at byte {at}\n".encode()
            yield invocation, result, diagnostic


def seed(disk, volume, out):
    ids = account_ids(volume)
    commands = []
    for name in ("good", "bad"):
        directory = f"{HOME}/m46f-{name}"
        acl = out / f"{name}.acl"
        acl.write_bytes(acl_value(True, 0o755, owner=ids["user"].bytes))
        commands += [f"mkdir {directory}", f'ea_set -f "{acl}" {directory} trusted.gultall.acl']
    inputs = {
        f"{HOME}/m46f-stage": BUILD, f"{HOME}/m46f-check": PREDICATES,
        f"{HOME}/m46f-bad-block": BAD_BLOCK, f"{HOME}/m46f-open": OPEN_BLOCK,
        f"{HOME}/m46f-conditional-ok": CONDITIONAL_OK,
        f"{HOME}/if": b"if filename\n", f"{HOME}/then": b"then filename\n",
        f"{HOME}/m46f-good/input.c": SOURCE, f"{HOME}/m46f-bad/input.c": b"syntax error!\n",
        f"{HOME}/m46f-default": b"\x1b[0;92muser@gultall\x1b[0m:/tmp $ \n",
        "/shared/m46f-bob-default": b"\x1b[0;92mbob@gultall\x1b[0m:/tmp $ \n",
        f"{HOME}/m46f-custom": b"\x1b[0;96;1m{user/tmp} $ \x1b[0m\n",
        f"{HOME}/m46f-plain": b"plain:/tmp $ \n",
    }
    inputs.update({f"{HOME}/m46f-syntax-{i}": source
                   for i, (source, _, _, _) in enumerate(CONDITIONAL_ERRORS)})
    driver = []
    for invocation, result, _ in conditional_invocations():
        driver.append(f"{invocation} > {result}-out 2> {result}-err")
        driver.append(f"echo $? > {result}-status")
    for invocation, result, _ in script_modes(f"{HOME}/m46f-conditional-ok"):
        driver.append(f"{invocation} > {result}-out 2> {result}-err")
        driver.append(f"echo $? > {result}-status")
    driver.append("write ~/m46f-syntax-done yes")
    inputs[f"{HOME}/m46f-syntax-driver"] = "\n".join(driver).encode()
    for index, (name, data) in enumerate(inputs.items()):
        fixture = out / f"seed-{index}"
        fixture.write_bytes(data)
        acl = out / f"file-{index}.acl"
        acl.write_bytes(acl_value(False, 0o644, owner=ids["user"].bytes))
        commands += [f'write "{fixture}" {name}', f'ea_set -f "{acl}" {name} trusted.gultall.acl']
    script = out / "stage.debugfs"
    script.write_text("\n".join(commands) + "\n")
    subprocess.run(["debugfs", "-w", "-f", script, volume], check=True, capture_output=True)
    for name, data in inputs.items():
        assert read(volume, name) == data
    replace_partition(disk, layout(disk).parts[-1], volume)


def opened(screen, *, launch=True):
    if launch:
        launch_terminal(screen)
    x, y = active_application(screen, (512, 284), "m46f-terminal")
    return x, y + 24  # Terminal reserves a menu bar above its text cells.


def prompt(screen, origin, label, text, sample):
    command(screen.guest, "cd /tmp")
    def cursor_row(image, column):
        return next((row for row in range(11) if bar(image, origin, column, row, GRAY)), None)

    initial = screen.see(f"{label}-cursor", lambda im: cursor_row(im, len(text)) is not None)
    row = cursor_row(initial, len(text))
    wanted = tuple(signature(initial, origin, col, row) for col in range(len(text)))
    command(screen.guest, f"cat {sample}")
    def reference_matches(image):
        row = cursor_row(image, len(text))
        return row is not None and row >= 2 and tuple(
            signature(image, origin, col, row - 2) for col in range(len(text))
        ) == wanted

    screen.see(f"{label}-glyphs", reference_matches)
    # The styled prompt width also determines where cursor editing writes.
    type_text(screen.guest, 'echo XZ')
    screen.key("left")
    type_text(screen.guest, "Y")
    screen.see(f"{label}-editing", lambda im: cursor_row(im, len(text) + len("echo XY")) is not None)
    screen.key("esc")


def scripts(guest, disk, out):
    command(guest, 'shell ~/m46f-stage ~/m46f-good "two words" "" > ~/m46f-stage-out && write ~/good-done yes')
    snapshot = wait_file(guest, disk, out, f"{HOME}/good-done", b"yes", timeout=120)
    assert read(snapshot, f"{HOME}/m46f-stage-out") == b"[two words]\n[]\n"
    # Interactive lists use && and ||; record each status on the following input line.
    command(guest, 'shell ~/m46f-stage /home/user/m46f-missing "two words" "" > ~/m46f-else')
    command(guest, 'echo $? > ~/m46f-else-status')
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-else-status", b"4\n")
    assert read(snapshot, f"{HOME}/m46f-else") == b"missing build directory: /home/user/m46f-missing\n"
    command(guest, 'shell ~/m46f-stage ~/m46f-bad "two words" "" > ~/m46f-bad-out 2> ~/m46f-clang')
    command(guest, 'echo $? > ~/m46f-bad-status')
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-bad-status", b"1\n", timeout=120)
    assert b"error:" in read(snapshot, f"{HOME}/m46f-clang")
    assert not read(snapshot, f"{HOME}/m46f-bad-out")
    assert b"File not found" in debugfs(snapshot, f"stat {HOME}/m46f-bad/staged")[1]

    command(guest, 'shell /home/user/m46f-check skip "two words" "" > ~/m46f-check-out 2> ~/m46f-check-errors')
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-check-out", b"done\n")
    assert b"expected a signed 64-bit decimal integer" in read(snapshot, f"{HOME}/m46f-check-errors")
    for name, reason in (("bad-block", b":4: unclosed quote at byte 9"), ("open", b":1: incomplete conditional")):
        command(guest, f"shell /home/user/m46f-{name} 2> ~/m46f-{name}-error")
        command(guest, f"echo $? > ~/m46f-{name}-status")
        snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-{name}-status", b"2\n")
        assert f"shell: /home/user/m46f-{name}".encode() + reason in read(snapshot, f"{HOME}/m46f-{name}-error")
    for name in ("inner", "condition", "malformed", "incomplete", "substitution", "redirection"):
        assert b"File not found" in debugfs(snapshot, f"stat {HOME}/wrong-{name}")[1]

    source = 'if test -z "$1"; then\necho selected\nelse\nexit 9\nfi'
    command(guest, f"shell -c {shlex.quote(source)} probe '' > ~/m46f-command-string")
    wait_file(guest, disk, out, f"{HOME}/m46f-command-string", b"selected\n")
    command(guest, "man --plain test > ~/m46f-test-man && man --plain shell > ~/m46f-shell-man && write ~/m46f-man yes")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-man", b"yes")
    assert b"signed 64-bit" in read(snapshot, f"{HOME}/m46f-test-man")
    assert b"shift [N]" in read(snapshot, f"{HOME}/m46f-shell-man")


def check_pwd(guest, disk, out):
    directory = f"/data{HOME}/m46f-detached"
    command(guest, f"mkdir {directory} && shell -c 'cd {directory} && pwd' > ~/m46f-pwd")
    command(guest, "echo $? > ~/m46f-pwd-status")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-pwd-status", b"0\n")
    assert read(snapshot, f"{HOME}/m46f-pwd") == f"{directory}\n".encode()
    command(guest, f"shell -c 'cd {directory} && rmdir {directory} && pwd' > ~/m46f-detached-out 2> ~/m46f-detached-err")
    command(guest, "echo $? > ~/m46f-detached-status")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-detached-status", b"1\n")
    assert not read(snapshot, f"{HOME}/m46f-detached-out")
    assert read(snapshot, f"{HOME}/m46f-detached-err") == b"pwd: cwd: error -2: No such file or directory\n"


def diagnostics(guest, disk, out):
    cases = (
        ("m46f-unknown", 127, b"m46f-unknown", b"command not found"),
        ("/tmp/m46f-missing", 127, b"/tmp/m46f-missing", b"No such file or directory"),
        ("PATH=/home/user/m46f-good:/bin input.c", 126, b"input.c", b"Permission denied"),
        ("cat /tmp/m46f-absent", 1, b"/tmp/m46f-absent", b"No such file or directory"),
        ("cat /data/state/accounts", 1, b"/data/state/accounts", b"Permission denied"),
        ("open /tmp/m46f-absent", 1, b"/tmp/m46f-absent", b"No such file or directory"),
        ("open /data/state/accounts", 1, b"/data/state/accounts", b"Permission denied"),
        ("folder-action list /tmp/m46f-absent", 1, b"/tmp/m46f-absent", b"folder, action or required file not found"),
        ("alias missing-alias", 1, b"missing-alias", b"unknown alias"),
        ("unalias missing-alias", 1, b"missing-alias", b"unknown alias"),
        ("wait %999", 1, b"%999", b"unknown job"),
        ("fg %999", 1, b"%999", b"unknown job"),
        ("bg %999", 1, b"%999", b"unknown job"),
        ("popd", 1, b"popd", b"empty directory stack"),
        ("pushd", 1, b"pushd", b"empty directory stack"),
        ("test -n 'two words' && test -z '' && shift 0", 0, b"", b""),
        ("shift", 2, b"shift", b"exceeds the number of positional arguments"),
    )
    for index, (line, code, operand, reason) in enumerate(cases):
        # Single commands are evaluated by the interactive shell. A second input records the status.
        command(guest, line)
        command(guest, f"echo $? > ~/m46f-interactive-{index}")
        wait_file(guest, disk, out, f"{HOME}/m46f-interactive-{index}", f"{code}\n".encode())
        if reason:
            command(guest, f"shell -c {shlex.quote(line)} 2> ~/m46f-diag-{index}")
            command(guest, f"echo $? > ~/m46f-diag-status-{index}")
            snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-diag-status-{index}", f"{code}\n".encode())
            diagnostic = read(snapshot, f"{HOME}/m46f-diag-{index}")
            assert operand in diagnostic and reason in diagnostic, diagnostic
            program, _, arguments = line.partition(" ")
            if program in {"alias", "unalias", "wait", "fg", "bg", "popd", "pushd"}:
                prefix = f"{program}: ".encode()
                if arguments:
                    prefix += operand + b": "
                assert diagnostic == prefix + reason + b"\n", diagnostic

    command(guest, "lspci -n > ~/m46f-pci && lsusb > ~/m46f-usb && write ~/m46f-inventory yes")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-inventory", b"yes")
    assert read(snapshot, f"{HOME}/m46f-pci")


def conditional_errors(guest, disk, out):
    command(guest, "shell ~/m46f-syntax-driver")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-syntax-done", b"yes")
    for _, result, expected in conditional_invocations():
        status = read(snapshot, f"{result}-status")
        assert status == b"2\n", (result, status)
        diagnostic = read(snapshot, f"{result}-err")
        assert diagnostic == expected, (expected, diagnostic)
        assert not read(snapshot, f"{result}-out")
    for name in ("assignment-condition", "assignment-branch", "assignment-substitution",
                 "stage-condition", "stage-branch", "stage-substitution", "stage-redirect",
                 "capture-condition", "capture-branch", "capture-inner", "keyword",
                 "skipped-capture"):
        assert b"File not found" in debugfs(snapshot, f"stat {HOME}/wrong-{name}")[1]
    for _, result, _ in script_modes(f"{HOME}/m46f-conditional-ok"):
        assert read(snapshot, f"{result}-status") == b"0\n", result
        assert read(snapshot, f"{result}-err") == (
            b"shell: command substitution exited with status 1\n"
            b"shell: command substitution exited with status 2\n"
        ), result
        assert read(snapshot, f"{result}-out") == (
            b"then filename\nif filename\nnested: captured\ncontinued\n"
        ), result


def desktop(guest):
    screen = launcher(guest)
    if content_origin(read_ppm(guest.capture("sign-in-desktop", display=1))) is not None:
        close_welcome(guest, screen, "welcome")
    return screen


def verify(guest, disk, out):
    guest.wait("BOOT 1: kernel entry", timeout=60)
    label_pixels(guest.capture("version", display=0), "Milestone 46f", 181)
    sign_in(guest, "user", "password", 1000, 1)
    screen = desktop(guest)
    prompt(screen, opened(screen), "user-default", "user@gultall:/tmp $ ", "~/m46f-default")
    check_pwd(guest, disk, out)
    scripts(guest, disk, out)
    conditional_errors(guest, disk, out)
    diagnostics(guest, disk, out)
    command(guest, "fetch > ~/m46f-fetch && cat /sys/summary > ~/m46f-summary && write ~/m46f-version yes")
    snapshot = wait_file(guest, disk, out, f"{HOME}/m46f-version", b"yes")
    assert b"0.46.6" in read(snapshot, f"{HOME}/m46f-fetch")
    assert json.loads(read(snapshot, f"{HOME}/m46f-summary"))["kernel_release"] == "0.46.6"

    for name, settings, text in (("custom", PROMPT, "{user/tmp} $ "), ("plain", PLAIN, "plain:/tmp $ ")):
        command(guest, f"mkdir ~/etc || true")
        command(guest, f"write ~/etc/shell.jsonc {shlex.quote(settings)}")
        wait_file(guest, disk, out, f"{HOME}/etc/shell.jsonc", settings.encode())
        screen.chord("alt", "f4")
        prompt(screen, opened(screen), name, text, f"~/m46f-{name}")

    command(guest, "useradd bob && write ~/m46f-bob-added yes", "bobpassword", "bobpassword")
    wait_file(guest, disk, out, f"{HOME}/m46f-bob-added", b"yes")
    logout(screen)
    sign_in(guest, "bob", "bobpassword", 1001, 2)
    screen = desktop(guest)
    prompt(screen, opened(screen), "bob-default", "bob@gultall:/tmp $ ", "/data/shared/m46f-bob-default")
    data_snapshot(disk, out, "final.ext4", guest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = boot_image(args.image, args.image, out, installed_mode=True)
    seed(disk, out / "enrolled.img", out)
    with boot(disk, out, "shell", args.accel) as guest:
        verify(guest, disk, out)
    print(f"{args.accel}: M46f native build, predicates, shell diagnostics and signed-in prompts passed")


if __name__ == "__main__":
    main()
