"""Regression checks for rejection of incomplete/contradictory guest transcripts."""
import unittest
from unittest.mock import patch
from pathlib import Path
from uuid import uuid4
from gultall import REQUIRED, validate_guest, boot_config, interactive_display, c_payload, command, set_limine_timeout
from prepare_m44c_trials import POWER_ENTRIES, boot_menu


class PayloadTests(unittest.TestCase):
    @patch("gultall.call")
    def test_standalone_c_probe_uses_existing_stage(self, call):
        c_payload("m25b_probe", "m25b_probe")
        self.assertEqual([invocation.args[0][0] for invocation in call.call_args_list],
                         ["clang", "ld.lld"])

    @patch.dict("os.environ", {"GULTALL_M23_DISK": "00:07.0"}, clear=True)
    def test_fixture_boot_and_accessory_use_separate_ports(self):
        disk, root, data = uuid4(), uuid4(), uuid4()
        settings = boot_config(volumes=(disk, root, data, "same"), fixture=True)
        self.assertTrue(settings.startswith("timeout: 0\n"))
        self.assertIn(f"system-gpt-id={disk} system-partuuid={root}", settings)
        self.assertIn("fixture-root=00:0a.0", settings)
        self.assertIn("m23-disk=00:07.0", settings)
        self.assertNotIn("data-partuuid=", settings)
        args = command(2, 512, "stdio", fixture_image=Path("fixture.img"), ext4_image=Path("accessory.img"))
        self.assertTrue(any("snapshot=on" in arg and arg.endswith("/fixture.img") for arg in args))
        self.assertTrue(any("drive=fixture,addr=0a.0" in arg for arg in args))
        self.assertTrue(any("addr=07.0" in arg for arg in args))


class DisplayTests(unittest.TestCase):
    @patch("gultall.subprocess.check_output", return_value="Available display backend types:\ngtk\nsdl\n")
    def test_wayland_graphics_prefers_native_sdl(self, backends):
        env = {"WAYLAND_DISPLAY": "wayland-0", "DISPLAY": ":0"}
        self.assertEqual(interactive_display(True, "auto", env), "sdl")
        self.assertEqual(env["SDL_VIDEODRIVER"], "wayland")
        backends.assert_called_once_with(["qemu-system-x86_64", "-display", "help"], text=True)

    @patch("gultall.subprocess.check_output", return_value="Available display backend types:\ngtk\n")
    def test_wayland_can_fall_back_to_xwayland_gtk(self, _backends):
        env = {"WAYLAND_DISPLAY": "wayland-0", "DISPLAY": ":0"}
        self.assertEqual(interactive_display(True, "auto", env), "gtk,show-tabs=on")
        self.assertEqual(env["GDK_BACKEND"], "x11")

    @patch("gultall.subprocess.check_output")
    def test_x11_text_and_explicit_gtk_do_not_probe(self, backends):
        self.assertEqual(interactive_display(True, "auto", {"DISPLAY": ":0"}), "gtk,show-tabs=on")
        self.assertEqual(interactive_display(False, "auto", {"WAYLAND_DISPLAY": "wayland-0"}), "gtk")
        env = {"WAYLAND_DISPLAY": "wayland-0", "GDK_BACKEND": "x11"}
        self.assertEqual(interactive_display(True, "gtk", env), "gtk,show-tabs=on")
        self.assertEqual(env["GDK_BACKEND"], "x11")
        backends.assert_not_called()


def transcript(cpus=1):
    lines = [f"CPUS discovered={cpus} online={cpus}"]
    lines += [f"TEST {case} PASS" for case in REQUIRED]
    lines += [f"USER label={label} id={i+1} cpu=0 cpl=3 cr3=0x{i+1}000" for i, label in enumerate("ABC")]
    lines += [f"SURVIVOR_PROGRESS label={label} id={i+10} after_faults=8" for i, label in enumerate("ABC")]
    lines += [f"CPU_RESULT cpu={i} ticks=10 switches=5 idle=3 sleep_wakes=3" for i in range(cpus)]
    if cpus > 1:
        lines += ["PARALLEL_DONE workers=2 progress0=100000000 progress1=100000000"]
    return "\n".join(lines + ["TEST real-exhaustion PASS", "M0_GUEST_PASS"])


