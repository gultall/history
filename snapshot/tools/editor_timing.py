"""First Editor launch on the installed desktop used for milestone metrics."""

from statistics import median
import time

from m36_launcher import launcher
from qualify_m16 import button, mouse, pixel, read_ppm
from qualify_m19a import region
from qualify_m33 import sign_in
from qualify_m34a import ICONS
from qualify_m36a import close_welcome
from qualify_m39a import EDITOR, editor_origin

POLL_MS = 10


def measure(guest, result, timeout):
    sign_in(guest, "user", "password", 1000, 1)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    y = screen.search("editor", ICONS["editor"])
    screen.move(276, y + 12)
    time.sleep(.25)
    guest.capture("ready", display=1)

    start = result["click_ns"] = time.monotonic_ns()
    mouse(guest, button(True))
    mouse(guest, button(False))
    deadline = start + int(timeout * 1_000_000_000)
    for phase in ("empty", "typed"):
        while time.monotonic_ns() < deadline:
            image = read_ppm(guest.capture(phase, display=1))
            observed = time.monotonic_ns()
            origin = editor_origin(image)
            if origin:
                # First character cell, excluding the insertion caret.
                x, y = origin
                # Older reference images have no tab strip.
                top = 26 if pixel(image, x + 200, y + 30) == EDITOR else 50
                cell = region(image, x + 7, y + top, 8, 15)
                ink = sum(red > 165 for red in cell[::3])
                if (phase == "empty" and ink == 0) or (phase == "typed" and ink >= 6):
                    result[phase + "_ns"] = observed
                    result[phase + "_ms"] = (observed - start) / 1_000_000
                    if phase == "empty":
                        guest.tap("x", display=1, delay=0)
                    break
            time.sleep(POLL_MS / 1000)
        else:
            raise ValueError(f"timed out waiting for {phase} Editor frame")


def compare(reference, candidate):
    def medians(rows):
        return {key: median(row[key] for row in rows) for key in ("empty_ms", "typed_ms")}

    before, after = medians(reference), medians(candidate)
    delta = {key: after[key] - before[key] for key in before}
    return {"reference_median": before, "candidate_median": after, "delta": delta,
            "delta_percent": {key: 100 * delta[key] / before[key] for key in before}}
