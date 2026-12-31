#!/usr/bin/env python3
"""Derive auditable phase, benchmark and observation statistics from M42b trials."""

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
from statistics import median

from profile_m42b import BOOT, NS_PER_MS, stats, write_json


def union(intervals):
    end = total = 0
    for left, right in sorted(intervals):
        if right > max(left, end):
            total += right - max(left, end)
            end = right
    return total


def boot(row, serial):
    absolute = row["boot_ns"]
    elapsed = {}
    keys = iter(BOOT)
    previous = next(keys)
    elapsed[previous] = absolute[previous] / NS_PER_MS
    for label in keys:
        elapsed[label] = (absolute[label] - absolute[previous]) / NS_PER_MS
        previous = label
    guest = {}
    block = {}
    for label, clock, counts, duration, parked in re.findall(
        r"M42B KERNEL (\S+) (\d+) block_ops=(\[[^\]]+\]) block_ns=(\[[^\]]+\])(?: park_ns=(\d+))?", serial
    ):
        guest[label] = int(clock)
        block[label] = {"operations": json.loads(counts), "ns": json.loads(duration),
                        "park_ns": int(parked) if parked else None}
    return {"host_milestone_ms": elapsed, "guest_checkpoint_ns": guest, "guest_block_totals": block}


def kernel_trace(text):
    users, faults = [], []
    for line in text.splitlines():
        if "M42B USER " in line:
            sequence, pid, label, start, end, *parked = line.split("M42B USER ", 1)[1].split()
            wait, cpu = (list(map(int, parked)) + [None, None])[:2]
            users.append((int(sequence), int(pid), label, int(start), int(end), wait, cpu))
        if "M42B FAULT " in line:
            sequence, pid, tid, code, success, start, end = line.split("M42B FAULT ", 1)[1].split()
            faults.append((int(sequence), int(pid), int(tid), int(code), success, int(start), int(end)))
    return users, faults


def loss(records):
    numbers = {row[0] for row in records}
    return {"retained": len(numbers), "missing_through_last": max(numbers, default=-1) + 1 - len(numbers),
            "duplicate_sequence_numbers": len(records) - len(numbers)}


