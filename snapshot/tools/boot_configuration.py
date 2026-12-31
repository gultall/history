"""Read native ESP configuration and adapt historical fixture option edits."""
import json
import re
from pathlib import Path
import subprocess
import tempfile

from command_metadata import load_json

FILE = '::/gultall.jsonc'
PREVIOUS_FILE = '::/limine.conf'


def from_text(config, *, diagnostics=False):
    """Convert the historical fixture entry syntax into the native schema."""
    timeout = int(re.search(r"^timeout:\s*(\d+)$", config, re.MULTILINE)[1])
    entries = []
    for title, settings in re.findall(r"^/([^\n]+)\n((?:[ ]+[^\n]*\n)*)", config, re.MULTILINE):
        fields = dict(line.strip().split(": ", 1) for line in settings.splitlines() if line.strip())
        width, height, _ = map(int, fields.get("resolution", "1920x1080x32").split("x"))
        kernel = fields.get("path", "boot():/gultall").removeprefix("boot():/")
        entries.append({"title": title, "kernel": "\\" + kernel,
                        "options": fields.get("cmdline", ""), "width": width, "height": height})
    if not entries:
        raise ValueError("boot configuration has no entries")
    if diagnostics:
        settings = entries[0]
        for title, flag in (("Gultall boot details", "boot-details"),
                            ("Gultall without ACPI SCI", "m44-no-sci"),
                            ("Gultall without panel control", "m44-no-panel")):
            entries.append({**settings, "title": title, "options": f"{settings['options']} {flag}".strip()})
    return {"version": 1, "default": 0, "timeout": timeout, "entries": entries}


def to_text(config):
    """Expose native menus in the editable syntax used by old fixtures."""
    text = f"timeout: {config['timeout']}\n"
    entries = config["entries"]
    default = config["default"]
    for entry in [entries[default], *entries[:default], *entries[default + 1:]]:
        kernel = entry["kernel"].removeprefix("\\")
        text += (f"\n/{entry['title']}\n    protocol: limine\n    path: boot():/{kernel}\n"
                 f"    paging_mode: 4level\n    resolution: {entry['width']}x{entry['height']}x32\n")
        if entry["options"]:
            text += f"    cmdline: {entry['options']}\n"
    return text


def native(esp):
    return subprocess.run(["mtype", "-i", esp, FILE], text=True, capture_output=True)


def read_text(esp):
    result = native(esp)
    if result.returncode == 0:
        return to_text(load_json(result.stdout, FILE, comments=True))
    return subprocess.check_output(["mtype", "-i", esp, PREVIOUS_FILE], text=True)


def extract_text(esp, destination):
    Path(destination).write_text(read_text(esp))


def store_text(esp, source):
    result = native(esp)
    if result.returncode != 0:
        subprocess.run(["mcopy", "-o", "-i", esp, source, PREVIOUS_FILE], check=True)
        return
    config = from_text(Path(source).read_text())
    store(esp, config)


def store(esp, config):
    with tempfile.NamedTemporaryFile(mode="w", suffix=".jsonc") as destination:
        json.dump(config, destination, indent=2)
        destination.write("\n")
        destination.flush()
        subprocess.run(["mcopy", "-o", "-i", esp, destination.name, FILE], check=True)
