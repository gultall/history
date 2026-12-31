"""Compile and exercise the production Rust service parser with host mappings."""
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent


class InitConfigTests(unittest.TestCase):
    def test_service_schema(self):
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            syscall = directory / 'libgultall_syscall.rlib'
            settings = directory / 'libgultall_settings.rlib'
            binary = directory / 'init-config-tests'
            subprocess.run(['rustc', '--edition=2024', '--crate-type=rlib',
                            '--crate-name=gultall_syscall', 'payloads/lib/gultall.rs',
                            '-o', syscall], cwd=ROOT, check=True)
            subprocess.run(['rustc', '--edition=2024', '--crate-type=rlib',
                            '--crate-name=gultall_settings', '--extern', f'gultall_syscall={syscall}',
                            'payloads/lib/settings.rs', '-o', settings], cwd=ROOT, check=True)
            subprocess.run(['rustc', '--edition=2024', '--test',
                            '--extern', f'gultall_syscall={syscall}',
                            '--extern', f'gultall_settings={settings}', '-L', f'dependency={directory}',
                            'payloads/init.rs', '-o', binary], cwd=ROOT, check=True)
            subprocess.run([binary], cwd=ROOT, check=True)
            subprocess.run(['rustc', '--edition=2024', '--test',
                            '--extern', f'gultall_syscall={syscall}',
                            'payloads/lib/settings.rs', '-o', binary], cwd=ROOT, check=True)
            subprocess.run([binary, 'machine_service_requires_explicit_override'],
                           cwd=ROOT, check=True)


if __name__ == '__main__':
    unittest.main()
