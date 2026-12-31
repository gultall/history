#!/usr/bin/env python3
"""Exercise native ACL and account administration on a disposable installed system."""

import boot_configuration
import argparse
from pathlib import Path
import re
import shutil
import struct
import subprocess
from uuid import uuid4

import disk_layout

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m30a import FIXTURE_ACCOUNTS, attach, layout, terminal_command
from qualify_m32a_accounts import read
from qualify_m32a_greeter import credentials, focus, logout, wait_screen
from qualify_m32a_retained import ext4, with_crc
from qualify_m32a_login import SignedInDesktop, boot_image
from qualify_m32b import content_origin, welcome


READY = "init: desktop ready"
GREETER = "init: graphical sign-in ready"


def sign_in(guest, user, password, ordinal, count):
    guest.wait(GREETER, count=count, timeout=60)
    wait_screen(guest, f"greeter-{count}", focus)
    credentials(guest, user, password)
    guest.wait(f"init: manual login admitted account={ordinal}", timeout=60)
    guest.wait(READY, count=count, timeout=60)


class Console:
    def __init__(self, guest, user):
        self.guest = guest
        _, (x, y), _ = welcome(guest, f"{user}-welcome")
        self.screen = SignedInDesktop(guest)
        self.screen.click(x + 414, y - 13)
        self.screen.see("welcome-closed", lambda image: content_origin(image) is None)
        self.screen.menu()
        self.screen.click(25, self.screen.app_y(0))
        self.origin = (A[0] + 56, A[1] + 56)
        prompt = f"gultall:/data/home/{user} $ "
        self.screen.see("terminal", lambda image: bar(image, self.origin, len(prompt), 2, GRAY))
        type_text(guest, "cd /\n")
        self.screen.see("root-prompt", lambda image: bar(image, self.origin, len(PROMPT), 3, GRAY))
        self.letters = normal_letters(guest, self.screen, punctuation=".:[]-/~$_=*#!", origin=self.origin)

    def command(self, command, expected=None):
        terminal_command(self.guest, self.screen, self.letters, command, expected, origin=self.origin)

    def see_text(self, label, expected):
        self.screen.see(label, lambda image: any(
            expected in row for row in read_rows(image, self.letters, self.origin, 48, 11)))

    def see_line(self, label, expected):
        self.screen.see(label, lambda image: expected in
                        read_rows(image, self.letters, self.origin, 48, 11))

    def wait_prompt(self):
        def prompt(image):
            return any(
                row.endswith(" $") and bar(image, self.origin, len(row) + 1, index, GRAY)
                for index, row in enumerate(read_rows(image, self.letters, self.origin, 48, 11)))
        self.screen.see("prompt-returned", prompt)

    def secret(self, command, new, current=None):
        type_text(self.guest, command + "\n")
        if current is not None:
            self.see_text("current-password", "Current password:")
            type_text(self.guest, current + "\n")
        self.see_text("new-password", "New password:")
        type_text(self.guest, new + "\n")
        self.see_text("repeat-password", "Repeat password:")
        type_text(self.guest, new + "\n")
        self.see_text("account-updated", "Account updated.")
        self.wait_prompt()


def cross_mount_move(console):
    console.command("mkdir /data/shared/move-case")
    console.command("cd /data/shared/move-case")
    console.command("echo pebble > stone")
    console.command("echo earlier > /tmp/move-dest")
    console.command("acl edit /tmp/move-dest --world none")
    console.command("acl edit . --owner rxm")
    console.command("cp stone /tmp/move-control")
    console.command("cat /tmp/move-control")
    console.see_line("copy-positive-control", "pebble")
    console.command("mv stone renamed", "error -13")
    console.command("cat renamed", "error -2")
    console.command("mv stone /tmp/move-dest", "error -13")
    console.command("echo status$?", "status1")
    console.command("cmp stone /tmp/move-control")
    console.command("echo source$?", "source0")
    console.command("cmp /tmp/move-dest /tmp/move-control")
    console.command("echo destination$?", "destination0")
    console.command("acl get /tmp/move-dest", "access owner=rwm world=none")
    console.command("acl edit . --owner rwxm")
    console.command("mv stone renamed")
    console.command("echo status$?", "status0")
    console.command("cmp renamed /tmp/move-control")
    console.command("echo renamed$?", "renamed0")
    console.command("cd /")


