#!/usr/bin/env python3
"""Exercise native ext4 block staging on disposable copies of a system image."""

import boot_configuration
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import time
from uuid import uuid4

from disk_layout import LINUX, SECTOR, create_image, extract_partition, read_layout
from profile_m42b import ALICE, CASCADE_LEFT, TERMINAL_ICON, close_welcome, launcher, sign_in
from qualify_fs007 import Terminals, needs_recovery
from qualify_m11c import Guest
from qualify_m19b import A
from qualify_m23 import debug, run
from qualify_m24_replay import free_blocks
from qualify_m30a import attach, layout
from qualify_m31g import chord
from qualify_m32a_login import boot_image
from qualify_m37a_administrator import command, wait_file


def fill_data(image, output):
    with image.open("rb") as stream:
        part = next(part for part in read_layout(stream).parts if part.name == "Gultall data")
    data = extract_partition(image, part, output / "full-data.ext4")
    debug(data, "write /dev/null /home/fs006-full", write=True)
    debug(data, "write /dev/null /fs006-padding", write=True)
    debug(data, f"fallocate /fs006-padding 0 {free_blocks(data) - 1}", write=True)
    assert free_blocks(data) == 0
    run("e2fsck", "-fn", data)
    with data.open("rb") as source, image.open("r+b") as disk:
        disk.seek(part.first * SECTOR)
        shutil.copyfileobj(source, disk)
    return part


def shutdown_clean(guest):
    try:
        command(guest, "shutdown")
    except (BrokenPipeError, ConnectionResetError):
        pass
    guest.wait("power: services retired and native storage flushed", timeout=30)


def shell_probes(image, output, accel):
    with Guest(4, "windows", root=output, system_image=image, graphics=True,
               ram=1024, accel=accel, debug_exit=False) as guest:
        ui = Terminals(guest)
        ui.command(A, "/tests/m23_probe Windows && echo windows-ok", "windows", "windows-ok")
        ui.command(A, "/tests/m23_probe Stream 0 >/tmp/expected && echo ramfs-ok", "ramfs", "ramfs-ok")
        ui.command(A, "/tests/m23_probe Stream 1 >/home/stream && echo stream-ok", "stream", "stream-ok")
        ui.command(A, "cmp /tmp/expected /home/stream && echo byte-match", "cmp", "byte-match")
        command(guest, "shutdown")
        guest.wait("power: services retired and native storage flushed", timeout=30)
    assert not needs_recovery(image)


def open_terminal(guest):
    sign_in(guest, *ALICE, 1001, 1)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    row = screen.search("terminal", TERMINAL_ICON)
    screen.click(CASCADE_LEFT + 38, row + 12)
    screen.see("terminal-open", lambda image: image[2].count(bytes(3)) > 18000)
    time.sleep(.35)


