#!/usr/bin/env python3
"""M15b real init/shell documentation path; host supplies keyboard and inspects output."""
import argparse
import hashlib
import json
import os
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m13a import type_text
from qualify_m12c import label_pixels


def invalidate_previous_result(name):
    """A failed build/boot/run must not leave a previous success in this slot.

    Historical qualification evidence is archived separately from build outputs.
    Invalidate before building or constructing Guest, either of which can fail.
    """
    directory=gultall.BUILD/'m15b'/name
    for artifact in ['result.json','commands.json','final.ppm']:
        (directory/artifact).unlink(missing_ok=True)


def run(cpus, build=True):
    invalidate_previous_result(f'console-{cpus}')
    if build:
        os.environ["GULTALL_M15B_TESTS"]="1"
        gultall.build()
    g=Guest(cpus,f'console-{cpus}',keyboards=1,root=gultall.BUILD/'m15b',debug_exit=False)
    transcript=[]
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'),gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()),181)
        assert (gultall.BUILD/'version.jsonc').read_bytes()==(gultall.ROOT/'config/version.jsonc').read_bytes()
        g.wait('gultall:/ $ ')
        def command(line,expected=None):
            before=g.text();count=before.count(' $ ')
            type_text(g,line+'\n');g.wait(' $ ',count=count+1,timeout=60)
            out=g.text()[len(before):]
            transcript.append(dict(command=line,output=out))
            if expected is not None:
                assert expected in out,(line,out)
            return out
        def status(line,code):
            out=command(line)
            command('echo $?',f'\n{code}\n')
            return out
        for name in ['ls','cat','cowsay']:
            out=command('man --plain '+name,'SYNOPSIS')
            assert '\x1b' not in out and '\x18' not in out
            assert 'Markdown source' not in out
            g.capture(name)
        assert 'gultall:/ $' in framebuffer_lines(g.capture('prompt'))
        command('man --plain /bin/head','default 10')
        command('man --plain -- /bin/wc','repeatable')
        status('man ls',0)
        status('man --plain --applet cat ls',1)
        status('man --plain missing',1)
        status('man --plain /bin/',2)
        command('mkdir /manual-test /manual-other')
        command('cp /bin/ls /manual-test/renamed')
        status('man --plain /manual-test/renamed',1)
        command('cp /bin/ls /manual-other/renamed')
        status('PATH=/manual-test:/manual-other /bin/man --plain renamed',1)
        command('PATH= /bin/man --plain /bin/cat','NAME')
        command('mkdir /usr /usr/man /usr/man/external')
        external=dict(version=1,default='external',commands=[dict(id='external',summary='External fixture',kind='program',aliases=[],parser='documentation-only',arguments=[],options=[],constraints=[],subcommands=[],prose=[])])
        raw=json.dumps(external,separators=(',',':'))
        command("write /usr/man/external/manual.json '"+raw+"'")
        command('man --plain external','External manual')
        command('unset PATH')
        command('/bin/man --plain external','External fixture')
        command('export PATH=/bin')
        command('/bin/printenv PATH','\n/bin\n')
        command('mkdir /usr/man/other')
        command('cp /usr/man/external/manual.json /usr/man/other/manual.json')
        status('man --plain other',1)
        command('write /usr/man/external/manual.json invalid')
        status('man --plain external',1)
        command('/tests/command_fixture run','number count=0 value=10')
        command('/tests/command_fixture run --c --a --number=42 item','number count=1 value=42')
        status('/tests/command_fixture run --a --b',2)
        status('/tests/command_fixture run --c',2)
        status('/tests/command_fixture run -n18446744073709551616',2)
        command('/tests/command_fixture run -- -n','operand=-n')
        out=command('man --plain /tests/command_fixture','CONSTRAINTS')
        assert '\x1b' not in out and '\\x1b[2J' in out
        command('man --plain --applet fixture-kitty /tests/command_fixture','Dispatcher: command_fixture')
        command('cp /tests/command_fixture /manual-test/fixture-alias')
        command('man --plain /manual-test/fixture-alias','Requested identity: fixture-alias')
        status('man --plain /tests/command_fixture_bad',1)
        command('cp /tests/command_fixture_bad /manual-test/ls')
        command('cp /bin/ls /manual-other/ls')
        status('PATH=/manual-test:/manual-other /bin/man --plain ls',1)
        for budget in gultall.MAN_ALLOCATION_CASES:
            out=status(f'/tests/man_alloc{budget} --plain ls',0 if budget==68 else 1)
            if budget!=68:
                assert ('allocation' in out or 'insufficient memory' in out) and 'NAME\n' not in out,out
            assert '\x1b' not in out
        command('man --plain ls','SYNOPSIS')
        command('echo -n -n')
        command('echo -- -n','\n-- -n\n')
        command('write /manual-test/lines hello')
        command('head -n 1 /manual-test/lines','hello')
        command('head /manual-test/lines','hello')
        command('wc -llwc /manual-test/lines','0 1 5')
        status('cmp /manual-test/lines /manual-test/lines',0)
        command('write /manual-test/different goodbye')
        status('cmp /manual-test/lines /manual-test/different',1)
        status('cmp /manual-test/lines /manual-test/missing',2)
        status('cmp',2)
        status('head -n 1 -n 2 /manual-test/lines',2)
        status('sleep 18446744073709551616',2)
        command('export MAN_TEST=preserved')
        command('printenv MAN_TEST','preserved')
        command('now','America/Denver')
        command('echo manual-shell-usable','\nmanual-shell-usable\n')
        g.capture('final')
        (g.directory/'commands.json').write_text(json.dumps(transcript,indent=2))
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,commands=len(transcript),hardware_verified=False,
            image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest()),indent=2)+'\n')
    finally:
        g.close()
    print(f'M15b native manuals, lookup, errors, version and regressions PASS ({cpus} CPUs)')