def reject_empty_password(console):
    type_text(console.guest, "passwd\n")
    console.see_text("current-password", "Current password:")
    type_text(console.guest, "\n")
    console.see_text("empty-password-rejected", "error -22")
    console.wait_prompt()


def exercise(guest):
    (owner, owner_password), (alice, alice_password) = FIXTURE_ACCOUNTS
    guest.wait("BOOT 1: kernel entry", timeout=60)
    label_pixels(guest.capture("version", display=0), "Milestone 33", 181)
    sign_in(guest, owner, owner_password, 1000, 1)
    console = Console(guest, owner)
    cross_mount_move(console)
    reject_empty_password(console)
    console.command("mkdir /data/shared/team")
    console.command("cd /data/shared/team")
    console.command("echo public > public")
    console.command("echo protected > private")
    console.command("tag add project")
    console.command(f"tag assign project {alice}")
    console.command("acl set private --owner rwm --world none --tag $(tag show project) r:none")
    console.command("acl set . --owner rwxm --world xm")
    console.command("acl get private", "access owner=rwm world=none")
    console.secret("useradd sam", "boulder88")
    console.command("userdel sam", "Account updated.")
    console.command("userdel sam", "error -2")
    logout(console.screen)

    sign_in(guest, alice, alice_password, 1001, 2)
    console = Console(guest, alice)
    console.command("cat /data/shared/team/public", "public")
    console.command("cat /data/shared/team/private", "protected")
    console.command("ls /data/shared/team", "error -13")
    console.command("stat /data/shared/team/private", "error -13")
    console.command("mkdir /data/shared/alice-files")
    console.command("cd /data/shared/alice-files")
    console.command("echo fromalice > slot")
    console.command("acl set slot --owner rwm --world none --tag $(tag show project) r:none")
    console.command("acl set . --owner rwxm --world x")
    console.secret("passwd", "snowpack88", current=alice_password)
    logout(console.screen)

    sign_in(guest, owner, owner_password, 1000, 3)
    console = Console(guest, owner)
    console.command("cat /data/shared/alice-files/slot", "error -13")
    console.command(f"tag assign project {owner}")
    console.command("cat /data/shared/alice-files/slot", "fromalice")
    console.command(f"tag unassign project {owner}")
    console.command("cat /data/shared/alice-files/slot", "error -13")
    console.command(f"tag unassign project {alice}")
    logout(console.screen)
    sign_in(guest, alice, "snowpack88", 1001, 4)
    console = Console(guest, alice)
    console.command("cat /data/shared/team/public", "public")
    console.command("cat /data/shared/team/private", "error -13")


def exercise_directory_operands(guest):
    (owner, owner_password), (alice, alice_password) = FIXTURE_ACCOUNTS
    guest.wait("BOOT 1: kernel entry", timeout=60)
    label_pixels(guest.capture("version", display=0), "Milestone 33", 181)
    sign_in(guest, owner, owner_password, 1000, 1)
    console = Console(guest, owner)
    console.command("cd /data/shared")
    console.command("mkdir inbox")
    console.command("acl edit inbox --world wx")
    console.command("mkdir closed")
    console.command("acl edit closed --world w")
    logout(console.screen)

    sign_in(guest, alice, alice_password, 1001, 2)
    console = Console(guest, alice)
    console.command("cd ~")
    console.command("stat /data/shared/inbox", "stat: /data/shared/inbox: error -13")
    console.command("ls /data/shared/inbox", "ls: /data/shared/inbox: error -13")
    console.command("echo copybytes > copy-item")
    console.command("echo movebytes > move-item")
    console.command("cp copy-item /data/shared/inbox")
    console.command("echo copy$? > copy-status")
    console.command("mv move-item /data/shared/inbox")
    console.command("echo move$? > move-status")
    console.command("cat copy-status move-status")
    console.see_line("copy-directory-status", "copy0")
    console.see_line("move-directory-status", "move0")
    console.command("cat /data/shared/inbox/copy-item")
    console.see_line("copied-bytes", "copybytes")
    console.command("cat /data/shared/inbox/move-item")
    console.see_line("moved-bytes", "movebytes")
    console.command("cat move-item", "cat: move-item: error -2")

    console.command("ln -s /data/shared/inbox inbox-link")
    console.command("echo linkbytes > link-item")
    console.command("cp link-item inbox-link/")
    console.command("cat /data/shared/inbox/link-item")
    console.see_line("symlink-directory-bytes", "linkbytes")
    console.command("clear")
    console.command("cp copy-item .", "same file")
    console.command("cat copy-item")
    console.see_line("same-file-intact", "copybytes")
    console.command("ln -s missing dangling")
    console.command("cp copy-item dangling", "cp: dangling: error -2")
    console.command("stat missing", "stat: missing: error -2")
    console.command("ln -s loop loop")
    for command in ("cp", "mv"):
        for target, failed, error in (
            ("/data/shared/closed", "/data/shared/closed/copy-item", -13),
            ("/data/state", "/data/state", -13),
            ("absent/", "absent/", -2),
            ("copy-status/child", "copy-status/child", -20),
            ("loop/child", "loop/child", -40),
        ):
            console.command(f"{command} copy-item {target}", f"{command}: {failed}: error {error}")
    console.command("clear")
    console.command("mv copy-item loop")
    console.command("cat loop")
    console.see_line("replaced-loop-bytes", "copybytes")


