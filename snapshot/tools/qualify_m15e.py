#!/usr/bin/env python3
"""Actual init/shell console leases, native probes and framebuffer restoration."""
import argparse
from collections import Counter
import re
import hashlib
import subprocess
import json
import os
import time

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m15c import prompt_pixels
from qualify_m15d import PAINT, restored_pixels


def authority_evidence(text, ps2=False, *, create=False):
    """Reject a basic demonstration presented as complete transition coverage."""
    assert 'INPUT authority PASS' in text
    assert text.count('AUTH window PASS') == (23 if create else 19)
    assert text.count('AUTH real key ready') == 4
    assert text.count('AUTH parked read PASS') == 2
    stages=Counter(map(int,re.findall(r'AUTH checkpoint stage=(\d+) task=',text)))
    expected = Counter([1,2,3,13,12,4,5,6,7,30,31,32,33,40,41,40,41])
    if create:
        expected.update([30, 31, 30, 31])
        for kind in ('file', 'directory'):
            for outcome in ('revoked', 'committed'):
                assert text.count(f'AUTH {kind} create {outcome} PASS') == 1
    assert stages == expected, stages
    if ps2:
        assert text.count('AUTH pending LED drain PASS') == 2
        acks=[int(line.rsplit('=',1)[1]) for line in text.splitlines() if 'I8042 LED ACK mask=' in line]
        assert acks and acks[-1] == 0 and acks.count(3) >= 2, acks


def run(cpus=1, ps2=False, build=True, normal=False):
    name=('normal-' if normal else '')+f'{cpus}-'+('ps2' if ps2 else 'virtio')
    root=gultall.BUILD/'m15e'
    directory=root/name;directory.mkdir(parents=True,exist_ok=True)
    (directory/'result.json').unlink(missing_ok=True)
    (directory/'commands.json').unlink(missing_ok=True)
    if build and normal:
        gultall.build()
    elif build:
        os.environ['GULTALL_M15E_TESTS']='1'
        os.environ['GULTALL_LED_TESTS']='1'
        config=root/'config';config.mkdir(parents=True,exist_ok=True)
        for previous in config.glob('*.jsonc'):previous.unlink()
        for source in (gultall.ROOT/'config/init').glob('shell.jsonc'):
            (config/source.name).write_bytes(source.read_bytes())
        (config/'input-authority.jsonc').write_text(json.dumps(dict(version=1,path='/tests/input_authority_probe',args=['input_authority_probe'],wait='once',startup='completed',grants=[dict(name='default-seat', operations=['consume', 'output'])],input_authority=25)))
        os.environ['GULTALL_INIT_CONFIG']=str(config)
        gultall.build()
    g=Guest(cpus,name,keyboards=0 if ps2 else 2,ps2=ps2,hpet=not ps2,root=root,debug_exit=False)
    artifacts={str(path):hashlib.sha256(path.read_bytes()).hexdigest() for path in [gultall.BUILD/'gultall-fixture.img',gultall.ROOT/'target/x86_64-unknown-none/release/gultall',gultall.FIRMWARE]}
    (g.directory/'qemu-command.json').write_text(json.dumps(g.command,indent=2))
    results=[]
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'),'Milestone 15e',181)
        if not normal:
            for count in range(1,5):
                g.wait('AUTH real key ready',count=count,timeout=60)
                g.tap('a')
            g.wait('INPUT authority PASS')
            authority_evidence(g.text(),ps2)
        g.wait('gultall:/ $ ',timeout=60)
        if not normal:assert 'INPUT authority PASS' in g.text()

        def command(text, expected=None, timeout=60):
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,text+'\n')
            if text == '/tests/console_probe':
                for key_count in range(1,6):
                    if key_count <= 2:
                        g.wait('CONSOLE real key ready',count=key_count)
                        g.tap('a')
                    g.wait('CONSOLE next key ready',count=key_count)
                    g.tap('a')
            g.wait('gultall:/ $ ',count=count+1,timeout=timeout)
            output=g.text()[len(before):]
            assert 'CONSOLE C FAIL' not in output,output
            if expected:assert expected in output,(text,output)
            results.append(dict(command=text,output=output))
            return output

        if not normal:
            output=command('/tests/console_probe','CONSOLE C PASS')
            for marker in ['CONSOLE transitions and stale commits PASS',
                           'CONSOLE delegated READ withdrawal PASS',
                           'CONSOLE sole and concurrent last-thread recovery before VM reaper PASS',
                           'CONSOLE exact frame/slot recovery PASS']:
                assert marker in output, marker
            command('/tests/console_probe_rust','CONSOLE Rust PASS')
            command('/tests/console_probe oom','CONSOLE allocation rollback PASS',timeout=90)
        command('echo edited-finaX\bl','edited-final')
        command('export M15E=console')
        command('printenv M15E','console')
        command('now','UTC')
        command('shell','keyboard seat=')
        command('echo nested-console','nested-console')
        command('export M15E=nested')
        command('exit')
        command('printenv M15E','console')
        command('man --plain ls','SYNOPSIS')
        for manual in ['man','ls','cat','cowsay']:
            before=g.text();count=before.count('gultall:/ $ ');paint=before.count(PAINT)
            type_text(g,'man '+manual+'\n');g.wait(PAINT,count=paint+1)
            g.capture('pager-'+manual)
            if manual=='man':
                g.tap('spc');g.wait(PAINT,count=paint+2)
                g.tap('pgup');g.wait(PAINT,count=paint+3)
                type_text(g,'must-not-replay\n')
            g.tap('q');g.wait('gultall:/ $ ',count=count+1)
            assert 'must-not-replay' not in g.text()[len(before):]
            restored_pixels(g.capture('restored-'+manual))

        # Fault after hiding the cursor and leaving an incomplete colored CSI.
        # Guest.wait rejects USER_FAULT by default; this single expected fault is
        # checked explicitly, while all other fatal/timeout conditions still fail.
        if not normal:
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,'/tests/console_probe crash\n')
            deadline=time.monotonic()+40
            while g.text().count('gultall:/ $ ')<=count:
                assert 'FATAL' not in g.text()[len(before):]
                if time.monotonic()>deadline:raise ValueError(g.text()[-3000:])
                time.sleep(.01)
            output=g.text()[len(before):]
            assert 'USER_FAULT' in output and 'vector=6' in output,output
            prompt_pixels(g.capture('fault-restored'))
            # The expected fault is checked without weakening ordinary waits.
            results.append(dict(command='crash',output=output))
        g.capture('final')
        (g.directory/'commands.json').write_text(json.dumps(results,indent=2))
        (g.directory/'result.json').write_text(json.dumps(dict(cpus=cpus,ps2=ps2,normal=normal,result='PASS',hardware='unverified',sha256=artifacts,commit=subprocess.check_output(['git','rev-parse','HEAD'],cwd=gultall.ROOT,text=True).strip(),dirty=bool(subprocess.check_output(['git','status','--porcelain'],cwd=gultall.ROOT,text=True))),indent=2))
        print(f'M15e {name} PASS')
    finally:
        g.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus',type=int,default=1)
    parser.add_argument('--ps2',action='store_true')
    parser.add_argument('--no-build',action='store_true')
    parser.add_argument('--normal',action='store_true',help='build/test the normal image without private fixtures or hooks')
    args=parser.parse_args()
    run(args.cpus,args.ps2,not args.no_build,args.normal)
