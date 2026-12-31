#!/usr/bin/env python3
"""Controlled QEMU CMOS source -> UTC -> real now, without host conversion."""
import argparse
import json
import re
import time
import gultall
from qualify_m11c import Guest
from qualify_m13a import type_text


def boot_time(name,base,pattern,rollover=False):
    original=gultall.command
    def command(*args,**kwargs):
        return original(*args,**kwargs)+['-rtc',f'base={base},clock=vm']
    gultall.command=command
    g=None
    try:
        g=Guest(4,name,root=gultall.BUILD/'m13a-clock',debug_exit=False)
        g.wait('gultall:/ $ ')
        g.wait('SPLASH complete: textual console active')
        def now():
            before=g.text();count=before.count('gultall:/ $ ')
            type_text(g,'now\n');g.wait('gultall:/ $ ',count=count+1)
            return g.text()[len(before):]
        first=now()
        assert re.search(pattern,first),(base,first)
        if rollover:
            # Real monotonic timer wait crosses the selected local date boundary.
            count=g.text().count('gultall:/ $ ')
            type_text(g,'sleep 25\n');g.wait('gultall:/ $ ',count=count+1,timeout=40)
            second=now();assert '2026-01-01 00:00:' in second,second
        elif 'error' not in pattern:
            time.sleep(1.2);second=now();assert first!=second,(first,second)
        g.capture('now')
        (g.directory/'result.json').write_text(json.dumps(dict(passed=True,base=base,pattern=pattern),indent=2)+'\n')
        print(f'M13a RTC {name}: PASS',flush=True)
    finally:
        if g:g.close()
        gultall.command=original


def run(selected=None):
    # Exact transition instants additionally have pure conversion unit vectors.
    for name,base,pattern in [
        ('winter','2026-01-15T19:00:00',r'2026-01-15 12:00:.*MST .*UTC-07:00'),
        ('summer','2026-07-15T18:00:00',r'2026-07-15 12:00:.*MDT .*UTC-06:00'),
        ('spring-before','2026-03-08T08:59:00',r'2026-03-08 01:59:.*MST .*UTC-07:00'),
        ('spring-after','2026-03-08T09:00:00',r'2026-03-08 03:00:.*MDT .*UTC-06:00'),
        ('fall-before','2026-11-01T07:59:00',r'2026-11-01 01:59:.*MDT .*UTC-06:00'),
        ('fall-after','2026-11-01T08:00:00',r'2026-11-01 01:00:.*MST .*UTC-07:00'),
        ('invalid-source','1999-01-01T00:00:00',r'UTC source unavailable: error -61'),
        ('unsupported-history','2006-01-01T12:00:00',r'America/Denver supports 2007..2099: error -34'),
    ]:
        if not selected or name in selected:boot_time(name,base,pattern)
    if not selected or 'rollover' in selected:boot_time('rollover','2026-01-01T06:59:40',r'2025-12-31 23:59:.*MST .*UTC-07:00',True)

if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--case',action='append');args=parser.parse_args();run(args.case)
