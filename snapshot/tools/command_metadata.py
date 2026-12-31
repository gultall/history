"""Version-1 command definitions: strict validation, self-contained bundles and C tables.

Only the build-time authoring source accepts JSONC. Runtime bundles are ordinary
JSON. All errors name the source and field; JSON syntax errors retain line/column.
"""
import copy
import json
from pathlib import Path
import re
import markdown_validation

ROOT = Path(__file__).resolve().parent.parent
IDENTITY = re.compile(r'[A-Za-z0-9][A-Za-z0-9_.+-]*\Z', re.ASCII)
U64 = 2**64 - 1


def fail(where, message):
    raise ValueError(f'{where}: {message}')


def load_json(raw, where, comments=False):
    try:
        text = raw.decode('utf-8', errors='strict') if isinstance(raw, bytes) else raw
    except UnicodeError as error:
        fail(where, str(error))
    # Preserve offsets/newlines when removing comments. Strings are left intact.
    if comments:
        pattern = re.compile(r'"(?:[^"\\]|\\.)*"|//[^\n]*|/\*[\s\S]*?\*/|/\*[\s\S]*\Z')
        def strip(match):
            s = match[0]
            if s.startswith('"'):
                return s
            if s.startswith('/*') and not s.endswith('*/'):
                fail(where, 'unterminated comment')
            return ''.join('\n' if c == '\n' else ' ' for c in s)
        text = pattern.sub(strip, text)
    # Bound parser recursion before Python's JSON decoder descends.
    depth = 0
    for token in re.finditer(r'"(?:[^"\\]|\\.)*"|[\[\]{}]', text):
        if token[0] in ('[', '{'):
            depth += 1
            if depth > 64:
                fail(where, 'JSON nesting exceeds 64')
        elif token[0] in (']', '}'):
            depth -= 1
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                fail(where, f'duplicate key {key!r}')
            result[key] = value
        return result
    try:
        value = json.loads(text, object_pairs_hook=unique,
                           parse_constant=lambda s: fail(where, f'invalid constant {s}'))
    except (ValueError, RecursionError) as e:
        fail(where, str(e))
    def strings(v):
        if isinstance(v, str):
            if '\0' in v:
                fail(where, 'NUL in string')
            try:
                v.encode('utf-8')
            except UnicodeError:
                fail(where, 'invalid Unicode scalar')
        elif isinstance(v, list):
            for x in v:
                strings(x)
        elif isinstance(v, dict):
            for k, x in v.items():
                strings(k)
                strings(x)
    strings(value)
    return value


def obj(value, required, optional, where):
    if not isinstance(value, dict):
        fail(where, 'expected object')
    missing, unknown = set(required) - value.keys(), value.keys() - set(required) - set(optional)
    if missing or unknown:
        fail(where, f'missing fields {sorted(missing)}, unknown fields {sorted(unknown)}')


def string(value, where, identity=False):
    if not isinstance(value, str) or (identity and not IDENTITY.fullmatch(value)):
        fail(where, 'expected identity' if identity else 'expected string')


def integer(value, where):
    if type(value) is not int or not 0 <= value <= U64:
        fail(where, 'expected u64')


def array(value, where):
    if not isinstance(value, list):
        fail(where, 'expected array')


def typed(value, kind, where):
    if kind == 'u64':
        integer(value, where)
    elif kind == 'flag':
        if type(value) is not bool:
            fail(where, 'expected boolean')
    else:
        string(value, where)