def launch_trace(serial, text):
    users, faults = kernel_trace(text)
    launches = []
    for app, *numbers in re.findall(
        r"M42B SPAWN (\w+) (\d+) (\d+) (\d+) (\d+) (\d+)", serial
    ):
        pid, spawn, load, loaded, publish = map(int, numbers)

        def prior(label, boundary):
            return max((end for _, _, event, _, end, _, _ in users if event == label and end <= boundary),
                       default=None)

        def event(label, after=0, *, scoped=True):
            return min(((start, end) for _, owner, name, start, end, _, _ in users
                        if name == label and end >= after and (not scoped or owner == pid)),
                       default=None)

        row = {
            "app": app, "pid": pid, "spawn_prepare_ns": load - spawn,
            "executable_load_ns": loaded - load, "spawn_finalize_ns": publish - loaded,
        }
        if app == "greeter":
            for label in ["greeter-worker", "greeter-font", "greeter-first-paint", "greeter-input-ready"]:
                row[label] = event(label)
            launches.append(row)
            continue
        dispatch = prior("menu-dispatch", spawn)
        pointer = prior("pointer-release", dispatch or spawn)
        descriptor = event("menu-descriptor", dispatch or 0, scoped=False)
        worker = event(f"{app}-worker", publish)
        resources = event(f"{app}-resources", publish)
        draw = event(f"{app}-draw", publish)
        app_publish = event(f"{app}-publish", draw[1] if draw else publish)
        present = event(f"compositor-{app}", draw[1] if draw else publish, scoped=False)
        probe = event(f"{app}-input", present[1] if present else publish)
        # Exclude the next trial's compositor input by taking the latest probe
        # delivery whose recorded endpoint precedes this process's input.
        receipt = max(((start, end) for _, _, label, start, end, _, _ in users
                       if label == "probe-key" and probe and end <= probe[1]), default=None)
        response_draw = event(f"{app}-draw", probe[1]) if probe else None
        response_present = (event(f"compositor-{app}", response_draw[1], scoped=False)
                            if response_draw else None)
        cutoff = present[1] if present else (draw or (publish, publish))[1]
        phase_faults = [(max(publish, start), min(end, cutoff))
                        for _, owner, _, _, ok, start, end in faults
                        if owner == pid and ok == "true" and start < cutoff and end > publish]
        row["resources_detail"] = {
            label: event(f"editor-{label}", publish)
            for label in ("ui-font", "emoji", "font-settings", "regular-font", "style-fonts")
        } if app == "editor" else {}
        if app == "editor":
            preview_font_opens = [
                {"start_ns": start, "end_ns": end, "device_park_total_ns": wait,
                 "cpu_samples_total": cpu}
                for _, owner, label, start, end, wait, cpu in users
                if owner == pid and label == "editor-preview-style-font" and start >= publish
            ]
            if preview_font_opens:
                row["editor_preview_font_opens"] = preview_font_opens
        row["device_park_by_event_ns"] = {
            label: wait for _, owner, label, _, end, wait, _ in reversed(users)
            if owner == pid and wait is not None and end <= cutoff
        }
        row["cpu_samples_by_event"] = {
            label: cpu for _, owner, label, _, end, _, cpu in reversed(users)
            if owner == pid and cpu is not None and end <= cutoff
        }
        row.update({
            "pointer_to_dispatch_ns": dispatch - pointer if dispatch and pointer else None,
            "dispatch_to_spawn_ns": spawn - dispatch if dispatch else None,
            "unaccounted_publish_to_worker_ns": worker[0] - publish if worker else None,
            "startup_fault_count": len(phase_faults),
            "startup_fault_union_ns": union(phase_faults),
            "first_frame_gaps": {
                "publish_to_worker_ns": worker[0] - publish if worker else None,
                "worker_to_resources_ns": resources[0] - worker[1] if worker and resources else None,
                "resources_to_draw_ns": draw[0] - resources[1] if resources and draw else None,
                "draw_to_output_ns": present[0] - draw[1] if present and draw else None,
            },
            "menu_descriptor": descriptor, "app_worker": worker, "app_resources": resources,
            "app_draw": draw, "app_publish": app_publish, "compositor_frame": present,
            "input_receipt": receipt, "input": probe, "input_draw": response_draw,
            "response_frame": response_present,
        })
        launches.append(row)
    return {"loss": {"user": loss(users), "fault": loss(faults)},
            "oldest_boot_event_retained": "BOOT 1: kernel entry" in text,
            "processes": launches}


def witness_times(row):
    results = {}
    for label, item in row.get("launch", {}).items():
        results[label] = {
            "click_qmp_ms": (item.get("activation_ack_ns", item["activation_ns"])
                             - item["activation_ns"]) / NS_PER_MS,
        }
        for phase, key in [("frame", "activation_ns"), ("response", "input_request_ns")]:
            samples = item[f"{phase}_samples"]
            results[label][phase] = {
                "total_ms": (samples[-1][1] - item[key]) / NS_PER_MS,
                "capture_ms": stats([(read - request) / NS_PER_MS for request, read, _, _ in samples]),
                "inspect_ms": stats([(checked - read) / NS_PER_MS for _, read, checked, _ in samples]),
                "last_negative_through_witness_ms": (
                    (samples[-1][1] - samples[-2][0]) / NS_PER_MS if len(samples) > 1 else None
                ),
            }
    return results


