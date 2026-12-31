#!/usr/bin/env python3
"""Drive native M31b commands and both shell entry points through QEMU input."""

import argparse
from pathlib import Path
import re
import shutil
import subprocess

from check_framebuffer import read_ppm
from disk_layout import create_image, extract_partition, read_layout, system_partitions
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_text
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, read_rows, signature, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m25b import backend, wait_for

VERSION = "Milestone 31b"
CONTROLS = re.compile(r"\x18|\x1b\[[0-?]*[ -/]*[@-~]")
SHARE = "/mnt/host"
READ_REPLY = re.compile(
    r"opcode=Read \(15\), [^\n]*unique=(\d+),.*?"
    r"Replying OK, header: OutHeader \{ len: (\d+), error: 0, unique: \1 \}",
    re.DOTALL,
)


class Console:
    def __init__(self, guest):
        self.guest = guest

    def enter(self, send, *, fault=False):
        before = self.guest.text()
        send()
        self.guest.wait(" $ ", count=before.count(" $ ") + 1, timeout=60, expected_fault=fault)
        return CONTROLS.sub("", self.guest.text()[len(before):])

    def command(self, line, expected=None):
        output = self.enter(lambda: console_text(self.guest, line + "\n"))
        if expected is not None:
            assert expected in output, (line, expected, output)
        return output

    def status(self, code):
        self.command("echo $?", f"\n{code}\n")

    def keys(self, *actions):
        for action in actions:
            if isinstance(action, str):
                self.guest.tap(action)
            else:
                console_text(self.guest, action[0])

    def complete(self, actions, expected):
        before = self.guest.text()
        self.keys(*actions)
        self.enter(lambda: self.keys("ret"))
        output = CONTROLS.sub("", self.guest.text()[len(before):])
        assert expected in output, (actions, expected, output)
        return output


def scope_parity(console):
    cmd = console.command
    cmd("VALUE='two words'")
    cmd('echo "$VALUE"', "\ntwo words\n")
    cmd('export SAMPLE=$VALUE')
    cmd("printenv SAMPLE", "\ntwo words\n")
    cmd("SAMPLE=child printenv SAMPLE", "\nchild\n")
    cmd("printenv SAMPLE", "\ntwo words\n")
    cmd("A=first B=$A")
    cmd('echo "$B"', "\nfirst\n")
    cmd("PATH=/tmp:/bin echo fallback", "\nfallback\n")
    cmd("PATH=/tmp echo nowhere", "error -2")
    console.status(127)
    cmd("false")
    console.status(1)
    cmd("unset SAMPLE")
    cmd("printenv SAMPLE")
    console.status(1)
    cmd("echo one ; echo two", "unsupported syntax")
    console.status(2)


def navigation(console):
    cmd = console.command
    cmd("cd /home/root", "gultall:/data/home/root $ ")
    cmd("mkdir m31b m31b/src m31b/src/nested")
    cmd("cd m31b")
    cmd("pushd src", "/data/home/root/m31b/src /data/home/root/m31b")
    cmd("pushd missing", "error -2")
    cmd("dirs", "/data/home/root/m31b/src /data/home/root/m31b")
    cmd("pushd", "/data/home/root/m31b /data/home/root/m31b/src")
    cmd("popd", "\n/data/home/root/m31b/src\n")
    cmd("popd", "empty directory stack")
    console.status(1)
    cmd("alias up='cd ..'")
    cmd("alias", "alias up=cd\\ ..")
    cmd("up", "gultall:/data/home/root/m31b $ ")
    cmd("alias show=cat")
    cmd("write src/item.c 'symbol symbol'")
    cmd("show src/item.c", "\nsymbol symbol\n")
    cmd("unalias show")
    assert "alias show=" not in cmd("alias")
    cmd("show src/item.c", "error -2")
    console.status(127)
    cmd("alias aa=bb bb=aa")
    cmd("aa", "error -40")
    console.status(1)
    cmd("alias echo='echo prefix'")
    cmd("echo tail", "\nprefix tail\n")
    cmd("unalias -a")
    cmd("cp src/item.c src/nested")
    cmd("write src/nested/item.c old")
    cmd("mv src/item.c src/nested")
    cmd("cat src/nested/item.c", "\nsymbol symbol\n")
    cmd("stat src/item.c", "error -2")
    cmd("mv src/nested/item.c src/start.c")
    cmd("mv src/start.c /tmp/")
    console.status(0)
    cmd("cat /tmp/start.c", "\nsymbol symbol\n")
    cmd("stat src/start.c", "error -2")
    cmd("mv /tmp/start.c src/start.c")
    console.status(0)
    cmd("mv src/start.c /etc/m31b-move-test", "error -30")
    console.status(1)
    cmd("cat src/start.c", "\nsymbol symbol\n")
    cmd("stat /etc/m31b-move-test", "error -2")
    cmd("ln -s .. src/nested/parent")
    cmd("cp /etc/version.jsonc src/nested/second.c")
    cmd("cd src")
    output = cmd("find . -type f -name '*.c'")
    assert "./nested/second.c\n" in output and "./start.c\n" in output and "/parent/" not in output, output
    cmd("find . -type d -name 'n[ae]sted'", "\n./nested\n")
    cmd("find ./nested/parent/ -type d", "find: ./nested/parent/: error -20")
    console.status(1)
    cmd("grep -F symbol start.c", "\nsymbol symbol\n")
    output = cmd("grep -r -l -F symbol .")
    assert output.splitlines().count("./start.c") == 1 and "parent/" not in output, output
    output = cmd("grep -r -l -F '  ' .")
    assert output.splitlines().count("./nested/second.c") == 1, output
    cmd("grep -F absent start.c")
    console.status(1)
    output = cmd("grep -l -F symbol missing start.c")
    assert "error -2" in output and "\nstart.c\n" in output, output
    console.status(2)
    for name, evidence in (("mv", "Across mounts"), ("find", "PATTERN"), ("grep", "no file matches")):
        cmd(f"man --plain {name}", evidence)