def focused(cpus, allocation, build=True):
    kind='allocations' if allocation else 'normal'
    invalidate_previous_result(f'{kind}-{cpus}')
    if build:
        if allocation:
            os.environ['GULTALL_M15B_TESTS']='1'
        else:
            os.environ.pop('GULTALL_M15B_TESTS',None)
            os.environ.pop('GULTALL_SHELL_TESTS',None)
        gultall.build()
    g=Guest(cpus,f'{kind}-{cpus}',keyboards=1,root=gultall.BUILD/'m15b',debug_exit=False)
    transcript=[]
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'),gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()),181)
        g.wait('gultall:/ $ ')
        def command(line,expected):
            before=g.text();count=before.count(' $ ')
            type_text(g,line+'\n');g.wait(' $ ',count=count+1,timeout=60)
            output=g.text()[len(before):]
            assert expected in output,(line,output)
            assert '\x1b' not in output
            transcript.append(dict(command=line,output=output))
            return output
        if allocation:
            for budget in gultall.MAN_ALLOCATION_CASES:
                output=command(f'/tests/man_alloc{budget} --plain ls','SYNOPSIS' if budget==68 else 'memory' if budget>=3 else 'allocation')
                if budget!=68:assert 'NAME\n' not in output
                command('echo $?','\n0\n' if budget==68 else '\n1\n')
        for name in ['ls','cat','echo']:
            output=command('man --plain '+name,'SYNOPSIS')
            if name=='echo':assert 'Suppress the newline only' in output
        command('echo focused-shell-usable','\nfocused-shell-usable\n')
        assert 'gultall:/ $' in framebuffer_lines(g.capture('final'))
        (g.directory/'commands.json').write_text(json.dumps(transcript,indent=2))
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,kind=kind,
            hardware_verified=False,image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest()),indent=2)+'\n')
    finally:
        g.close()
    print(f'M15b {kind} guest checks PASS ({cpus} CPUs)')


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus',type=int,default=1)
    parser.add_argument('--no-build',action='store_true')
    group=parser.add_mutually_exclusive_group()
    group.add_argument('--allocations-only',action='store_true')
    group.add_argument('--smoke-normal',action='store_true')
    args=parser.parse_args()
    if args.allocations_only or args.smoke_normal:
        focused(args.cpus,args.allocations_only,not args.no_build)
    else:
        run(args.cpus,not args.no_build)