def validate(bundle, where='bundle', source=None):
    """Return a normalized private bundle; resolve prose only for source inputs."""
    b = copy.deepcopy(bundle)
    obj(b, ['version', 'default', 'commands'], [], where)
    if type(b['version']) is not int or b['version'] != 1:
        fail(where, 'unsupported version')
    string(b['default'], where+'.default', True)
    array(b['commands'], where+'.commands')
    if not b['commands']:
        fail(where, 'empty commands')
    identities, kinds = set(), []
    dependencies = []

    def interface(c, loc, depth, top=False):
        if depth > 16:
            fail(loc, 'command hierarchy exceeds 16')
        required = ['id', 'summary', 'parser']
        optional = ['arguments', 'options', 'constraints', 'subcommands', 'prose']
        if top:
            required += ['kind']
            optional += ['aliases']
        obj(c, required, optional+['policy'], loc) if source else obj(c, required+optional, ['policy'], loc)
        string(c['id'], loc+'.id', True)
        string(c['summary'], loc+'.summary')
        for key in ['arguments', 'options', 'constraints', 'subcommands', 'prose'] + (['aliases'] if top else []):
            c.setdefault(key, [])
            array(c[key], loc+'.'+key)
        if top:
            if c['kind'] not in ['program', 'dispatcher', 'applet']:
                fail(loc, 'invalid kind')
            kinds.append(c['kind'])
            for name in [c['id']] + c['aliases']:
                string(name, loc+'.aliases', True)
                if name in identities:
                    fail(loc, 'duplicate identity '+name)
                identities.add(name)
        if c['parser'] not in ['generated', 'documentation-only']:
            fail(loc, 'invalid parser kind')
        parser = c.get('policy')
        if c['parser'] == 'generated' or 'policy' in c:
            obj(parser, ['option_mode', 'double_dash', 'unknown_option', 'short_clusters'], [], loc+'.parser')
            if parser['option_mode'] not in ['leading', 'intermixed', 'literal'] or parser['double_dash'] not in ['terminator', 'operand'] or parser['unknown_option'] not in ['error', 'operand'] or type(parser['short_clusters']) is not bool:
                fail(loc, 'invalid parser policy')
        args = set()
        for i, a in enumerate(c['arguments']):
            aloc = f'{loc}.arguments[{i}]'
            obj(a, ['id', 'metavar', 'summary', 'type', 'min', 'max'], ['default'], aloc)
            for key in ['id', 'metavar', 'summary']:
                string(a[key], aloc+'.'+key, key == 'id')
            if a['id'] in args:
                fail(aloc, 'duplicate argument')
            args.add(a['id'])
            if a['type'] not in ['string', 'u64']:
                fail(aloc, 'invalid argument type')
            integer(a['min'], aloc+'.min')
            if a['max'] is not None:
                integer(a['max'], aloc+'.max')
                if a['max'] < a['min']:
                    fail(aloc, 'max below min')
            if i+1 < len(c['arguments']) and (a['min'] != 1 or a['max'] != 1):
                fail(aloc, 'only final positional may be optional or repeat')
            if 'default' in a:
                typed(a['default'], a['type'], aloc+'.default')
                if a['min'] != 0 or a['max'] != 1:
                    fail(aloc, 'default requires single optional positional')
        options, spellings = {}, set()
        for i, o in enumerate(c['options']):
            oloc = f'{loc}.options[{i}]'
            obj(o, ['id', 'summary', 'type'], ['short', 'long', 'metavar', 'default', 'repeatable'], oloc)
            string(o['id'], oloc+'.id', True)
            string(o['summary'], oloc+'.summary')
            if o['id'] in options:
                fail(oloc, 'duplicate option ID')
            options[o['id']] = o
            if o['type'] not in ['flag', 'string', 'u64']:
                fail(oloc, 'invalid option type')
            o.setdefault('repeatable', False)
            if type(o['repeatable']) is not bool:
                fail(oloc, 'repeatable must be boolean')
            if not ('short' in o or 'long' in o):
                fail(oloc, 'option needs spelling')
            for key in ['short', 'long']:
                if key in o:
                    string(o[key], oloc+'.'+key, True)
                    if key == 'short' and (len(o[key]) != 1 or not o[key].isascii()):
                        fail(oloc, 'short must be one ASCII identity character')
                    spelling = ('-' if key == 'short' else '--') + o[key]
                    if spelling in spellings:
                        fail(oloc, 'duplicate spelling')
                    spellings.add(spelling)
            if 'metavar' in o:
                string(o['metavar'], oloc+'.metavar')
            if 'default' in o:
                typed(o['default'], o['type'], oloc+'.default')
        requires, exclusive = {key: set() for key in options}, []
        for i, constraint in enumerate(c['constraints']):
            cloc = f'{loc}.constraints[{i}]'
            if isinstance(constraint, dict) and set(constraint) == {'exclusive'}:
                refs = constraint['exclusive']
                array(refs, cloc)
                if len(refs) < 2:
                    fail(cloc, 'exclusive needs at least two IDs')
                if any(not isinstance(x, str) for x in refs):
                    fail(cloc, 'option reference must be a string')
                exclusive.append(set(refs))
            elif isinstance(constraint, dict) and set(constraint) == {'requires'}:
                r = constraint['requires']
                obj(r, ['option', 'all'], [], cloc)
                string(r['option'], cloc, True)
                refs = r['all']
                array(refs, cloc)
                if r['option'] not in options or not refs or r['option'] in refs:
                    fail(cloc, 'invalid dependency')
                if any(not isinstance(x, str) for x in refs):
                    fail(cloc, 'option reference must be a string')
                requires[r['option']].update(refs)
            else:
                fail(cloc, 'invalid constraint')
            if any(not isinstance(x, str) or x not in options for x in refs) or len(set(refs)) != len(refs):
                fail(cloc, 'duplicate or unknown option reference')
        for key in requires:
            closure = {key}
            while True:
                expanded = closure | set().union(*(requires[x] for x in closure))
                if expanded == closure:
                    break
                closure = expanded
            if any(len(closure & group) > 1 for group in exclusive):
                fail(loc, 'statically impossible dependency/conflict')
        names = set()
        for i, child in enumerate(c['subcommands']):
            interface(child, f'{loc}.subcommands[{i}]', depth+1)
            if child['id'] in names:
                fail(loc, 'duplicate subcommand')
            names.add(child['id'])
        for i, prose in enumerate(c['prose']):
            ploc = f'{loc}.prose[{i}]'
            obj(prose, ['heading', 'path' if source else 'markdown'], [], ploc)
            string(prose['heading'], ploc+'.heading')
            if source:
                string(prose['path'], ploc+'.path')
                path = (source.parent / prose.pop('path')).resolve()
                if not path.is_relative_to(ROOT):
                    fail(ploc, 'prose path escapes source tree')
                try:
                    prose['markdown'] = path.read_text(encoding='utf-8')
                    prose['markdown'].encode('utf-8')
                except (OSError, UnicodeError) as e:
                    fail(ploc, str(e))
                if '\0' in prose['markdown']:
                    fail(ploc, 'NUL in prose')
                dependencies.append(path)
            string(prose['markdown'], ploc+'.markdown')
            try:
                markdown_validation.validate(prose['markdown'])
            except ValueError as error:
                fail(ploc + (f' ({path})' if source else ''), str(error))
    for i, c in enumerate(b['commands']):
        interface(c, f'{where}.commands[{i}]', 1, True)
    default = next((c for c in b['commands'] if c['id'] == b['default']), None)
    if not default or not ((kinds == ['program']) or (kinds.count('dispatcher') == 1 and kinds.count('applet') == len(kinds)-1 and len(kinds) > 1 and default['kind'] == 'dispatcher')):
        fail(where, 'invalid bundle kind/default combination')
    return b, dependencies


