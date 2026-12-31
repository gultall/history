#!/usr/bin/env python3
"""Native shell-driven ANSI qualification; inspect real guest-rendered pixels."""
import argparse
import hashlib
import json
import time
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m13a import type_text
from qualify_m12c import label_pixels
from check_framebuffer import read_ppm
from terminal_pixels import cell, glyph


def expect_text(path, text, row, column=0, bold=False, foreground=7, background=0):
    width, _, pixels = read_ppm(path)
    for i, ch in enumerate(text):
        expected = glyph(ord(ch), bold, foreground, background)
        actual = cell(width, pixels, column+i, row)
        if actual != expected:
            raise ValueError(f'{path}: cell {column+i},{row} expected {ch!r} fg={foreground} bg={background} bold={bold}')


def run(cpus, ps2=False, build=True):
    if build:
        gultall.build()
    root = gultall.BUILD/'m15a'
    g = Guest(cpus, f'{cpus}-'+('ps2' if ps2 else 'virtio'), keyboards=0 if ps2 else 1,
              ps2=ps2, hpet=not ps2, root=root, debug_exit=False)
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'), gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()), 181)
        assert (gultall.BUILD/'version.jsonc').read_bytes() == (gultall.ROOT/'config/version.jsonc').read_bytes()
        g.wait('gultall:/ $ ')
        g.wait('SPLASH complete: textual console active')
        assert 'gultall:/ $' in framebuffer_lines(g.capture('initial'))
        def command(line, expected=None):
            before = g.text()
            count = before.count('gultall:/ $ ')
            type_text(g, line+'\n')
            g.wait('gultall:/ $ ', count=count+1, timeout=60)
            output = g.text()[len(before):]
            if expected is not None:
                assert expected in output, (line, output)
            return output
        command('ansidemo palette', 'Defaults restored.')
        path=g.capture('palette')
        for i in range(16):
            regular='Regular 0O 1Il {} []  '
            bold='Bold 0O 1Il {} []  '
            expect_text(path,regular,i+1,foreground=i)
            expect_text(path,bold,i+1,len(regular),bold=True,foreground=i)
            expect_text(path,' background ',i+1,len(regular)+len(bold),background=i)
        command('ansidemo font')
        path=g.capture('font')
        for weight in range(2):
            for line, start in enumerate(range(32,127,40)):
                expect_text(path,''.join(chr(c) for c in range(start,min(start+40,127))),
                            weight*4+line+1,bold=bool(weight))
        command('ansidemo controls','ANSI controls complete')
        path=g.capture('controls')
        expect_text(path,'Z',0,9)
        expect_text(path,'     BCXY  !',1)
        expect_text(path,'ANSI controls complete',3)
        expect_text(path,' '*20,5)
        command('ansidemo split','ANSI recovery complete')
        path=g.capture('split')
        expect_text(path,'SPLIT',0,bold=True,foreground=9,background=4)
        expect_text(path,' normal',0,5)
        expect_text(path,'ANSI recovery complete',1)
        command('ansidemo scroll','ANSI scroll complete')
        path=g.capture('scroll')
        width,height,_=read_ppm(path)
        rows=height//16
        # 160 rows, completion, then shell prompt; last original row is rows-3.
        for visible in range(rows-2):
            n=160-(rows-2)+visible
            expect_text(path,f'ANSI scroll {n} 0O 1Il {{}} []',visible,
                        bold=bool(n%2),foreground=11 if n%2 else 2,
                        background=4 if n%2 else 5)
        expect_text(path,'ANSI scroll complete',rows-2)
        expect_text(path,'gultall:/ $ ',rows-1)
        # Cursor phase deliberately pauses in the native program; no host output.
        count=g.text().count('gultall:/ $ ')
        type_text(g,'ansidemo cursor\n')
        g.wait('hidden cursor')
        hidden=g.capture('cursor-hidden')
        time.sleep(3.2)
        shown=g.capture('cursor-shown')
        w,_,hidden_pixels=read_ppm(hidden)
        _,_,shown_pixels=read_ppm(shown)
        assert cell(w,hidden_pixels,1,1)==glyph(32)
        assert cell(w,shown_pixels,1,1)==glyph(32)[:-36]+b'\xff'*36
        g.wait('gultall:/ $ ',count=count+1)
        command('ansidemo incomplete')
        command('ansidemo recover','ANSI recovered')
        command('clear')
        lines=framebuffer_lines(g.capture('clear'))
        assert lines[0]=='gultall:/ $' and all(not line for line in lines[1:]),lines
        command('echo editx\b','\nedit\n')
        # Real history, editable recall and command execution after ANSI controls.
        count=g.text().count('gultall:/ $ ')
        g.tap('up');type_text(g,'\n');g.wait('gultall:/ $ ',count=count+1)
        command('export ANSI_TEST=retained')
        command('printenv ANSI_TEST','retained')
        command('PATH=/bin echo path-ok','path-ok')
        command('mkdir /ansi')
        command('write /ansi/file native')
        command('cat /ansi/file','native')
        command('now','America/Denver UTC-')
        command('unknown','error -2')
        command('sleep bad','usage:')
        command('echo final-usable','final-usable')
        framebuffer_lines(g.capture('final'))
        artifacts={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in g.directory.glob('*.ppm')}
        result=dict(passed=True,cpus=cpus,input='ps2' if ps2 else 'virtio',
                    width=width,height=height,hardware_verified=False,
                    image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest(),
                    captures=artifacts)
        (g.directory/'result.json').write_text(json.dumps(result,indent=2)+'\n')
        print(f'M15a native ANSI/font/cursor/scroll and shell regression PASS cpus={cpus} ps2={ps2}',flush=True)
    finally:
        g.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus',type=int,default=1)
    parser.add_argument('--ps2',action='store_true')
    parser.add_argument('--no-build',action='store_true')
    args=parser.parse_args()
    run(args.cpus,args.ps2,not args.no_build)
