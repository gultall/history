"""Use the production C semantic parser for build-time Markdown diagnostics."""
import functools
import subprocess
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
_VALIDATOR_LOCK = threading.Lock()
_VALIDATOR = None


def validator():
    """Compile the host Markdown validator once per process and retain its directory."""
    global _VALIDATOR
    if _VALIDATOR is not None:
        return _VALIDATOR
    with _VALIDATOR_LOCK:
        if _VALIDATOR is None:
            directory = tempfile.TemporaryDirectory(prefix='gultall-markdown-')
            binary = Path(directory.name) / 'check'
            try:
                subprocess.run(['clang', '-DGULTALL_SYSCALL_TEST', '-O2', '-Wall', '-Wextra', '-Werror',
                                str(ROOT/'tools/markdown_check.c'), str(ROOT/'payloads/lib/markdown.c'),
                                '-o', str(binary)], check=True)
            except BaseException:
                directory.cleanup()
                raise
            _VALIDATOR = (directory, binary)
        return _VALIDATOR


@functools.lru_cache(maxsize=256)
def validate(text):
    directory, binary = validator()
    # Keep the owning TemporaryDirectory alive across subprocess execution.
    result = subprocess.run([str(binary)], input=text.encode(), capture_output=True)
    del directory
    if result.returncode:
        raise ValueError(result.stderr.decode().strip() or 'Markdown validator failed')