def encode(bundle):
    return json.dumps(bundle, ensure_ascii=False, separators=(',', ':'), allow_nan=False).encode('utf-8')


def compile_definition(path):
    path = Path(path).resolve()
    return validate(load_json(path.read_bytes(), str(path), True), str(path), source=path)


def generate_c(bundle):
    """Emit only parser data into mapped storage; full manuals stay non-ALLOC."""
    lines = ['#include "command.h"']
    def quoted(s):
        if s is None:
            return '0'
        if not isinstance(s, str):
            s = str(s).lower()
        return '"' + ''.join(f'\\{b:03o}' for b in s.encode('utf-8')) + '"'
    def table(name, kind, entries):
        if not entries:
            return '0'
        lines.append(f'static const {kind} {name}[]={{'+','.join(entries)+'};')
        return name
    def interface(c, name):
        if c['parser'] != 'generated':
            fail(c['id'], 'a generated command subtree needs generated interfaces; use documentation-only for the enclosing command')
        children = [interface(x, f'{name}_child_{i}') for i, x in enumerate(c['subcommands'])]
        args = table(name+'_args', 'command_argument', ['{'+','.join([
            quoted(a['id']), quoted(a['metavar']), quoted(a['summary']), quoted(a.get('default')),
            str(a['min'])+'ULL', str(a['max'] or 0)+'ULL', str(int(a['type']=='u64')), str(int(a['max'] is None))])+'}' for a in c['arguments']])
        opts = table(name+'_opts', 'command_option', ['{'+','.join([
            quoted(o['id']), quoted(o.get('short')), quoted(o.get('long')), quoted(o['summary']),
            quoted(o.get('metavar')), quoted(o.get('default')), str(int(o['type']=='u64')),
            str(int(o['type']=='flag')), str(int(o['repeatable']))])+'}' for o in c['options']])
        constraints = []
        for i, k in enumerate(c['constraints']):
            refs = k.get('exclusive', k.get('requires', {}).get('all'))
            t = table(f'{name}_refs_{i}', 'char *const', [quoted(x) for x in refs])
            constraints.append('{'+','.join([quoted(k.get('requires', {}).get('option')), t, str(len(refs))])+'}')
        cons = table(name+'_constraints', 'command_constraint', constraints)
        kids = table(name+'_children', 'command_interface *const', ['&'+x for x in children])
        policy = c['policy']
        lines.append(f'static const command_interface {name}={{'+','.join([
            quoted(c['id']), str(['leading','intermixed','literal'].index(policy['option_mode'])),
            str(int(policy['double_dash']=='terminator')), str(int(policy['unknown_option']=='operand')),
            str(int(policy['short_clusters'])), args, str(len(c['arguments'])), opts, str(len(c['options'])),
            cons, str(len(constraints)), kids, str(len(children))])+'};')
        return name
    default = next(c for c in bundle['commands'] if c['id'] == bundle['default'])
    if default['parser'] == 'generated':
        generated = [(c, interface(c, f'definition_{i}')) for i,c in enumerate(bundle['commands']) if c['parser'] == 'generated']
        default_name = next(name for c,name in generated if c['id'] == bundle['default'])
        lines += ['command_result native_command_result;',
                  'extern int command_main(const gultall_startup *);',
                  '#include "command_entry.h"',
                  'int payload_main(const gultall_startup *s){',
                  f'const command_interface *selected=&{default_name};',
                  'const char *invocation=s->argc?((const char *const*)s->argv)[0]:"";',
                  "for(const char *p=invocation;*p;p++)if(*p=='/')invocation=p+1;"]
        for c,name in generated:
            for identity in [c['id']] + c['aliases']:
                lines.append(f'if(user_equal(invocation,{quoted(identity)}))selected=&{name};')
        lines += ['return command_run(selected,s,command_main);}', '']
    return '\n'.join(lines)+'\n'


def check_elf(path):
    """Post-link invariant: exactly one nonmapped, flags-zero byte-aligned section."""
    import struct
    raw = Path(path).read_bytes()
    header = struct.unpack_from('<16sHHIQQQIHHHHHH', raw)
    offset, stride, count, names = header[6], header[11], header[12], header[13]
    sections = [struct.unpack_from('<IIQQQQIIQQ', raw, offset+i*stride) for i in range(count)]
    strings = sections[names]
    selected = []
    for s in sections:
        start = strings[4]+s[0]
        name = raw[start:raw.index(b'\0', start)]
        if name == b'.gultall.command':
            selected.append(s)
    if len(selected) != 1:
        fail(path, 'expected exactly one command section')
    s = selected[0]
    if s[1] != 1 or s[2] != 0 or s[8] != 1:
        fail(path, 'command section must be PROGBITS, flags 0, align 1')
    for i in range(header[10]):
        p = struct.unpack_from('<IIQQQQQQ', raw, header[5]+i*header[9])
        if p[0] == 1 and s[4] < p[2]+p[5] and p[2] < s[4]+s[5]:
            fail(path, 'command section intersects PT_LOAD')
    validate(load_json(raw[s[4]:s[4]+s[5]], str(path)))
