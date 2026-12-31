#!/usr/bin/env python3
"""Drive C and C++ source creation, compilation and execution in Gultall."""

import argparse
import json
from pathlib import Path
import re
import shutil
import statistics
import subprocess

import disk_layout
from m36_launcher import launcher
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m32a_accounts import debugfs, read
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import launch_terminal


HOME = "/home/user"
SCRIPT = """cd /home/user || exit 1
export TMPDIR=/home/user
fetch > m46d-fetch || exit 2
cat /sys/summary > m46d-summary || exit 3
echo 'int main(void) { return 0; }' > conftest.c || exit 4
cat conftest.c > staged.c && cmp conftest.c staged.c || exit 5
"""
BUILD = """echo 'previous output' > conftest || exit 6
clang -v conftest.c -Wl,-v -o conftest && ./conftest || exit 8
echo M46D native configuration probe PASS
clang conftest.c && ./a.out && stat a.out || exit 34
ls a.out > direct-list && ls -l a.out > long-list || exit 35
cat conftest > prior-executable || exit 26
echo 'extern int missing(void); int main(void) { return missing(); }' > unresolved.c || exit 27
clang unresolved.c -o failed-initial && exit 28
clang unresolved.c -o conftest && exit 29
cmp conftest prior-executable && ./conftest || exit 30
clang native_access.c -o native-access && ./native-access && ./native-access || exit 31
echo '#include <stdio.h>' > replacement.c || exit 32
echo 'int main(void) { puts("M46D relink replacement PASS"); }' >> replacement.c || exit 32
clang replacement.c -o conftest && ./conftest || exit 33
echo 'int count = 40; int next(void) { return ++count; }' > lib.c || exit 9
echo '#include <stdio.h>' > check.c || exit 10
echo '#include <errno.h>' >> check.c || exit 10
echo '#include <fcntl.h>' >> check.c || exit 10
echo '#include <sys/stat.h>' >> check.c || exit 10
echo '#include <unistd.h>' >> check.c || exit 10
echo 'extern int count; extern int next(void);' >> check.c || exit 11
echo 'int main(void) {' >> check.c || exit 12
echo '  if (count != 40 || next() != 41 || count != 41) return 1;' >> check.c || exit 13
echo '  int fd = open("native-io", O_RDWR | O_CREAT | O_EXCL, 0600);' >> check.c || exit 14
echo '  struct stat st; char c;' >> check.c || exit 14
echo '  if (fd < 0 || fstat(fd, &st) || (st.st_mode & 0777) != 0600) return 2;' >> check.c || exit 14
echo '  if (write(fd, "a", 1) != 1 || pwrite(fd, "b", 1, 0) != 1) return 3;' >> check.c || exit 14
echo '  if (pread(fd, &c, 1, 0) != 1 || c != "b"[0] || lseek(fd, 0, SEEK_CUR) != 1) return 4;' >> check.c || exit 14
echo '  if (ftruncate(fd, 0) || pread(fd, &c, 1, 0) != 0 || fchmod(fd, 0400)) return 5;' >> check.c || exit 14
echo '  if (close(fd) || access("native-io", R_OK)) return 6;' >> check.c || exit 14
echo '  if (access("native-io", W_OK) != -1 || errno != EACCES || unlink("native-io")) return 7;' >> check.c || exit 14
echo '  puts("M46D C PIE AND SHARED LIBRARY PASS"); return 0; }' >> check.c || exit 14
clang -fPIC -shared lib.c -Wl,-soname,libcount.so -o libcount.so || exit 15
clang check.c -L. -lcount '-Wl,-rpath,$ORIGIN' -o check || exit 17
./check || exit 18
echo '#include <cstdio>' > check.cpp || exit 19
echo '#include <vector>' >> check.cpp || exit 20
echo '#include <stdexcept>' >> check.cpp || exit 20
echo 'int main() { std::vector<int> values{41, 46};' >> check.cpp || exit 21
echo '  if (values.at(1) != 46) return 1;' >> check.cpp || exit 22
echo '  try { (void)values.at(3); return 2; } catch (const std::out_of_range &) {}' >> check.cpp || exit 22
echo '  std::puts("M46D C++ LIBCXX PASS"); return 0; }' >> check.cpp || exit 23
clang++ -std=c++20 check.cpp -o check-cxx && ./check-cxx || exit 24
clang -c absent.c -o absent.o && exit 25
echo 'M46D invalid input rejected'
"""
TOOLS = """cd /home/user || exit 1
export TMPDIR=/home/user
man clang > manual-clang || exit 23
man clang++ > manual-clang++ || exit 23
man ld.lld > manual-ld.lld || exit 23
man llvm-ar > manual-llvm-ar || exit 23
man lua > manual-lua || exit 23
man luac > manual-luac || exit 23
man samu > manual-samu || exit 23
man byacc > manual-byacc || exit 23
man yacc > manual-yacc || exit 23
man re2c > manual-re2c || exit 23
man flex > manual-flex || exit 23
man m4 > manual-m4 || exit 23
man lemon > manual-lemon || exit 23
luac -o check.luac check.lua && lua check.luac || exit 2
echo 'print(6 * 7)' > stdin.lua && echo 42 > lua-expected || exit 24
lua < stdin.lua > lua-file && cmp lua-file lua-expected || exit 25
cat stdin.lua | lua - > lua-pipe && cmp lua-pipe lua-expected || exit 26
luac -p - < stdin.lua || exit 27
echo 'M46D Lua redirected input PASS'
samu -v || exit 3
echo '14 + 4 * 8' > arithmetic.txt || exit 4
echo 46 > expected || exit 5
./parser < arithmetic.txt > re2c-result && cmp re2c-result expected || exit 6
./flex-parser < arithmetic.txt > flex-result && cmp flex-result expected || exit 7
./lemon-parser > lemon-result || exit 8
echo 48 > expected && cmp lemon-result expected || exit 9
echo 'M46D generated parsers PASS'
samu -v > incremental.log 2> incremental.err || exit 10
grep 'nothing to do' incremental.err || exit 11
echo '/* Incremental lexer rebuild. */' >> scan.re || exit 12
samu -v > rebuild.log || exit 13
echo '[1/3] re2c -o scan.c scan.re' > expected-rebuild || exit 17
echo '[2/3] clang -c scan.c -o scan.o' >> expected-rebuild || exit 17
echo '[3/3] clang parser.o scan.o -o parser' >> expected-rebuild || exit 17
cmp rebuild.log expected-rebuild || exit 17
cat rebuild.log
echo 'M46D selective rebuild PASS'
samu -f /usr/share/samurai/rebuild.ninja || exit 18
./samu-rebuilt --version > rebuilt-version && samu --version > installed-version || exit 19
cmp rebuilt-version installed-version || exit 20
./samu-rebuilt -v > self-hosted.log 2> self-hosted.err || exit 21
grep 'nothing to do' self-hosted.err || exit 22
echo 'M46D Samurai self-rebuild PASS'
"""


