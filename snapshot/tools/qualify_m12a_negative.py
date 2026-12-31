#!/usr/bin/env python3
"""Reintroduce a wake defect in an isolated local clone and require rejection.

Never mutates the implementation checkout or its evidence. The default negative
guest must reach the registration fixture, then time out without its PASS.
Lock mutations must instead fail with the notification-condition assertion.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import gultall


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm12a-negative')
    parser.add_argument('--defect', choices=['second-load', 'completion-lock', 'registration-lock', 'timer-lock'], default='second-load')
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=gultall.ROOT, text=True).strip()
    with tempfile.TemporaryDirectory(prefix='m12a-negative-', dir='/tmp') as temporary:
        root = Path(temporary) / 'source'
        subprocess.run(['git', 'clone', '--shared', '--no-checkout', str(gultall.ROOT), str(root)], check=True)
        subprocess.run(['git', 'sparse-checkout', 'init', '--cone'], cwd=root, check=True)
        subprocess.run(['git', 'sparse-checkout', 'set', 'core', 'kernel', 'payloads', 'tools', 'config', 'vendor', '.cargo'], cwd=root, check=True)
        subprocess.run(['git', 'checkout', commit], cwd=root, check=True)
        source = root / 'kernel/src/process.rs'
        text = source.read_text()
        if args.defect == 'second-load':
            old = 'if !l.linked {\n                        l.next = list.head;'
            new = 'if !l.linked && !w.target.complete.load(Ordering::Acquire) {\n                        l.next = list.head;'
            assert text.count(old) == 1
            text = text.replace(old, new)
        elif args.defect in {'completion-lock', 'registration-lock'}:
            old = '            drop(list);\n            wakes.publish();'
            assert text.count(old) == 2
            start = 0 if args.defect == 'completion-lock' else text.index('pub fn wait(')
            at = text.index(old, start)
            text = text[:at] + text[at:].replace(old, '            wakes.publish();\n            drop(list);', 1)
        else:
            old = '            }\n            wakes.publish();\n            arch::restore(flags);\n        }\n        let flags'
            assert text.count(old) == 1
            text = text.replace(old, '                wakes.publish();\n            }\n            arch::restore(flags);\n        }\n        let flags')
        source.write_text(text)
        patch = subprocess.check_output(['git', 'diff', '--', 'kernel/src/process.rs'], cwd=root)
        (args.output / f'{args.defect}.patch').write_bytes(patch)
        command = ['python3', 'tools/qualify_m12a.py', '--cpus', '4', '--timeout', '35']
        with (args.output / 'runner.log').open('wb') as log:
            result = subprocess.run(command, cwd=root, stdout=log, stderr=log, timeout=180)
        report = json.loads((root / 'build/m12a/cpu4.json').read_text())
        serial = (root / 'build/m12a/cpu4.log').read_text(errors='replace')
        assert result.returncode != 0 and report['status'] == 'failed'
        if args.defect == 'second-load':
            assert 'timed out' in report['error'], report
            assert 'M12A_TEST termination race PASS mode=8 child-entries=0' in serial
            assert 'controlled registration before/during/after flag load PASS' not in serial
            assert 'FATAL' not in serial
            assert 'registration barrier enter boundary=7' in serial
            assert 'registration published boundary=7' in serial
        else:
            assert 'FATAL' in serial
            assert 'wake publication under process notification condition' in serial
        for name in ['cpu4.json', 'cpu4.log', 'cpu4.stderr']:
            shutil.copy2(root / 'build/m12a' / name, args.output / name)
        (args.output / 'result.json').write_text(json.dumps(dict(
            status='passed', defect=args.defect, meaning='defective wake implementation rejected by guest',
            base_commit=commit, command=command, runner_returncode=result.returncode,
            defective_source_sha256=hashlib.sha256(source.read_bytes()).hexdigest()), indent=2) + '\n')
    print(f'M12A negative {args.defect} guest regression PASS (defective implementation rejected)')


if __name__ == '__main__':
    main()
