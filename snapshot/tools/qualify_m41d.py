#!/usr/bin/env python3
"""Exercise the M41d commands in an installed graphical Terminal."""
import argparse
import gzip
from io import BytesIO
import json
from pathlib import Path
import subprocess
import tarfile

from PIL import Image

from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import ALICE, OWNER
from qualify_m37a_administrator import wait_file
from qualify_m39a import read_file
from qualify_m40e import Desktop, observed_file


COMMANDS = ("sed", "awk", "xargs", "patch", "tar", "gzip", "gunzip", "expr")
CASES = {
    "fetch": ("fetch", 0, None),
    "summary": ("cat /sys/summary", 0, None),
    "configured": ("cat /etc/version.jsonc", 0, None),
    "sed": ("echo 'pear:12' | sed -E 's/^([a-z]+):([0-9]+)$/\\2 \\1/'", 0, b"12 pear\n"),
    "sed-script": ("seq 1 4 | sed -n -e '2,3p' -e '4q'", 0, b"2\n3\n"),
    "sed-range": ("sed -n '/^a$/,/^a$/p' </m41d-range", 0, b"a\nx\na\na\nz\na\n"),
    "sed-bad": ("sed '[' <original", 1, None),
    "awk": ("sed 's/:/ /' fruit | awk -v n=2 '{total+=$2; print $1, $2*n} END {print total}'",
            0, b"pear 24\nplum 6\n15\n"),
    "awk-csv": ("""echo 'one,"two, fields"' | awk --csv '{print NF, $2}'""",
                0, b"2 two, fields\n"),
    "awk-dir": ("awk 'END {print NR}' batch", 2, b""),
    "awk-getline-dir": ("""awk 'BEGIN { print (getline x < "batch"); print (getline y < "/m41d-empty") }'""",
                        0, b"-1\n0\n"),
    "awk-getline-main-dir": ("""awk 'BEGIN { print (getline x) }' batch""", 0, b"-1\n"),
    "awk-pipe": ("""awk 'BEGIN { "echo spawned" | getline line; print line; close("echo spawned") }'""",
                 0, b"spawned\n"),
    "awk-append": ("""awk 'BEGIN { print "appended" >> "append-file" }'""", 0, b""),
    "awk-appended": ("cat append-file", 0, b"start\nappended\n"),
    "awk-system": ("""awk 'BEGIN { print system("false") }'""", 0, b"1\n"),
    "find-xargs": ("find batch -type f | xargs -n 1 cat", 0, b"from find\n"),
    "xargs-quotes": ("""echo 'one "two words" three' | xargs -n 2 echo""", 0,
                    b"one two words\nthree\n"),
    "xargs-zero": ("xargs -0 -n 1 echo </m41d-nul", 0, b"one two\nthree\nfour\n\n"),
    "xargs-child-fail": ("echo word | xargs false", 123, b""),
    "xargs-missing": ("echo word | xargs nonexistent-m41d-command", 127, b""),
    "xargs-empty": ("xargs -r echo default </m41d-empty", 0, b""),
    "xargs-child-eof": ("echo ignored | xargs shell -c cat", 0, b""),
    "unified": ("diff -u original modified", 1, None),
    "patch-acl-before": ("acl get copy", 0, None),
    "patch-check": ("patch -C -i unified.out copy", 0, b""),
    "patch-unchanged": ("cmp original copy", 0, b""),
    "patch-check-ro": ("patch -C -i unified.out readonly", 0, b""),
    "patch-ro-unchanged": ("cmp original readonly", 0, b""),
    "patch-apply-ro": ("patch -i unified.out readonly", 1, b""),
    "patch-apply": ("cat unified.out | patch copy", 0, b""),
    "patch-acl-after": ("acl get copy", 0, None),
    "patch-match": ("cmp modified copy", 0, b""),
    "patch-reverse": ("patch -R -i unified.out copy", 0, b""),
    "patch-reversed": ("cmp original copy", 0, b""),
    "patch-explicit-multiple": ("patch copy </m41d-multi", 1, b""),
    "patch-explicit-intact": ("cmp original copy", 0, b""),
    "patch-reject": ("patch -i unified.out wrong", 1, b""),
    "patch-intact": ("cat wrong", 0, b"something else\n"),
    "patch-create": ("patch -p 1 </m41d-add", 0, b""),
    "patch-created": ("xxd -p created", 0, b"6e6f206e65776c696e65\n"),
    "patch-remove": ("patch -R -p 1 </m41d-add", 0, b""),
    "patch-removed": ("cat created", 1, b""),
    "patch-no-escape": ("patch </m41d-escape", 1, b""),
    "archive": ("tar -c batch | gzip", 0, None),
    "archive-file": ("tar -cf named.tar batch", 0, b""),
    "archive-file-list": ("tar -tf named.tar", 0, b"batch\nbatch/file\n"),
    "archive-file-failure": ("tar -cf self.tar self.tar", 1, b""),
    "archive-file-cleanup": ("cat self.tar", 1, b""),
    "archive-valid": ("gzip -t archive.out", 0, b""),
    "archive-list": ("gunzip -c archive.out | tar -t", 0, b"batch\nbatch/file\n"),
    "archive-unpack": ("gunzip -c archive.out | tar -x -C unpack", 0, b""),
    "archive-match": ("cmp batch/file unpack/batch/file", 0, b""),
    "archive-digest": ("sha256sum batch/file unpack/batch/file", 0, None),
    "archive-host": ("tar -x -f /m41d-host-tar -C from-host", 0, b""),
    "archive-host-data": ("cat from-host/foreign/data", 0, b"from host tar\n"),
    "archive-escape": ("tar -x -f /m41d-bad-tar -C unpack", 1, b""),
    "archive-existing-link": ("tar -x -f /m41d-host-tar -C link-root", 1, b""),
    "archive-checksum": ("tar -t -f /m41d-bad-checksum", 1, b""),
    "archive-replace": ("tar -x -f /m41d-host-tar -C from-host", 1, b""),
    "gzip-members": ("gunzip -c /m41d-host-gzip", 0, b"first\nsecond\n"),
    "gzip-binary": ("gunzip -c /m41d-large-gzip", 0, bytes(range(256)) * 100),
    "gzip-crc": ("gzip -t /m41d-bad-gzip", 1, b""),
    "gzip-truncated": ("gzip -t /m41d-short-gzip", 1, b""),
    "gzip-file": ("gzip named", 0, b""),
    "gzip-remove-input": ("cat named", 1, b""),
    "gzip-roundtrip": ("gunzip named.gz", 0, b""),
    "gzip-restored": ("cat named", 0, b"compress me\n"),
    "gzip-keep": ("gzip -k named", 0, b""),
    "gzip-existing": ("gzip -k named", 1, b""),
    "gzip-kept": ("cat named", 0, b"compress me\n"),
    "gzip-acl-in": ("acl get shared-acl/secret", 0, None),
    "gzip-acl-compress": ("gzip shared-acl/secret", 0, b""),
    "gzip-acl-gz": ("acl get shared-acl/secret.gz", 0, None),
    "gzip-acl-decompress": ("gunzip shared-acl/secret.gz", 0, b""),
    "gzip-acl-out": ("acl get shared-acl/secret", 0, None),
    "gzip-acl-ro-in": ("acl get shared-acl/ro-secret", 0, None),
    "gzip-acl-ro-compress": ("gzip shared-acl/ro-secret", 0, b""),
    "gzip-acl-ro-gz": ("acl get shared-acl/ro-secret.gz", 0, None),
    "gzip-acl-ro-decompress": ("gunzip shared-acl/ro-secret.gz", 0, b""),
    "gzip-acl-ro-out": ("acl get shared-acl/ro-secret", 0, None),
    "gzip-acl-r-only-in": ("acl get shared-acl/r-only", 0, None),
    "gzip-acl-r-only-compress": ("gzip shared-acl/r-only", 0, b""),
    "gzip-acl-r-only-gz": ("acl get shared-acl/r-only.gz", 0, None),
    "gzip-acl-r-only-decompress": ("gunzip shared-acl/r-only.gz", 0, b""),
    "gzip-acl-r-only-out": ("acl get shared-acl/r-only", 0, None),
    "gzip-foreign-owner": ("gzip /data/shared/m41d-foreign-owner", 1, b""),
    "gzip-foreign-intact": ("cat /data/shared/m41d-foreign-owner", 0, b"owned by system\n"),
    "gzip-foreign-no-output": ("cat /data/shared/m41d-foreign-owner.gz", 1, b""),
    "sbase-notice": ("cat /usr/share/licenses/sbase/NOTICE", 0, None),
    "expr": ("expr 3 + 4 '*' 2", 0, b"11\n"),
    "expr-derived": ("expr '(' 3 + 4 ')' = 7", 0, b"1\n"),
    "expr-match": ("expr abc123 : '.*\\([0-9][0-9][0-9]\\)'", 0, b"123\n"),
    "expr-zero": ("expr 0 '|' fallback", 0, b"fallback\n"),
    "expr-false": ("expr 3 = 4", 1, b"0\n"),
    "expr-overflow": ("expr 9223372036854775807 + 1", 2, b""),
    "expr-divide": ("expr 1 / 0", 2, b""),
    "hosted-regression": ("/tests/mlibc_posix_probe previous-link", 0,
                          b"M41B POSIX PRIMITIVES PASS\n"),
    "tee-regression": ("echo bytes | tee tee-file | xxd -p", 0, b"62797465730a\n"),
    **{f"manual-{command}": (f"man --plain {command}", 0, None) for command in COMMANDS},
}


