#!/usr/bin/env python3
"""M13c: real keyboard-driven shell/environment/PATH integration in QEMU."""
import argparse
import json
import os
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text

CONSOLE_RESTORE = '\x18\x1b[0m\x1b[?25h'


def run(cpus, build=True, ram=128):
    if build:
        os.environ['GULTALL_SHELL_TESTS'] = '1'
        gultall.build()
    g = Guest(cpus, f'console-{cpus}', root=gultall.BUILD/'m13c', debug_exit=False, ram=ram)
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'), gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()), 181)
        assert (gultall.BUILD/'version.jsonc').read_bytes() == (gultall.ROOT/'config/version.jsonc').read_bytes()
        g.wait('gultall:/ $ ')

        def command(line, expected=None):
            before = g.text()
            count = before.count(' $ ')
            type_text(g, line+'\n')
            g.wait(' $ ', count=count+1)
            out = g.text()[len(before):].replace(CONSOLE_RESTORE, '')
            if expected is not None:
                assert expected in out, (line, out)
            return out

        def status(line, code):
            command(line)
            command('/bin/echo $?', f'\n{code}\n')

        command('printenv PATH', '\n/bin:/usr/local/bin\n')
        command('export', '\nPATH=/bin:/usr/local/bin\n')
        command('printenv HOME', '\n/home/root\n')
        command('export SHELL_TEST=parent')
        command('/tests/shell_environment_probe', 'M13C child mutation and explicit empty snapshot PASS')
        command('printenv SHELL_TEST', '\nparent\n')
        command('unset SHELL_TEST')
        command('SHELL_TEST=parent /tests/shell_environment_probe', 'M13C child mutation and explicit empty snapshot PASS')
        status('printenv SHELL_TEST', 1)
        command('LOCAL=hello')
        command('echo "$LOCAL" "${LOCAL}"', '\nhello hello\n')
        status('printenv LOCAL', 1)
        command('export LOCAL')
        command('printenv LOCAL', '\nhello\n')
        command('LOCAL=updated')
        command('printenv LOCAL', '\nupdated\n')
        command('LOCAL=temporary printenv LOCAL', '\ntemporary\n')
        command('printenv LOCAL', '\nupdated\n')
        command('export EMPTY=')
        status('printenv EMPTY', 0)
        command('printenv', '\nEMPTY=\n')
        command('unset LOCAL EMPTY')
        status('printenv LOCAL EMPTY', 1)
        command('echo "x${LOCAL}y"', '\nxy\n')
        command('WORDS=" one  two "')
        command('echo a${WORDS}b', '\na one two b\n')
        command('echo "$WORDS"', '\n one  two \n')
        command("echo '$WORDS' \\$WORDS", '\n$WORDS $WORDS\n')
        command('write /quoted "$ABSENT"')
        command('stat /quoted', 'bytes=0')
        status('write /split $ABSENT', 2)
        command('export COPY=$WORDS')
        command('printenv COPY', '\n one  two \n')
        command('FIRST=one SECOND=$FIRST')
        command('echo "$SECOND"', '\none\n')
        command('FIRST=temporary echo "$FIRST"', '\none\n')
        command('FIRST=temp export FIRST=other THIRD=hidden')
        command('echo "$FIRST" "${THIRD}"', '\none \n')
        status('printenv FIRST THIRD', 1)
        command('FIRST=temp unset FIRST')
        command('echo "$FIRST"', '\none\n')
        status('export GOOD=bad 1BAD=x', 2)
        status('printenv GOOD', 1)
        status('unset WORDS 1BAD', 2)
        command('echo "$WORDS"', '\n one  two \n')
        status('1BAD=x true', 2)
        status('export BAD-NAME=x', 2)
        status('printenv BAD-NAME', 2)
        status('unset MISSING', 0)
        for form in ['${WORDS:-fallback}', '${WORDS+x}', '${}', '$1', '$(true)']:
            status('write /bad '+form, 2)
        command('stat /bad', 'error -2')
        command('mkdir /path1 /path2 /work')
        command('cp /bin/false /path1/pick')
        command('cp /bin/true /path2/pick')
        command('PATH=/path1:/path2:/bin')
        status('pick', 1)
        command('PATH=/path2:/path1:/bin')
        status('pick', 0)
        command('printenv PATH', '\n/path2:/path1:/bin\n')
        command('cp /bin/false /work/local')
        command('cp /bin/false /work/help')
        command('cd /work')
        status('local', 127)  # no implicit cwd
        status('PATH= local', 1)  # empty PATH is cwd for this command only
        command('printenv PATH', '\n/path2:/path1:/bin\n')
        command('PATH=')
        status('local', 1)
        status('true', 127)
        status('/bin/true', 0)
        command('help', 'Builtins:')  # builtin wins over /work/help
        status('./local', 1)
        command('PATH=../path2')
        status('pick', 0)
        command('PATH=:/bin')
        status('local', 1)
        command('unset PATH')
        status('local', 127)
        status('true', 127)
        status('/bin/true', 0)
        command('PATH=/path1:/path2:/bin')
        command('write /path1/pick invalid-elf')
        status('pick', 0)  # unusable candidate does not hide a later executable
        command('PATH=/path1')
        status('pick', 126)
        status('missing', 127)
        command('PATH=/bin')
        command('HOME=/work')
        command('cd /');command('cd')
        command('pwd', '\n/work\n')
        command('HOME=/path2 cd')
        command('pwd', '\n/path2\n')
        command('echo "$HOME"', '\n/work\n')
        command('unset HOME');command('cd')
        command('pwd', '\n/\n')
        command('/tests/shell_probe', 'M13A COMMAND PROBE PASS')
        status('false', 1)
        command("echo '$?'", '\n$?\n')
        command('exit 999', 'usage:')
        # Existing EOF policy: pending input survives Ctrl+D, then empty EOF
        # exits and init respawns a fresh shell with its initial environment.
        type_text(g, 'echo pendingx\b')
        g.key('ctrl', True);g.tap('d');g.key('ctrl', False)
        before=g.text();count=before.count(' $ ')
        type_text(g, '\n');g.wait(' $ ', count=count+1)
        assert '\npending\n' in g.text()[len(before):].replace(CONSOLE_RESTORE, '')
        command('export RESPAWN=old');command('false')
        before=g.text();count=before.count('gultall:/ $ ')
        g.key('ctrl', True);g.tap('d');g.key('ctrl', False)
        g.wait('gultall:/ $ ', count=count+1)
        assert 'status=1' in g.text()[len(before):]
        command('printenv PATH', '\n/bin:/usr/local/bin\n')
        status('printenv RESPAWN', 1)
        command('true');command('echo "$?"', '\n0\n')
        assert 'M9C C filesystem PASS' in g.text() and 'M9C Rust filesystem PASS' in g.text()
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True, cpus=cpus), indent=2)+'\n')
        print(f'M13c shell/environment/PATH cpu={cpus}: PASS', flush=True)
    finally:
        g.close()


if __name__ == '__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus', type=int, choices=[1,4])
    parser.add_argument('--ram', type=int, default=128, help='guest memory in MiB')
    parser.add_argument('--no-build', action='store_true')
    args=parser.parse_args()
    for i,cpus in enumerate([args.cpus] if args.cpus else [1,4]):
        run(cpus, not args.no_build and i==0, args.ram)
