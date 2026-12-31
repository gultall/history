#!/usr/bin/env python3
"""M15d real guest paging and foreground boundaries; host only types/observes."""
import argparse
import hashlib
import json
import os
import re
import time

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m15a import expect_text
from qualify_m15c import prompt_pixels
from terminal_pixels import cell, glyph

PAINT = 'q:quit\x1b[0m\x1b[?25h'


def restored_pixels(path):
    """Check the immediate returned prompt and every row for leaked pager status."""
    width, height, pixels = read_ppm(path)
    prefix = [glyph(ord(ch), bold=True, foreground=7, background=4)
              for ch in 'man rows ']
    residual = [row for row in range(height//16)
                if all(cell(width, pixels, column, row) == expected
                       for column, expected in enumerate(prefix))]
    assert not residual, f'Pager status remains visible on rows {residual}'
    prompt_pixels(path)


def run(cpus=1, ps2=False, build=True, normal=False):
    name=f'{cpus}-'+('ps2' if ps2 else 'virtio')+('-normal' if normal else '')
    directory=gultall.BUILD/'m15d'/name
    directory.mkdir(parents=True,exist_ok=True)
    for artifact in ['result.json','commands.json','final.ppm']:
        (directory/artifact).unlink(missing_ok=True)
    if build:
        if normal:os.environ.pop('GULTALL_M15B_TESTS',None)
        else:os.environ['GULTALL_M15B_TESTS']='1'
        gultall.build()
    g=Guest(cpus,name,keyboards=0 if ps2 else 1,ps2=ps2,hpet=not ps2,
            root=gultall.BUILD/'m15d',debug_exit=False)
    commands=[]
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'),'Milestone 15d',181)
        assert (gultall.BUILD/'version.jsonc').read_bytes()==(gultall.ROOT/'config/version.jsonc').read_bytes()
        g.wait('gultall:/ $ ')

        def command(line,expected=None):
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,line+'\n');g.wait('gultall:/ $ ',count=count+1,timeout=60)
            output=g.text()[len(before):];commands.append(dict(command=line,output=output))
            if expected is not None:assert expected in output,(line,output)
            return output

        def status(line,code,expected=None,capture=None):
            out=command(line,expected)
            if capture:restored_pixels(g.capture(capture))
            command('echo $?',f'\n{code}\n');return out

        def start(line):
            before=g.text();prompts=before.count('gultall:/ $ ');paints=before.count(PAINT)
            type_text(g,line+'\n');g.wait(PAINT,count=paints+1)
            assert g.text().count('gultall:/ $ ')==prompts
            return before,prompts

        def current():
            return tuple(map(int,re.findall(r'man rows (\d+)-(\d+)/(\d+)',g.text())[-1]))

        def move(key,expected_top):
            count=g.text().count(PAINT)
            g.tap(key);g.wait(PAINT,count=count+1)
            assert current()[0]==expected_top,(key,current(),expected_top)

        def quit(before,prompts,label):
            g.tap('q');g.wait('gultall:/ $ ',count=prompts+1)
            out=g.text()[len(before):];commands.append(dict(command=label,output=out))
            assert 'input loss' not in out and 'man: ' not in out
            restored_pixels(g.capture(label+'-restored'))
            command('echo $?', '\n0\n')

        before,prompts=start('man man')
        first=g.capture('page-first');w,h,pixels=read_ppm(first);rows=h//16
        top,bottom,total=current();page=rows-1
        assert top==1 and bottom==page and total>page
        expect_text(first,f'man rows 1-{page}/{total}',rows-1,bold=True,foreground=7,background=4)
        # Top boundaries do not repaint or shift. The next action proves input is live.
        count=g.text().count(PAINT);g.tap('pgup');g.tap('up');time.sleep(.1)
        assert g.text().count(PAINT)==count
        last_top=total-page+1
        move('spc',min(page+1,last_top));g.capture('page-forward')
        move('pgup',1)
        assert read_ppm(g.capture('page-back'))[2]==pixels
        move('down',2);g.capture('row-down');move('up',1)
        move('pgdn',min(page+1,last_top));g.capture('page-down')
        while current()[0]<last_top:
            move('pgdn',min(current()[0]+page,last_top))
        count=g.text().count(PAINT);g.tap('down');g.tap('pgdn');time.sleep(.1)
        assert current()[1]==total and g.text().count(PAINT)==count
        g.capture('page-end')
        # These are consumed by the pager, never replayed as shell typeahead.
        type_text(g,'echo must-not-replay\n')
        quit(before,prompts,'long-manual')
        assert 'must-not-replay' not in g.text()[len(before):]
        command('echo edited-finaX\bl','\nedited-final\n')
        for name in ['ls','cat','cowsay']:
            before,prompts=start('man '+name)
            g.capture('manual-'+name);quit(before,prompts,'manual-'+name)
            plain=command('man --plain '+name,'SYNOPSIS');assert '\x1b' not in plain
        if not normal:
            # Recovery uses a real SYNC and real subsequent QMP key records.
            before,prompts=start('/tests/man_input1 man')
            g.wait(PAINT,count=before.count(PAINT)+2)
            quit(before,prompts,'input-loss')
            for fault,expected in [(2,'input read failed'),(3,'insufficient memory')]:
                status(f'/tests/man_input{fault} man',1,expected,
                       capture=f'input-failure-{fault}')
            out=status('/tests/man_input4 man',0,'SYNOPSIS');assert '\x1b' not in out
            for budget in gultall.MAN_ALLOCATION_CASES:
                out=status(f'/tests/man_alloc{budget} man',1)
                assert 'insufficient memory' in out or 'allocation failed' in out
                assert '\x1b' not in out
            for fault in [1,2,3]:
                code=3 if fault==3 else 1
                if fault==3:
                    before,prompts=start('/tests/man_output3 ls')
                    g.tap('q');g.wait('gultall:/ $ ',count=prompts+1)
                    out=g.text()[len(before):];commands.append(dict(command='failed-cleanup',output=out))
                    assert 'man: terminal restoration failed' in out
                    command('echo $?','\n3\n')
                    command('ansidemo recover','ANSI recovered')
                else:
                    status(f'/tests/man_output{fault} ls',code,'man: output failed',
                           capture=f'output-failure-{fault}')
            before,prompts=start('/tests/man_output4 ls')
            quit(before,prompts,'short-writes')
            status('man --plain /tests/command_fixture_bad',1,'malformed')
            command('man --plain --applet fixture-kitty /tests/command_fixture','Dispatcher: command_fixture')
            command('/tests/console_geometry_c','GEOMETRY C')
            command('/tests/console_geometry_rust','GEOMETRY Rust PASS')
        # Foreground typeahead in an ordinary noninteractive child is discarded.
        before=g.text();prompts=before.count('gultall:/ $ ')
        type_text(g,'sleep 1\n');type_text(g,'echo discarded-typeahead\n')
        g.wait('gultall:/ $ ',count=prompts+1)
        command('echo handoff-usable','\nhandoff-usable\n')
        assert '\ndiscarded-typeahead\n' not in g.text()[len(before):]
        status('false',1);status('true',0)
        command('export PAGER_TEST=preserved');command('printenv PAGER_TEST','preserved')
        command('now','America/Denver')
        assert 'M9C C filesystem PASS' in g.text() and 'M9C Rust filesystem PASS' in g.text()
        command('clear');command('echo pager-shell-usable','\npager-shell-usable\n')
        final=g.capture('final');prompt_pixels(final)
        (directory/'commands.json').write_text(json.dumps(commands,indent=2)+'\n')
        (directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,ps2=ps2,
            normal=normal,hardware_verified=False,commands=len(commands),
            image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest()),indent=2)+'\n')
    finally:g.close()
    print(f'M15d paging, handoff, restoration, version and regressions PASS ({cpus} CPUs, ps2={ps2}, normal={normal})')


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus',type=int,default=1)
    parser.add_argument('--ps2',action='store_true')
    parser.add_argument('--no-build',action='store_true')
    parser.add_argument('--normal',action='store_true')
    args=parser.parse_args()
    run(args.cpus,args.ps2,not args.no_build,args.normal)