def archive(name, data):
    buffer = BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.USTAR_FORMAT) as stream:
        entry = tarfile.TarInfo(name)
        entry.size = len(data)
        stream.addfile(entry, BytesIO(data))
    return buffer.getvalue()


def prepare_script(disk, directory):
    commands = [
        "mkdir ~/m41d", "cd ~/m41d", "mkdir batch", "echo 'from find' >batch/file",
        "mkdir unpack", "mkdir from-host", "mkdir link-root", "mkdir unrelated",
        "ln -s ../unrelated link-root/foreign",
        "echo 'pear:12' >fruit", "echo 'plum:3' | tee -a fruit",
        "seq 1 8 >original", "sed 's/^3$/three/; s/^7$/seven/' original >modified",
        "cp original copy", "acl set copy --owner rwm --world r", "echo start >append-file",
        "cp original readonly", "acl set readonly --owner rm --world none",
        "mkdir shared-acl", "acl default-file shared-acl --owner rwm --world r",
        "echo private >shared-acl/secret", "acl set shared-acl/secret --owner rwm --world none",
        "echo readonly >shared-acl/ro-secret", "acl set shared-acl/ro-secret --owner rm --world none",
        "echo r-only >shared-acl/r-only", "acl set shared-acl/r-only --owner r --world none",
        "echo 'something else' >wrong", "echo 'compress me' >named",
        "ln -s target previous-link",
    ]
    for name, (command, _, _) in CASES.items():
        commands.extend((f"{command} >{name}.out 2>{name}.err", f"echo $? >{name}.status"))
    script = "\n".join((*commands, "echo finished >complete", ""))
    zipped = gzip.compress(b"first\n", mtime=0) + gzip.compress(b"second\n", mtime=0)
    foreign = archive("foreign/data", b"from host tar\n")
    changes = {
        "qualification": script.encode(),
        "empty": b"",
        "range": b"a\nx\na\ny\na\nz\na\n",
        "nul": b"one two\0three\nfour\0\0",
        "add": b"--- /dev/null\n+++ b/created\n@@ -0,0 +1 @@\n+no newline\n\\ No newline at end of file\n",
        "multi": (b"--- original\n+++ modified\n@@ -1 +1 @@\n-1\n+one\n"
                  b"--- other\n+++ another\n@@ -1 +1 @@\n-a\n+b\n"),
        "escape": b"--- /dev/null\n+++ ../escaped\n@@ -0,0 +1 @@\n+escaped\n",
        "host-tar": foreign,
        "bad-tar": archive("../escaped", b"escaped\n"),
        "bad-checksum": b"x" + foreign[1:],
        "host-gzip": zipped,
        "large-gzip": gzip.compress(bytes(range(256)) * 100, mtime=0),
        "bad-gzip": zipped[:-8] + bytes(8),
        "short-gzip": zipped[:-3],
    }
    root = directory / "root.img"
    for name, data in changes.items():
        fixture = directory / f"fixture-{name}"
        fixture.write_bytes(data)
        subprocess.run(["debugfs", "-w", "-R", f'write "{fixture}" /m41d-{name}', str(root)],
                       check=True, capture_output=True)
    _, system, data_part = layout(disk).parts
    replace_partition(disk, system, root)
    foreign_owner = directory / "fixture-foreign-owner"
    foreign_owner.write_bytes(b"owned by system\n")
    enrolled = directory / "enrolled.img"
    subprocess.run(["debugfs", "-w", "-R", f'write "{foreign_owner}" /shared/m41d-foreign-owner',
                    str(enrolled)], check=True, capture_output=True)
    replace_partition(disk, data_part, enrolled)