class EvidenceTests(unittest.TestCase):
    @patch.dict("os.environ", {}, clear=True)
    def test_power_menu_retains_boot_device_and_defaults_to_active_usb(self):
        volumes = (uuid4(), uuid4(), uuid4(), "same")
        original = boot_config(firmware_desktop=True, volumes=volumes)
        base = next(line for line in original.splitlines() if "cmdline:" in line)
        configured = boot_menu(original, POWER_ENTRIES, 12)
        self.assertTrue(configured.startswith("timeout: 12\n"))
        titles = [line for line in configured.splitlines() if line.startswith("/")]
        cmdlines = [line for line in configured.splitlines() if "cmdline:" in line]
        self.assertEqual(titles[:2], [
            "/Power saving (USB port active)", "/Recovery (kernel defaults)",
        ])
        self.assertEqual(cmdlines, [
            f"{base} {options}" if options else base
            for _, options in POWER_ENTRIES
        ])
        for _, options in POWER_ENTRIES:
            names = [option.split("=")[0] for option in options.split()]
            self.assertEqual(len(names), len(set(names)))

    def test_usb_diagnostics_keep_loader_visible_and_four_level_paging(self):
        self.assertTrue(boot_config(True).startswith("timeout: 1\n"))
        self.assertIn("verbose: yes\n", boot_config(True))
        self.assertIn("interface_branding: Gultall hardware boot\n", boot_config(True))
        self.assertIn("paging_mode: 4level\n", boot_config(True))
        self.assertIn("timeout: 0\n", boot_config(False))

    @patch.dict("os.environ", {}, clear=True)
    def test_system_image_has_interruptible_one_second_menu(self):
        volumes = (uuid4(), uuid4(), uuid4(), "same")
        self.assertTrue(boot_config(volumes=volumes).startswith("timeout: 1\n"))
        self.assertTrue(boot_config(diagnostics=True, volumes=volumes).startswith("timeout: 1\n"))

    def test_override_timeout_in_current_and_archived_configs(self):
        for old in (0, 1, 5):
            with self.subTest(old=old):
                self.assertEqual(set_limine_timeout(f"timeout: {old}\n\n/Gultall\n", 0),
                                 "timeout: 0\n\n/Gultall\n")
        with self.assertRaises(ValueError):
            set_limine_timeout("/Gultall\n", 0)

    def test_trackpad_diagnostic_boot_profiles(self):
        default = boot_config(True)
        desktop = boot_config(True, firmware_desktop=True)
        diagnostic = boot_config(True, trackpad_diagnostics=True)
        self.assertNotIn("trackpad-diagnostics", default)
        self.assertLess(desktop.index("firmware-desktop"), desktop.index("trackpad-diagnostics"))
        self.assertLess(diagnostic.index("trackpad-diagnostics"), diagnostic.index("firmware-desktop"))

    def test_complete_transcript(self):
        self.assertEqual(len(validate_guest(transcript(), 1, 128)["users"]), 3)

    def test_reject_incomplete_evidence(self):
        for token in ["TEST firmware-mapping PASS", "M0_GUEST_PASS", "TEST kernel-preemption PASS", "TEST real-exhaustion PASS", "cpl=3", "CPU_RESULT", "SURVIVOR_PROGRESS"]:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_guest(transcript().replace(token, "missing"), 1, 128)

    def test_reject_contradictions(self):
        for text, cpus in [(transcript()+"\nFATAL", 1), (transcript(), 2), (transcript().replace("0x2000", "0x1000"), 1)]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                validate_guest(text, cpus, 128)

    def test_parallel_requires_guest_progress(self):
        with self.assertRaises(ValueError):
            validate_guest(transcript(2).replace("PARALLEL_DONE", "missing"), 2, 128)