def run(fixture, output, accel, *, directory_operands=False):
    output.mkdir(parents=True)
    boot = output / "boot.img"
    data = output / "other.img"
    shutil.copyfile(fixture / "boot.img", boot)
    shutil.copyfile(fixture / "other.img", data)
    with Guest(4, "guest", root=output, system_image=boot, data_image=data, graphics=True,
               ram=1024, accel=accel, debug_exit=False) as guest:
        if directory_operands:
            exercise_directory_operands(guest)
        else:
            exercise(guest)
    scenario = ("directory destinations and lookup failures" if directory_operands
                else "installed ACL and account administration")
    print(f"{accel}: {scenario} PASS", flush=True)


def live_probe(image, output, accel):
    output.mkdir(parents=True)
    disk = output / "live.img"
    shutil.copyfile(image, disk)
    with Guest(4, "guest", root=output, system_image=disk, graphics=True, ram=1024,
               accel=accel, debug_exit=False) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), "Milestone 33", 181)
        guest.wait(READY, timeout=60)
        console = Console(guest, "user")
        console.command("/tests/acl_probe", "M33 ACL probe passed")
        console.command("mkdir /data/shared/scripts")
        console.command("cd /data/shared/scripts")
        console.command("echo '#!/bin/cat' > first")
        console.command("./first", "error -13")
        console.command("acl default-file . --owner rwxm --world rm")
        console.command("echo '#!/bin/cat' > second")
        console.command("./second", "/bin/cat")
        console.see_line("script-output", "#!/bin/cat")
        console.command("acl set second --owner rx --world none")
        console.command("./second", "/bin/cat")
        console.see_line("script-output", "#!/bin/cat")
        console.command("shell /data/shared/scripts/second > /tmp/script-read")
        console.command("echo code$?", "code0")
        console.command("cp first copy")
        console.command("acl get copy", "access owner=rwxm world=rm")
        console.command("acl default-directory . --world xm --owner rwxm")
        console.command("mkdir subdir")
        console.command("acl get subdir", "access owner=rwxm world=xm")
        console.command("acl edit copy --world m")
        console.command("acl get copy", "access owner=rwxm world=m")
        low, high = "a" * 32, "b" * 32
        console.command(f"acl edit copy --tag {high} r:none --tag {low} none:w")
        console.command(f"acl edit copy --remove-tag {high} --owner rwm")
        console.command("acl get copy", "access owner=rwm world=m")
        console.see_text("surviving-tag", low)
        console.command("echo scratch > /tmp/acl-edit")
        for path in ("copy", "/tmp/acl-edit"):
            console.command(f"acl edit {path} --owner rm &")
            console.command(f"acl edit {path} --world none &")
            console.command("wait")
            console.command(f"acl get {path}", "access owner=rm world=none")
        console.command("acl get first", "access owner=rwm world=rm")
    print(f"{accel}: explicit and inherited ACL, execute, symlink and retained I/O PASS", flush=True)


