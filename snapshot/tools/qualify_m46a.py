#!/usr/bin/env python3
"""Exercise native, hosted, and protected dynamic ELF programs."""

import argparse
import json
from pathlib import Path
import shlex
import subprocess
import time
from uuid import UUID, uuid4

import disk_layout
from gultall import acl_value, kernel_release
from qualify_m11c import Guest
from qualify_m19b import PROMPT
from qualify_m30a import layout
from qualify_m31b import Console, console_text, recovery_copy
from qualify_m32a_accounts import read
from qualify_m33 import sign_in
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_corrections import account_ids
from qualify_m45a_hotplug import insert
from splash_pixels import Splash


def qualify_recovery(image, output, cpus, accel, rdrand, release="46a", production=False):
    output.mkdir(parents=True, exist_ok=True)
    disk = recovery_copy(image, output)

    def cpu_profile(cmd):
        if not rdrand:
            cpu = cmd.index("-cpu") + 1
            cmd[cpu] = cmd[cpu].replace(",+rdrand", "") + ",-rdrand"
        return cmd

    with Guest(cpus, "recovery", root=output, system_image=disk, text_profile=True,
               accel=accel, ram=1024, debug_exit=False, command_transform=cpu_profile) as guest:
        guest.wait("Startup stopped: [R]", timeout=60)
        Splash(guest.capture("recovery-splash")).version_label(f"Milestone {release}")
        guest.tap("r")
        guest.wait("init: starting console recovery shell", timeout=60)
        guest.wait(PROMPT)
        shell = Console(guest)
        expected_release = kernel_release(f"Milestone {release}")
        shell.command("cat /sys/summary", f'"kernel_release":"{expected_release}"')
        shell.command("fetch", expected_release)
        for _ in range(2):
            transcript = shell.command("/tests/m46a_native_spawner",
                                       "M46A overlapping native launches: PASS")
            assert "M46A native PIE stderr: PASS" in transcript, transcript
            shell.status(0)
        shell.command(
            "/tests/m46a_hosted_spawner /tests/m46a_hosted_child "
            "/tests/m46a_hosted_peer /tests/m46a_hosted_missing",
            "M46A hosted descriptors and loader stderr: PASS (overlapping=2)",
        )
        shell.status(0)
        shell.command("/tests/m46a_hosted_tls", "M46A C++ TLS cleanup before join: PASS")
        shell.status(0)
        shell.command("/tests/m46a_introspection", "M46A loader introspection: PASS")
        shell.status(0)
        churn = shell.command("/tests/m46a_tls_churn",
                              "M46A TLS churn and sleeping-thread refresh: PASS")
        if production:
            assert "M46A rtld test hooks: omitted (production ld.so)" in churn, churn
        else:
            assert "M46A rtld allocation rollback: PASS" in churn, churn
            assert "M46A rtld slot-growth rollback: PASS" in churn, churn
        shell.status(0)
        errors_expected = (
            "M46A dependency cycles and loader rollback: PASS (production ld.so)"
            if production else
            "M46A dependency cycles and loader rollback: PASS (tls-windows=2)"
        )
        shell.command("/tests/m46a_loader_errors", errors_expected)
        shell.status(0)
        if not rdrand:
            guest.wait("AT_RANDOM omitted")
        shell.command("which /tests/m46a_native", "/tests/m46a_native")
        shell.status(0)
        shell.command("which /lib/libm46a_native.so")
        shell.status(1)
        # Run /tests/m46a_syscalls last because Guest.wait tracks cumulative USER_FAULTs.
        syscalls = shell.enter(lambda: console_text(guest, "/tests/m46a_syscalls\n"), fault=3)
        assert "M46A direct VM and image ABI: PASS (cpl3-faults=3)" in syscalls, syscalls
        assert guest.text().count("USER_FAULT") == 3, guest.text()[-1000:]
        status_out = shell.enter(lambda: console_text(guest, "echo $?\n"), fault=3)
        assert "\n0\n" in status_out, status_out
        print(f"M{release} dynamic launch passed on {accel}, {cpus} vCPU(s), RDRAND={rdrand}",
              flush=True)


