import copy
import unittest
from pathlib import Path
import command_metadata as cm


def command():
    return dict(version=1, default='sample', commands=[dict(
        id='sample', summary='A sample', kind='program', parser='generated',
        policy=dict(option_mode='leading', double_dash='terminator', unknown_option='error', short_clusters=False))])


class MetadataTests(unittest.TestCase):
    def test_normalization_and_strict_bundle(self):
        b, deps = cm.validate(command(), source=cm.ROOT/'sample.jsonc')
        self.assertEqual(deps, [])
        self.assertEqual(cm.validate(cm.load_json(cm.encode(b), 'roundtrip'))[0], b)
        self.assertRaises(ValueError, cm.validate, command())

    def test_jsonc_and_invalid_syntax(self):
        self.assertEqual(cm.load_json(b'{/*x*/"x":"//",//line\n"y":2}', 'test', True), dict(x='//', y=2))
        for raw in [b'{"x":1,"x":2}', b'{"x":1,}', b'/*unfinished', b'{"x":"\\u0000"}',
                    b'{"x":"\\ud800"}', b'{"x":"\xc0\xaf"}', b'['*65+b'0'+b']'*65]:
            with self.subTest(raw=raw):
                self.assertRaises((ValueError, UnicodeError), cm.load_json, raw, 'test', True)
        self.assertRaises(ValueError, cm.load_json, b'/*x*/{}', 'test')

    def test_constraints_defaults_and_invalid_references(self):
        b = command()
        c = b['commands'][0]
        c['options'] = [dict(id=k, long=k, type='flag', summary=k, default=True) for k in ['a', 'b', 'c']]
        c['constraints'] = [dict(exclusive=['a', 'b']), dict(requires=dict(option='c', all=['a']))]
        cm.validate(b, source=cm.ROOT/'sample.jsonc')
        for constraint in [dict(exclusive=['a','a']), dict(exclusive=['a','missing']),
                           dict(requires=dict(option='a', all=['a'])),
                           dict(requires=dict(option='c', all=['a','b']))]:
            bad = copy.deepcopy(b)
            bad['commands'][0]['constraints'].append(constraint)
            self.assertRaises(ValueError, cm.validate, bad, source=cm.ROOT/'sample.jsonc')

    def test_unknown_fields_defaults_and_prose(self):
        b = command()
        b['commands'][0]['mystery'] = True
        self.assertRaises(ValueError, cm.validate, b, source=cm.ROOT/'sample.jsonc')
        b = command()
        b['commands'][0]['prose'] = [dict(heading='Notes', path='missing.md')]
        self.assertRaises(ValueError, cm.validate, b, source=cm.ROOT/'sample.jsonc')
        b['commands'][0]['prose'][0]['path'] = '/etc/passwd'
        self.assertRaises(ValueError, cm.validate, b, source=cm.ROOT/'sample.jsonc')
        b = command()
        b['commands'][0]['arguments'] = [dict(id='x', metavar='X', summary='x', type='u64', min=0, max=1, default=-1)]
        self.assertRaises(ValueError, cm.validate, b, source=cm.ROOT/'sample.jsonc')

    def test_identity_and_kinds(self):
        b = command()
        b['commands'][0]['aliases'] = ['sample']
        self.assertRaises(ValueError, cm.validate, b, source=cm.ROOT/'sample.jsonc')
        b = command()
        b['commands'][0]['kind'] = 'applet'
        self.assertRaises(ValueError, cm.validate, b, source=cm.ROOT/'sample.jsonc')


class RuntimeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        import subprocess
        import tempfile
        cls.temp = tempfile.TemporaryDirectory()
        cls.directory = Path(cls.temp.name)
        cls.flags = ['clang', '-DGULTALL_SYSCALL_TEST', '-g', '-fsanitize=address,undefined',
                     '-I', str(cm.ROOT/'payloads/lib')]
        cls.sources = [str(cm.ROOT/'tools/command_metadata_unit.c'),
                       str(cm.ROOT/'payloads/lib/manual.c'), str(cm.ROOT/'payloads/lib/manual_elf.c'),
                       str(cm.ROOT/'payloads/lib/command.c')]
        cls.binary = cls.directory/'manual-test'
        subprocess.run(cls.flags+cls.sources+['-o',str(cls.binary)],check=True)

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    def capture(self, binary, args, failure=-1):
        import subprocess
        import os
        return subprocess.run([str(binary),*map(str,args)],text=True,capture_output=True,
                              env={**os.environ,'FAIL_AFTER':str(failure),'ASAN_OPTIONS':'detect_leaks=0'},check=True)

    def run_binary(self, binary, args, failure=-1):
        result = self.capture(binary, args, failure)
        self.assertEqual(result.stderr,'')
        return result.stdout

    def diagnostic(self, binary, args):
        result = self.capture(binary, args)
        self.assertEqual(result.stdout, '')
        return result.stderr

    def check_allocation_routes(self, binary, args, budgets, success):
        for budget in budgets:
            with self.subTest(budget=budget):
                result = self.capture(binary, args, budget)
                if result.stderr:
                    self.assertIn('allocation', result.stderr)
                    self.assertEqual(result.stdout, '')
                else:
                    self.assertIn(success, result.stdout)

    def runtime(self, raw, identity=None, applet=None, failure=-1):
        path=self.directory/'bundle.json'
        path.write_bytes(raw)
        return self.run_binary(self.binary,['json',path]+([identity] if identity else [])+([applet] if applet else []),failure)

    def test_shared_valid_invalid_fixtures(self):
        b,_=cm.validate(command(),source=cm.ROOT/'sample.jsonc')
        self.assertIn('valid=1',self.runtime(cm.encode(b)))
        cases=[b'{"x":1,"x":2}',b'/*x*/{}',b'{"x":1,}',b'{"x":"\\u0000"}',
               b'{"x":"\\ud800"}', b'{"x":"\xc0\xaf"}', b'['*65+b'0'+b']'*65]
        bad=copy.deepcopy(b);bad['commands'][0]['unknown']=True;cases.append(cm.encode(bad))
        bad=copy.deepcopy(b);bad['commands'][0]['aliases']=['sample'];cases.append(cm.encode(bad))
        for raw in cases:
            with self.subTest(raw=raw[:80]):
                self.assertIn('valid=0',self.runtime(raw))
                with self.assertRaises((ValueError,UnicodeError)):
                    cm.validate(cm.load_json(raw,'shared'))

    def test_documentation_only_policy_parity(self):
        b,_=cm.validate(command(),source=cm.ROOT/'sample.jsonc')
        c=b['commands'][0];c['parser']='documentation-only'
        policy=c.pop('policy')
        # Absence is valid; every present policy must be a complete object.
        for value in ['absent',policy,None,False,0,'policy',[],{},
                      {**policy,'short_clusters':None}]:
            fixture=copy.deepcopy(b)
            if value!='absent':fixture['commands'][0]['policy']=value
            valid=value=='absent' or value==policy
            with self.subTest(policy=value):
                self.assertIn('valid='+str(int(valid)),self.runtime(cm.encode(fixture)))
                for source in [None,cm.ROOT/'sample.jsonc']:
                    if valid:
                        normalized,_=cm.validate(fixture,source=source)
                        self.assertEqual(normalized,fixture)
                    else:
                        with self.assertRaises(ValueError):
                            cm.validate(fixture,source=source)

    def test_identity_and_applets(self):
        b,_=cm.validate(command(),source=cm.ROOT/'sample.jsonc')
        for kind in ['program','dispatcher']:
            b['commands'][0]['kind']=kind
            b['commands'][0]['aliases']=['alias']
            if kind=='dispatcher':
                child=copy.deepcopy(b['commands'][0]);child.update(id='cat',aliases=['kitty'],kind='applet');b['commands'].append(child)
            raw=cm.encode(b)
            for name,applet,valid in [('sample',None,True),('alias',None,True),('other',None,False),
                                      ('sample','cat',kind=='dispatcher'),('other','cat',False),
                                      ('cat','cat',False),('sample','missing',False)]:
                result=self.runtime(raw,name,applet)
                self.assertIn('valid=1',result)
                self.assertEqual('selected=0' not in result,valid,(name,applet,result))

    def test_generated_parser(self):
        import subprocess
        b=command();c=b['commands'][0]
        c['policy']['short_clusters']=True
        c['options']=[dict(id=k,short=k,long=k,type='flag',summary=k,default=True) for k in ['a','b','c']]
        c['options'].append(dict(id='number',short='n',long='number',type='u64',summary='Number',default=10))
        c['constraints']=[dict(exclusive=['a','b']),dict(requires=dict(option='c',all=['a']))]
        c['arguments']=[dict(id='file',metavar='FILE',summary='file',type='string',min=0,max=None)]
        b,_=cm.validate(b,source=cm.ROOT/'sample.jsonc')
        source=self.directory/'generated.c';source.write_text(cm.generate_c(b))
        binary=self.directory/'parser-test'
        subprocess.run(self.flags+['-DPARSER_TEST']+self.sources+[str(source),'-o',str(binary)],check=True)
        self.assertIn('a=0:true',self.run_binary(binary,[]))
        self.assertIn('number=1:18446744073709551615',self.run_binary(binary,['-n18446744073709551615']))
        for args,message in [(['-ab'],'conflicting'),(['-c'],'requires'),(['-a','-a'],'repeated'),
                             (['-n','18446744073709551616'],'decimal'),(['--missing'],'unknown')]:
            self.assertIn(message,self.diagnostic(binary,args))
        self.assertIn('arg=-n',self.run_binary(binary,['--','-n']))
        self.assertIn('arg=-a',self.run_binary(binary,['file','-a']))
        self.check_allocation_routes(binary, ['-a','-c','file'], range(5), 'arg=file')

    def test_cmp_generated_entry(self):
        import subprocess
        b,_=cm.compile_definition(cm.ROOT/'payloads/commands/definitions/cmp.jsonc')
        source=self.directory/'cmp-generated.c';source.write_text(cm.generate_c(b))
        obj=self.directory/'cmp.o';binary=self.directory/'cmp-entry-test'
        subprocess.run(self.flags+['-Wall','-Wextra','-Werror','-DGULTALL_GENERATED_COMMAND',
            '-Dpayload_main=command_main','-c',str(cm.ROOT/'payloads/commands/cmp.c'),'-o',str(obj)],check=True)
        subprocess.run(self.flags+['-Wall','-Wextra','-Werror','-Dutility_main=payload_main',
            str(cm.ROOT/'tools/cmp_unit.c'),str(source),str(obj),
            str(cm.ROOT/'payloads/lib/command.c'),'-o',str(binary)],check=True)
        # Original equal/different/I/O regressions plus parser allocation,
        # normalized argv allocation, usage, and failed/zero diagnostic writes.
        for case in range(17):
            with self.subTest(case=case):
                self.assertIn('PASS',self.run_binary(binary,[case]))

    def test_native_definitions(self):
        for path in (cm.ROOT/'payloads/commands/definitions').glob('*.jsonc'):
            with self.subTest(path=path):
                b,deps=cm.compile_definition(path)
                self.assertTrue(deps)
                self.assertIn('valid=1',self.runtime(cm.encode(b)))

    def test_subcommand_scope_and_failure_cleanup(self):
        import subprocess
        b=command();c=b['commands'][0]
        c['arguments']=[dict(id='project',metavar='PROJECT',summary='project',type='string',min=1,max=1)]
        c['options']=[dict(id='a',short='a',type='flag',summary='a',default=True)]
        child=copy.deepcopy(c);child.pop('kind');child['id']='run'
        child['arguments']=[];child['options'].append(dict(id='c',short='c',type='flag',summary='c'))
        child['constraints']=[dict(requires=dict(option='c',all=['a']))]
        c['subcommands']=[child]
        b,_=cm.validate(b,source=cm.ROOT/'sample.jsonc')
        source=self.directory/'nested.c';source.write_text(cm.generate_c(b))
        binary=self.directory/'nested-test'
        subprocess.run(self.flags+['-DPARSER_TEST']+self.sources+[str(source),'-o',str(binary)],check=True)
        out=self.run_binary(binary,['-a','project','run'])
        self.assertIn('interface=run',out);self.assertIn('ancestors=1',out);self.assertIn('a=0:true',out)
        self.assertIn('requires',self.diagnostic(binary,['-a','project','run','-c']))
        self.check_allocation_routes(binary, ['-a','project','run','-a','-c'], range(12), 'interface=run')

    def test_policies_and_literal_operands(self):
        import subprocess
        for mode,terminator,unknown,args,wanted in [
            ('leading','terminator','error',['file','-a'],'a=0:true'),
            ('intermixed','terminator','error',['file','-a'],'a=1:true'),
            ('literal','operand','error',['-a','--'],'arg=--'),
            ('leading','operand','error',['--'],'arg=--'),
            ('leading','terminator','operand',['-az'],'a=0:true'),
            ('leading','terminator','operand',['--unknown'],'arg=--unknown')]:
            b=command();c=b['commands'][0]
            c['policy'].update(option_mode=mode,double_dash=terminator,unknown_option=unknown,short_clusters=True)
            c['options']=[dict(id='a',short='a',type='flag',summary='a',default=True)]
            c['arguments']=[dict(id='items',metavar='ITEM',summary='items',type='string',min=0,max=None)]
            b,_=cm.validate(b,source=cm.ROOT/'sample.jsonc')
            source=self.directory/'policy.c';source.write_text(cm.generate_c(b));binary=self.directory/'policy-test'
            subprocess.run(self.flags+['-DPARSER_TEST']+self.sources+[str(source),'-o',str(binary)],check=True)
            with self.subTest(mode=mode,terminator=terminator,unknown=unknown,args=args):
                self.assertIn(wanted,self.run_binary(binary,args))

    def test_runtime_schema_constraint_and_depth_parity(self):
        b=command();c=b['commands'][0]
        c['options']=[dict(id=k,short=k,type='flag',summary=k,default=True) for k in ['a','b','c']]
        c['constraints']=[dict(exclusive=['a','b']),dict(requires=dict(option='c',all=['a']))]
        b,_=cm.validate(b,source=cm.ROOT/'sample.jsonc')
        self.assertIn('valid=1',self.runtime(cm.encode(b)))
        cases=[]
        for constraint in [dict(exclusive=['a','a']),dict(exclusive=['a','missing']),
                           dict(requires=dict(option='c',all=['a','b'])),
                           dict(requires=dict(option='a',all=['a']))]:
            bad=copy.deepcopy(b);bad['commands'][0]['constraints'].append(constraint);cases.append(bad)
        for value in [-1,2**64,True,'10']:
            bad=copy.deepcopy(b);bad['commands'][0]['arguments']=[dict(id='n',metavar='N',summary='n',type='u64',min=0,max=1,default=value)];cases.append(bad)
        for bad in cases:
            raw=cm.encode(bad)
            self.assertIn('valid=0',self.runtime(raw))
            self.assertRaises(ValueError,cm.validate,bad)
        b,_=cm.validate(command(),source=cm.ROOT/'sample.jsonc');child=b['commands'][0]
        for depth in range(2,18):
            nested=copy.deepcopy(child);nested.pop('kind',None);nested.pop('aliases',None)
            child['subcommands']=[nested];child=nested
            raw=cm.encode(b)
            if depth<=16:
                self.assertIn('valid=1',self.runtime(raw));cm.validate(b)
            else:
                self.assertIn('valid=0',self.runtime(raw));self.assertRaises(ValueError,cm.validate,b)


if __name__ == '__main__':
    unittest.main()