def admission_and_exhaustion(image, enrolled, output, accel):
    """Drive production reads and mutations with an opt-in kernel barrier."""
    output.mkdir(parents=True)
    boot = boot_image(image, enrolled, output, installed_mode=True)
    data_part, = (part for part in layout(boot).parts if part.name == "Gultall data")
    (owner, password), (alice, alice_password) = FIXTURE_ACCOUNTS
    tag_path = "/data/shared/m33-tag-file"
    fault_path = "/data/shared/m33-fault-file"

    def guest(name):
        return Guest(4, name, root=output, system_image=boot, graphics=True,
                     ram=1024, accel=accel, debug_exit=False)

    def snapshot(phase):
        volume = disk_layout.extract_partition(boot, data_part, output / f"{phase}.ext4")
        contents = {}
        for label, path in (("tag", tag_path), ("fault", fault_path)):
            local = output / f"{phase}-{label}.acl"
            result = subprocess.run(
                ["debugfs", "-R", f"ea_get -f {local} {path[5:]} trusted.gultall.acl", volume],
                check=True, capture_output=True, text=True)
            assert len(result.stderr.splitlines()) == 1, result.stderr
            contents[label] = (local.read_bytes(), read(volume, path[5:]))
        for name in ("accounts", "tags"):
            contents[name] = read(volume, f"/state/{name}")
            (output / f"{phase}-{name}.bin").write_bytes(contents[name])
        return contents

    with guest("setup") as running:
        sign_in(running, owner, password, 1000, 1)
        console = Console(running, owner)
        console.command("/tests/m33_probe 6")
        running.wait("M33 production sticky ownership passed")
        console.command("tag add admission")
        console.command("echo tagcreated$?", "tagcreated0")
        console.command(f"echo aclbytes > {fault_path}")
        logout(console.screen)
        sign_in(running, alice, alice_password, 1001, 2)
        console = Console(running, alice)
        console.command(f"echo tagonly > {tag_path}")
        console.command(f"acl set {tag_path} --owner rwm --world none --tag $(tag show admission) r:none")
        console.command(f"acl get {tag_path}", "access owner=rwm world=none")
    before = snapshot("before")
    assert struct.unpack_from("<I", before["tags"], 16)[0] == 0

    with guest("race-and-fault") as running:
        sign_in(running, owner, password, 1000, 1)
        console = Console(running, owner)
        for stage in (2, 1):
            console.command("clear")
            console.command(f"tag assign admission {owner}")
            console.command(f"/tests/m33_probe {stage} &")
            running.wait(f"M33 read paused at admission ordering {stage}")
            console.command(f"tag unassign admission {owner}")
            console.command(f"echo revoked{stage}$?", f"revoked{stage}0")
            console.see_line("revocation-completed", f"revoked{stage}0")
            console.command("/tests/m33_probe 3")
            running.wait(f"M33 retained and transferred reads passed ordering {stage}")
        console.command("/tests/m33_probe 5", "ACL ENOMEM preserved state")
        running.wait("M33 ACL replacement transaction selected")
        running.wait("M33 replacement transaction allocation exhausted")
        console.command("/tests/m33_probe 4")
        type_text(running, "passwd\n")
        console.see_text("alloc-current-password", "Current password:")
        type_text(running, password + "\n")
        console.see_text("alloc-new-password", "New password:")
        type_text(running, "allocation88\n")
        console.see_text("alloc-repeat-password", "Repeat password:")
        type_text(running, "allocation88\n")
        console.see_text("alloc-password-enomem", "error -12")
        console.wait_prompt()
        running.wait("M33 account replacement transaction selected")
        running.wait("M33 replacement transaction allocation exhausted", count=2)
        console.command(f"cat {tag_path}", "error -13")
        console.command(f"cat {fault_path}", "aclbytes")

    with guest("reboot") as running:
        sign_in(running, owner, password, 1000, 1)
        console = Console(running, owner)
        console.command(f"cat {tag_path}", "error -13")
        console.command(f"cat {fault_path}", "aclbytes")
        console.command(f"acl get {fault_path}", "access owner=rwm world=rm")
    after = snapshot("after")
    assert before == after, "protected records, inode ACLs or file bytes changed"
    subprocess.run(["e2fsck", "-fn", output / "after.ext4"], check=True)
    print(f"{accel}: both read admission orderings and account/ACL ENOMEM recovery PASS", flush=True)