def validate_batch(snapshot, output, home):
    def read_batch(name):
        raw = read_file(snapshot, f"{home}/m41d/{name}")
        (output / name).write_bytes(raw)
        return raw

    observed = {}
    observed_err = {}
    failures = []
    for name, (_, expected_status, expected_output) in CASES.items():
        status = read_batch(name + ".status")
        errors = read_batch(name + ".err")
        observed[name] = read_batch(name + ".out")
        observed_err[name] = errors
        if status != f"{expected_status}\n".encode() or (
                expected_output is not None and observed[name] != expected_output) or (
                expected_status == 0 and name != "hosted-regression" and errors != b""):
            failures.append((name, status, errors, observed[name][:240]))
    assert not failures, failures
    assert b"batch" in observed_err["awk-dir"], observed_err["awk-dir"]
    assert observed["gzip-acl-gz"] == observed["gzip-acl-in"], (
        observed["gzip-acl-in"], observed["gzip-acl-gz"])
    assert observed["gzip-acl-out"] == observed["gzip-acl-in"], (
        observed["gzip-acl-in"], observed["gzip-acl-out"])
    assert b"world=none" in observed["gzip-acl-gz"], observed["gzip-acl-gz"]
    assert observed["gzip-acl-ro-gz"] == observed["gzip-acl-ro-in"], (
        observed["gzip-acl-ro-in"], observed["gzip-acl-ro-gz"])
    assert observed["gzip-acl-ro-out"] == observed["gzip-acl-ro-in"], (
        observed["gzip-acl-ro-in"], observed["gzip-acl-ro-out"])
    assert b"owner=rm" in observed["gzip-acl-ro-gz"] and b"world=none" in observed["gzip-acl-ro-gz"], (
        observed["gzip-acl-ro-gz"])
    assert observed["gzip-acl-r-only-gz"] == observed["gzip-acl-r-only-in"], (
        observed["gzip-acl-r-only-in"], observed["gzip-acl-r-only-gz"])
    assert observed["gzip-acl-r-only-out"] == observed["gzip-acl-r-only-in"], (
        observed["gzip-acl-r-only-in"], observed["gzip-acl-r-only-out"])
    assert b"owner=r " in observed["gzip-acl-r-only-gz"] and b"world=none" in observed["gzip-acl-r-only-gz"], (
        observed["gzip-acl-r-only-gz"])
    assert b"owner" in observed_err["gzip-foreign-owner"].lower() or b"principal" in observed_err["gzip-foreign-owner"].lower(), (
        observed_err["gzip-foreign-owner"])
    for attribution in (b"Otto Moerbeek", b"Todd C. Miller", b"Ted Unangst"):
        assert attribution in observed["sbase-notice"], attribution
    assert b"Milestone 41d" in observed["fetch"] and b"0.41.4" in observed["fetch"]
    assert json.loads(observed["summary"])["kernel_release"] == "0.41.4"
    assert json.loads(observed["configured"])["label"] == "Milestone 41d"
    for command in COMMANDS:
        manual = observed[f"manual-{command}"]
        assert b"DESCRIPTION" in manual and command.encode() in manual, command
    assert observed["archive-digest"].splitlines()[0].split()[0] == (
        observed["archive-digest"].splitlines()[1].split()[0]
    )
    assert observed["patch-acl-before"] == observed["patch-acl-after"]
    assert b"world=r" in observed["patch-acl-after"], observed["patch-acl-after"]
    with tarfile.open(fileobj=BytesIO(gzip.decompress(observed["archive"]))) as result:
        assert result.extractfile("batch/file").read() == b"from find\n"
    assert read_file(snapshot, f"{home}/m41d/unrelated/data", missing_ok=True) is None
    assert read_file(snapshot, f"{home}/m41d/escaped", missing_ok=True) is None
    assert read_file(snapshot, f"{home}/escaped", missing_ok=True) is None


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
        label_pixels(splash, "Milestone 41d", 181, build_date=args.build_date)
        with Image.open(splash) as image:
            image.save(output / "splash-version.png")
        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)
        desktop.shell("shell /m41d-qualification")
        snapshot = wait_file(guest, disk, output, f"{desktop.home}/m41d/complete",
                             b"finished", timeout=120)
        validate_batch(snapshot, output, desktop.home)
        desktop.shell("sed 's/interactive/typed/' >~/m41d/live-sed", focus=False)
        live = f"{desktop.home}/m41d/live-sed"
        observed_file(desktop, live, lambda raw: raw is not None)
        type_text(guest, "interactive input\n")
        guest.key("ctrl", True)
        guest.tap("d")
        guest.key("ctrl", False)
        result = observed_file(desktop, live, lambda raw: raw == b"typed input\n")
        (output / "live-sed").write_bytes(result)
    with boot(disk, output, "admin", args.accel) as guest:
        desktop = Desktop(guest, disk, output)
        desktop.login(OWNER, 1000, 1)
        foreign = f"/home/{ALICE[0]}/m41d/shared-acl/secret"
        desktop.shell(
            f"runas Administrator /tests/mlibc_posix_probe admin-handle-acl "
            f"/home/Administrator/m41d-admin-own {foreign} "
            f">~/m41d-admin.out 2>~/m41d-admin.err && echo 0 >~/m41d-admin.status"
        )
        guest.wait("init: trusted runas prompt ready", timeout=60)
        desktop.shell(OWNER[1], focus=False)
        snapshot = wait_file(guest, disk, output, f"{desktop.home}/m41d-admin.status",
                             b"0\n", timeout=60)
        admin_out = read_file(snapshot, f"{desktop.home}/m41d-admin.out")
        admin_err = read_file(snapshot, f"{desktop.home}/m41d-admin.err")
        (output / "admin-handle-acl.out").write_bytes(admin_out)
        (output / "admin-handle-acl.err").write_bytes(admin_err)
        assert admin_out == b"M41D ADMIN HANDLE ACL PASS\n", (admin_out, admin_err)
        assert admin_err == b"", admin_err
    print(f"{args.accel}: {len(CASES)} M41d Terminal cases, live input, Administrator handle ACL, manuals and release passed")


if __name__ == "__main__":
    main()
