#!/usr/bin/env python3
"""Drive actual guest shell via virtio keyboard; never supply command results."""
import argparse
import json
import os
import shutil
import time
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m12c import label_pixels

# US layout, including punctuation needed for shell grammar.
SHIFT = dict(zip('!@#$%^&*()_+{}:"~|<>?', ['1','2','3','4','5','6','7','8','9','0','minus','equal','bracket_left','bracket_right','semicolon','apostrophe','grave_accent','backslash','comma','dot','slash']))
PLAIN = {' ': 'spc', '\n': 'ret', '\b': 'backspace', '-': 'minus', '=': 'equal', '/': 'slash', '.': 'dot', ',': 'comma', "'": 'apostrophe', ';': 'semicolon', '[': 'bracket_left', ']': 'bracket_right', '\\': 'backslash', '`': 'grave_accent'}
def type_text(g, text):
    for ch in text:
        if ch in SHIFT:
            g.key('shift', True)
            g.tap(SHIFT[ch])
            g.key('shift', False)
        elif ch.isupper():
            g.key('shift', True); g.tap(ch.lower()); g.key('shift', False)
        else:
            g.tap(PLAIN.get(ch, ch))

def run(cpus, build=True):
    if build:
        os.environ["GULTALL_SHELL_TESTS"]="1"
        gultall.build()
    g = Guest(cpus, f'console-{cpus}', root=gultall.BUILD/'m13a', debug_exit=False)
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'), gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()), 181)
        assert (gultall.BUILD/'version.jsonc').read_bytes() == (gultall.ROOT/'config/version.jsonc').read_bytes()
        g.wait('gultall:/ $ ')
        g.wait('SPLASH complete: textual console active')
        def command(line, expected=None):
            before=g.text(); count=before.count(' $ ')
            type_text(g,line+'\n')
            g.wait(' $ ', count=count+1)
            out=g.text()[len(before):]
            if expected is not None:
                assert expected in out, (line, out)
            return out
        probe=command('/tests/shell_probe', 'M13A COMMAND PROBE PASS')
        assert 'M13A HEAD BEGIN\none\ntwo\n\nM13A HEAD END' in probe
        assert 'M13A TAIL BEGIN\ntwo\nthree\nM13A TAIL END' in probe
        assert '2 3 13 /probe/lines' in probe and '4 5 21 total' in probe
        assert '1 6 12 /probe/spaces' in probe
        assert '255 256 20480 /probe/large' in probe
        command('help', 'Bare commands search PATH')
        command('false');command('echo $?', '\n1\n')
        command('true');command('echo "$?"', '\n0\n')
        command("echo '$?'", '\n$?\n')
        command('unknown');command('echo $?', '\n127\n')
        command('/bin', 'error');command('echo $?', '\n126\n')
        command('write /bad "unclosed', 'unclosed quote')
        command('stat /bad', 'error -2')
        command('echo one | echo two', 'unsupported syntax')
        command('echo $?', '\n2\n')
        command('mkdir /work /work/sub')
        command('cd /work');assert 'gultall:/work $ ' in g.text()
        command('pwd', '\n/work\n')
        command('cd missing', 'error -2');assert g.text().endswith('gultall:/work $ ')
        command('write text "hello world"')
        command('cat text', 'hello world')
        command('write text hi');command('cat text','\nhi')
        command('write text ""');command('stat text','bytes=0')
        command('write text abc');command('cp text copy');command('cmp text copy')
        command('cp text sub');command('cat sub/text','abc')
        command('cp text text', 'same file');command('cat text','abc')
        command('write copy x');command('cp text copy');command('cmp text copy')
        command('write -- -notes ""');command('rm -- -notes')
        command('rm text copy sub/text');command('rmdir sub');command('ls .')
        command('write data "one"')
        command('head -n 1 data', '\none')
        command('tail -n 1 data', '\none')
        command('wc data', '\n0 1 3 data\n')
        command('write empty ""');command('head empty');command('tail empty');command('wc empty','0 0 0 empty')
        command('cmp data empty','EOF');command('echo $?','\n1\n')
        command('write other two');command('cmp data other','byte 1')
        command('cmp missing other','error');command('echo $?','\n2\n')
        command('head -n 0 data');command('tail -n 0 data')
        command('head -n x data','usage:');command('wc -z data','usage:')
        command('mkdir existing');command('mkdir existing','error -17')
        command('mkdir missing/child','error -2');command('rmdir data','error -20')
        command('rm existing','error -21');command('write existing x','error')
        command('cp empty existing');command('stat existing/empty','bytes=0')
        command('rmdir existing','error -39');command('rm existing/empty');command('rmdir existing')
        command('/bin/echo absolute','absolute')
        command('cp /bin/true ./local');command('./local');command('echo $?','\n0\n')
        command('cp /bin/false ./local');command('./local');command('echo $?','\n1\n')
        command('sleep 0');start=time.monotonic();command('sleep 1');assert time.monotonic()-start>=1
        command('sleep -1','usage:');command('now','America/Denver UTC-')
        command('cowsay hello','< hello >')
        command('clear')
        cleared=framebuffer_lines(g.capture('clear-home'))
        assert cleared[0]=='gultall:/work $' and all(not line for line in cleared[1:]),cleared
        command('echo visible','visible')
        assert 'visible' in framebuffer_lines(g.capture('cleared'))
        command('exit 999','usage:');command('echo $?','\n2\n')
        # Nonempty Ctrl+D preserves input; Backspace still edits it.
        type_text(g,'echo pendingx\b');g.key('ctrl',True);g.tap('d');g.key('ctrl',False)
        before=g.text();count=before.count(' $ ');type_text(g,'\n');g.wait(' $ ',count=count+1);assert '\npending\n' in g.text()[len(before):]
        command('cd /');command('false')
        before=g.text();count=before.count('gultall:/ $ ');g.key('ctrl',True);g.tap('d');g.key('ctrl',False)
        g.wait('gultall:/ $ ',count=count+1);assert 'status=1' in g.text()[len(before):],g.text()[-1000:]
        before=g.text();count=before.count('gultall:/ $ ');type_text(g,'exit 7\n');g.wait('gultall:/ $ ',count=count+1);assert 'status=7' in g.text()[len(before):],g.text()[-1000:]
        assert 'M9C C filesystem PASS' in g.text() and 'M9C Rust filesystem PASS' in g.text()
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus),indent=2)+'\n')
        print(f'M13a shell cpu={cpus}: PASS',flush=True)
    finally:
        g.close()

