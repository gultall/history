"""Exercise PDF Viewer against the bundled guide in a disposable live guest."""
import argparse
import io
import json
import subprocess
from PIL import Image, ImageStat, ImageChops
from pathlib import Path
import shutil
import time

from m36_launcher import launcher, launch_program
import disk_layout
from gultall import ROOT, acl_value
from qualify_m30a import layout
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel, button, mouse
from qualify_m32a_accounts import read
from qualify_m34a import opaque_points, replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import Manager, wait_dialog
from qualify_m39b import active_application, click, enter, locate, open_path

SIZE = (640, 480)


def finish_pdf(pdf, offsets):
    xref = pdf.tell()
    size = len(offsets) + 1
    pdf.write(f"xref\n0 {size}\n0000000000 65535 f \n".encode())
    for off in offsets:
        pdf.write(f"{off:010d} 00000 n \n".encode())
    pdf.write(f"trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())


def small_document(path, contents, damaged_neighbor=False):
    with path.open("wb") as pdf:
        pdf.write(b"%PDF-1.7\n")
        offsets = []
        pages = (b"<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >>" if damaged_neighbor
                 else b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>")
        objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            pages,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 60] /Resources << >> "
            b"/Contents [" + contents + b"] >>",
            b"<< /Length 4 >>\nstream\nq Q\nendstream",
            b"<< /Filter /FlateDecode /Length 8 >>\nstream\nbad data\nendstream",
        ]
        if damaged_neighbor:
            objects.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 60] "
                           b"/Resources << >> /Contents [5 0 R] >>")
        for body in objects:
            offsets.append(pdf.tell())
            pdf.write(f"{len(offsets)} 0 obj\n".encode() + body + b"\nendobj\n")
        finish_pdf(pdf, offsets)


def large_document(path):
    """A valid 65 MiB sparse PDF with a 9000 × 11250 point page."""
    with path.open("wb") as pdf:
        pdf.write(b"%PDF-1.7\n")
        offsets = []

        def obj(body):
            offsets.append(pdf.tell())
            pdf.write(f"{len(offsets)} 0 obj\n".encode() + body + b"\nendobj\n")

        obj(b"<< /Type /Catalog /Pages 2 0 R >>")
        obj(b"<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >>")
        obj(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9000 11250] "
            b"/Resources << >> /Contents 4 0 R >>")
        # Green band across the center, red above, blue below.
        content = (b"1 0 0 rg 0 5625 9000 5625 re f\n"
                   b"0 0 1 rg 0 0 9000 5625 re f\n"
                   b"0 1 0 rg 0 5600 9000 50 re f\n")
        obj(f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"endstream")
        # Unused stream keeps the logical file large without filling the USB image.
        offsets.append(pdf.tell())
        size = 65 * 1024 * 1024
        pdf.write(f"5 0 obj\n<< /Length {size} >>\nstream\n".encode())
        pdf.seek(size, 1)
        pdf.write(b"\nendstream\nendobj\n")
        # A wide blank page tests centering and the previous page's trailing edge.
        obj(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 800 200] /Resources << >> >>")
        finish_pdf(pdf, offsets)


def seed_large(disk, out):
    part = layout(disk).parts[2]
    volume = out / "large.ext4"
    disk_layout.extract_partition(disk, part, volume)
    large_document(out / "large.pdf")
    (out / "read.acl").write_bytes(acl_value(False, 0o644))
    small_document(out / "single.pdf", b"5 0 R")
    small_document(out / "mixed.pdf", b"4 0 R 5 0 R")
    small_document(out / "tiny.pdf", b"4 0 R")
    small_document(out / "neighbor.pdf", b"4 0 R", damaged_neighbor=True)
    names = ("large", "single", "mixed", "tiny", "neighbor")
    commands = ""
    for name in names:
        commands += (f"write {name}.pdf /{name}.pdf\n"
                     f"ea_set -f read.acl /{name}.pdf trusted.gultall.acl\n"
                     f"stat /{name}.pdf\n")
    result = subprocess.run(["debugfs", "-w", "-f", "-", volume], input=commands,
                            cwd=out, check=True, capture_output=True, text=True)
    for name in names:
        assert f"Size: {(out / (name + '.pdf')).stat().st_size}" in result.stdout, result
    replace_partition(disk, part, volume)


