#!/usr/bin/env python3
"""Drive two real virtio keyboards; guest code validates native input records."""
import argparse
import hashlib
import json
import os
import socket
import subprocess
import time
import gultall


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1, 4], default=4)
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--ram', type=int, default=128, help='guest memory in MiB')
    args = parser.parse_args()
    if not args.no_build:
        gultall.build(qualification=True, keyboard_only=True)
    directory = gultall.BUILD / 'm11b'
    directory.mkdir(exist_ok=True)
    log = directory / f'cpu{args.cpus}.log'
    qmp_path = directory / f'cpu{args.cpus}.qmp'
    qmp_path.unlink(missing_ok=True)
    command = gultall.command(args.cpus, args.ram, f'file:{log}') + [
        '-vga', 'none', '-device', 'VGA,id=display0',
        '-device', 'secondary-vga,id=display1',
        '-device', 'virtio-keyboard-pci,id=kbd0,display=display0',
        '-device', 'virtio-keyboard-pci,id=kbd1,display=display1',
        '-qmp', f'unix:{qmp_path},server=on,wait=off']
    started = time.monotonic()
    result = {'command': command, 'status': 'failed', 'cpus': args.cpus, 'ram_mib': args.ram,
              'source_commit': subprocess.check_output(['git','rev-parse','HEAD'],cwd=gultall.ROOT,text=True).strip(),
              'source_dirty': bool(subprocess.check_output(['git','status','--porcelain'],cwd=gultall.ROOT,text=True)),
              'host_tools': gultall.host_tool_versions(),
              'sha256': {str(p): hashlib.sha256(p.read_bytes()).hexdigest() for p in [gultall.FIRMWARE, gultall.BUILD/'gultall-fixture.img',gultall.ROOT/'target/x86_64-unknown-none/release/gultall']}}
    stderr = (directory/f'cpu{args.cpus}.stderr').open('wb')
    proc = subprocess.Popen(command, cwd=gultall.ROOT, stdout=stderr, stderr=stderr,
                            env={**os.environ,'TMPDIR':str(gultall.BUILD)})
    def wait_for(token, timeout=35):
        deadline = time.monotonic()+timeout
        while time.monotonic()<deadline:
            text = log.read_text(errors='replace') if log.exists() else ''
            if 'FATAL' in text or proc.poll() is not None:
                raise ValueError(f'guest stopped waiting for {token}: {text[-1800:]}')
            if token in text:
                return
            time.sleep(.01)
        raise ValueError(f'timeout waiting for {token}')
    try:
        deadline = time.monotonic()+10
        while not qmp_path.exists():
            if proc.poll() is not None or time.monotonic()>deadline:
                raise ValueError('QMP startup failed')
            time.sleep(.01)
        with socket.socket(socket.AF_UNIX) as sock:
            sock.connect(str(qmp_path))
            sock.settimeout(10)
            stream = sock.makefile('rwb', buffering=0)
            json.loads(stream.readline())
            def qmp(name, arguments=None):
                stream.write((json.dumps({'execute':name,'arguments':arguments or {}})+'\n').encode())
                while True:
                    response=json.loads(stream.readline())
                    if 'error' in response:
                        raise ValueError(response)
                    if 'return' in response:
                        return response['return']
            qmp('qmp_capabilities')
            def key(display, code, down, delay=.025):
                qmp('input-send-event',{'device':f'display{display}','events':[
                    {'type':'key','data':{'down':down,'key':{'type':'qcode','data':code}}}]})
                if delay:
                    time.sleep(delay)
            wait_for('M11B READY input')
            key(0,'shift',True)
            key(0,'a',True); key(0,'a',False)
            key(1,'b',True); key(1,'b',False)
            wait_for('M11B READY shared')
            for _ in range(16):
                key(0,'a',True);key(0,'a',False)
            wait_for('M11B READY overflow')
            for _ in range(40):
                key(0,'a',True);key(0,'a',False)
            wait_for('M11B READY transport')
            for _ in range(100):
                key(0,'a',True,0);key(0,'a',False,0)
            wait_for('M11B READY recovery')
            key(0,'c',True);key(0,'c',False)
            wait_for('M11B READY survivor')
            key(1,'d',True);key(1,'d',False)
            wait_for('M11B READY rust')
            key(1,'e',True);key(1,'e',False)
        proc.wait(timeout=15)
        result['returncode']=proc.returncode
        text=log.read_text(errors='replace')
        required=['M11B_TEST shared PASS','M11B_TEST input PASS','M11B_TEST overflow PASS','M11B_TEST transport PASS',
                  'M11B_TEST lifetime PASS','M11B_TEST Rust input PASS', 'M11B_TEST cancellation PASS',
                  'M11B_TEST registration PASS', 'M11B_TEST complete PASS']
        if proc.returncode!=33 or 'FATAL' in text or 'USER_FAULT' in text or any(text.count(t)!=1 for t in required):
            raise ValueError('guest validation failed')
        result['status']='passed'
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        result['error']=str(error)
    finally:
        if proc.poll() is None:
            proc.kill();proc.wait()
        stderr.close()
        qmp_path.unlink(missing_ok=True)
    result['elapsed_seconds']=time.monotonic()-started
    (directory/f'cpu{args.cpus}.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result,indent=2))
    if result['status']!='passed':
        raise SystemExit(1)

if __name__=='__main__':
    main()
