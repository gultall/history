#!/bin/micropython
import gc
import json
import math
import os
import sys
import time
import mpy_helper

assert sys.platform == "gultall"
assert sys.argv[1:] == ["two words", "48"]
assert os.getenv("M48A_MPY") == "guest"
assert math.sqrt(144) == 12
assert (2 ** 80) >> 76 == 16
assert time.time_ns() > 0

name = "mpy-output.json"
record = mpy_helper.progress(int(sys.argv[2]))
with open(name, "w") as f:
    f.write(json.dumps(record))
    f.flush()
gc.collect()
with open(name, "r") as f:
    assert json.loads(f.read()) == record
assert name in os.listdir(".")
os.remove(name)
try:
    open(name)
except OSError:
    pass
else:
    raise AssertionError("missing file opened")
try:
    bytearray(4 * 1024 * 1024)
except MemoryError:
    print("recovered from MemoryError")
else:
    raise AssertionError("default heap exceeded")