def pathname_regressions(console):
    cmd = console.command
    cmd("mkdir move-source found-dir")
    cmd("write move-source/child token")
    console.complete((("mv move-s",), "tab", (" moved",)), "\ngultall:")
    console.status(0)
    cmd("cat moved/child", "\ntoken\n")
    cmd("mv moved// found-dir/", "\ngultall:")
    console.status(0)
    cmd("cat found-dir/moved/child", "\ntoken\n")
    cmd("write regular token")
    cmd("mv regular// rejected", "error -20")
    console.status(1)
    cmd("cat regular", "\ntoken\n")
    cmd("stat rejected", "error -2")
    cmd("ln -s found-dir dir-link")
    cmd("mv dir-link/ rejected", "error -20")
    console.status(1)
    cmd("mv dir-link bare-link")
    console.status(0)
    cmd("cat bare-link/moved/child", "\ntoken\n")
    cmd("mv // rejected", "error -22")
    console.status(1)

    cmd("find regular/", "find: regular/: error -20")
    console.status(1)
    output = cmd("grep -r -l -F token regular/ regular", "grep: regular/: error -20")
    assert "\nregular\n" in output, output
    console.status(2)
    cmd("find found-dir// -name found-dir -type d", "\nfound-dir//\n")
    cmd("grep -r -l -F token found-dir/", "\nfound-dir/moved/child\n")
    cmd("find bare-link -name bare-link", "\nbare-link\n")
    cmd("find bare-link/", "find: bare-link/: error -20")
    console.status(1)
    cmd("grep -r -l -F token bare-link/", "grep: bare-link/: error -20")
    console.status(2)
    cmd("find // -name / -type d", "\n//\n")
    console.status(0)
    cmd("grep -r -l -F Milestone /etc/", "/etc/version.jsonc")
    console.status(0)

    cmd("ln -s loop loop")
    cmd("mv regular loop/", "error -40")
    console.status(1)
    cmd("mv regular loop/child", "error -40")
    console.status(1)
    cmd("cat regular", "\ntoken\n")
    cmd("mv regular loop")
    console.status(0)
    cmd("cat loop", "\ntoken\n")
    cmd("stat regular", "error -2")
    cmd("ln -s found-dir existing-dir")
    cmd("mv loop existing-dir")
    console.status(0)
    cmd("cat found-dir/loop", "\ntoken\n")


def recovery_copy(image, folder):
    with image.open("rb") as stream:
        layout = read_layout(stream)
    esp, root = system_partitions(layout)
    volumes = [(part.kind, part.identity, part.name,
                extract_partition(image, part, folder / f"{name}.part"))
               for part, name in ((esp, "esp"), (root, "root"))]
    return create_image(folder / "recovery.img", layout.identity, volumes)


def share_fixture(image, out):
    export = out / "export"
    export.mkdir()
    with image.open("rb") as stream:
        _, root = system_partitions(read_layout(stream))
    volume = extract_partition(image, root, out / "share-source.ext4")
    executable = export / "shareecho"
    subprocess.run(["debugfs", "-R", f'dump /bin/echo "{executable}"', volume], check=True)
    (export / "word space").write_text("shared argument\n")
    return export