def installed_probes(system, enrolled, output, accel):
    disk = boot_image(system, enrolled, output, installed_mode=True)
    fault = output / "fault.img"
    shutil.copyfile(disk, fault)
    worker = output / "worker.img"
    subprocess.run(["cp", "--reflink=auto", "--sparse=always", disk, worker], check=True)
    options = dict(root=output, graphics=True, graphics_size=(800, 600), ram=1024,
                   accel=accel, debug_exit=False)
    with Guest(4, "writeback", system_image=disk, **options) as guest:
        guest.wait("init: graphical sign-in ready", timeout=60)
        open_terminal(guest)
        command(guest, "/tests/m23_probe Interrupt >ext4-interrupted")
        guest.wait("ext4 buffered interrupt prefix accepted", timeout=20)
        chord(guest, "c", 1)
        time.sleep(.5)
        command(guest, "/tests/m23_probe Buffered")
        guest.wait("ext4 buffered visibility and sync handles PASS", timeout=30)
        command(guest, "/tests/m23_probe Retry 0")
        guest.wait("ext4 foreground writeback allocation retry PASS")
        command(guest, "/tests/m23_probe Y")
        guest.wait("ext4 sync open combinations PASS")
        for overwrite in (0, 1):
            command(guest, f"/tests/m23_probe Durable {overwrite}")
            guest.wait("ext4 synchronous flush counts PASS", count=overwrite + 1)
        command(guest, "/tests/m23_probe Pressure >/tmp/pressure.csv")
        guest.wait("M42e log pressure and wrap PASS", timeout=60)
        time.sleep(.5)
        shutdown_clean(guest)
    assert not needs_recovery(disk)
    part = layout(disk).parts[2]
    data = extract_partition(disk, part, output / "written-data.ext4")
    expected = bytearray(i % 251 for i in range(65536))
    expected[4096] = ord("S")
    for name in ("ext4-writeback", "ext4-background"):
        payload = output / name
        debug(data, f"dump /home/{ALICE[0]}/{name} {payload}")
        assert payload.read_bytes() == expected, name
    payload = output / "ext4-interrupted"
    debug(data, f"dump /home/{ALICE[0]}/ext4-interrupted {payload}")
    assert payload.read_bytes() == expected[:4096]
    payload = output / "ext4-retry"
    debug(data, f"dump /home/{ALICE[0]}/ext4-retry {payload}")
    assert payload.read_bytes() == b"retry accepted data\0"
    run("e2fsck", "-fn", data)

    with Guest(4, "worker", system_image=worker, **options) as guest:
        guest.wait("init: graphical sign-in ready", timeout=60)
        open_terminal(guest)
        command(guest, "/tests/m23_probe Retry 1")
        guest.wait("ext4 writeback worker injecting pre-submission allocation failure")
        guest.wait("ext4 writeback worker allocation retry PASS")
    data = extract_partition(worker, part, output / "worker-data.ext4")
    assert "Journal starts at block 0," in debug(data, "logdump -a")
    payload = output / "ext4-worker-retry"
    debug(data, f"dump /home/{ALICE[0]}/ext4-worker-retry {payload}")
    assert payload.read_bytes() == b"retry accepted data\0"
    run("e2fsck", "-fn", data)

    with Guest(4, "fault", system_image=fault, **options) as guest:
        guest.wait("init: graphical sign-in ready", timeout=60)
        open_terminal(guest)
        command(guest, "/tests/m23_probe Error")
        guest.wait("ext4 writeback injecting checkpoint device completion error")
        guest.wait("ext4 delayed writeback error PASS")
    assert needs_recovery(fault)
    with Guest(4, "recovery", system_image=fault, **options) as guest:
        guest.wait("init: graphical sign-in ready", timeout=60)
        open_terminal(guest)
        shutdown_clean(guest)
    assert not needs_recovery(fault)
    data = extract_partition(fault, part, output / "recovered-data.ext4")
    run("e2fsck", "-fn", data)
    payload = output / "replayed-writeback"
    debug(data, f"dump /home/{ALICE[0]}/ext4-delayed-error {payload}")
    assert payload.read_bytes() == bytes(i % 251 for i in range(4096))

    # Cut power immediately after consecutive committed rolling transactions
    # (both fsync and FS_SYNC) before background checkpointing runs.
    for mode in (0, 1):
        rolling = output / f"rolling-{mode}.img"
        subprocess.run(["cp", "--reflink=auto", "--sparse=always", disk, rolling], check=True)
        with Guest(4, f"rolling-cut-{mode}", system_image=rolling, **options) as guest:
            guest.wait("init: graphical sign-in ready", timeout=60)
            open_terminal(guest)
            command(guest, f"/tests/m23_probe L {mode}")
            guest.wait(f"M42e checkpoint held after sync mode={mode}", timeout=30)
        assert needs_recovery(rolling)
        pre = extract_partition(rolling, part, output / f"rolling-{mode}-pre.ext4")
        pre_log = debug(pre, "logdump -a")
        assert "Journal starts at block 0," not in pre_log, pre_log
        ext_disk = None
        ext_sha = None
        bad_seq = None
        commit_jblk = None
        if mode == 0:
            # R42E-02 guest negative test: corrupt the last commit record's
            # sequence (N -> N-1) and verify boot recovery fails closed with
            # zero mutations rather than silently discarding synced data.
            corrupt_disk = output / "r42e02-corrupt.img"
            subprocess.run(["cp", "--reflink=auto", "--sparse=always", rolling, corrupt_disk], check=True)
            corrupt_data = extract_partition(corrupt_disk, part, output / "r42e02-pre.ext4")
            commits = re.findall(r"Found expected sequence (\d+), type 2 \(commit block\) at block (\d+)", pre_log)
            assert len(commits) >= 2, pre_log
            bad_seq, commit_jblk = int(commits[-1][0]), int(commits[-1][1])
            bmap = debug(corrupt_data, f"bmap <8> {commit_jblk}").strip()
            phys_blk = int(bmap.splitlines()[-1].strip())
            before_sha = hashlib.sha256(corrupt_data.read_bytes()).hexdigest()
            with corrupt_disk.open("r+b") as raw:
                offset = part.first * SECTOR + phys_blk * 4096
                raw.seek(offset)
                hdr = bytearray(raw.read(12))
                assert hdr[:4] == b"\xc0\x3b\x39\x98" and int.from_bytes(hdr[4:8], "big") == 2
                assert int.from_bytes(hdr[8:12], "big") == bad_seq
                hdr[8:12] = (bad_seq - 1).to_bytes(4, "big")
                raw.seek(offset)
                raw.write(hdr)
            mutated_pre = extract_partition(corrupt_disk, part, output / "r42e02-damaged.ext4")
            mutated_sha = hashlib.sha256(mutated_pre.read_bytes()).hexdigest()
            assert mutated_sha != before_sha
            with Guest(4, "r42e02-reject", system_image=corrupt_disk, **options) as guest:
                guest.wait(f"ext4: journal replay failed at sequence {bad_seq} block {commit_jblk}", timeout=60)
            after_data = extract_partition(corrupt_disk, part, output / "r42e02-after.ext4")
            assert hashlib.sha256(after_data.read_bytes()).hexdigest() == mutated_sha, "rejected replay mutated disk"
            corrupt_disk.unlink()
            print("R42E-02 corrupted commit sequence rejected with zero mutations PASS", flush=True)
            # R42E-06 guest interface check: exercise Call 37 Check (0x409) via
            # fsck on both a packed (sequence, block) journal failure and an
            # unknown (subject == 0) journal superblock failure.
            zero_subject = output / "r42e06-zero-subject.ext4"
            shutil.copyfile(corrupt_data, zero_subject)
            j0_phys = int(debug(zero_subject, "bmap <8> 0").strip().splitlines()[-1].strip())
            with zero_subject.open("r+b") as raw:
                raw.seek(j0_phys * 4096)
                raw.write(b"\x00\x00\x00\x00")
            ext_disk = output / "r42e06-check.img"
            create_image(
                ext_disk,
                uuid4(),
                [
                    (LINUX, uuid4(), "Packed", mutated_pre),
                    (LINUX, uuid4(), "ZeroSubject", zero_subject),
                ],
            )
            ext_sha = hashlib.sha256(ext_disk.read_bytes()).hexdigest()
        recover_options = dict(options)
        if ext_disk is not None:
            recover_options["extra_options"] = attach([ext_disk])
        with Guest(4, f"rolling-recover-{mode}", system_image=rolling, **recover_options) as guest:
            guest.wait("init: graphical sign-in ready", timeout=60)
            open_terminal(guest)
            if ext_disk is not None:
                command(guest, "fsck check /dev/vd1p1 >fsck-packed.txt || true")
                command(guest, "fsck check /dev/vd1p2 >fsck-zero.txt || true")
                command(guest, "write fsck-done yes")
                wait_file(guest, rolling, output, f"/home/{ALICE[0]}/fsck-done", b"yes", timeout=30)
            shutdown_clean(guest)
        assert not needs_recovery(rolling)
        data = extract_partition(rolling, part, output / f"rolling-{mode}.ext4")
        run("e2fsck", "-fn", data)
        if ext_disk is not None:
            assert hashlib.sha256(ext_disk.read_bytes()).hexdigest() == ext_sha, "fsck check mutated source"
            packed_out = debug(data, f"cat /home/{ALICE[0]}/fsck-packed.txt")
            zero_out = debug(data, f"cat /home/{ALICE[0]}/fsck-zero.txt")
            expected_packed = f"in the journal (sequence {bad_seq}, block {commit_jblk}) (error -5)."
            assert expected_packed in packed_out, packed_out
            assert "in the journal (error -5)." in zero_out and "(sequence " not in zero_out, zero_out
            ext_disk.unlink()
            print("R42E-06 guest fsck check packed and zero journal subjects PASS", flush=True)
        payload = output / f"rolling-{mode}-bytes"
        debug(data, f"dump /home/{ALICE[0]}/m42e-recovered {payload}")
        assert payload.read_bytes() == bytes((i + 17) % 251 for i in range(4096))
        rolling.unlink()

    # Exercise journal flush failure (1), journal write failure (2), and
    # retirement power cut (3) with guest reboot recovery.
    for kind, label, marker in (
        (1, "flush-fault", "M42e journal flush fault PASS"),
        (2, "write-fault", "M42e journal write fault PASS"),
        (3, "retire-cut", "M42e retirement cut stable; awaiting power cut"),
    ):
        case_disk = output / f"{label}.img"
        subprocess.run(["cp", "--reflink=auto", "--sparse=always", disk, case_disk], check=True)
        with Guest(4, f"m42e-{label}", system_image=case_disk, **options) as guest:
            guest.wait("init: graphical sign-in ready", timeout=60)
            open_terminal(guest)
            command(guest, f"/tests/m23_probe JournalFault {kind}")
            guest.wait(marker, timeout=30)
        assert needs_recovery(case_disk)
        with Guest(4, f"m42e-{label}-recover", system_image=case_disk, **options) as guest:
            guest.wait("init: graphical sign-in ready", timeout=60)
            open_terminal(guest)
            shutdown_clean(guest)
        assert not needs_recovery(case_disk)
        data = extract_partition(case_disk, part, output / f"{label}-recovered.ext4")
        run("e2fsck", "-fn", data)
        payload = output / f"{label}-bytes"
        if kind == 3:
            debug(data, f"dump /home/{ALICE[0]}/m42e-retire {payload}")
            assert payload.read_bytes() == bytes((i + 29) % 251 for i in range(4096))
        else:
            debug(data, f"dump /home/{ALICE[0]}/m42e-fault {payload}")
            assert payload.read_bytes() == bytes(i % 251 for i in range(4096))
        case_disk.unlink()
        print(f"M42e {label} recovery and e2fsck PASS", flush=True)

    print("FS006 buffered visibility, sync opens, retries, log pressure, faults, rolling/retirement cuts, and replay PASS", flush=True)


