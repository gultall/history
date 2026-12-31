#!/usr/bin/env python3
"""Focused M11a guest run. Guest code owns every record and assertion."""
import argparse
import json
import hashlib
import os
import subprocess
import time
import gultall


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=[1, 4], default=4)
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument('--ram', type=int, default=128, help='guest memory in MiB')
    args = parser.parse_args()
    if not args.no_build:
        gultall.build(qualification=True, device_only=True)
    directory = gultall.BUILD / "m11a"
    directory.mkdir(exist_ok=True)
    log = directory / f"cpu{args.cpus}.log"
    command = gultall.command(args.cpus, args.ram, f"file:{log}")
    started = time.monotonic()
    status = {"command":command,"cpus":args.cpus,"ram_mib":args.ram,"status":"failed",
              "source_commit":subprocess.check_output(["git","rev-parse","HEAD"],cwd=gultall.ROOT,text=True).strip(),
              "source_dirty":bool(subprocess.check_output(["git","status","--porcelain"],cwd=gultall.ROOT,text=True)),
              "host_tools": gultall.host_tool_versions(),
              "sha256":{str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [gultall.FIRMWARE,gultall.BUILD/"gultall-fixture.img",gultall.ROOT/"target/x86_64-unknown-none/release/gultall"]}}
    try:
        with (directory/f"cpu{args.cpus}.stderr").open("wb") as stderr:
            proc = subprocess.run(command, cwd=gultall.ROOT, stdout=stderr, stderr=stderr, timeout=90, env={**os.environ, "TMPDIR":str(gultall.BUILD)})
        status["returncode"] = proc.returncode
        if proc.returncode != 33:
            raise ValueError(f"unexpected QEMU exit: {proc.returncode}")
        gultall.validate_device_guest(log.read_text(errors="replace"), focused=True)
        status["status"] = "passed"
    except (ValueError, subprocess.TimeoutExpired) as error:
        status["error"] = str(error)
    status["elapsed_seconds"] = time.monotonic()-started
    (directory/f"cpu{args.cpus}.json").write_text(json.dumps(status,indent=2)+"\n")
    print(json.dumps(status,indent=2))
    if status["status"] != "passed":
        raise SystemExit(1)

if __name__ == "__main__":
    main()