def workloads(directory, row):
    output = {}
    io_path = directory / "io.txt"
    if io_path.exists():
        groups, device, fsync = defaultdict(list), {}, {}
        for line in io_path.read_text().splitlines():
            parts = line.split()
            if parts[0] == "FSYNC":
                _, size, order, duration = parts
                fsync[f"{size}_{order}"] = int(duration)
            if parts[0] in ("IO", "DEVICE"):
                phase, size, order, *values = parts[1:]
                name = f"{phase}_{size}_{order}"
                if parts[0] == "IO":
                    groups[name].append(int(values[1]))
                else:
                    device[name] = list(map(int, values))
        output["io"] = {
            name: {"operations": len(samples), "latency_ns": stats(samples),
                   "MiB_s": int(name.split("_")[1]) * len(samples) * 1e9 / sum(samples) / (1024**2),
                   "device_delta": device.get(name)}
            for name, samples in sorted(groups.items())
        }
        if fsync:
            output["io_fsync_ns"] = fsync
        for suite in ("io", "memory"):
            counters = row.get(f"{suite}_block")
            if counters:
                def node(records):
                    return next((device["stats"] for device in records if device.get("device") == "system"), {})
                before, after = map(node, (counters["before"], counters["after"]))
                output[f"{suite}_qemu"] = {key: after[key] - before[key]
                    for key in ("rd_operations", "wr_operations", "flush_operations",
                                "rd_total_time_ns", "wr_total_time_ns", "flush_total_time_ns")
                    if key in before and key in after}

    memory_path = directory / "memory.txt"
    if memory_path.exists():
        groups, reclaim = defaultdict(list), defaultdict(list)
        for line in memory_path.read_text().splitlines():
            parts = line.split()
            if parts[0] == "MEM":
                mode, size, n, _, _, *durations = parts[1:]
                groups[f"{mode}_{size}_{n}"].append([int(x) for x in durations])
            if parts[0] == "RECLAIM":
                mode, size, n, _, before, resident, after = parts[1:]
                reclaim[f"{mode}_{size}_{n}"].append((int(before), int(resident), int(after)))
        output["memory"] = {
            name: {**{phase: stats(list(values)) for phase, values in
                      zip(("setup_ns", "first_touch_ns", "second_touch_ns", "release_ns"), zip(*samples))},
                   "available_memory_bytes": reclaim[name]}
            for name, samples in sorted(groups.items())
        }
    return output


def heap(serial):
    cases, parallel = [], defaultdict(list)
    for line in serial.splitlines():
        if "M42B HEAP sample " in line:
            phase, worker, batch, alloc, free = map(int, line.split("M42B HEAP sample ", 1)[1].split())
            parallel[phase].append({"worker": worker, "count": batch, "allocate_ns": alloc,
                                    "release_ns": free})
        if "M42B HEAP case " in line:
            values = list(map(int, line.split("M42B HEAP case ", 1)[1].split()))
            keys = ("phase", "size", "workers", "count", "allocate_ns", "release_ns", "free_before",
                    "free_after", "frame_count", "frame_pop_ns", "frame_zero_ns")
            cases.append(dict(zip(keys, values, strict=True)))
    for item in cases:
        if item["workers"] > 1:
            item["secondary_samples"] = parallel[item["phase"]]
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", nargs="+", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    report = {}
    for run in args.run:
        trials = {}
        for timing in sorted(run.glob("*/timing.json")):
            directory = timing.parent
            row = json.loads(timing.read_text())
            serial = (directory / "serial.log").read_text(errors="replace")
            item = trials[directory.name] = {"error": row.get("error")}
            if row.get("error"):
                continue
            item["boot"] = boot(row, serial)
            item["observation"] = witness_times(row)
            klog = directory / "klog.txt"
            if klog.exists():
                item["trace"] = launch_trace(serial, klog.read_text())
            item.update(workloads(directory, row))
            kernel = heap(serial)
            if kernel:
                item["kernel_heap"] = kernel
        report[str(run)] = trials
    if args.output:
        write_json(args.output, report)
    else:
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