def superblock_cuts(system, enrolled, output, accel):
    seed = boot_image(system, enrolled, output, installed_mode=True)
    part = layout(seed).parts[2]
    payload = output / "recovered-bytes"
    options = dict(root=output, graphics=True, graphics_size=(800, 600), ram=1024,
                   accel=accel, debug_exit=False)
    # By the time the desktop opens a terminal, earlier live writes have
    # already staged the recovery flag (phase 0). Exercise both sectors of the
    # growth primary-superblock checkpoint (phase 1) and the clean-drain clear
    # (phase 2) for both growth and overwrite.
    for overwrite, phases in ((0, (1, 2)), (1, (2,))):
        for phase in phases:
            for sector in (0, 1):
                case = f"{'overwrite' if overwrite else 'growth'}-{phase}-{sector}"
                disk = output / f"{case}.img"
                subprocess.run(["cp", "--reflink=auto", "--sparse=always", seed, disk], check=True)
                with Guest(4, f"cut-{case}", system_image=disk, **options) as guest:
                    guest.wait("init: graphical sign-in ready", timeout=60)
                    open_terminal(guest)
                    command(guest, f"/tests/m23_probe Durable {overwrite} {2 * phase + sector}")
                    if phase == 2:
                        time.sleep(.5)
                        command(guest, "shutdown")
                    guest.wait(f"M25a superblock phase={phase} sector={sector} stable; awaiting power cut")

                with disk.open("rb") as raw:
                    raw.seek(part.first * SECTOR)
                    backup, primary = raw.read(1024), raw.read(1024)
                # A published home checkpoint backs up its new primary
                # image; flag transitions back up the previous primary.
                written_half_matches = phase == 1
                matches = [primary[i:i + 512] == backup[i:i + 512] for i in (0, 512)]
                assert matches[sector] == written_half_matches and matches[sector] != matches[1 - sector]

                with Guest(4, f"recover-{case}", system_image=disk, **options) as guest:
                    guest.wait("init: graphical sign-in ready", timeout=60)
                    assert "ext4: restored primary superblock" in guest.text()
                    open_terminal(guest)
                    shutdown_clean(guest)
                assert not needs_recovery(disk)
                recovered = extract_partition(disk, part, output / f"{case}.ext4")
                run("e2fsck", "-fn", recovered)
                debug(recovered, f"dump /home/{ALICE[0]}/ext4-durable-cut {payload}")
                expected = b"" if phase == 0 else bytes(i % 251 for i in range(4096))
                assert payload.read_bytes() == expected
                disk.unlink()
                print(f"Durable write recovered from a torn superblock at {case} PASS", flush=True)