def exercise(guest, out):
    guest.wait("BOOT 1: kernel entry", timeout=60)
    label_pixels(guest.capture("version", display=0), "Milestone 47b", 181)
    guest.wait("init: automatic login admitted account=1000", timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, "welcome")
    row = screen.search("file manager", opaque_points(ROOT / "config/icons/file-manager.png"))
    screen.click(270, row + 12)
    manager = Manager(screen, launch=False)
    manager.go("/usr/share/documents", 1)
    manager.double(0)
    screen.move(20, 510)
    parent = active_application(screen, SIZE, "viewer")
    x, y = parent
    references = {}
    for page in range(1, 4):
        raw = subprocess.check_output(["pdftoppm", "-r", "144", "-f", str(page),
                                       "-singlefile", ROOT / "config/pdf-guide.pdf"])
        references[page] = Image.open(io.BytesIO(raw)).resize((310, 388), Image.Resampling.BOX)
        references[page].save(out / f"reference-{page}.png")

    def crop(im):
        return Image.frombytes("RGB", im[:2], im[2]).crop((x+165, y+63, x+475, y+451))

    def check(page, name):
        def error(im):
            return max(ImageStat.Stat(ImageChops.difference(crop(im), references[page])).mean)
        im = screen.see(name, lambda im: error(im) < 7)
        print(f"{name} page {page}, maximum channel mean error {error(im):.2f}", flush=True)
        return crop(im)

    def wheel(direction, count=1):
        screen.move(x + 310, y + 270)
        for _ in range(count):
            mouse(guest, button(True, "wheel-" + direction), button(False, "wheel-" + direction),
                  display=screen.display)
            time.sleep(.025)
        screen.move(20, 510)

    def actual():
        screen.chord("alt", "v")
        # Disabled zoom rows may be skipped during keyboard navigation.
        screen.click(x + 260, y + 136)
        screen.move(20, 510)

    def reader(im):
        return (pixel(im, x+20, y+68) == bytes.fromhex("0e715f") and
                pixel(im, x+620, y+68) == bytes.fromhex("0e715f"))

    def step_check(label, original):
        # Compare actual translated page pixels. For 388 visible pixels
        # Xreader moves 53.197 per wheel notch and 38.8 per arrow press.
        for key, distance in (("wheel", 53), ("arrow", 39)):
            move = wheel if key == "wheel" else screen.key
            move("down")
            time.sleep(.35)
            screen.see(label + "-" + key, lambda im:
                       crop(im).crop((0, 0, 310, 388-distance)) ==
                       original.crop((0, distance, 310, 388)))
            move("up")
            time.sleep(.35)
            screen.see(label + "-" + key + "-back", lambda im: crop(im) == original)

    first = screen.see("reader-first", reader)
    step_check("reader", crop(first))
    wheel("down", 8)
    time.sleep(.55)
    # At a 426 pixel offset, the gap follows row 359 of the viewport.
    screen.see("continuous", lambda im: pixel(im, x+300, y+426)==bytes.fromhex("171b24")
               and pixel(im, x+300, y+436)!=bytes.fromhex("171b24"))
    screen.click(x+570, y+40)
    check(1, "first")
    screen.key("down")
    time.sleep(.4)
    check(2, "page-arrow-down")
    screen.key("up")
    time.sleep(.4)
    check(1, "page-arrow-up")
    wheel("down")
    time.sleep(.4)
    check(2, "wheel-forward")
    wheel("up")
    time.sleep(.4)
    check(1, "wheel-back")
    wheel("down", 2)
    time.sleep(.65)
    check(3, "wheel-burst")
    screen.key("home")
    check(1, "wheel-home")
    screen.chord("alt", "v")
    screen.key("ret")
    screen.see("reader-menu", reader)
    screen.chord("alt", "v")
    screen.key("down")
    screen.key("ret")
    check(1, "page-menu")
    screen.key("pgdn")
    check(2, "page-next")
    screen.click(x+58, y+40)
    time.sleep(.4)
    enlarged = crop(screen.see("zoom-in", lambda im: pixel(im, x+140, y+120) != bytes.fromhex("171b24")))
    screen.click(x+22, y+40)
    screen.see("zoom-out", lambda im: crop(im) != enlarged)
    screen.click(x+570, y+40)
    # Manual 65% is close to fit. Wait for the exact fitted left edge.
    screen.see("fit-edge", lambda im: pixel(im, x+164, y+66) == bytes.fromhex("171b24") and
               pixel(im, x+165, y+66) == bytes.fromhex("245e9c"))
    check(2, "toolbar-fit")
    screen.chord("ctrl", "g")
    screen.key("3")
    screen.key("ret")
    check(3, "jump")
    screen.key("pgup")
    check(2, "previous")
    screen.key("pgdn")
    fit = check(3, "next")
    actual()
    zoom = crop(screen.see("zoom", lambda im: crop(im) != fit))
    screen.key("down")
    screen.see("scroll", lambda im: crop(im) != zoom)
    screen.click(x+570, y+40)
    check(3, "fit")
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "bad-picker", "/usr/share/welcome/tips.txt")
    wait_dialog(screen, parent, SIZE, (448, 134), "reported")
    screen.key("ret")
    check(3, "retained")
    screen.key("home")
    check(1, "usable")
    screen.chord("alt", "f4")
    time.sleep(.5)
    row = screen.search("terminal", opaque_points(ROOT / "config/icons/terminal.png"), "terminal-row")
    screen.click(270, row + 12)
    active_application(screen, (512, 312), "terminal")
    time.sleep(.5)
    command(guest, "cd ~ && fetch > release && cat /sys/summary > summary")
    command(guest, "head -n 2 /usr/share/documents/Guide.pdf > damaged.pdf")
    command(guest, "cp /usr/share/documents/Guide.pdf denied.pdf")
    command(guest, "acl set denied.pdf --owner m --world none && write ready yes")
    snapshot = wait_file(guest, out / "live.img", out, "/home/user/ready", b"yes")
    assert b"0.47.2" in read(snapshot, "/home/user/release")
    assert json.loads(read(snapshot, "/home/user/summary"))["kernel_release"] == "0.47.2"
    assert read(snapshot, "/home/user/damaged.pdf").startswith(b"%PDF-")
    screen.chord("alt", "f4")
    time.sleep(.5)
    launch_program(screen, opaque_points(ROOT / "config/icons/pdf-viewer.png"), "pdf-in-programs")
    parent = wait_dialog(screen, (0, 0), (800, 556), SIZE, "program")
    x, y = parent
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "guide-picker", "/usr/share/documents/Guide.pdf")
    screen.move(20, 510)
    screen.see("reader-reopened", reader)
    screen.click(x+570, y+40)
    check(1, "opened")
    for name in ("damaged", "denied"):
        screen.chord("ctrl", "o")
        path = "/home/user/" + name + ".pdf"
        if name == "damaged":
            open_path(screen, parent, SIZE, "damaged-picker", path)
            wait_dialog(screen, parent, SIZE, (448, 134), "damaged-reported")
            screen.key("ret")
        else:
            # Permission checks happen in the picker too. Its embedded
            # selection error leaves the picker open for another choice.
            picker = locate(screen, parent, SIZE, "denied-picker")
            click(screen, picker, 200, 310)
            enter(screen, path)
            px, py = picker
            screen.see("denied-reported", lambda im:
                       pixel(im, px + 305, py + 128) == bytes.fromhex("3169bb")
                       and pixel(im, px + 120, py + 179) == bytes.fromhex("d84d57"))
            screen.key("ret")
            screen.key("esc")
        screen.move(20, 510)
        check(1, name + "-preserved")
        screen.key("pgdn")
        check(2, name + "-usable")
        screen.key("home")
        check(1, name + "-home")
    for name in ("single", "mixed"):
        screen.key("pgdn")
        check(2, name + "-before")
        screen.chord("ctrl", "o")
        open_path(screen, parent, SIZE, name + "-picker", f"/data/{name}.pdf")
        wait_dialog(screen, parent, SIZE, (448, 134), name + "-reported")
        screen.key("ret")
        screen.move(20, 510)
        check(2, name + "-preserved")
        screen.key("pgup")
        check(1, name + "-usable")
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "large-picker", "/data/large.pdf")
    screen.move(20, 510)
    red, green, blue = (bytes.fromhex(c) for c in ("ff0000", "00ff00", "0000ff"))

    def at(im, dx, dy):
        return pixel(im, x + 320 + dx, y + 257 + dy)

    def fitted(im):
        return (at(im, 0, -120) == red and at(im, 0, 120) == blue
                and at(im, -240, -120) != red)

    def zoom_limit(name, plus, matches):
        # Try the unavailable direction from both the toolbar and View.
        screen.click(x + (58 if plus else 22), y + 40)
        screen.move(20, 510)
        time.sleep(.4)
        screen.see(name + "-toolbar", matches)
        screen.chord("alt", "v")
        row = 86 if plus else 111

        def disabled(im):
            menu = Image.frombytes("RGB", im[:2], im[2])
            def brightness(center):
                return menu.crop((x+230, y+center-9, x+280, y+center+9)).getextrema()[0][1]
            return brightness(row) < 160 and brightness(197 - row) > 180

        screen.see(name + "-disabled", disabled)
        screen.click(x + 260, y + row)
        screen.key("esc")
        screen.move(20, 510)
        time.sleep(.4)
        screen.see(name + "-menu", matches)

    screen.see("large-fit", fitted)
    zoom_limit("large", False, fitted)
    actual()
    full = screen.see("large-actual", lambda im:
               at(im, -240, -120) == red and at(im, 0, 0) == green)
    step_check("actual", crop(full))
    screen.click(x + 570, y + 40)
    screen.see("large-restored", fitted)
    wheel("down")
    time.sleep(.6)
    screen.see("landscape", lambda im:
               at(im, 0, -120) == bytes.fromhex("171b24") and at(im, 240, 0) == bytes.fromhex("ffffff")
               and at(im, 0, 90) == bytes.fromhex("171b24"))
    wheel("up")
    time.sleep(.6)
    screen.see("portrait", fitted)
    print("65 MiB PDF, 405 MP at 144 dpi, fit, actual size and scrolling passed.")
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "tiny-picker", "/data/tiny.pdf")
    screen.move(20, 510)

    def tiny_fit(im):
        return at(im, 140, 175) == bytes.fromhex("ffffff") and at(im, 170, 0) == bytes.fromhex("171b24")

    screen.see("tiny-fit", tiny_fit)
    zoom_limit("tiny", True, tiny_fit)
    screen.click(x + 22, y + 40)
    screen.see("tiny-smaller", lambda im:
               at(im, 90, 110) == bytes.fromhex("ffffff") and at(im, 110, 0) == bytes.fromhex("171b24"))
    print("Toolbar and View menu zoom limits passed at both extremes.")
    # A failed speculative render stays silent. Only navigating to
    # the broken second page should raise an error.
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "neighbor-picker", "/data/neighbor.pdf")
    screen.move(20, 510)
    screen.see("neighbor-open", tiny_fit)
    time.sleep(.5)
    white = bytes.fromhex("ffffff")
    screen.see("neighbor-idle", lambda im: tiny_fit(im) and at(im, 0, 0) == white)
    screen.key("pgdn")
    wait_dialog(screen, parent, SIZE, (448, 134), "neighbor-reported")
    screen.key("ret")
    screen.see("neighbor-preserved", lambda im: tiny_fit(im) and at(im, 0, 0) == white)
    # A new document must never reuse the previous one's prefetched frames.
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "again-picker", "/usr/share/documents/Guide.pdf")
    screen.move(20, 510)
    check(1, "again-open")
    for i in range(3):
        screen.key("pgdn")
        check(2, f"again-next-{i}")
        screen.key("pgup")
        check(1, f"again-previous-{i}")
    screen.key("pgdn")
    check(2, "same-file-before")
    screen.chord("ctrl", "o")
    open_path(screen, parent, SIZE, "same-file-picker", "/usr/share/documents/Guide.pdf")
    screen.move(20, 510)
    check(1, "same-file-reopened")
    screen.key("pgdn")
    check(2, "same-file-usable")
    print("Damaged neighbor, replacement, repeat turns and reopen passed.")
    assert "USER_FAULT" not in guest.text()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / "live.img"
    shutil.copyfile(args.image, disk)
    seed_large(disk, out)
    with Guest(4, "viewer", root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(800, 600), debug_exit=False) as guest:
        exercise(guest, out)


if __name__ == "__main__":
    main()