def startup(cpus,build=True):
    if build:gultall.build()
    g=Guest(cpus,f'startup-{cpus}',root=gultall.BUILD/'m13a',debug_exit=False)
    try:
        g.wait('SPLASH complete: textual console active')
        g.wait('gultall:/ $ ')
        time.sleep(.2)
        lines=framebuffer_lines(g.capture('before-any-input'))
        visible=[line for line in lines if line]
        assert visible[-1]=='gultall:/ $',visible[-8:]
        log=g.text()
        assert log.rfind('gultall:/ $ ')>log.index('SPLASH complete: textual console active')
        assert log.count('init service=shell file=/etc/init/services/shell.jsonc: starting')==1,log
        assert 'init service=keyboard' not in log
        assert log.count('init service=shell file=/etc/init/services/shell.jsonc: configured')==1
        # Successful shell seat synchronization validates its exact consume grant.
        count=log.count('gultall:/ $ ')
        type_text(g,'echo startup\n');g.wait('gultall:/ $ ',count=count+1)
        assert '\nstartup\n' in g.text()
        before=g.text();count=before.count('gultall:/ $ ')
        type_text(g,'exit 7')
        begin=time.monotonic();type_text(g,'\n')
        g.wait('gultall:/ $ ',count=count+1)
        assert time.monotonic()-begin>=.1
        time.sleep(.2)
        visible=[line for line in framebuffer_lines(g.capture('after-respawn')) if line]
        assert visible[-1]=='gultall:/ $',visible[-8:]
        log=g.text()
        assert 'init service=shell file=/etc/init/services/shell.jsonc: exited kind=1 status=7' in log
        assert log.count('init service=shell file=/etc/init/services/shell.jsonc: starting')==2
        count=log.count('gultall:/ $ ')
        type_text(g,'stat /etc/init/services/keyboard.jsonc\n');g.wait('gultall:/ $ ',count=count+1)
        assert 'stat: /etc/init/services/keyboard.jsonc: error -2' in g.text()
        count=g.text().count('gultall:/ $ ')
        type_text(g,'stat /etc/init/services/shell.jsonc\n');g.wait('gultall:/ $ ',count=count+1)
        assert '/etc/init/services/shell.jsonc: file bytes=' in g.text()
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,initial_visible_prompt=True,respawn=True,shell_service=True),indent=2)+'\n')
        print(f'M13a startup prompt/service cpu={cpus}: PASS',flush=True)
    finally:g.close()