def volume_guest(fixture, output, external, accel, stage):
    output.mkdir(parents=True)
    boot, data = (output / name for name in ("boot.img", "other.img"))
    shutil.copyfile(fixture / "boot.img", boot)
    shutil.copyfile(fixture / "other.img", data)
    options = [option.replace("addr=08.0", "addr=09.0") for option in attach([external])]
    with Guest(4, "guest", root=output, system_image=boot, data_image=data, graphics=True,
               ram=1024, accel=accel, debug_exit=False, extra_options=options) as guest:
        (owner, password), _ = FIXTURE_ACCOUNTS
        sign_in(guest, owner, password, 1000, 1)
        console = Console(guest, owner)
        if stage == "origin":
            type_text(guest, "format -T ext4 /dev/vd2p1\n")
            console.see_text("format-confirmation", "Proceed")
            guest.tap("y", display=1)
            console.see_text("formatted", "ext4 created and flushed.")
            console.wait_prompt()
        console.command("disk mount /dev/vd2p1 /mnt/exchange", "Mounted")
        console.command("cd /mnt/exchange")
        if stage != "return":
            console.command("tag add project")
            console.command("tag show project")
            frame = console.screen.see("local-tag-uuid", lambda image: any(
                re.fullmatch("[0-9a-f]{32}", row) for row in
                read_rows(image, console.letters, console.origin, 48, 11)))
            tag, = {row for row in read_rows(frame, console.letters, console.origin, 48, 11)
                    if re.fullmatch("[0-9a-f]{32}", row)}
        else:
            tag = None
        if stage == "origin":
            console.command("acl set . --owner rwxm --world wxm")
            console.command("echo shared > public")
            console.command("echo native > secret")
            console.command("acl set secret --owner rwm --world none --tag $(tag show project) r:none")
        elif stage == "foreign":
            console.command(f"tag assign project {owner}")
            console.command("cat public", "shared")
            console.command("cat secret", "error -13")
            console.command("acl set secret --owner rwm --world none", "error -13")
            console.command("echo newcomer > newfile")
            console.command("cat newfile", "newcomer")
        else:
            console.command("cat secret", "native")
            console.command("cat newfile", "newcomer")
            console.command("acl set newfile --owner rwm --world none", "error -13")
        console.command("cd /")
        console.command("disk unmount /dev/vd2p1", "Unmounted")
        return tag


def cross_volume(first, second, output, accel):
    output.mkdir(parents=True)
    blank = output / "partition.bin"
    with blank.open("wb") as file:
        file.truncate(64 << 20)
    external = output / "exchange.img"
    disk_layout.create_image(external, uuid4(), [(disk_layout.LINUX, uuid4(), "Exchange", blank)])
    original = output / "origin"
    first_tag = volume_guest(first, original, external, accel, "origin")
    second_tag = volume_guest(second, output / "foreign", external, accel, "foreign")
    assert first_tag != second_tag, "independent installations reused a tag UUID"
    volume_guest(original, output / "return", external, accel, "return")
    print(f"{accel}: independent workstation UUIDs and secondary-volume ACLs PASS", flush=True)


def recover_intent(fixture, output, accel):
    """Seed the protected state from a cut after durable intent publication."""
    output.mkdir(parents=True)
    boot, data = (output / name for name in ("boot.img", "other.img"))
    shutil.copyfile(fixture / "boot.img", boot)
    shutil.copyfile(fixture / "other.img", data)
    part, = (part for part in layout(data).parts if part.name == "Gultall data")
    volume = disk_layout.extract_partition(data, part, output / "before.ext4")
    database = read(volume, "/state/accounts")
    assert struct.unpack_from("<I", database, 8)[0] == 2
    records = [database[start:start + 132] for start in range(40, len(database), 132)]
    alice, = (record for record in records if record[16:21] == b"alice")
    next_id = max(struct.unpack_from("<I", record)[0] for record in records) + 1
    pending = bytearray(alice[:128])
    name = b"recovered"
    new_uuid = uuid4().bytes
    struct.pack_into("<III", pending, 0, next_id, 0xffffffff, 0xffffffff)
    pending[13] = len(name)
    pending[16:48] = name.ljust(32, b"\0")
    pending[112:128] = new_uuid
    intent = output / "intent.bin"
    intent.write_bytes(with_crc(pending))
    ext4(volume, f"write {intent} /state/account-intent")
    ext4(volume, "set_inode_field /state/account-intent mode 0100600")
    with volume.open("rb") as source, data.open("r+b") as target:
        target.seek(part.first * disk_layout.SECTOR)
        shutil.copyfileobj(source, target)
    with Guest(4, "guest", root=output, system_image=boot, data_image=data, graphics=True,
               ram=1024, accel=accel, debug_exit=False) as guest:
        sign_in(guest, name.decode(), FIXTURE_ACCOUNTS[1][1], next_id, 1)
        welcome(guest, "recovered-account")
    volume = disk_layout.extract_partition(data, part, output / "after.ext4")
    result = read(volume, "/state/accounts")
    assert len(result) == len(database) + 132 and new_uuid in result
    assert "Inode:" in ext4(volume, "stat /home/recovered")
    print(f"{accel}: durable enrollment intent recovered before sign-in PASS", flush=True)


