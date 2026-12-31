"""Production guest man hosted under sanitizers with ordinary-file syscall adapters."""
import copy
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest
import command_metadata as cm
from test_command_metadata import command


class ManTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp=tempfile.TemporaryDirectory()
        cls.directory=Path(cls.temp.name)
        flags=['clang','-DGULTALL_SYSCALL_TEST','-g','-fsanitize=address,undefined','-I',str(cm.ROOT/'payloads/lib')]
        obj=cls.directory/'man.o'
        subprocess.run(flags+['-DGULTALL_GENERATED_COMMAND','-Dpayload_main=command_main','-c',str(cm.ROOT/'payloads/commands/man.c'),'-o',str(obj)],check=True)
        b,_=cm.compile_definition(cm.ROOT/'payloads/commands/definitions/man.jsonc')
        source=cls.directory/'definition.c';source.write_text(cm.generate_c(b))
        cls.binary=cls.directory/'man-test'
        subprocess.run(flags+[str(cm.ROOT/'tools/man_unit.c'),str(source),str(obj)]+
                       [str(cm.ROOT/f'payloads/lib/{module}.c') for module in ['command','manual','manual_elf','manual_plain','markdown','manual_output','manual_pager']]+['-o',str(cls.binary)],check=True)

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    def setUp(self):
        self.root=self.directory/'root'
        shutil.rmtree(self.root,ignore_errors=True)
        (self.root/'bin').mkdir(parents=True)
        self.bundle,_=cm.validate(command(),source=cm.ROOT/'sample.jsonc')

    def invoke(self,*args,status=0,diagnostics=None,**env):
        result=subprocess.run([str(self.binary),*args],capture_output=True,env={**os.environ,'ASAN_OPTIONS':'detect_leaks=0',
            'MAN_ROOT':str(self.root),'MAN_PATH':'/bin',**{k:str(v) for k,v in env.items()}},check=True)
        suffix=f'status={status}\n'.encode()
        self.assertTrue(result.stderr.endswith(suffix),(args,result.stdout,result.stderr))
        if diagnostics is not None or status==0:
            self.assertEqual(result.stderr[:-len(suffix)].decode(),diagnostics or '')
        for line in result.stderr[:-len(suffix)].splitlines():
            self.assertTrue(line.startswith(b'man: '),line)
            self.assertNotIn(line,result.stdout)
        if '--plain' in args or int(env.get('COLUMNS',80))<=0 or int(env.get('ROWS',25))<2:self.assertNotIn(b'\x1b',result.stdout)
        return result.stdout.decode()

    def external(self,name,bundle=None):
        path=self.root/'usr/man'/name/'manual.json';path.parent.mkdir(parents=True,exist_ok=True)
        path.write_bytes(cm.encode(bundle or self.bundle));return path

    def elf(self,name,bundle=None):
        # Minimal valid ELF header plus a real section table; man never executes it.
        raw=cm.encode(bundle or self.bundle)
        names=b'\0.shstrtab\0.gultall.command\0'
        header=struct.pack('<16sHHIQQQIHHHHHH',b'\x7fELF\x02\x01\x01'+b'\0'*9,2,62,1,0,0,64,0,64,56,0,64,3,1)
        sh0=b'\0'*64
        sh1=struct.pack('<IIQQQQIIQQ',1,3,0,0,256,len(names),0,0,1,0)
        sh2=struct.pack('<IIQQQQIIQQ',11,1,0,0,256+len(names),len(raw),0,0,1,0)
        path=self.root/'bin'/name;path.write_bytes(header+sh0+sh1+sh2+names+raw);return path

    def test_plain_identity_alias_and_external(self):
        self.elf('sample')
        self.assertIn('SYNOPSIS',self.invoke('--plain','sample'))
        self.assertIn('NAME',self.invoke('--plain','/bin/sample',MAN_PATH=''))
        self.invoke('sample',COLUMNS=-95)
        self.elf('renamed')
        self.external('renamed',dict(self.bundle,default='sample'))
        self.invoke('--plain','renamed',status=1,diagnostics='man: documentation identity or applet mismatch\n')
        self.bundle['commands'][0]['aliases']=['alias']
        self.elf('alias')
        self.assertIn('Requested identity: alias',self.invoke('--plain','alias'))
        self.external('alias')
        (self.root/'bin/alias').unlink()
        self.assertIn('External manual',self.invoke('--plain','alias',MAN_PATH=''))
        self.invoke('--plain','sample/',status=2)
        self.invoke('--plain','/missing/sample',status=1)

    def test_applets_external_and_embedded_same_rules(self):
        self.bundle['commands'][0]['kind']='dispatcher'
        child=copy.deepcopy(self.bundle['commands'][0]);child.update(kind='applet',id='cat',aliases=['kitty'])
        self.bundle['commands'].append(child)
        for external in [False,True]:
            if external:
                (self.root/'bin/sample').unlink();self.external('sample')
            else:self.elf('sample')
            self.assertIn('Dispatcher: sample',self.invoke('--plain','--applet','kitty','sample'))
            self.invoke('--plain','--applet','missing','sample',status=1)
            self.external('other')
            self.invoke('--plain','--applet','cat','other',status=1)
        self.external('cat')
        self.invoke('--plain','--applet','cat','cat',status=1)

    def test_hostile_prose_and_allocation_sweep(self):
        self.bundle['commands'][0]['prose']=[dict(heading='Danger\x1b[31m',markdown='x\x1b[2J\x07\x7f\x85\t café\n'+'long text '*3000)]
        self.elf('sample')
        out=self.invoke('--plain','sample',SHORT_WRITE=3)
        self.assertIn('\\x1b[2J\\x07\\x7f\\x85     café',out)
        success=False
        for i in range(1000):
            result=subprocess.run([str(self.binary),'--plain','sample'],capture_output=True,env={**os.environ,'ASAN_OPTIONS':'detect_leaks=0','MAN_ROOT':str(self.root),'MAN_PATH':'/bin','FAIL_AFTER':str(i),'PAGER_KEYS':'q'},check=True)
            self.assertIn(result.stderr.splitlines()[-1],[b'status=0',b'status=1'])
            self.assertNotIn(b'\x1b',result.stdout)
            if result.stderr==b'status=0\n':
                success=True;break
            self.assertNotIn(b'NAME\n',result.stdout)
            self.assertTrue(b'insufficient memory' in result.stderr or b'allocation failed' in result.stderr)
        self.assertTrue(success)
        for failure in [dict(ZERO_OUTPUT=1),dict(OUTPUT_FAIL_AFTER=0),dict(OUTPUT_FAIL_AFTER=3)]:
            self.invoke('--plain','sample',status=1,diagnostics='man: output failed\n',**failure)
        self.invoke('--plain','sample',status=1,READ_FAIL_AFTER=2)

    def test_malformed_elf_and_no_fallback(self):
        path=self.elf('sample');original=path.read_bytes()
        self.external('sample')
        def mutate(offset,fmt,value):
            raw=bytearray(original);struct.pack_into(fmt,raw,offset,value);return raw
        for raw in [mutate(64+128+8,'<Q',2),mutate(64+128+24,'<Q',65),
                    mutate(64+128+32,'<Q',2**64-1),mutate(62,'<H',99),
                    original[:-1],original.replace(b'"version":1',b'"version":2')]:
            path.write_bytes(raw)
            out=self.invoke('--plain','sample',status=1)
            self.assertNotIn('External manual',out)
        # Extended section-count and string-index encoding.
        raw=bytearray(original);struct.pack_into('<H',raw,60,0);struct.pack_into('<H',raw,62,65535)
        struct.pack_into('<Q',raw,64+32,3);struct.pack_into('<I',raw,64+40,1)
        path.write_bytes(raw);self.invoke('--plain','sample')
        # Valid ELF with no section table selects fallback.
        raw=bytearray(original[:64]);struct.pack_into('<Q',raw,40,0);struct.pack_into('<H',raw,60,0);struct.pack_into('<H',raw,62,0)
        path.write_bytes(raw);self.assertIn('External manual',self.invoke('--plain','sample'))

    def test_nested_usage_and_preparation_failures(self):
        c=self.bundle['commands'][0]
        c['arguments']=[dict(id='project',metavar='PROJECT',summary='Project',type='string',min=1,max=1)]
        c['options']=[dict(id='flag'+str(i),long='flag'+str(i),summary='Flag '+str(i),type='flag',repeatable=False,default=True) for i in range(90)]
        c['constraints']=[dict(requires=dict(option='flag0',all=['flag1']))]
        child=copy.deepcopy(c);child.pop('kind');child.pop('aliases');child.update(id='run',arguments=[],options=[],constraints=[])
        c['subcommands']=[child]
        self.elf('sample')
        out=self.invoke('--plain','sample')
        self.assertIn('sample [OPTIONS] [--] <PROJECT> run [--]',out)
        self.assertIn('--flag0 requires all of --flag1',out)
        for i in range(1000):
            result=subprocess.run([str(self.binary),'--plain','sample'],capture_output=True,env={**os.environ,'ASAN_OPTIONS':'detect_leaks=0','MAN_ROOT':str(self.root),'MAN_PATH':'/bin','FAIL_AFTER':str(i),'PAGER_KEYS':'q'},check=True)
            if result.stderr==b'status=0\n':break
            self.assertTrue(result.stderr.endswith(b'status=1\n'));self.assertTrue(b'insufficient memory' in result.stderr or b'allocation failed' in result.stderr);self.assertNotIn(b'NAME\n',result.stdout)
        else:self.fail('allocation sweep did not reach success')

    def test_rich_output_geometry_and_checked_restoration(self):
        self.bundle['commands'][0]['prose']=[dict(heading='Details',markdown='[outer **bold**]{fg=green} café\n')]
        self.elf('sample')
        out=self.invoke('sample',SHORT_WRITE=3,PAGER_KEYS='q')
        self.assertTrue(out.startswith('\x18\x1b[0m\x1b[?25h\x1b[?25l'))
        self.assertTrue(out.endswith('\x18\x1b[0m\x1b[?25h\r\x1b[25;1H\x1b[2K\r'))
        self.assertIn('caf?',out)
        self.invoke('sample',ROWS=-95)
        # Fail the very first control write once: cleanup still succeeds.
        out=self.invoke('sample',status=1,diagnostics='man: output failed\n',OUTPUT_FAIL_AT=0,PAGER_KEYS='q')
        self.assertIn('\x18\x1b[0m\x1b[?25h\r',out)
        for key in ['OUTPUT_FAIL_AT','ZERO_AT']:
            failures=0;success=False
            for index in range(2000):
                p=subprocess.run([str(self.binary),'sample'],capture_output=True,env={**os.environ,'ASAN_OPTIONS':'detect_leaks=0','MAN_ROOT':str(self.root),'MAN_PATH':'/bin','PAGER_KEYS':'q',key:str(index),'SHORT_WRITE':'3'},check=True)
                self.assertNotIn(b'Sanitizer',p.stderr)
                self.assertIn(p.stderr.splitlines()[-1],[b'status=0',b'status=1',b'status=3'])
                if p.stderr.endswith(b'status=3\n'):
                    failures+=1;self.assertIn(b'man: terminal restoration failed\n',p.stderr)
                elif p.stderr==b'status=0\n':success=True;break
                else:self.assertEqual(p.stderr,b'man: output failed\nstatus=1\n')
                self.assertNotIn(b'man: ',p.stdout)
            self.assertTrue(success);self.assertGreater(failures,0)
        self.invoke('sample',status=3,OUTPUT_FAIL_AFTER=0,PAGER_KEYS='q')
        self.invoke('sample',status=3,ZERO_OUTPUT=1,PAGER_KEYS='q')
        self.invoke('sample',status=3,OUTPUT_FAIL_AFTER=2,PAGER_KEYS='q')

    def test_pager_navigation_boundaries_and_fallback(self):
        import re
        self.bundle['commands'][0]['prose']=[dict(heading='Long',markdown='\n\n'.join('row '+str(i) for i in range(90)))]
        self.elf('sample')
        out=self.invoke('sample',PAGER_KEYS='UuDduU'+'D'*70+'dq',ROWS=5)
        positions=[tuple(map(int,m)) for m in re.findall(r'man rows (\d+)-(\d+)/(\d+)',out)]
        self.assertEqual([p[0] for p in positions[:5]],[1,5,6,5,1])
        self.assertEqual(positions[-1][1],positions[-1][2])
        self.assertEqual(positions[-1][0],positions[-1][2]-3)
        for env in [dict(),dict(COLUMNS=-95),dict(ROWS=1),dict(ROWS=-95)]:
            plain=self.invoke('sample',**env)
            self.assertNotIn('\x1b',plain);self.assertIn('row 89',plain)
        self.assertNotIn('\x1b',self.invoke('--plain','sample',PAGER_KEYS='E'))

    def test_pager_input_loss_held_keys_and_active_failure(self):
        self.elf('sample')
        self.invoke('sample',PAGER_KEYS='!q')
        self.invoke('sample',PAGER_KEYS='qq',HELD_Q=1)
        self.invoke('sample',status=1,diagnostics='man: input read failed\n',PAGER_KEYS='q',HELD_Q=1)
        self.invoke('sample',status=1,PAGER_KEYS='E')
        out=self.invoke('sample',status=1,diagnostics='man: input resynchronization failed\n',PAGER_KEYS='!q',SYNC_ERROR=1)
        self.assertIn('\x18\x1b[0m\x1b[?25h\r',out)
        self.invoke('sample',PAGER_KEYS='!q',GROW_SNAPSHOT=1,ALLOW_ACTIVE_ALLOCATION=1)
        out=self.invoke('sample',status=1,diagnostics='man: insufficient memory during input resynchronization\n',PAGER_KEYS='Aq',GROW_SNAPSHOT=1,ALLOW_ACTIVE_ALLOCATION=1)
        self.assertIn('\x18\x1b[0m\x1b[?25h\r',out)
        self.invoke('sample',status=1,PAGER_KEYS='Aq',GROW_SNAPSHOT=1,
                    ALLOW_ACTIVE_ALLOCATION=1,ACTIVE_FAIL_AFTER=1)
        self.invoke('sample',status=3,PAGER_KEYS='Aq',GROW_SNAPSHOT=1,
                    ALLOW_ACTIVE_ALLOCATION=1,FAIL_CLEANUP=1,
                    diagnostics='man: insufficient memory during input resynchronization\nman: terminal restoration failed\n')

    def test_rich_preparation_exhaustion_and_invalid_runtime_markup(self):
        self.bundle['commands'][0]['prose']=[dict(heading='Large',markdown='A | B\n---|---\n'+('**bold** text | [styled]{.warning}\n'*200))]
        self.elf('sample')
        for i in range(2000):
            p=subprocess.run([str(self.binary),'sample'],capture_output=True,env={**os.environ,'ASAN_OPTIONS':'detect_leaks=0','MAN_ROOT':str(self.root),'MAN_PATH':'/bin','FAIL_AFTER':str(i),'PAGER_KEYS':'q'},check=True)
            if p.stderr==b'status=0\n':break
            self.assertTrue(p.stderr.endswith(b'status=1\n'));self.assertNotIn(b'\x1b',p.stdout);self.assertNotIn(b'NAME\n',p.stdout)
            self.assertTrue(b'insufficient memory' in p.stderr or b'allocation failed' in p.stderr)
        else:self.fail('rich allocation sweep never succeeded')
        self.bundle['commands'][0]['prose'][0]['markdown']='[bad]{fg=invalid}'
        self.elf('sample')
        self.invoke('sample',status=1,diagnostics='man: invalid manual markup\n')