def share_failures(console, export, daemon, log):
    executable = (export / "shareecho").read_bytes()
    (export / "truncated").write_bytes(executable[:32])
    output = console.command(f"{SHARE}/truncated never-ran", "error -8")
    assert "\nnever-ran\n" not in output, output
    console.status(126)

    def failed_transfer(name, fault):
        path = export / name
        path.write_bytes(executable)
        # Keep valid ELF contents at the front and leave ample unread padding.
        with path.open("ab") as stream:
            stream.truncate(len(executable) + 1024 * 1024)
        start = log.stat().st_size

        def send():
            console.keys((f"{SHARE}/{name} never-ran",), "ret")
            with log.open() as trace:
                trace.seek(start)
                recent = ""

                def read_replied():
                    nonlocal recent
                    recent += trace.read()
                    return any(int(length) > 16 for _, length in READ_REPLY.findall(recent))

                wait_for(read_replied, f"{name} first successful staging read")
            fault(path)

        output = console.enter(send)
        assert "error -5" in output and "\nnever-ran\n" not in output, output
        console.status(126)

    def truncate(path):
        with path.open("r+b") as stream:
            stream.truncate(len(executable))

    failed_transfer("shortread", truncate)
    console.command(f"{SHARE}/shareecho short-read-recovery", "\nshort-read-recovery\n")
    console.status(0)

    def disconnect(_path):
        daemon.kill()
        daemon.wait()

    failed_transfer("disconnect", disconnect)
    console.command("/bin/echo native-after-disconnect", "\nnative-after-disconnect\n")
    console.status(0)


def recovery(image, out, accel, share, export, log):
    daemon, socket = share
    system = recovery_copy(image, out)
    with Guest(4, "recovery", root=out, system_image=system, text_profile=True,
               accel=accel, ram=1024, debug_exit=False, host_share_socket=socket) as guest:
        guest.wait(f"OS VERSION: {VERSION}", timeout=65)
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        c = Console(guest)
        c.command("printenv HOME")
        c.status(1)
        c.complete((("hel",), "tab"), "Bare commands search PATH")
        c.command("alias zz=echo")
        c.complete((("z",), "tab", ("works",)), "\nworks\n")
        c.complete((("printen",), "tab", ("PATH",)), "\n/bin\n")
        c.command("write '/tmp/word space' exact")
        c.complete((("cat '/tmp/wor",), "tab"), "\nexact\n")
        c.command("write /tmp/abc first")
        c.command("write /tmp/abd second")
        before = guest.text()
        c.keys(("cat /tmp/a",), "tab")
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
        candidates = guest.text()[len(before):]
        assert "/tmp/abc\n" in candidates and "/tmp/abd\n" in candidates, candidates
        c.complete((("c",),), "\nfirst\n")
        c.complete((("echo zq",), "left", "tab", ("x",)), "\nzxq\n")
        c.complete((("echo /tmp/wor tail",), *("left",) * 5, "tab"), "\n/tmp/word space tail\n")
        c.complete((("/bin/ech",), "tab", ("explicit",)), "\nexplicit\n")
        c.command("cp /bin/echo /tmp/native")
        c.command("write /tmp/natural ordinary")
        c.complete((("PATH=/tmp:/bin nat",), "tab", ("temporary",)), "\ntemporary\n")
        c.command("PATH=/tmp:/bin")
        c.complete((("nat",), "tab", ("path",)), "\npath\n")
        c.command("alias echo=false echoalias=false")
        c.complete((("\\ec",), "tab", ("escaped",)), "\nescaped\n")
        c.complete((("'ec",), "tab", ("quoted",)), "\nquoted\n")
        c.complete((("echo\\",), "tab", ("unfinished",)), "\nunfinished\n")
        c.complete((("echoa",), "tab"), "\ngultall:")
        c.command("\\echo $?", "\n1\n")
        c.command("unalias echo echoalias")
        c.command(f"PATH={SHARE}:/bin")
        c.complete(((f"{SHARE}/shareec",), "tab", ("absolute",)), "\nabsolute\n")
        c.status(0)
        c.complete((("shareec",), "tab", ("via-path",)), "\nvia-path\n")
        c.status(0)
        c.complete(((f"cat {SHARE}/word",), "tab"), "\nshared argument\n")
        c.status(0)
        share_failures(c, export, daemon, log)


