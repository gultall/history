#!/usr/bin/env python3
"""Boot a provisioned authenticated working disk with a protected local tty."""
import argparse
import fcntl
import hashlib
import json
from pathlib import Path
from m04_command import refresh
from m06_auth_console import run
from boot import memory_size


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image',type=Path)
    parser.add_argument('output',type=Path)
    parser.add_argument('--working-image',type=Path,required=True)
    parser.add_argument('--accelerator',choices=('kvm','tcg'),default='kvm')
    parser.add_argument('--cpus',type=int,default=8)
    parser.add_argument('--memory',default='512M')
    args=parser.parse_args()
    memory_size(args.memory)
    if not 1<=args.cpus<=255:
        parser.error('CPU count must be 1..255')
    image=args.image.resolve();working=args.working_image.resolve()
    if image==working or not working.is_file():
        parser.error('working disk must be a separate existing provisioned disk; use just provision')
    manifest=json.loads(Path(str(image)+'.manifest.json').read_text())
    with image.open('rb') as source:
        actual=hashlib.file_digest(source,'sha256').hexdigest()
    if (manifest.get('sha256')!=actual or manifest.get('kernel_feature')!='authenticated-runtime'
            or manifest.get('memory_backend')!='resource'
            or manifest.get('security_crypto',{}).get('qualification_controls') is not False):
        parser.error('image/receipt is not the current authenticated runtime')
    with working.with_suffix('.lock').open('a') as lock:
        fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        refresh(image,working)
        print('Protected native console. Ctrl-] locks; passwords have no echo. Use logout to stop and reclaim session jobs.',flush=True)
        run(working,args.output,None,cpus=args.cpus,accelerator=args.accelerator,memory=args.memory)


if __name__=='__main__':
    main()
