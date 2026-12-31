#!/usr/bin/env python3
"""Exercise script files and init login startup using the production guest."""

import argparse
import json
from pathlib import Path
import shutil

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, type_text as terminal_text
from qualify_m19c import GRAY, bar
from qualify_m28c import shutdown
from qualify_m28e import graphical_shell
from qualify_m31b import Console, recovery_copy
from qualify_m31c import interrupt

VERSION = "Milestone 31e"
SERVICE = "init service=m31e-login file=/data/etc/init/services/m31e-login.jsonc:"
PROFILE = "/data/etc/m31e-login"
MARKER = "/home/root/m31e-login-ran"
DUPLICATE = "/home/root/m31e-login-repeated"


def create_script(guest, shell, path, source):
    def enter():
        type_text(guest, f"cat >{path}\n")
        type_text(guest, source)
        guest.key("ctrl", True)
        guest.tap("d")
        guest.key("ctrl", False)

    shell.enter(enter)
    shell.status(0)


def recovery(image, directory, accel):
    system = recovery_copy(image, directory)
    with Guest(4, "recovery", root=directory, system_image=system, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait(f"OS VERSION: {VERSION}", timeout=60)
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        shell = Console(guest)
        shell.command("man --plain shell", "Path to the text script")
        shell.status(0)
        shell.command("cat /etc/version.jsonc", VERSION)
        create_script(guest, shell, "/tmp/receive", """echo "received-$#"
echo "first=<$1>"
echo "second=<$2>"
""")
        create_script(guest, shell, "/tmp/main", """#!/bin/shell
# written in the guest
echo start
echo "$0"
true && echo and-ran
false && echo and-skipped
true || echo or-skipped
false || echo or-ran
shell /tmp/receive "$@"
false | true && echo ready
true | false || echo failed
echo end
false
# blank and comment lines preserve status

""")
        output = shell.command('shell /tmp/main "two words" "" && echo wrong || echo recovered')
        assert ("\nstart\n/tmp/main\nand-ran\nor-ran\nreceived-2\nfirst=<two words>\n"
                "second=<>\nready\nfailed\nend\n\nrecovered\n") in output, output
        assert all(word not in output.splitlines() for word in ("and-skipped", "or-skipped", "wrong"))
        shell.status(0)
        shell.command("cd /tmp")
        output = shell.command('./main "two words" "" || echo direct-recovered')
        assert ("\nstart\n./main\nand-ran\nor-ran\nreceived-2\nfirst=<two words>\n"
                "second=<>\nready\nfailed\nend\n\ndirect-recovered\n") in output, output
        shell.status(0)
        shell.complete([("PATH=/tmp:/bin mai",), "tab", ('"two words" ""',)], "\n/tmp/main\n")
        shell.status(1)
        create_script(guest, shell, "/tmp/native-echo", "#!  /bin/echo   one   word  \n")
        shell.command("./native-echo tail", "\none   word ./native-echo tail\n")
        shell.status(0)
        create_script(guest, shell, "/tmp/invalid-directive", "#!bin/shell\necho must-not-run\n")
        shell.command("./invalid-directive", "shell: ./invalid-directive: error -8")
        shell.status(126)
        create_script(guest, shell, "/tmp/missing-directive", "#!/tmp/absent\n")
        shell.command("./missing-directive", "shell: ./missing-directive: error -2")
        shell.status(127)
        create_script(guest, shell, "/tmp/chained-directive", "#!/tmp/main\n")
        shell.command("./chained-directive", "shell: ./chained-directive: error -8")
        shell.status(126)
        shell.command("write overlong '#!/bin/echo " + "x" * 260 + "'")
        shell.command("./overlong", "shell: ./overlong: error -8")
        shell.status(126)
        shell.command("cd /")

        create_script(guest, shell, "/tmp/exit", "exit 37\necho unreachable\n")
        output = shell.command("shell /tmp/exit")
        assert "unreachable" not in output
        shell.status(37)
        create_script(guest, shell, "/tmp/nonewline", "false")
        shell.command("shell /tmp/nonewline")
        shell.status(1)
        shell.command("echo -n >/tmp/empty")
        shell.command("shell /tmp/empty")
        shell.status(0)
        shell.command("shell /tmp/absent", "shell: /tmp/absent: error -2")
        shell.status(1)
        shell.command("shell /tmp", "shell: /tmp: error")
        shell.status(1)
        create_script(guest, shell, "/tmp/invalid", "echo wrong &&\necho unreachable\n")
        output = shell.command("shell /tmp/invalid", "shell: /tmp/invalid:1: expected a command")
        assert "\nwrong\n" not in output and "unreachable" not in output
        shell.status(2)
        shell.command("echo wrong || cat >", "expected a redirection operand")
        shell.status(2)

        create_script(guest, shell, "/tmp/copy", "#!/bin/shell\ncat | cat\n")
        shell.command("echo stream-data >/tmp/source")
        shell.command("/tmp/copy </tmp/source | cat >/tmp/result")
        shell.command("cmp /tmp/source /tmp/result")
        shell.status(0)
        shell.command("alias onconditional=echo")
        shell.complete([("true && oncond",), "tab", ("complete",)], "\ncomplete\n")
        shell.status(0)
        shell.command("echo background | cat &", "[1] started")
        shell.command("wait %1")
        shell.status(0)

        create_script(guest, shell, "/tmp/block", "#!/bin/shell\necho blocking\ncat /dev/klog-follow|cat\n")
        before = guest.text()
        prompts = before.count(PROMPT)
        type_text(guest, "/tmp/block\n")
        guest.wait("blocking\n", count=before.count("blocking\n") + 1)
        replay = "SPLASH complete: textual console active"
        guest.wait(replay, count=before.count(replay) + 1)
        assert guest.text().count(PROMPT) == prompts
        interrupt(guest)
        guest.wait(PROMPT, count=prompts + 1)
        shell.status(130)
        shell.command("echo restored | cat", "\nrestored\n")
        assert SERVICE not in guest.text()
        print(f"{accel}: recovery script, arguments, streams, status, errors and cancellation PASS", flush=True)


def login(image, directory, accel):
    system = directory / "login.img"
    shutil.copyfile(image, system)
    config = json.dumps({
        "version": 1,
        "start": "after-startup",
        "path": PROFILE,
        "args": [PROFILE],
        "wait": "once",
        "grants": [],
    }, separators=(",", ":"))
    options = dict(root=directory, system_image=system, graphics=True, accel=accel,
                   ram=1024, debug_exit=False, extra_options=("-no-shutdown",))
    with Guest(4, "configure", **options) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), VERSION, 181)
        guest.wait("init: desktop ready", timeout=60)
        screen = Desktop(guest)
        run, checked = graphical_shell(guest, screen, PROMPT)
        terminal_text(guest, f"cat >{PROFILE}\n")
        terminal_text(guest, f"#!/bin/shell\ncat {MARKER} > /tmp/m31e-prior && echo repeated > {DUPLICATE}"
                      f" || echo login-started | cat > {MARKER}\n")
        screen.chord("ctrl", "d")
        screen.see("write-login-script", lambda im: any(
            bar(im, A, len(PROMPT), row, GRAY) for row in range(2, 11)))
        checked("configure-login-service", f"""write /data/etc/init/services/m31e-login.jsonc '{config}'""")
        run("before-fresh-session", f"cat {MARKER} || echo waiting-for-login", "waiting-for-login")
        shutdown(guest, graphical=True)

    with Guest(4, "fresh-login", **options) as guest:
        guest.wait("init: desktop ready", timeout=60)
        guest.wait(f"{SERVICE} exited kind=1 status=0", timeout=60)
        screen = Desktop(guest)
        run, checked = graphical_shell(guest, screen, PROMPT)
        run("automatic-login-effect", f"cat {MARKER}", "login-started", status=0)
        checked("write-terminal-script", """write /tmp/m31e-terminal 'echo "$1"'""")
        run("terminal-script", "shell /tmp/m31e-terminal 'terminal value'", "terminal value", status=0)
        screen.menu()
        screen.click(25, screen.app_y(0))
        second = (A[0] + 56, A[1] + 56)
        screen.see("second-terminal", lambda im: bar(im, second, len(PROMPT), 2, GRAY))
        screen.click(58, 50)
        screen.move(720, 450)
        run("no-repeat-on-new-terminal", f"cat {DUPLICATE} || echo launched-once",
            "launched-once", status=0)
        assert guest.text().count(f"{SERVICE} starting") == 1
        shutdown(guest, graphical=True)
    print(f"{accel}: splash, guest-configured login startup and fresh Terminal PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--phase", choices=("all", "recovery", "login"), default="all")
    args = parser.parse_args()
    directory = args.output.resolve()
    directory.mkdir(parents=True, exist_ok=True)
    if args.phase != "login":
        recovery(args.image.resolve(), directory, args.accel)
    if args.phase != "recovery":
        login(args.image.resolve(), directory, args.accel)


if __name__ == "__main__":
    main()