def prepare_installed_and_fat(image, output):
    output.mkdir(parents=True, exist_ok=True)
    table = layout(image)
    efi, root, data = [
        disk_layout.extract_partition(image, part, output / f"{name}.img")
        for part, name in zip(table.parts, ("efi", "root", "data"), strict=True)
    ]
    service = output / "m46a-dynamic-service.jsonc"
    service.write_text(json.dumps({
        "version": 2,
        "scope": "login",
        "start": "login",
        "wait": "once",
        "path": "/tests/m46a_protected",
        "args": ["m46a_protected", "service"],
        "grants": [{"name": "session", "operations": ["lookup"]}],
    }))
    target = output / "graphical-session.jsonc"
    target.write_text(json.dumps({
        "version": 2,
        "scope": "login",
        "members": ["runasd", "desktop", "desktop-shell", "login-actions", "mountd",
                    "m46a-dynamic-service"],
        "ready_after": [{"service": "desktop", "ready": "public-desktop"}],
    }))
    acl_0644 = output / "file-0644.acl"
    acl_0644.write_bytes(acl_value(False, 0o644))
    batch = output / "root.debugfs"
    batch.write_text(
        "rm /gultall.install\n"
        "rm /etc/init/targets/graphical-session.jsonc\n"
        f"write {target} /etc/init/targets/graphical-session.jsonc\n"
        "sif /etc/init/targets/graphical-session.jsonc mode 0100644\n"
        f"ea_set -f {acl_0644} /etc/init/targets/graphical-session.jsonc trusted.gultall.acl\n"
        f"write {service} /etc/init/services/m46a-dynamic-service.jsonc\n"
        "sif /etc/init/services/m46a-dynamic-service.jsonc mode 0100644\n"
        f"ea_set -f {acl_0644} /etc/init/services/m46a-dynamic-service.jsonc trusted.gultall.acl\n"
    )
    subprocess.run(["debugfs", "-w", "-f", batch, root], check=True)
    subprocess.run(["e2fsck", "-fn", root], check=True)

    mountd_cfg = output / "mountd.jsonc"
    mountd_cfg.write_text(json.dumps({"version": 1, "automount": "read-only"}))
    data_batch = output / "data.debugfs"
    data_batch.write_text(
        f"write {mountd_cfg} /etc/mountd.jsonc\n"
        "sif /etc/mountd.jsonc mode 0100644\n"
        f"ea_set -f {acl_0644} /etc/mountd.jsonc trusted.gultall.acl\n"
    )
    subprocess.run(["debugfs", "-w", "-f", data_batch, data], check=True)
    subprocess.run(["e2fsck", "-fn", data], check=True)

    installed = disk_layout.create_image(
        output / "installed.img",
        table.identity,
        [(part.kind, part.identity, part.name, path)
         for part, path in zip(table.parts, (efi, root, data), strict=True)],
    )

    sample = output / "libm46a_fat.so"
    sample.write_bytes(read(root, "/lib/libm46a_native.so"))
    fat_part = output / "fat.part"
    with fat_part.open("wb") as stream:
        stream.truncate(64 << 20)
    subprocess.run(["mkfs.fat", "-F", "32", str(fat_part)], check=True,
                   stdout=subprocess.DEVNULL)
    subprocess.run(["mcopy", "-i", str(fat_part), str(sample), "::/libm46a_fat.so"], check=True)
    fat_disk = disk_layout.create_image(
        output / "fat.img", uuid4(),
        [(UUID("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"), uuid4(), "M46aFAT", fat_part)],
    )
    return installed, fat_disk