def host_export(fixture, output, accel):
    from qualify_m25b import backend

    output.mkdir(parents=True)
    boot, data = (output / name for name in ("boot.img", "other.img"))
    shutil.copyfile(fixture / "boot.img", boot)
    shutil.copyfile(fixture / "other.img", data)
    efi = layout(boot).parts[0]
    target = f"{boot}@@{efi.first * disk_layout.SECTOR}"
    config = output / "limine.conf"
    boot_configuration.extract_text(target, config)
    lines = config.read_text().splitlines()
    assert any("cmdline:" in line for line in lines)
    config.write_text("".join(
        line + (" host-share=gultall-host" if "cmdline:" in line and "host-share=" not in line else "")
        + "\n" for line in lines))
    boot_configuration.store_text(target, config)
    export = output / "export"
    export.mkdir()
    (export / "shared").write_text("hostinit\n")
    locked = export / "locked"
    locked.write_text("unchanged\n")
    locked.chmod(0o444)
    executable = shutil.which("virtiofsd") or "/usr/libexec/virtiofsd"
    with backend(executable, export, output / "virtiofsd.log") as (_, socket):
        with Guest(4, "guest", root=output, system_image=boot, data_image=data, graphics=True,
                   ram=1024, accel=accel, debug_exit=False, host_share_socket=socket) as guest:
            guest.wait("virtio-fs: mounted /mnt/host", timeout=60)
            for index, (user, password) in enumerate(FIXTURE_ACCOUNTS):
                sign_in(guest, user, password, 1000 + index, index + 1)
                console = Console(guest, user)
                console.command("cat /mnt/host/shared", "hostinit" if index == 0 else "fromfirst")
                console.command("echo " + ("fromfirst" if index == 0 else "fromsecond") + " > /mnt/host/shared")
                console.command("echo invalid > /mnt/host/locked", "error -13")
                console.command("acl get /mnt/host/shared", "error -95")
                console.command("acl set /mnt/host/shared --owner rwm --world none", "error -95")
                if index == 0:
                    logout(console.screen)
    assert locked.read_text() == "unchanged\n"
    assert (export / "shared").read_text() == "fromsecond\n"
    print(f"{accel}: two guest logins shared the host-mapped identity and ACL operations returned unsupported", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", type=Path, help="fresh split installation with automatic login off")
    parser.add_argument("output", type=Path)
    parser.add_argument("--host-export", action="store_true",
                        help="exercise virtio-fs server enforcement in successive guest logins")
    parser.add_argument("--recover-intent", action="store_true",
                        help="seed a durable enrollment intent in a disposable fresh fixture")
    parser.add_argument("--cross", metavar="OTHER_FIXTURE", type=Path,
                        help="also mount a secondary volume across two independent enrollments")
    parser.add_argument("--live-probe", action="store_true",
                        help="use an M33 live image built with GULTALL_M33_PROBE=1")
    parser.add_argument("--directory-operands", action="store_true",
                        help="exercise cp and mv directory operands across two installed accounts")
    parser.add_argument("--admission-and-exhaustion", metavar="ENROLLED_DATA", type=Path,
                        help="boot an opt-in GULTALL_M33_TESTS=1 system image with enrolled data")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    options = parser.parse_args()
    if options.admission_and_exhaustion:
        admission_and_exhaustion(options.fixture, options.admission_and_exhaustion,
                                 options.output.resolve(), options.accel)
    elif options.host_export:
        host_export(options.fixture, options.output.resolve(), options.accel)
    elif options.recover_intent:
        recover_intent(options.fixture, options.output.resolve(), options.accel)
    elif options.cross:
        cross_volume(options.fixture, options.cross, options.output.resolve(), options.accel)
    elif options.live_probe:
        live_probe(options.fixture, options.output.resolve(), options.accel)
    else:
        run(options.fixture, options.output.resolve(), options.accel,
            directory_operands=options.directory_operands)