def linux_fixture_recovery(image, enrolled, fixture, output, accel):
    """Qualify offline check, interrupted replay, recovery and remount of a Linux ext4 fixture."""
    seed = boot_image(image, enrolled, output, installed_mode=True)
    efi, _root, part = layout(seed).parts
    fixture_bytes = fixture.read_bytes()
    assert len(fixture_bytes) == part.blocks * SECTOR
    options = dict(root=output, graphics=True, graphics_size=(800, 600), ram=1024, accel=accel, debug_exit=False)

    # 1. Offline read-only classification via fsck check on an attached GPT disk,
    #    plus negative control with a mutated immutable field (s_uuid) + valid CRC.
    bad_sb = output / "linux-bad-immutable.ext4"
    bad_bytes = bytearray(fixture_bytes)
    # Journal block 2 holds the superblock in the 3-commit Linux fixture (bmap <8> 2).
    j2_phys = int(debug(fixture, "bmap <8> 2").strip().splitlines()[-1].strip())
    sb_off = j2_phys * 4096 + 1024
    bad_bytes[sb_off + 0x68] ^= 0x01  # mutate s_uuid (immutable)
    crc = 0xFFFFFFFF
    for byte in bad_bytes[sb_off:sb_off + 1020]:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0x82F63B78 if crc & 1 else 0)
    bad_bytes[sb_off + 1020:sb_off + 1024] = crc.to_bytes(4, "little")
    bad_sb.write_bytes(bad_bytes)

    ext_disk = output / "linux-check.img"
    create_image(
        ext_disk,
        uuid4(),
        [
            (LINUX, uuid4(), "LinuxUntouched", fixture),
            (LINUX, uuid4(), "LinuxBadImmutable", bad_sb),
        ],
    )
    ext_sha = hashlib.sha256(ext_disk.read_bytes()).hexdigest()
    check_disk = output / "check-boot.img"
    subprocess.run(["cp", "--reflink=auto", "--sparse=always", seed, check_disk], check=True)
    with Guest(4, "linux-offline-check", system_image=check_disk, extra_options=attach([ext_disk]), **options) as guest:
        guest.wait("init: graphical sign-in ready", timeout=60)
        open_terminal(guest)
        command(guest, "fsck check /dev/vd1p1 >linux-check.txt || true")
        command(guest, "fsck check /dev/vd1p2 >linux-bad.txt || true")
        command(guest, "write linux-check-done yes")
        wait_file(guest, check_disk, output, f"/home/{ALICE[0]}/linux-check-done", b"yes", timeout=30)
        shutdown_clean(guest)
    assert hashlib.sha256(ext_disk.read_bytes()).hexdigest() == ext_sha, "offline fsck check mutated Linux fixture"
    check_data = extract_partition(check_disk, part, output / "check-boot-data.ext4")
    check_out = debug(check_data, f"cat /home/{ALICE[0]}/linux-check.txt")
    bad_out = debug(check_data, f"cat /home/{ALICE[0]}/linux-bad.txt")
    assert "Interrupted write requires native recovery." in check_out, check_out
    assert "in the journal (sequence 227, block 2) (error -5)." in bad_out, bad_out
    ext_disk.unlink()
    check_disk.unlink()
    print("R42E-05 Linux fixture offline pending classification and immutable-field rejection PASS", flush=True)

    # 2. Authorized boot replay with interruption after first home block stable,
    #    followed by resumed recovery and clean remount.
    disk = output / "linux-replay.img"
    subprocess.run(["cp", "--reflink=auto", "--sparse=always", seed, disk], check=True)
    with disk.open("r+b") as raw:
        raw.seek(part.first * SECTOR)
        raw.write(fixture_bytes)

    def set_limine(extra):
        cfg = output / "limine.conf"
        cfg.write_text((output / "limine.conf.base").read_text().rstrip() + extra + "\n")
        boot_configuration.store_text(f"{disk}@@{efi.first * SECTOR}", cfg)

    (output / "limine.conf.base").write_text((output / "limine.conf").read_text())
    set_limine(" m23-test=20")
    with Guest(4, "linux-replay-cut", system_image=disk, **options) as guest:
        guest.wait("M24 replay first home block stable", timeout=30)
    set_limine("")
    assert needs_recovery(disk)
    print("R42E-05 Linux fixture replay interrupted after first home block PASS", flush=True)

    for phase in ("recover", "remount"):
        with Guest(4, f"linux-{phase}", system_image=disk, **options) as guest:
            guest.wait("init: graphical sign-in ready", timeout=60)
            open_terminal(guest)
            shutdown_clean(guest)
        assert not needs_recovery(disk)
        extracted = extract_partition(disk, part, output / f"linux-{phase}.ext4")
        run("e2fsck", "-fn", extracted)
        for index in range(3):
            payload = output / f"linux-{phase}-file-{index}"
            debug(extracted, f"dump /home/{ALICE[0]}/fs011-linux-{index} {payload}")
            assert payload.read_bytes() == bytes([65 + index]) * 4096
        print(f"R42E-05 Linux fixture {phase} byte check and e2fsck PASS", flush=True)
    disk.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--enrolled", type=Path, help="fixture disk with current manual sign-in accounts")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--superblock-cuts", action="store_true",
                        help="cut at either sector of each synchronous superblock update")
    parser.add_argument("--linux-fixture", type=Path,
                        help="qualify offline check, interrupted replay, recovery and remount of a Linux ext4 fixture")
    args = parser.parse_args()
    if (args.superblock_cuts or args.linux_fixture) and not args.enrolled:
        parser.error("--superblock-cuts and --linux-fixture require --enrolled")
    output = args.output.resolve()
    output.mkdir(parents=True)
    if args.linux_fixture:
        linux_fixture_recovery(
            args.image.resolve(), args.enrolled.resolve(), args.linux_fixture.resolve(), output, args.accel
        )
        return
    if args.enrolled:
        qualify = superblock_cuts if args.superblock_cuts else installed_probes
        qualify(args.image.resolve(), args.enrolled.resolve(), output, args.accel)
        return
    windows, full = (output / name for name in ("windows.img", "full.img"))
    for image in (windows, full):
        subprocess.run(["cp", "--reflink=auto", "--sparse=always", args.image, image], check=True)

    shell_probes(windows, output, args.accel)
    part = fill_data(full, output)
    with Guest(4, "full", root=output, system_image=full, graphics=True,
               ram=1024, accel=args.accel, debug_exit=False) as guest:
        ui = Terminals(guest)
        ui.command(A, "/tests/m23_probe Full && echo full-ok", "disk-full", "full-ok")
        command(guest, "shutdown")
        guest.wait("power: services retired and native storage flushed", timeout=30)
    assert not needs_recovery(full)
    run("e2fsck", "-fn", extract_partition(full, part, output / "checked-data.ext4"))
    print("FS006 native write windows, standard streams, disk-full rollback and e2fsck PASS", flush=True)


if __name__ == "__main__":
    main()