def startup_phase(cpus,failure=False):
    """A required one-shot sorts after shell; deferred launch must still wait."""
    name='required-failure' if failure else 'required-delay'
    config=gultall.BUILD/'m13a'/f'{name}-config'
    config.mkdir(parents=True,exist_ok=True)
    for old in config.glob('*.jsonc'):old.unlink()
    for path in (gultall.ROOT/'config/init').glob('*.jsonc'):shutil.copyfile(path,config/path.name)
    required=dict(version=1,startup='completed',path='/bin/false' if failure else '/bin/sleep',
                  args=['false'] if failure else ['sleep','1'],wait='fatal_nonzero',grants=[])
    (config/'zz_required.jsonc').write_text(json.dumps(required))
    previous=os.environ.get('GULTALL_INIT_CONFIG')
    try:
        os.environ['GULTALL_INIT_CONFIG']=str(config)
        gultall.build()
    finally:
        if previous is None:os.environ.pop('GULTALL_INIT_CONFIG',None)
        else:os.environ['GULTALL_INIT_CONFIG']=previous
    g=Guest(cpus,f'{name}-{cpus}',root=gultall.BUILD/'m13a',debug_exit=False)
    try:
        if failure:
            from qualify_m12c import wait
            wait(g,'INIT_FATAL')
            assert 'init: FATAL startup completion failed' in g.text()
            assert 'service=shell file=/etc/init/services/shell.jsonc: starting' not in g.text()
            assert 'gultall:/ $ ' not in g.text()
        else:
            g.wait('gultall:/ $ ');time.sleep(.2)
            log=g.text()
            assert log.index('service=zz_required file=/etc/init/services/zz_required.jsonc: exited kind=1 status=0')<log.index('SPLASH complete: textual console active')<log.index('service=shell file=/etc/init/services/shell.jsonc: starting')<log.index('gultall:/ $ ')
            assert [line for line in framebuffer_lines(g.capture('initial-prompt')) if line][-1]=='gultall:/ $'
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,required_failure=failure),indent=2)+'\n')
        print(f'M13a {name} cpu={cpus}: PASS',flush=True)
    finally:g.close()


def live_echo(cpus,build=True):
    if build:gultall.build()
    g=Guest(cpus,f'live-echo-{cpus}',root=gultall.BUILD/'m13a',debug_exit=False)
    try:
        g.wait('gultall:/ $ ');g.wait('SPLASH complete: textual console active')
        count=g.text().count('gultall:/ $ ')
        type_text(g,'clear\n');g.wait('gultall:/ $ ',count=count+1)
        type_text(g,'echo liveX')
        g.wait('gultall:/ $ echo liveX')
        assert framebuffer_lines(g.capture('typed-before-enter'))[0]=='gultall:/ $ echo liveX'
        type_text(g,'\b')
        g.wait('echo liveX\x08 \x08')
        assert framebuffer_lines(g.capture('backspace-before-enter'))[0]=='gultall:/ $ echo live'
        before=g.text();count=before.count('gultall:/ $ ')
        type_text(g,'\n');g.wait('gultall:/ $ ',count=count+1)
        assert g.text()[len(before):]=='\nlive\ngultall:/ $ ',g.text()[len(before):]
        baseline=framebuffer_lines(g.capture('before-wrapped-edit'))
        import check_framebuffer as fb
        width,_,_=fb.read_ppm(g.capture('dimensions'))
        pending='echo '+('a'*(width//12+2))
        type_text(g,pending);g.wait(pending)
        edited=framebuffer_lines(g.capture('wrapped-input'))
        assert edited!=baseline
        type_text(g,'\b'*len(pending));time.sleep(.1)
        assert framebuffer_lines(g.capture('wrapped-erased'))==baseline
        type_text(g,'\b');time.sleep(.1)
        assert framebuffer_lines(g.capture('empty-backspace'))==baseline
        count=g.text().count('gultall:/ $ ')
        type_text(g,'echo done\n');g.wait('gultall:/ $ ',count=count+1)
        assert '\ndone\n' in g.text()
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,immediate_echo=True,wrapped_backspace=True),indent=2)+'\n')
        print(f'M13a immediate echo/editing cpu={cpus}: PASS',flush=True)
    finally:g.close()


