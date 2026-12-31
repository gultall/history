"""The production semantic parser/layout, under ASan/UBSan and fallible storage."""
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
import markdown_validation

ROOT=Path(__file__).resolve().parent.parent
ANSI=re.compile(r'\x1b\[[0-9;?]*[a-zA-Z]')

class MarkdownTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp=tempfile.TemporaryDirectory()
        cls.binary=Path(cls.temp.name)/'markdown'
        subprocess.run(['clang','-DGULTALL_SYSCALL_TEST','-Wall','-Wextra','-Werror','-g','-fsanitize=address,undefined',
                        str(ROOT/'tools/markdown_unit.c'),str(ROOT/'payloads/lib/markdown.c'),'-o',str(cls.binary)],check=True)
    @classmethod
    def tearDownClass(cls):cls.temp.cleanup()
    def render(self,text,width=80,rich=False,fail=None):
        env={**os.environ,'ASAN_OPTIONS':'detect_leaks=0'}
        if fail is not None:env['FAIL_AFTER']=str(fail)
        p=subprocess.run([str(self.binary),str(width),str(int(rich))],input=text.encode(),capture_output=True,env=env)
        self.assertIn(p.returncode,[0,1],p.stderr)
        self.assertNotIn(b'Sanitizer',p.stderr)
        return p
    def test_blocks_and_content(self):
        text='# Header\n\nA **bold** paragraph\nsoft newline `literal ** code` [site](https://example.com).\n\n- first item\n12. second item\n\n```c**\na|b\t café\n```\n\n![image](file.png) <html> [reference][id]\n'
        out=self.render(text).stdout.decode()
        self.assertIn('A bold paragraph soft newline literal ** code site (https://example.com).',out)
        self.assertIn('c**\na|b     café',out)
        self.assertIn('![image](file.png) <html> [reference][id]',out)
        self.assertEqual(self.render('Use `ls | cat`.').stdout,b'Use ls | cat.\n')
        self.assertNotIn('\x1b',out)
        rich=self.render(text,rich=True).stdout.decode()
        self.assertIn('caf?',rich);self.assertIn('\x1b[',rich)
    def test_nested_styles_and_attributes(self):
        text='[outer [warn]{.warning} after]{fg=green bg="blue"} normal [unknown]{.future size=huge}\n'
        out=self.render(text,rich=True).stdout.decode()
        self.assertIn('\x1b[0;22;32;44mouter ',out)
        self.assertIn('\x1b[0;1;93;44mwarn',out)
        self.assertIn('\x1b[0;22;32;44m after',out)
        self.assertIn('\x1b[0;22;39;49m normal unknown',out)
        self.assertEqual(self.render(text).stdout.decode(),'outer warn after normal unknown\n')
        self.assertEqual(self.render('**bold `**` literal**').stdout,b'bold ** literal\n')
        self.assertEqual(self.render('**outer [**inner**]{fg=red} after**').stdout,b'outer inner after\n')
        self.assertEqual(self.render('[code `]`]{.tip future="x}y"}').stdout,b'code ]\n')
        self.assertIn('31;44',self.render('[x]{.warning fg=red bg=blue}',rich=True).stdout.decode())
    def test_controls_unicode_and_wrapping(self):
        text='x\x1b[2J\x07\x7f\x85\t café é中\n'
        plain=self.render(text).stdout.decode()
        self.assertIn(r'x\x1b[2J\x07\x7f\x85',plain)
        self.assertIn('café é中',plain)
        rich=self.render(text,rich=True).stdout.decode()
        self.assertIn('caf? ??',rich)
        for width in [1,2,3,4,7,20,80,200]:
            literal=self.render('`a  b  c`',width).stdout.decode().replace('\n','')
            self.assertEqual(literal,'a  b  c')
            p=self.render('alphabet soup overlongwordhere\n\n```\n0123456789abcdefghij\n```\n',width)
            self.assertEqual(p.returncode,0,p.stderr)
            self.assertTrue(all(len(line)<=width for line in p.stdout.decode().splitlines()))
            self.assertIn('0123456789abcdefghij',p.stdout.decode().replace('\n',''))
    def test_tables_alignment_escapes_and_vertical(self):
        text='Left | Middle | Right\n:--- | :---: | ---:\nsmall | a long cell that wraps | z\na\\|b | **bold** | final\n'
        for width in [1,2,4,6,7,10,20,80,200]:
            p=self.render(text,width);self.assertEqual(p.returncode,0,p.stderr)
            out=p.stdout.decode();self.assertTrue(all(len(line)<=width for line in out.splitlines()),out)
            flat=out.replace(' ','').replace('\n','')
            if width>=80:
                for word in ['Left','Middle','Right','small','final']:self.assertIn(word,flat)
            from collections import Counter
            expected=('LeftMiddleRight'*(2 if width<7 else 1)+'smallalongcellthatwrapsza|bboldfinal')
            self.assertEqual(Counter(flat.replace('|','')),Counter(expected.replace('|','')))
        self.assertIn('a|b',self.render(text).stdout.decode())
        self.assertIn('z',self.render(text,4).stdout.decode())
        # Large tables cross several growth boundaries of field, width and cell buffers.
        header=' | '.join('Column'+str(i) for i in range(200))
        text=header+'\n'+' | '.join(['---']*200)+'\n'+ ' | '.join(['value']*200)+'\n'
        self.assertEqual(self.render(text,160).returncode,0)
    def test_invalid_markup_generation_and_guest_match(self):
        bad=['**unclosed','`unclosed','[x](unclosed','[x]{fg=purple}', '[x]{.tip .warning}',
             '[x]{fg=red fg=blue}', '[x]{fg="red}', '[x]{bg}', '```\nopen',
             'a | b\n--- | --\nx | y', 'a | b\n--- | ---\nx | y | z']
        for text in bad:
            with self.subTest(text=text):
                p=self.render(text);self.assertEqual(p.returncode,1);self.assertEqual(p.stdout,b'')
                with self.assertRaises(ValueError):markdown_validation.validate(text)
        text='ok'
        for _ in range(16):text='['+text+']{.tip}'
        self.assertEqual(self.render(text).returncode,0)
        self.assertEqual(self.render('['+text+']{.tip}').returncode,1)
    def test_allocation_sweep_partial_table_and_rows(self):
        text='# Title\n\n'+ ('[a **nested** style]{.warning bg=blue} longword '*30)+'\n\nA | B | C\n---|---|---\n'+('a long cell | **bold** | words\n'*60)
        reached=False
        for fail in range(1000):
            p=self.render(text,15,True,fail)
            if p.returncode==0:reached=True;break
            self.assertEqual(p.stdout,b'');self.assertEqual(p.stderr,b'insufficient memory\n')
        self.assertTrue(reached)

    def test_concurrent_validator_first_use(self):
        script = (
            'import subprocess, sys, threading\n'
            f'sys.path.insert(0, {str(ROOT / "tools")!r})\n'
            'import markdown_validation\n'
            'real_run = subprocess.run\n'
            'compiles = 0\n'
            'def counting_run(cmd, *args, **kwargs):\n'
            '    global compiles\n'
            '    if cmd and cmd[0] == "clang":\n'
            '        compiles += 1\n'
            '    return real_run(cmd, *args, **kwargs)\n'
            'subprocess.run = counting_run\n'
            'barrier = threading.Barrier(8)\n'
            'errors = []\n'
            'def worker(i):\n'
            '    barrier.wait()\n'
            '    try:\n'
            '        if i == 0:\n'
            '            try:\n'
            '                markdown_validation.validate("**unclosed")\n'
            '            except ValueError:\n'
            '                return\n'
            '            errors.append("missing ValueError")\n'
            '        else:\n'
            '            markdown_validation.validate(f"concurrent text {i}")\n'
            '    except Exception as exc:\n'
            '        errors.append(repr(exc))\n'
            'threads = [threading.Thread(target=worker, args=(i,)) for i in range(8)]\n'
            'for t in threads: t.start()\n'
            'for t in threads: t.join()\n'
            'assert not errors, errors\n'
            'assert compiles == 1, f"expected 1 compile, got {compiles}"\n'
        )
        for attempt in range(8):
            with self.subTest(attempt=attempt):
                result = subprocess.run([sys.executable, '-c', script], capture_output=True, text=True)
                self.assertEqual(result.returncode, 0, result.stderr or result.stdout)
