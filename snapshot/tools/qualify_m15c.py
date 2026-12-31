#!/usr/bin/env python3
"""Real init/shell rich manuals: host types keys and inspects serial/pixels."""
import argparse
import hashlib
import json
import os
import gultall
from qualify_m11c import Guest,framebuffer_lines
from qualify_m13a import type_text
from qualify_m12c import label_pixels
from qualify_m15a import expect_text
from check_framebuffer import read_ppm
from terminal_pixels import cell,glyph


def prompt_pixels(path):
    w,h,pixels=read_ppm(path)
    text='gultall:/ $ '
    blank=glyph(32);cursor=blank[:-36]+bytes(v^255 for v in blank[-36:])
    assert any(all(cell(w,pixels,col,row)==glyph(ord(ch)) for col,ch in enumerate(text)) and
               cell(w,pixels,len(text),row)==cursor for row in range(h//16)),path


def run(cpus,ps2=False,build=True,normal=False):
    name=f'{cpus}-'+('ps2' if ps2 else 'virtio')+('-normal' if normal else '')
    directory=gultall.BUILD/'m15c'/name
    for artifact in ['result.json','commands.json','final.ppm']:(directory/artifact).unlink(missing_ok=True)
    if build:
        if normal:os.environ.pop('GULTALL_M15B_TESTS',None)
        else:os.environ['GULTALL_M15B_TESTS']='1'
        gultall.build()
    g=Guest(cpus,name,keyboards=0 if ps2 else 1,ps2=ps2,hpet=not ps2,root=gultall.BUILD/'m15c',debug_exit=False)
    transcript=[]
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'),'Milestone 15c',181)
        assert (gultall.BUILD/'version.jsonc').read_bytes()==(gultall.ROOT/'config/version.jsonc').read_bytes()
        g.wait('gultall:/ $ ')
        def command(line,expected=None):
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,line+'\n');g.wait('gultall:/ $ ',count=count+1,timeout=60)
            out=g.text()[len(before):];transcript.append(dict(command=line,output=out))
            if expected is not None:assert expected in out,(line,out)
            return out
        def status(line,code):
            out=command(line);command('echo $?',f'\n{code}\n');return out
        for name in ['ls','cat','cowsay']:
            out=status('man '+name,0)
            assert '\x1b[' in out and '\x18\x1b[0m\x1b[?25h\n' in out
            g.capture(name)
            plain=command('man --plain '+name,'SYNOPSIS')
            assert '\x1b' not in plain and 'Markdown source' not in plain
        # Long native manual scrolls without input/pager; final prompt stays usable.
        out=status('man man',0);assert 'Paging and foreground input handoff belong to M15d.' in out
        long=g.capture('long-manual');_,height,_=read_ppm(long)
        expect_text(long,'Paging and foreground input handoff belong to M15d.',height//16-5)
        expect_text(long,'gultall:/ $ ',height//16-1)
        command('mkdir /usr /usr/man /usr/man/rich')
        prose='[outer [warn]{.warning} after]{fg=green bg=blue} normal\n\nLeft | Middle | Right\n:---|:---:|---:\na long cell | **bold** | end\n\nHostile: \x1b[2J\x07\x85 café\n'
        bundle=dict(version=1,default='rich',commands=[dict(id='rich',summary='Rich fixture',kind='program',aliases=[],parser='documentation-only',arguments=[],options=[],constraints=[],subcommands=[],prose=[dict(heading='Details',markdown=prose)])])
        raw=json.dumps(bundle,separators=(',',':'))
        command("write /usr/man/rich/manual.json '"+raw+"'")
        command('clear')
        out=command('man rich')
        assert '\\x1b[2J\\x07\\x85 caf?' in out and '\x1b[2J' not in out
        image=g.capture('rich-styles');w,h,pixels=read_ppm(image)
        row=next(row for row in range(h//16) if cell(w,pixels,0,row)==glyph(ord('o'),foreground=2,background=4))
        expect_text(image,'outer ',row,foreground=2,background=4)
        expect_text(image,'warn',row,6,bold=True,foreground=11,background=4)
        expect_text(image,' after',row,10,foreground=2,background=4)
        expect_text(image,' normal',row,16)
        # Plain output removes semantic syntax but preserves original Unicode.
        out=command('man --plain rich');assert 'outer warn after normal' in out and 'café' in out and '\x1b' not in out
        if not normal:
            status('/tests/console_geometry_c',0)
            assert f'GEOMETRY C columns={w//12} rows={h//16} PASS' in transcript[-2]['output']
            command('/tests/console_geometry_rust','GEOMETRY Rust PASS')
            status('/tests/command_fixture run --c --a --number=42 item',0)
            status('/tests/command_fixture run --a --b',2)
            command('man --plain --applet fixture-kitty /tests/command_fixture','Dispatcher: command_fixture')
            status('man --plain /tests/command_fixture_bad',1)
            for budget in gultall.MAN_ALLOCATION_CASES:
                out=status(f'/tests/man_alloc{budget} man',1)
                assert '\x1b' not in out and 'SYNOPSIS' not in out
            for fault in [1,2,3,4]:
                out=status(f'/tests/man_output{fault} ls',3 if fault==3 else 0 if fault==4 else 1)
                if fault==3:
                    assert 'man: terminal restoration failed' in out
                    command('ansidemo recover','ANSI recovered')
                elif fault in [1,2]:
                    assert 'man: output failed' in out and '\x18\x1b[0m\x1b[?25h\n' in out
                if fault!=3:prompt_pixels(g.capture(f'fault-{fault}-restored'))
                command('echo restored-shell','\nrestored-shell\n')
        status('man --plain --applet cat ls',1)
        command('man --plain /bin/head','default 10')
        command('PATH= /bin/man --plain /bin/cat','SYNOPSIS')
        command('cp /bin/ls /renamed');status('man /renamed',1)
        command('export RICH_TEST=preserved');command('printenv RICH_TEST','preserved')
        command('now','America/Denver')
        command('ansidemo recover','ANSI recovered')
        command('clear');command('echo manual-shell-usable','\nmanual-shell-usable\n')
        final=g.capture('final');lines=framebuffer_lines(final)
        assert 'gultall:/ $' in lines
        row=lines.index('gultall:/ $');w,_,pixels=read_ppm(final)
        expected=glyph(32);assert cell(w,pixels,len("gultall:/ $ "),row)==expected[:-36]+bytes(v^255 for v in expected[-36:])
        (g.directory/'commands.json').write_text(json.dumps(transcript,indent=2)+'\n')
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,ps2=ps2,normal=normal,hardware_verified=False,commands=len(transcript),image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest()),indent=2)+'\n')
    finally:g.close()
    print(f'M15c rich manuals, styles, cleanup, version and regressions PASS ({cpus} CPUs, ps2={ps2}, normal={normal})')


def geometry(cpus,ps2=False,restoration=False):
    name=f'{"restoration" if restoration else "geometry"}-{cpus}'
    directory=gultall.BUILD/'m15c'/name
    for artifact in ['result.json','commands.json','final.ppm']:(directory/artifact).unlink(missing_ok=True)
    g=Guest(cpus,name,keyboards=0 if ps2 else 1,ps2=ps2,hpet=not ps2,root=gultall.BUILD/'m15c',debug_exit=False)
    transcript=[]
    try:
        g.wait('gultall:/ $ ')
        w,h,_=read_ppm(g.capture('initial'))
        cases=[('/tests/console_geometry_c',f'GEOMETRY C columns={w//12} rows={h//16} PASS'),('/tests/console_geometry_rust','GEOMETRY Rust PASS')]
        if restoration:cases=[(f'/tests/man_output{fault} ls','man: output failed' if fault!=4 else 'SYNOPSIS') for fault in [1,2,4]]
        for index,(line,expected) in enumerate(cases):
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,line+'\n');g.wait('gultall:/ $ ',count=count+1)
            output=g.text()[len(before):];assert expected in output,(line,output)
            transcript.append(dict(command=line,output=output))
            prompt_pixels(g.capture(f'probe-{index}'))
        g.capture('final')
        (g.directory/'commands.json').write_text(json.dumps(transcript,indent=2)+'\n')
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,ps2=ps2,hardware_verified=False,image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest()),indent=2)+'\n')
    finally:g.close()
    print(f'M15c {"restoration pixels" if restoration else "C/Rust geometry ABI"} PASS ({cpus} CPUs, ps2={ps2})')

if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus',type=int,default=1)
    parser.add_argument('--ps2',action='store_true')
    parser.add_argument('--no-build',action='store_true')
    parser.add_argument('--normal',action='store_true')
    parser.add_argument('--geometry-only',action='store_true')
    parser.add_argument('--restoration-only',action='store_true')
    args=parser.parse_args()
    if args.geometry_only or args.restoration_only:geometry(args.cpus,args.ps2,args.restoration_only)
    else:run(args.cpus,args.ps2,not args.no_build,args.normal)