def qualify_protected(image, output, cpus, accel):
    disk, fat_disk = prepare_installed_and_fat(image, output)
    home = "/home/user"
    def disable_sata(cmd):
        machine = cmd.index("-machine") + 1
        cmd[machine] += ",sata=off"
        return cmd

    with Guest(cpus, "protected", root=output, graphics=True, system_image=disk,
               accel=accel, ram=1024, debug_exit=False, graphics_size=(800, 600),
               command_transform=disable_sata,
               extra_options=(
                   "-device", "intel-iommu,intremap=off",
                   "-device", "qemu-xhci,id=xhci,addr=14.0,p3=4",
                   "-nic", "none",
               )) as guest:
        sign_in(guest, "user", "password", 1000, 1)
        Desktop(guest).terminal()
        assert "m46a-dynamic-service.jsonc: launch failed errno=-95" in guest.text(), guest.text()

        # Hot-plug read-only FAT32 USB storage (auto-mounted by mountd at /mnt/usb0p1).
        fat_part = insert(guest, fat_disk, "fat")
        fat_mount = f"/mnt/{Path(fat_part).name}"
        guest.wait(f"mountd: mounted {fat_mount} read-only", timeout=30)
        fat_dso = f"{fat_mount}/libm46a_fat.so"

        # Enroll bob so chained user -> bob -> Administrator can verify client.principal mutation checks.
        command(guest, "useradd bob && write ~/bob-added yes", "bobpassword", "bobpassword")
        snapshot = wait_file(guest, disk, output, f"{home}/bob-added", b"yes")
        ids = account_ids(snapshot)

        # Stage relative, poison, and Administrator-owned fixtures.
        command(guest, "mkdir /data/shared/work /data/shared/work/rel /data/shared/poison && "
                "acl set /data/shared/work --owner rwxm --world rxm && "
                "acl set /data/shared/work/rel --owner rwxm --world rxm && "
                "acl set /data/shared/poison --owner rwxm --world rxm && "
                "cp /lib/libm46a_native.so /data/shared/work/rel/libm46a_rel.so && "
                "acl set /data/shared/work/rel/libm46a_rel.so --owner rwxm --world rxm && "
                "cp /lib/libm46a_poison.so /data/shared/poison/libm46a_poison.so && "
                "acl set /data/shared/poison/libm46a_poison.so --owner rwxm --world rxm && "
                "write ~/staged-local yes")
        wait_file(guest, disk, output, f"{home}/staged-local", b"yes")

        admin_setup = (
            "mkdir /data/home/Administrator/rel && "
            "cp /lib/libm46a_native.so /data/home/Administrator/rel/libm46a_rel.so && "
            "acl set /data/home/Administrator/rel/libm46a_rel.so --owner rwxm --world rxm && "
            "acl set /data/etc --owner rwxm --world rxm && "
            "cp /lib/libm46a_native.so /data/etc/libm46a_admin.so && "
            "acl set /data/etc/libm46a_admin.so --owner rwxm --world rxm && "
            'write /data/etc/m46a_protected_script "#!/tests/m46a_protected" && '
            "acl set /data/etc/m46a_protected_script --owner rwxm --world rxm"
        )
        prompts = guest.text().count("init: trusted runas prompt ready")
        command(guest, f"runas Administrator /bin/shell -c {shlex.quote(admin_setup)} "
                "&& write ~/admin-staged yes")
        guest.wait("init: trusted runas prompt ready", count=prompts + 1, timeout=45)
        command(guest, "password")
        wait_file(guest, disk, output, f"{home}/admin-staged", b"yes")

        # Wildcard rule ("*"): AT_SECURE=0, ignores LD_PRELOAD/LD_LIBRARY_PATH, allows relative & user DSO.
        wildcard_cmd = (
            "cd /data/shared/work && "
            "LD_LIBRARY_PATH=/data/shared/poison "
            "LD_PRELOAD=/data/shared/poison/libm46a_poison.so "
            "runas Administrator /tests/m46a_protected wildcard "
            f"./rel/libm46a_rel.so /data/shared/work/rel/libm46a_rel.so {fat_dso} "
            "> ~/wildcard-out 2> ~/wildcard-err && write ~/wildcard-done yes"
        )
        command(guest, wildcard_cmd)
        snapshot = wait_file(guest, disk, output, f"{home}/wildcard-done", b"yes")
        assert read(snapshot, f"{home}/wildcard-out").strip() == b"wildcard:ok", (
            read(snapshot, f"{home}/wildcard-out"))

        # Install exact protected-path policy for chained user -> bob -> Administrator and revalidation.
        policy = json.dumps({"version": 1, "rules": [
            {"identity": str(ids["user"]), "target": str(ids["bob"]),
             "action": "/bin/shell", "authentication": "never"},
            {"identity": str(ids["bob"]), "target": str(ids["Administrator"]),
             "action": "/tests/m46a_protected", "authentication": "never"},
            {"identity": str(ids["bob"]), "target": str(ids["Administrator"]),
             "action": "/data/etc/m46a_protected_script", "authentication": "never"},
            {"identity": str(ids["user"]), "target": str(ids["Administrator"]),
             "action": "/bin/remount-root", "authentication": "never"},
            {"identity": str(ids["user"]), "target": str(ids["Administrator"]),
             "action": "/bin/shell", "authentication": "never"},
            {"identity": str(ids["user"]), "target": str(ids["Administrator"]),
             "action": "/tests/m46a_protected", "authentication": "timeout",
             "timeout_seconds": 300},
        ]}, separators=(",", ":"))
        command(guest, f"write ~/m46a-policy {shlex.quote(policy)} && write ~/policy-written yes")
        wait_file(guest, disk, output, f"{home}/policy-written", b"yes")
        command(guest, "administrator set-policy ~/m46a-policy && write ~/policy-set yes",
                "password")
        wait_file(guest, disk, output, f"{home}/policy-set", b"yes")

        # Create a Bob-owned, Alice-unwritable DSO under /data/shared/bob_dir.
        bob_setup = (
            "mkdir /data/shared/bob_dir && "
            "acl set /data/shared/bob_dir --owner rwxm --world rxm && "
            "cp /lib/libm46a_native.so /data/shared/bob_dir/libm46a_bob.so && "
            "acl set /data/shared/bob_dir/libm46a_bob.so --owner rwxm --world rxm"
        )
        command(guest, f"runas bob /bin/shell -c {shlex.quote(bob_setup)} && write ~/bob-staged yes")
        wait_file(guest, disk, output, f"{home}/bob-staged", b"yes")

        # Chained user -> bob -> Administrator exact protected-path dynamic PIE + descendant check.
        chained = (
            "cd /data/shared/work && "
            "LD_LIBRARY_PATH=/data/shared/poison "
            "LD_PRELOAD=/data/shared/poison/libm46a_poison.so "
            "runas Administrator /tests/m46a_protected protected "
            "./rel/libm46a_rel.so /data/shared/bob_dir/libm46a_bob.so "
            f"{fat_dso} /data/etc/libm46a_admin.so"
        )
        command(guest, f"runas bob /bin/shell -c {shlex.quote(chained)} "
                "> ~/protected-out && write ~/protected-done yes")
        snapshot = wait_file(guest, disk, output, f"{home}/protected-done", b"yes")
        assert read(snapshot, f"{home}/protected-out").strip() == b"protected:ok", (
            read(snapshot, f"{home}/protected-out"))

        # Chained user -> bob -> Administrator exact protected-path dynamic script interpreter.
        chained_script = (
            "cd /data/shared/work && "
            "runas Administrator /data/etc/m46a_protected_script script"
        )
        command(guest, f"runas bob /bin/shell -c {shlex.quote(chained_script)} "
                "> ~/script-out && write ~/script-done yes")
        snapshot = wait_file(guest, disk, output, f"{home}/script-done", b"yes")
        assert read(snapshot, f"{home}/script-out").strip() == b"script:ok", (
            read(snapshot, f"{home}/script-out"))

        # PT_INTERP (/lib/ld.so) witness revalidation across atomic replacement during prompt.
        prep_ldso = (
            "cp /lib/ld.so /lib/ld.so.next && "
            "acl set /lib/ld.so.next --owner rwxm --world rxm"
        )
        prompts = guest.text().count("init: trusted runas prompt ready")
        command(guest, "runas Administrator /bin/remount-root && "
                f"runas Administrator /bin/shell -c {shlex.quote(prep_ldso)} && "
                "write ~/ldso-ready yes")
        guest.wait("init: trusted runas prompt ready", count=prompts + 1, timeout=45)
        command(guest, "password")
        guest.wait("ext4: system root remounted read-write", timeout=30)
        wait_file(guest, disk, output, f"{home}/ldso-ready", b"yes")

        prompts = guest.text().count("init: trusted runas prompt ready")
        command(guest, "runas Administrator /bin/shell -c "
                "'sleep 12 && mv /lib/ld.so.next /lib/ld.so && write /data/shared/ldso-moved yes' &")
        command(guest, "runas --forget && runas Administrator /tests/m46a_protected script "
                "> ~/reval-stale 2> ~/reval-err || write ~/reval-denied yes")
        guest.wait("init: trusted runas prompt ready", count=prompts + 1, timeout=45)
        wait_file(guest, disk, output, "/shared/ldso-moved", b"yes", timeout=30)
        command(guest, "password")
        snapshot = wait_file(guest, disk, output, f"{home}/reval-denied", b"yes")
        assert read(snapshot, f"{home}/reval-stale") == b"", read(snapshot, f"{home}/reval-stale")

        prompts = guest.text().count("init: trusted runas prompt ready")
        command(guest, "runas --forget && runas Administrator /tests/m46a_protected script "
                "> ~/reval-fresh && write ~/reval-fresh-done yes")
        guest.wait("init: trusted runas prompt ready", count=prompts + 1, timeout=45)
        command(guest, "password")
        snapshot = wait_file(guest, disk, output, f"{home}/reval-fresh-done", b"yes")
        assert read(snapshot, f"{home}/reval-fresh").strip() == b"script:ok", (
            read(snapshot, f"{home}/reval-fresh"))
    print(f"M46a protected service refusal, wildcard/exact/chained runas, and ld.so revalidation "
          f"passed on {accel}, {cpus} vCPU(s)", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--cpus", type=int, default=4)
    parser.add_argument("--accel", choices=("tcg", "kvm"), default="kvm")
    parser.add_argument("--no-rdrand", action="store_true")
    parser.add_argument("--release", choices=("46a", "46b", "46c", "46d"), default="46a")
    parser.add_argument("--recovery-only", action="store_true")
    parser.add_argument("--production", action="store_true")
    args = parser.parse_args()
    output = args.output.resolve()
    qualify_recovery(args.image.resolve(), output, args.cpus, args.accel,
                     not args.no_rdrand, args.release, args.production)
    if not args.recovery_only and not args.no_rdrand:
        qualify_protected(args.image.resolve(), output / "protected", args.cpus, args.accel)


if __name__ == "__main__":
    main()