def terminal_session(guest, disk, out, name, invocation, *lines):
    """Keep stdin on the Terminal seat and capture stdout for exact checks."""
    command(guest, f"{invocation} > ~/{name} && write ~/{name}-done yes", *lines)
    guest.key("ctrl", True, display=1)
    guest.tap("d", display=1)
    guest.key("ctrl", False, display=1)
    snapshot = wait_file(guest, disk, out, f"{HOME}/{name}-done", b"yes")
    output = read(snapshot, f"{HOME}/{name}")
    (out / f"{name}.log").write_bytes(output)
    return output


def check_lua_terminal(guest, disk, out):
    repl = terminal_session(guest, disk, out, "lua-repl", "lua", "6*7x\b", "io.read()", "second")
    assert repl.startswith(b"Lua 5.4.9") and repl.endswith(b"\n> 42\n> second\n> \n"), repl
    script = terminal_session(guest, disk, out, "lua-stdin", "lua -", "print(40+6)")
    assert script == b"46\n", script


def report_benchmark(log):
    rows = re.findall(rb"^RESULT (\d+) (\w+) (\d+) (\d+)$", log, re.MULTILINE)
    assert len(rows) == 28, log
    print("Warm medians in ms          total      spawn")
    for name in ("clang_start", "tiny_obj", "ld_start", "link_dso", "tiny_exe", "run_exe", "medium_obj"):
        samples = [(int(i), int(total), int(spawn)) for i, op, total, spawn in rows if op == name.encode()]
        assert [i for i, _, _ in samples] == list(range(4)), samples
        total, spawn = (statistics.median(row[k] for row in samples[1:]) / 1000 for k in (1, 2))
        print(f"{name:20} {total:12.3f} {spawn:10.3f}")


