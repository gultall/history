"""Dependency tracking for the host build's single-output payload tools."""

from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time


@contextmanager
def build_lock(directory):
    """Serialize producers of the shared staged files through image assembly."""
    directory.mkdir(exist_ok=True)
    with (directory / ".build.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def write_changed(path, data):
    """Keep mtimes on identical generated inputs, including Cargo include! files."""
    if not path.is_file() or path.read_bytes() != data:
        path.write_bytes(data)


def extract_changed(package, build):
    """Refresh verified vendor sources while preserving unchanged prerequisites."""
    with tempfile.TemporaryDirectory(dir=build) as temporary:
        staging = Path(temporary)
        package.extractall(staging, filter="data")
        for source in staging.rglob("*"):
            target = build / source.relative_to(staging)
            if source.is_dir():
                target.mkdir(parents=True, exist_ok=True)
            elif source.is_file():
                target.parent.mkdir(parents=True, exist_ok=True)
                write_changed(target, source.read_bytes())


def file_state(path):
    info = path.stat()
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns]


def prerequisites(depfile):
    """Read the first rule from the compiler's Make depfile.

    The supported tools emit the main rule first. Unsupported escapes or a malformed
    depfile disable reuse for the output rather than guessing its inputs.
    """
    rule = depfile.read_text().replace("\\\n", " ").splitlines()[0]
    _, inputs = rule.split(": ", 1)
    patterns = r"(?:[^\s\\$#:]|\\[ \t#:\\]|\$\$)+"
    if not re.fullmatch(rf"\s*{patterns}(?:\s+{patterns})*\s*", inputs):
        raise ValueError("unsupported compiler depfile")
    return [Path(re.sub(r"\\([ \t#:\\])|(\$\$)", lambda m: m[1] or "$", token))
            for token in re.findall(patterns, inputs)]


class PayloadBuild:
    def __init__(self, root, directory, run):
        self.root = root
        self.directory = directory
        self.run = run
        self.tools = {}
        self.include_trees = {}
        self.resource_headers = None
        # Tool and compiler environment changes invalidate cached artifacts.
        # Leave per-invocation bookkeeping out of the key, and never persist its values.
        environment = {key: value for key, value in os.environ.items()
                       if key not in {"_", "PWD", "OLDPWD", "SHLVL", "CODEX_TOOL_CALL_ID",
                                      "GULTALL_BUILD_JOBS"}}
        context = hashlib.sha256(Path(__file__).read_bytes())
        context.update(json.dumps(environment, sort_keys=True).encode())
        self.context = context.hexdigest()

    def tool_state(self, tool, target=None):
        key = tool, target
        if key in self.tools:
            return self.tools[key]
        executable = shutil.which(tool)
        if executable is None:
            raise FileNotFoundError(tool)
        path = Path(executable).resolve()
        inputs = [path]
        if tool == "rustc":
            options = ["--target", target] if target else []
            libdir = Path(subprocess.check_output(
                [tool, "--print", "target-libdir", *options], cwd=self.root, text=True).strip())
            inputs += sorted(libdir.glob("*.rlib"))
            inputs += [libdir.parents[3] / "bin/rustc"]
        state = [[str(path), file_state(path)] for path in inputs]
        self.tools[key] = state
        return state

    def include_tree(self, root):
        """Track names as well as open headers so new files can shadow an include."""
        root = self.path(root)
        if root not in self.include_trees:
            # These source/include directories are disjoint from build outputs.
            names = sorted(str(path.relative_to(root)) for path in root.rglob("*"))
            self.include_trees[root] = hashlib.sha256(json.dumps(names).encode()).hexdigest()
        return self.include_trees[root]

    def clang_search(self, args):
        if self.resource_headers is None:
            resource = subprocess.check_output(["clang", "-print-resource-dir"],
                                               cwd=self.root, text=True).strip()
            self.resource_headers = Path(resource) / "include"
        roots = [Path("payloads"), Path("vendor/toybox"), self.resource_headers]
        roots.extend(Path(args[index + 1]) for index, arg in enumerate(args) if arg == "-I")
        for name in ("CPATH", "C_INCLUDE_PATH"):
            if os.environ.get(name):
                # These can point at arbitrary or large trees. Let clang run.
                return None
        return [self.include_tree(root) for root in roots]

    def path(self, path):
        return self.root / path

    def snapshot(self, paths):
        return {str(path): file_state(self.path(path)) for path in paths}

    def execute(self, args, *, inputs=()):
        """Run a compiler, linker or archive task when its output is stale."""
        args = list(map(str, args))
        tool = args[0]
        output = self.path(Path(args[2] if tool == "llvm-ar" else args[args.index("-o") + 1]))
        target = args[args.index("--target") + 1] if "--target" in args else None
        stamp = self.directory / f"{output.name}.build.json"
        depfile = stamp.with_suffix(".d")
        explicit = list(map(Path, inputs))
        command = args
        if tool == "clang":
            command = args + ["-MD", "-MF", depfile, "-MT", "output"]
        elif tool == "rustc":
            explicit.extend(Path(args[index + 1].split("=", 1)[1])
                            for index, arg in enumerate(args) if arg == "--extern")
            command = args + ["--emit", f"link,dep-info={depfile}"]
        elif tool == "llvm-ar":
            explicit.extend(map(Path, args[3:]))
        elif tool == "ld.lld":
            command = args + [f"--dependency-file={depfile}"]
        else:
            raise ValueError(f"unexpected payload tool {tool}")
        search = self.clang_search(args) if tool == "clang" else []
        key = [args, self.context, self.tool_state(tool, target), search]
        try:
            previous = json.loads(stamp.read_text())
            if (search is not None and previous["key"] == key and previous["output"] == file_state(output)
                    and self.snapshot(previous["inputs"]) == previous["inputs"]):
                return
        except (FileNotFoundError, KeyError, ValueError, TypeError):
            pass
        stamp.unlink(missing_ok=True)
        depfile.unlink(missing_ok=True)
        if tool == "llvm-ar":
            # rcs would retain members removed from the command line.
            output.unlink(missing_ok=True)
        started = time.time_ns()
        self.run(command)
        try:
            if tool != "llvm-ar":
                explicit.extend(prerequisites(depfile))
            state = self.snapshot(explicit)
        except (FileNotFoundError, ValueError, IndexError):
            return
        finally:
            depfile.unlink(missing_ok=True)
        if search is not None and all(info[-1] < started for info in state.values()):
            stamp.write_text(json.dumps({"key": key, "output": file_state(output), "inputs": state}))
