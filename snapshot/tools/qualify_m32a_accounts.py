#!/usr/bin/env python3
"""Inspect the account store on a disposable two-account Bitblast fixture."""

import argparse
import ctypes
import ctypes.util
import json
from pathlib import Path
import re
import struct
import subprocess
import tempfile

import disk_layout
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_retained import with_crc


def debugfs(volume, command):
    result = subprocess.run(['debugfs', '-R', command, volume], check=True, capture_output=True)
    return result.stdout, result.stderr


def read(volume, path):
    data, diagnostic = debugfs(volume, f'cat {path}')
    if diagnostic.count(b'\n') != 1:
        raise ValueError(diagnostic)
    return data


def stat(volume, path, kind, uid, mode):
    info = debugfs(volume, f'stat {path}')[0].decode()
    assert f'Type: {kind}' in info, info
    assert int(re.search(r'Mode:\s+(\d+)', info)[1], 8) == mode, info
    assert int(re.search(r'User:\s+(\d+)', info)[1]) == uid, info
    return tuple(int(re.search(rf'{field}:\s+(\d+)', info)[1]) for field in ('Inode', 'Generation'))


def verify(path, directory, automatic):
    part = layout(path).parts[-1]
    volume = disk_layout.extract_partition(path, part, directory / 'data.ext4')
    raw = read(volume, '/state/accounts')
    stat(volume, '/state', 'directory', 0, 0o700)
    stat(volume, '/state/accounts', 'regular', 0, 0o600)
    version, = struct.unpack_from('<I', raw, 8)
    assert version in (1, 2)
    assert raw[:40] == with_crc(struct.pack('<8sII16sI', b'PNGUACCT', version, 1000,
                                            part.identity.bytes_le, 3))
    records = struct.Struct('<IIIBB2x32sIIII16s32s' + ('16s' if version == 2 else '') + 'I')
    assert len(raw) == 40 + 3 * records.size
    admin, alice, root = tuple(records.iter_unpack(raw[40:]))
    admin_bytes = struct.pack('<IIIBB2x32s64x', 1, 0, 0, 0, 13, b'Administrator')
    if version == 2:
        assert len({record[12] for record in (admin, alice, root)}) == 3
        assert all(record[12] != bytes(16) for record in (admin, alice, root))
        admin_bytes += admin[12]
    assert admin == records.unpack(with_crc(admin_bytes))
    lib = ctypes.CDLL(ctypes.util.find_library('argon2') or 'libargon2.so.1')
    derive = lib.argon2id_hash_raw
    derive.argtypes = [ctypes.c_uint32] * 3 + [ctypes.c_void_p, ctypes.c_size_t] * 3
    enrolled = (root, alice)
    for record, (name, password), uid in zip(enrolled, FIXTURE_ACCOUNTS, (1000, 1001)):
        record_uid, inode, generation, enabled, size, stored, scheme, memory, passes, lanes, salt, digest = record[:12]
        assert (record_uid, enabled, scheme, memory, passes, lanes) == (uid, 1, 1, 65536, 3, 4)
        assert stored[:size].decode() == name
        assert stat(volume, f'/home/{name}', 'directory', uid, 0o700) == (inode, generation)
        if version == 2:
            acl = directory / f'{name}.acl'
            _, diagnostic = debugfs(volume, f'ea_get -f {acl} /home/{name} trusted.gultall.acl')
            assert acl.is_file(), diagnostic
            assert acl.read_bytes() == (bytes([1, 1, 0, 0]) + record[12] +
                                        bytes([15, 0, 0, 0, 11, 9, 0, 0, 15, 9, 0, 0]))
        output = ctypes.create_string_buffer(len(digest))
        secret = password.encode()
        assert derive(passes, memory, lanes, secret, len(secret), salt, len(salt), output, len(output)) == 0
        assert output.raw == digest
        assert secret not in raw
    assert root[10] != alice[10], 'accounts reused a salt'
    setting = '/state/automatic-login.json'
    if automatic:
        stat(volume, setting, 'regular', 0, 0o600)
        assert json.loads(read(volume, setting)) == {'version': 1, 'account_id': 1001}
    else:
        _, diagnostic = debugfs(volume, f'stat {setting}')
        assert b'File not found' in diagnostic, diagnostic
    print('Fresh account store: two valid verifiers, durable homes, owner, disabled Administrator, '
          f'automatic login {"Alice" if automatic else "off"}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('data_disk', type=Path)
    parser.add_argument('--automatic', action='store_true', help='expect automatic login for fixture account alice')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='gultall-accounts-') as directory:
        verify(args.data_disk, Path(directory), args.automatic)