def terminal(image, out, accel, socket):
    copied = out / "terminal.img"
    shutil.copyfile(image, copied)
    with Guest(4, "terminal", root=out, system_image=copied, graphics=True,
               accel=accel, ram=1024, debug_exit=False, host_share_socket=socket) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=65)
        label_pixels(guest.capture("version", display=0), VERSION, 181)
        guest.wait("init: desktop ready", timeout=65)
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        desktop.see("terminal-ready", lambda image: bar(image, A, len(PROMPT), 2, GRAY))
        desktop.move(720, 450)
        letters = normal_letters(guest, desktop, punctuation=":/._-\\=$")
        image = read_ppm(guest.capture("trained", display=1))
        last_prompt = next(row for row in range(11) if bar(image, A, len(PROMPT), row, GRAY))
        for col, char in enumerate("gultall"):
            letters[signature(image, A, col, last_prompt)] = char

        def rows(image):
            return read_rows(image, letters, A, 48, 11)

        def prompt(image):
            return any(bar(image, A, len(PROMPT), row, GRAY) for row in range(11))

        def output(label, expected, *, exact=False):
            def matches(im):
                return prompt(im) and any(row == expected if exact else expected in row
                                          for row in rows(im))
            desktop.see(label, matches)

        def ready(label):
            type_text(guest, "clear\n")
            desktop.see(label + "-ready", lambda im: bar(im, A, len(PROMPT), 1, GRAY))

        def setup(label, line):
            ready(label)
            type_text(guest, line + "\n")
            desktop.see(label, lambda im: any(bar(im, A, len(PROMPT), row, GRAY) for row in range(2, 11)))

        def complete(label, prefix, suffix, expected, *, exact=False):
            ready(label)
            type_text(guest, prefix)
            desktop.key("tab")
            type_text(guest, suffix + "\n")
            output(label, expected, exact=exact)

        complete("builtin", "pop", "", "empty directory stack")
        setup("alias-setup", "alias zz=echo")
        complete("alias", "z", "works", "works")
        setup("alias-bypass-setup", "alias echo=false echoalias=false")
        complete("alias-bypass", "\\ec", "escaped", "escaped", exact=True)
        setup("alias-bypass-cleanup", "unalias echo echoalias")
        complete("path-executable", "printen", "PATH", "/bin:")
        setup("file-with-space", "write '/tmp/word space' exact")
        complete("quoted-path", "cat /tmp/wor", "", "exact")
        setup("first-ambiguous-file", "write /tmp/abc first")
        setup("second-ambiguous-file", "write /tmp/abd second")
        ready("ambiguous")
        type_text(guest, "cat /tmp/a")
        desktop.key("tab")
        desktop.see("candidates", lambda im: "/tmp/abc" in rows(im) and "/tmp/abd" in rows(im))
        type_text(guest, "c\n")
        output("candidate-selected", "first")
        ready("unmatched")
        type_text(guest, "echo zq")
        desktop.key("left")
        desktop.key("tab")
        type_text(guest, "x\n")
        output("unmatched", "zxq")
        setup("share-path-setup", f"PATH={SHARE}:/bin")
        for label, prefix, suffix, expected in (
            ("share-path", "shareec", "via-path", "via-path"),
            ("share-explicit", f"{SHARE}/shareec", "absolute", "absolute"),
            ("share-argument", f"cat {SHARE}/word", "", "shared argument"),
        ):
            complete(label, prefix, suffix, expected, exact=True)
            type_text(guest, "echo $?\n")
            output(label + "-status", "0", exact=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--virtiofsd", default=shutil.which("virtiofsd") or "/usr/libexec/virtiofsd")
    parser.add_argument("--phase", choices=("all", "navigation", "recovery", "terminal"), default="all")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    image = args.image.resolve()
    if args.phase in ("all", "navigation"):
        system = out / "navigation.img"
        shutil.copyfile(image, system)
        with Guest(4, "navigation", root=out, system_image=system, text_profile=True,
                   accel=args.accel, ram=1024, debug_exit=False) as guest:
            guest.wait(f"OS VERSION: {VERSION}", timeout=65)
            guest.wait(PROMPT)
            console = Console(guest)
            scope_parity(console)
            navigation(console)
            pathname_regressions(console)
        print(f"{args.accel}: persistent hierarchy, aliases, native search, scope, statuses and manuals passed",
              flush=True)
    if args.phase != "navigation":
        export = share_fixture(image, out)
        if args.phase in ("all", "recovery"):
            log = out / "recovery-daemon.log"
            with backend(args.virtiofsd, export, log) as share:
                recovery(image, out, args.accel, share, export, log)
            print(f"{args.accel}: recovery completion, eager launch and transfer failures passed", flush=True)
        if args.phase in ("all", "terminal"):
            with backend(args.virtiofsd, export, out / "terminal-daemon.log") as (_, socket):
                terminal(image, out, args.accel, socket)
            print(f"{args.accel}: Terminal native/share completion and splash pixels passed", flush=True)


if __name__ == "__main__":
    main()