def stage_script(image, output, shell_only, tools_only, benchmark=False):
    with image.open("rb") as stream:
        layout = disk_layout.read_layout(stream)
    disk_layout.system_partitions(layout)
    if len(layout.parts) != 3:
        raise ValueError("qualification needs the system image with its data partition")
    data = layout.parts[2]
    volume = disk_layout.extract_partition(image, data, output / "data.ext4")
    source = output / "m46d-build.sh"
    bench = "cd /home/user && clang compile_bench.c -o bench && ./bench\n"
    source.write_text(bench if benchmark else TOOLS if tools_only else SCRIPT if shell_only else SCRIPT + BUILD)
    acl = output / "script.acl"
    acl.write_bytes(gultall.acl_value(False, 0o644))
    writable = output / "fixture.acl"
    writable.write_bytes(gultall.acl_value(False, 0o666))
    script = output / "stage.debugfs"
    inputs = {source.name: source}
    if benchmark:
        inputs["compile_bench.c"] = gultall.ROOT / "qualification/m46d/compile_bench.c"
    elif tools_only:
        fixtures = gultall.ROOT / "qualification/developer-tools"
        inputs.update({file.name: file for file in sorted(fixtures.iterdir()) if file.is_file()})
    elif not shell_only:
        inputs["native_access.c"] = gultall.ROOT / "qualification/m46d/native_access.c"
        inputs["gultall.h"] = gultall.ROOT / "payloads/lib/gultall.h"
    script.write_text("".join(f'write "{file}" {HOME}/{name}\n'
                              f'ea_set -f "{acl if file == source else writable}" '
                              f'{HOME}/{name} trusted.gultall.acl\n'
                              for name, file in inputs.items()))
    subprocess.run(["debugfs", "-w", "-f", script, volume], check=True, capture_output=True)
    assert read(volume, f"{HOME}/m46d-build.sh") == source.read_bytes()
    replace_partition(image, data, volume)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.SYSTEM_IMAGE)
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "m46d-qualification")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    checks = parser.add_mutually_exclusive_group()
    checks.add_argument("--shell-only", action="store_true",
                        help="check shell staging and release metadata on a regular image")
    checks.add_argument("--tools-only", action="store_true",
                        help="exercise the developer build and code generation tools")
    checks.add_argument("--benchmark", action="store_true",
                        help="time native compilation and linking on a disposable system image")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / "live.img"
    shutil.copyfile(args.image, disk)
    stage_script(disk, out, args.shell_only, args.tools_only, args.benchmark)

    with Guest(4, "native-clang", root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(800, 600), debug_exit=False) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version", display=0), "Milestone 46d", 181)
        guest.wait("init: automatic login admitted account=1000", timeout=120)
        screen = launcher(guest)
        close_welcome(guest, screen, "welcome")
        launch_terminal(screen)
        command(guest, "shell ~/m46d-build.sh > ~/m46d-log 2> ~/m46d-errors "
                "|| write ~/m46d-failed yes && write ~/m46d-done yes")
        timeout = 60 if args.shell_only else 900 if args.tools_only else 600
        snapshot = wait_file(guest, disk, out, f"{HOME}/m46d-done", b"yes", timeout=timeout)
        log = read(snapshot, f"{HOME}/m46d-log")
        errors = read(snapshot, f"{HOME}/m46d-errors")
        (out / "build.log").write_bytes(log)
        (out / "build-errors.log").write_bytes(errors)
        failed, _ = debugfs(snapshot, f"cat {HOME}/m46d-failed")
        assert not failed, (log, errors)
        if args.benchmark:
            report_benchmark(log)
            return
        if args.tools_only:
            for marker in (b"M46D Lua bytecode PASS", b"M46D Lua redirected input PASS",
                           b"M46D generated parsers PASS",
                           b"M46D selective rebuild PASS", b"M46D Samurai self-rebuild PASS"):
                assert marker in log, (marker, log)
            check_lua_terminal(guest, disk, out)
            print(f"{args.accel}: M46d Lua terminal, developer build and code generation tools PASS")
            return
        assert b"0.46.4" in read(snapshot, f"{HOME}/m46d-fetch")
        assert json.loads(read(snapshot, f"{HOME}/m46d-summary"))["kernel_release"] == "0.46.4"
        assert read(snapshot, f"{HOME}/staged.c") == b"int main(void) { return 0; }\n"
        if not args.shell_only:
            assert b"a.out: file executable bytes=" in log, log
            assert read(snapshot, f"{HOME}/direct-list") == b"a.out\n"
            listing = read(snapshot, f"{HOME}/long-list")
            assert re.fullmatch(rb"-[r-][w-]x[rwx-]{6} +[0-9]+ .+ a\.out\n", listing), listing
            assert b"Target: x86_64-unknown-gultall" in errors, errors
            assert b"--eh-frame-hdr" in errors, errors
            assert errors.count(b"undefined symbol: missing") == 2, errors
            ids = re.findall(rb"^M46D native pid ([1-9][0-9]*)$", log, re.MULTILINE)
            assert len(ids) == 2 and ids[0] != ids[1], log
            home, _ = debugfs(snapshot, f"ls -p {HOME}")
            assert home and b"/failed-initial/" not in home, home
            assert not re.search(rb"\.tmp|/(conftest|unresolved|replacement)-[^/]+\.o/", home), home
            for marker in (b"LLD 22.",
                           b"M46D native configuration probe PASS",
                           b"M46D relink replacement PASS",
                           b"M46D C PIE AND SHARED LIBRARY PASS", b"M46D C++ LIBCXX PASS",
                           b"M46D invalid input rejected"):
                assert marker in log, (marker, log)
    print(f"{args.accel}: M46d shell, release metadata and "
          f"{'source staging' if args.shell_only else 'native C/C++ compilation'} PASS")


if __name__ == "__main__":
    main()
