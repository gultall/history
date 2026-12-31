"""Run against a system image built with GULTALL_M32A_KEYBOARD_TESTS=1."""

import argparse
from pathlib import Path
import re
import time

from qualify_m11c import Guest
from qualify_m31b import Console, recovery_copy


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    disk = recovery_copy(args.system, args.output)
    with Guest(2, "burst", root=args.output, ps2_only=True,
               system_image=disk, accel=args.accel, ram=1024, debug_exit=False) as guest:
        guest.wait("init: starting console recovery shell", timeout=90)
        guest.wait(":/ $ ")
        guest.key("shift", True)
        for count, key in enumerate(["f10", "f11"] * 4, 1):
            guest.tap(key)
            guest.wait("I8042 keyboard resynchronized:", count=count, timeout=10)
        # Shift remained physically down across capture loss. Its stale state
        # must not capitalize the next command, even before its break code.
        Console(guest).command("echo recovered", "\nrecovered\n")
        guest.key("shift", False)
        log = guest.text()
        assert "I8042 keyboard disconnected" not in log
        markers = re.findall(r"I8042 keyboard loss: .*?marker: (\d+)", log)
        assert list(map(int, markers)) == [0, 255] * 4, markers
        # A slow guest may need additional probes after command timeouts.
        # Every probe consumes a backoff step, including those retries.
        delays = re.findall(r"I8042 keyboard (?:loss|retry): .*?delay_ms=(\d+)", log)
        assert list(map(int, delays)) == [0, 25, 50, 100, 200, 400] + [800] * (len(delays) - 6), delays
        # After a quiet second a new loss starts immediately. Corrupt the
        # echo itself and verify the second probe completes in the same gap.
        time.sleep(1.2)
        guest.tap("f9")
        guest.wait("I8042 keyboard resynchronized:", count=9, timeout=10)
        tail = guest.text()[len(log):]
        assert re.search(r"keyboard loss: .*delay_ms=0", tail), tail
        assert re.search(r"recovery capture failed: .*command=0xee .*marker: 255", tail), tail
        assert re.search(r"keyboard retry: .*attempt=2 timeouts=0 delay_ms=25", tail), tail
        Console(guest).command("echo retried", "\nretried\n")
        assert "I8042 keyboard disconnected" not in guest.text()
    print("PS/2 burst, held Shift, backoff reset and interrupted recovery passed")


if __name__ == "__main__":
    main()