def history(cpus,build=True):
    if build:gultall.build()
    g=Guest(cpus,f'history-{cpus}',root=gultall.BUILD/'m13a',debug_exit=False)
    try:
        g.wait('gultall:/ $ ');g.wait('SPLASH complete: textual console active')
        def capture(name):return framebuffer_lines(g.capture(name))
        def last(name):return [row for row in capture(name) if row][-1]
        def key(code):g.tap(code);time.sleep(.03)
        def enter(expected=None):
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,'\n');g.wait('gultall:/ $ ',count=count+1)
            out=g.text()[len(before):]
            if expected is not None:assert expected in out,out
            return out
        baseline=capture('empty-history')
        key('up');key('down');assert capture('empty-navigation')==baseline
        type_text(g,'false');enter()
        type_text(g,'echo $?');key('esc');assert last('escape-unsubmitted')=='gultall:/ $'
        # Editing/navigation does not reset the foreground status.
        type_text(g,'echo $?');key('up');key('down')
        assert last('status-draft')=='gultall:/ $ echo $?'
        enter('\n1\n')
        type_text(g,'echo first');enter('\nfirst\n')
        type_text(g,'echo second');enter('\nsecond\n')
        type_text(g,'echo draft')
        key('up');assert last('newest')=='gultall:/ $ echo second'
        key('up');assert last('older')=='gultall:/ $ echo first'
        key('up');assert last('raw-status-command')=='gultall:/ $ echo $?'
        key('up');key('up');assert last('oldest-boundary')=='gultall:/ $ false'
        key('down');key('down');assert last('newer')=='gultall:/ $ echo first'
        key('down');assert last('newest-again')=='gultall:/ $ echo second'
        key('down');key('down');assert last('restored-draft')=='gultall:/ $ echo draft'
        key('up');key('esc');assert last('escape-recall')=='gultall:/ $'
        key('down');assert last('escape-clears-draft')=='gultall:/ $'
        key('up');type_text(g,'\bX');assert last('edited-recall')=='gultall:/ $ echo seconX'
        enter('\nseconX\n')
        key('up');assert last('executed-recall-stored')=='gultall:/ $ echo seconX'
        key('up');assert last('original-preserved')=='gultall:/ $ echo second'
        key('esc')
        # A wrapped line is erased in full, without leaving trailing cells.
        import check_framebuffer as fb
        width,_,_=fb.read_ppm(g.capture('dimensions'))
        type_text(g,'clear');enter()
        baseline=capture('before-wrapped-escape')
        pending='echo '+('a'*(width//12+2))
        type_text(g,pending);key('esc');assert capture('wrapped-escape')==baseline
        # Long submitted entries survive storage growth and are editable on recall.
        type_text(g,'echo ');g.repeated('a',4500)
        pending='echo '+('a'*4500);g.wait(pending)
        enter()
        key('up');g.wait(pending,count=2)
        count=g.text().count('gultall:/ $ ')
        key('esc');g.wait('gultall:/ $ ',count=count+1)
        assert last('escape-long-recall')=='gultall:/ $'
        # Escape restores ordinary EOF semantics; history is session-local.
        type_text(g,'not executed');key('esc')
        count=g.text().count('gultall:/ $ ')
        g.key('ctrl',True);g.tap('d');g.key('ctrl',False)
        g.wait('gultall:/ $ ',count=count+1);time.sleep(.1)
        baseline=capture('fresh-session');key('up');key('down')
        assert capture('fresh-session-no-history')==baseline
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,cpus=cpus,history=True,escape=True,draft_restore=True,respawn_reset=True),indent=2)+'\n')
        print(f'M13a history/Up/Down/Escape cpu={cpus}: PASS',flush=True)
    finally:g.close()


def smoke(cpus):
    """Final default image, without optional test programs/configuration."""
    os.environ.pop('GULTALL_SHELL_TESTS',None)
    gultall.build()
    inventory=json.loads((gultall.BUILD/'payload_inventory.json').read_text())
    assert 'shell_probe' not in inventory
    for name in gultall.COMMANDS:
        assert inventory[name]=='/bin/'+name
        assert (gultall.ROOT/'payloads/commands'/f'{name}.c').is_file()
        assert (gultall.BUILD/f'{name}.elf').is_file()
    g=Guest(cpus,f'default-{cpus}',root=gultall.BUILD/'m13a',debug_exit=False)
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'),gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()),181)
        g.wait('gultall:/ $ ');g.wait('SPLASH complete: textual console active')
        for line,expect in [('help','Bare commands search PATH'),('write /default \"final image\"',''),('cat /default','final image'),("''",'empty command'),('echo $?','\n127\n'),('now','America/Denver UTC-')]:
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,line+'\n');g.wait('gultall:/ $ ',count=count+1)
            assert expect in g.text()[len(before):]
        g.capture('console')
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,default_image=True,cpus=cpus),indent=2)+'\n')
        print(f'M13a final default image cpu={cpus}: PASS',flush=True)
    finally:g.close()

if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--cpus',type=int,default=4)
    parser.add_argument('--no-build',action='store_true')
    parser.add_argument('--history-only',action='store_true')
    parser.add_argument('--startup-phase',choices=['delay','failure'])
    parser.add_argument('--startup-only',action='store_true')
    parser.add_argument('--live-echo-only',action='store_true')
    parser.add_argument('--normal-smoke',action='store_true')
    args=parser.parse_args()
    if args.history_only:history(args.cpus,not args.no_build)
    elif args.startup_phase:startup_phase(args.cpus,args.startup_phase=='failure')
    elif args.startup_only:startup(args.cpus,not args.no_build)
    elif args.live_echo_only:live_echo(args.cpus,not args.no_build)
    elif args.normal_smoke:smoke(args.cpus)
    else:run(args.cpus,not args.no_build)