class VmEvidenceTests(unittest.TestCase):
    def test_missing_and_incomplete_vm_evidence_is_rejected(self):
        from gultall import validate_vm_guest
        tokens = ["VM_TEST mechanisms PASS", "VM_TEST rollback PASS existing=false",
                  "VM_TEST rollback PASS existing=true", "VM_TEST faults PASS",
                  "VM_TEST reaper-preempt PASS", "VM_TEST sparse-rollback PASS", "VM_TEST reaper-races PASS", "VM_TEST independent-vm PASS", "VM_TEST stress PASS", "VM_TEST pressure-recovery PASS",
                  "VM_TEST cross-process-reuse PASS", "VM_TEST churn-overlap PASS",
                  "VM_TEST operation-preemption PASS", "VM_TEST ownership PASS",
                  "VM_TEST shared surface PASS", "VM_TEST surface ABI PASS",
                  "VM_TEST shared surface SMP PASS"]
        text = "\n".join(tokens + ["VM_PARALLEL_DONE progress=192 migrations=10 timer_preempt=2 allocation_failures=3 baseline=100"])
        validate_vm_guest(text, 4)
        for token in tokens + ["VM_PARALLEL_DONE"]:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_vm_guest(text.replace(token, "missing"), 4)
        for before, after in [("progress=192", "progress=191"), ("migrations=10", "migrations=0"),
                              ("timer_preempt=2", "timer_preempt=0"), ("allocation_failures=3", "allocation_failures=0")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                validate_vm_guest(text.replace(before, after), 4)


class DemandEvidenceTests(unittest.TestCase):
    def test_reject_missing_and_contradictory_demand_evidence(self):
        from gultall import DEMAND_REQUIRED, validate_demand_guest
        text = "\n".join(DEMAND_REQUIRED + [
            "DEMAND_TEST smp PASS workers=4 faults=640 timers=3 migrations=8 independent=1 state-preserved=1 baseline=100",
            "DEMAND_TEST exhaustion PASS zero-free=1 process-local=1 survivor=1 reclaimed=1 baseline=100"])
        validate_demand_guest(text, 4)
        for token in DEMAND_REQUIRED + ["DEMAND_TEST smp PASS"]:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_demand_guest(text.replace(token, "missing"), 4)
        for before, after in [("faults=640", "faults=639"), ("timers=3", "timers=0"),
                              ("migrations=8", "migrations=0"), ("independent=1", "independent=0"),
                              ("workers=4", "workers=3"), ("reclaimed=1 baseline=100", "reclaimed=1 baseline=99")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                validate_demand_guest(text.replace(before, after), 4)
        with self.assertRaises(ValueError):
            validate_demand_guest(text + "\nFATAL", 4)

    def test_normal_demo_requires_payload_success_and_quiet_faults(self):
        from gultall import validate_demand_demo
        text = "\n".join([
            "VM: reserve/allocate, zero/read/write, release PASS; ordinary allocation failure=-12",
            "DEMAND: reserved 1 TiB; touching 256 sparse pages",
            "DEMAND: verified 256 pages; sparse release PASS"])
        validate_demand_demo(text)
        for invalid in [text.replace("sparse release PASS", "sparse release missing"),
                        text + "\nUSER_FAULT",
                        text + "\nDEMAND base=0x802000 faults=1 resident=1 bytes=4096"]:
            with self.subTest(transcript=invalid), self.assertRaises(ValueError):
                validate_demand_demo(invalid)


class CommitEvidenceTests(unittest.TestCase):
    def test_reject_missing_and_inconsistent_commit_and_reclaim_evidence(self):
        from gultall import COMMIT_PRESSURE, validate_commit_guest
        text = "\n".join([COMMIT_PRESSURE,
            "COMMIT_TEST accounting PASS smp=1 rollback=1 release=1 retirement=1",
            "TEST boot-snapshot PASS rollback-sites=1",
            "TEST boot-handoff PASS delayed-aps=3 poisoned=1",
            "BOOT_RECLAIM pages=10 bytes=40960 online=4 loader-references=0"])
        validate_commit_guest(text, 4)
        for before, after in [("accounting=1", "accounting=0"),
                              ("preserved=1", "preserved=0"),
                              ("boot-snapshot PASS", "boot-snapshot FAIL"),
                              ("delayed-aps=3", "delayed-aps=0"),
                              ("poisoned=1", "poisoned=0"),
                              ("pages=10", "pages=0"), ("bytes=40960", "bytes=4096"),
                              ("online=4", "online=1"),
                              ("loader-references=0", "loader-references=1")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                validate_commit_guest(text.replace(before, after), 4)
        with self.assertRaises(ValueError):
            validate_commit_guest(text + "\nFATAL", 4)

    def test_commit_demo_requires_preserved_data_and_failure(self):
        from gultall import COMMIT_DEMO, validate_commit_demo
        validate_commit_demo(COMMIT_DEMO)
        for text in ["", COMMIT_DEMO.replace("failure=-12", "failure=0"),
                     COMMIT_DEMO + "\nVM demonstration FAIL", COMMIT_DEMO + "\nFATAL"]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                validate_commit_demo(text)


class ThreadEvidenceTests(unittest.TestCase):
    def test_reject_missing_and_contradictory_thread_evidence(self):
        from gultall import THREAD_REQUIRED, MUTEX_DEMO, validate_threads_guest
        text = "\n".join([MUTEX_DEMO, "PAYLOAD C PASS", "PAYLOAD Rust PASS", "M6_TEST parking PASS pending=1 blocked=8"] +
                         [token + (" fifo-grants=8 contention=8" if "userspace PASS" in token else "") +
                          " baseline=100" for token in THREAD_REQUIRED])
        validate_threads_guest(text)
        for token in THREAD_REQUIRED + [MUTEX_DEMO, "PAYLOAD C PASS", "PAYLOAD Rust PASS", "M6_TEST parking PASS"]:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_threads_guest(text.replace(token, "missing"))
        for before, after in [("pending=1", "pending=0"), ("blocked=8", "blocked=0"),
                              ("counter=800", "counter=799"), ("fifo-grants=8", "fifo-grants=0")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                validate_threads_guest(text.replace(before, after))
        with self.assertRaises(ValueError):
            validate_threads_guest(text.replace("baseline=100", "baseline=99", 1))
        with self.assertRaises(ValueError):
            validate_threads_guest(text + "\nFATAL")


class SemaphoreEvidenceTests(unittest.TestCase):
    def test_reject_missing_or_contradictory_semaphore_evidence(self):
        from gultall import SEMAPHORE_DEMO, validate_semaphores_guest
        tokens = [SEMAPHORE_DEMO,
                  "M7_TEST userspace PASS fifo=1 close-wait=1 overflow=1 rights=1 rollback=2 spurious=1 grants=8 baseline=100",
                  *[f"M7_TEST cancellation PASS mode={m} zero-free=1 acquire-release=1 baseline=100" for m in [7, 8, 9]]]
        text = "\n".join(tokens)
        validate_semaphores_guest(text)
        for token in tokens:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_semaphores_guest(text.replace(token, "missing"))
        for before, after in [("grants=8", "grants=7"), ("fifo=1", "fifo=0"),
                              ("zero-free=1", "zero-free=0"), ("sum=500500", "sum=500499")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                validate_semaphores_guest(text.replace(before, after))
        with self.assertRaises(ValueError):
            validate_semaphores_guest(text.replace("baseline=100", "baseline=99", 1))
        with self.assertRaises(ValueError):
            validate_semaphores_guest(text + "\nFATAL")

class IpcEvidenceTests(unittest.TestCase):
    def test_incomplete_ipc_evidence_is_rejected(self):
        from gultall import validate_ipc_guest
        rows = ["M8A_TEST allocation PASS", "M8A_TEST abi PASS", "M8A_TEST teardown PASS", "M8A_TEST binding PASS",
                *[f"M8A_TEST reservation PASS slots={slots} stage={stage}" for slots in [1, 2] for stage in [1, 2, 3]],
              "M8A_TEST reservation PASS slots=2 stage=6", "M8A_TEST reservation PASS slots=2 stage=7"]
        rows += [
            'M8A_TEST descriptor PASS boundary=1 absent=1 zero-free=1 preserved=1 c=1 rust=1',
            'M8A_TEST receiver-fifo PASS registered=2 served=2 exact=1',
            *[f'M11B_TEST nested-wait PASS lock={lock} cancel={cancel} fifo=1 zero-free=1 exact=1'
              for lock in ['vm', 'graph'] for cancel in [0, 1]],
            'M8A_TEST peer-death PASS last-receiver=1 sender-epipe=1 unrelated=1 foreign-handle=1',
            'M8A_TEST wait-cancel PASS mode=1 parking=0 publications=0 zero-free=1 exact=1',
            'M8A_TEST wait-cancel PASS mode=1 parking=1 publications=1 zero-free=1 exact=1',
            'M8A_TEST wait-cancel PASS mode=4 parking=0 publications=0 zero-free=1 exact=1',
            'M8A_TEST wait-cancel PASS mode=4 parking=1 publications=1 zero-free=1 exact=1',
        ]
        validate_ipc_guest("\n".join(rows))
        for index in range(len(rows)):
            with self.subTest(index=index), self.assertRaises(ValueError):
                validate_ipc_guest("\n".join(rows[:index] + rows[index+1:]))


class SharedSyncEvidenceTests(unittest.TestCase):
    def test_require_complete_shared_sync_and_smp_retirement_evidence(self):
        from gultall import SHARED_SYNC_REQUIRED, SHARED_SYNC_SMP_REQUIRED, validate_shared_sync_guest
        text = "\n".join(SHARED_SYNC_REQUIRED + SHARED_SYNC_SMP_REQUIRED)
        validate_shared_sync_guest(text, 4)
        for token in SHARED_SYNC_REQUIRED + SHARED_SYNC_SMP_REQUIRED:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_shared_sync_guest(text.replace(token, "missing"), 4)
        validate_shared_sync_guest("\n".join(SHARED_SYNC_REQUIRED), 1)
        with self.assertRaises(ValueError):
            validate_shared_sync_guest(text + "\nFATAL", 1)


class AttachmentEvidenceTests(unittest.TestCase):
    def test_require_complete_attachment_transaction_and_race_evidence(self):
        from gultall import ATTACH_REQUIRED, validate_attachments_guest
        text = "\n".join(ATTACH_REQUIRED)
        validate_attachments_guest(text)
        for token in ATTACH_REQUIRED:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_attachments_guest(text.replace(token, "missing"))
        for bad in ["FATAL", "FAIL"]:
            with self.assertRaises(ValueError):
                validate_attachments_guest(text + "\n" + bad)


class IpcStorageEvidenceTests(unittest.TestCase):
    def test_reject_missing_savings_cleanup_or_concurrency(self):
        from gultall import IPC_STORAGE_CONCURRENCY, validate_ipc_storage_guest
        populations = "M9D_TEST populations PASS count=32 endpoint-frames=71 batch-frames=5 name-frames=34 alignment=1 exact=1"
        text = populations + "\n" + IPC_STORAGE_CONCURRENCY
        validate_ipc_storage_guest(text)
        for bad in [populations, IPC_STORAGE_CONCURRENCY,
                    text.replace("endpoint-frames=71", "endpoint-frames=224"),
                    text.replace("batch-frames=5", "batch-frames=96"),
                    text.replace("name-frames=34", "name-frames=96"),
                    text.replace("exact=1", "exact=0"),
                    text.replace("alignment=1", "alignment=0"),
                    text + "\nFATAL"]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate_ipc_storage_guest(bad)

    def test_allocation_sweep_counts_may_change_but_must_be_positive(self):
        from gultall import ATTACH_REQUIRED, validate_attachments_guest
        text = "\n".join(ATTACH_REQUIRED)
        validate_attachments_guest(text.replace("send-sites=6", "send-sites=17"))
        with self.assertRaises(ValueError):
            validate_attachments_guest(text.replace("send-sites=6", "send-sites=0"))


class VfsEvidenceTests(unittest.TestCase):
    def test_reject_missing_or_contradictory_filesystem_evidence(self):
        from gultall import VFS_REQUIRED, validate_vfs_guest
        text = "\n".join(VFS_REQUIRED)
        validate_vfs_guest(text)
        for token in VFS_REQUIRED:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_vfs_guest(text.replace(token, "missing"))
        for bad in ["FATAL", "FAIL"]:
            with self.assertRaises(ValueError):
                validate_vfs_guest(text + "\n" + bad)


class UserspaceFilesystemEvidence(unittest.TestCase):
    def test_required_markers_and_contradictions(self):
        from gultall import FILESYSTEM_REQUIRED, validate_filesystem_guest
        transcript = "\n".join(FILESYSTEM_REQUIRED)
        validate_filesystem_guest(transcript)
        for token in FILESYSTEM_REQUIRED:
            with self.assertRaises(ValueError):
                validate_filesystem_guest(transcript.replace(token, "missing"))
        for bad in ["FATAL", "M9C Rust FAIL", "VM demonstration FAIL"]:
            with self.assertRaises(ValueError):
                validate_filesystem_guest(transcript + "\n" + bad)

    def test_demo_requires_both_languages(self):
        from gultall import FILESYSTEM_DEMO, validate_filesystem_guest
        validate_filesystem_guest("\n".join(FILESYSTEM_DEMO), demo=True)
        for token in FILESYSTEM_DEMO:
            with self.assertRaises(ValueError):
                validate_filesystem_guest(token, demo=True)


class ExecutableEvidenceTests(unittest.TestCase):
    def test_loader_evidence_is_required(self):
        from gultall import EXECUTABLE_REQUIRED, validate_executable_guest
        rollback = "M10_TEST allocation rollback PASS sites=42 exact=1 unpublished=1"
        valid = "\n".join(EXECUTABLE_REQUIRED + [rollback])
        validate_executable_guest(valid)
        for token in EXECUTABLE_REQUIRED + [rollback]:
            with self.subTest(token=token), self.assertRaises(ValueError):
                validate_executable_guest(valid.replace(token, "missing"))
        with self.assertRaises(ValueError):
            validate_executable_guest(valid.replace("sites=42", "sites=0"))


class DeviceEvidenceTests(unittest.TestCase):
    def test_device_evidence_requires_transactions_and_registration(self):
        from gultall import DEVICE_REQUIRED, validate_device_guest
        registration="M11A_TEST registration PASS failure-sites=6 publication=1 frames=1 slabs=1"
        text="\n".join(DEVICE_REQUIRED+[registration])
        validate_device_guest(text)
        for token in DEVICE_REQUIRED+[registration]:
            with self.subTest(token=token):
                with self.assertRaises(ValueError):
                    validate_device_guest(text.replace(token,"missing"))
                with self.assertRaises(ValueError):
                    validate_device_guest(text+"\n"+token)
        for suffix in ["FATAL", "M11A_TEST races FAIL"]:
            with self.assertRaises(ValueError):
                validate_device_guest(text+"\n"+suffix)
        with self.assertRaises(ValueError):
            validate_device_guest(text.replace("failure-sites=6","failure-sites=0"))
        # The full suite validates intentional fault counts in its own checker.
        validate_device_guest(text+"\nUSER_FAULT")
        with self.assertRaises(ValueError):
            validate_device_guest(text+"\nUSER_FAULT",focused=True)


class SystemStagingPermissionsTests(unittest.TestCase):
    def test_executable_zero_pages_have_backing_for_demand_paging(self):
        import re
        import subprocess
        import tempfile
        from gultall import build_ext4

        with tempfile.TemporaryDirectory() as raw:
            work = Path(raw)
            tree = work / "root"
            tree.mkdir()
            binary = tree / "tool"
            binary.write_bytes(b"ELF" + bytes(8192) + b"end")
            binary.chmod(0o755)
            image = work / "system.ext4"
            build_ext4(tree, image, 16)
            def inspect(command):
                return subprocess.check_output(["debugfs", "-R", command, image])

            sectors = int(re.search(rb"Blockcount:\s*(\d+)", inspect("stat /tool"))[1])
            self.assertGreaterEqual(sectors * 512, binary.stat().st_size)
            self.assertEqual(inspect("cat /tool"), binary.read_bytes())

    def test_directory_modes_archives_and_acls_independent_of_umask(self):
        import os
        import stat
        import tarfile
        import tempfile
        from pathlib import Path
        from gultall import acl_value, release_archive, set_directory_modes, stage_system_tree

        archives = {}
        original = os.umask(0o022)
        try:
            for mask in (0o000, 0o022, 0o077):
                os.umask(mask)
                with tempfile.TemporaryDirectory() as raw:
                    root = Path(raw)
                    src = root / "src.txt"
                    src.write_text("v\n", encoding="ascii")
                    tree = root / "sys"
                    stage_system_tree(
                        tree,
                        {"/etc/version.jsonc": src, "/bin/sh": src, "/usr/libexec/probe": src},
                        frozenset({"/bin/sh", "/usr/libexec/probe"}),
                    )
                    for rel in ("", "etc", "etc/init", "etc/init/services", "bin", "usr", "usr/libexec"):
                        target = tree / rel if rel else tree
                        mode = stat.S_IMODE(target.lstat().st_mode)
                        self.assertEqual(mode, 0o755, f"umask {mask:04o} path /{rel}")
                        acl = acl_value(True, mode)
                        # Owner rights 0x0f (rwx+meta), Everyone rights 0x0d (rx+meta, no write).
                        self.assertEqual(acl[20], 0x0F)
                        self.assertEqual(acl[21], 0x0D)

                    archive = root / "gultall.install"
                    release_archive(tree, archive)
                    archives[mask] = archive.read_bytes()
                    with tarfile.open(archive, "r") as tf:
                        modes = {m.name: m.mode for m in tf.getmembers() if m.isdir()}
                    self.assertEqual(modes["etc"], 0o755)
                    self.assertEqual(modes["bin"], 0o755)
                    self.assertEqual(modes["usr/libexec"], 0o755)

                    data_tree = root / "data"
                    for d in ("home/user/etc", "local/bin", "state", "lost+found", "shared"):
                        (data_tree / d).mkdir(parents=True, exist_ok=True)
                    (data_tree / ".trash").mkdir(mode=0o700)
                    set_directory_modes(data_tree, {
                        "home/user": 0o700,
                        "home/user/etc": 0o700,
                        "lost+found": 0o700,
                        "state": 0o700,
                        "shared": 0o777,
                        ".trash": 0o1777,
                    })
                    self.assertEqual(stat.S_IMODE(data_tree.lstat().st_mode), 0o755)
                    self.assertEqual(stat.S_IMODE((data_tree / "home").lstat().st_mode), 0o755)
                    self.assertEqual(stat.S_IMODE((data_tree / "home/user").lstat().st_mode), 0o700)
                    self.assertEqual(stat.S_IMODE((data_tree / "home/user/etc").lstat().st_mode), 0o700)
                    self.assertEqual(stat.S_IMODE((data_tree / "state").lstat().st_mode), 0o700)
                    self.assertEqual(stat.S_IMODE((data_tree / "lost+found").lstat().st_mode), 0o700)
                    self.assertEqual(stat.S_IMODE((data_tree / "shared").lstat().st_mode), 0o777)
                    self.assertEqual(stat.S_IMODE((data_tree / ".trash").lstat().st_mode), 0o1777)
        finally:
            os.umask(original)

        self.assertEqual(archives[0o000], archives[0o022])
        self.assertEqual(archives[0o022], archives[0o077])


class SbaseAttributionTests(unittest.TestCase):
    def test_shipped_sbase_source_headers_are_covered_by_packaged_notices(self):
        import re
        from gultall import HOSTED_TOOLS, ROOT
        sbase_root = ROOT / "vendor/sbase"
        notice_text = (
            (sbase_root / "LICENSE").read_text(encoding="utf-8")
            + "\n"
            + (sbase_root / "NOTICE").read_text(encoding="utf-8")
        )
        shipped = set()
        for tool in ("sed", "expr"):
            for source in HOSTED_TOOLS[tool]:
                shipped.add(ROOT / source)
        for header in sbase_root.rglob("*.h"):
            shipped.add(header)
        pattern = re.compile(r"\bCopyright\b|\(c\)\s*\d{4}")
        matched = 0
        for path in sorted(shipped):
            text = path.read_text(encoding="utf-8")
            for line in text.splitlines():
                stripped = line.lstrip("/* \t").rstrip("*/ \t")
                if pattern.search(stripped):
                    matched += 1
                    self.assertIn(stripped, notice_text, f"missing notice from {path.relative_to(ROOT)}")
        self.assertGreaterEqual(matched, 8)
        gultall_src = (ROOT / "tools/gultall.py").read_text(encoding="utf-8")
        self.assertIn("/usr/share/licenses/sbase/NOTICE", gultall_src)
