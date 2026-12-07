#!/usr/bin/env python3
"""Try to bounce on every regular enemy (docs/enemies.md, last column).

    enemy_bounce_probe.py

For each type listed in docs/enemies.md it starts a round where the type
is placed (extracted/levels/*/round.json, from make extract). It then
teleports the player near up to 4 placements until an instance is live,
and drops the player onto it from 40, 60 and 80 px while he jumps and
holds Down. Prints "bounced" if the slot turned into the score sparkle
($03), "not bounced" if it did not, and "not found" if no instance went
live. A miss is not evidence that the type can't be bounced on (the
probe also misses the mushroom, which test_bounce_and_touch bounces on).
"""
import sys
import json
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / 'tools'), str(ROOT / 'tools' / 'trace_analyser')]
from libretro_host import LibretroHost
from common.rom import find_rom
import object_census as oc
h=LibretroHost(find_rom(), workdir=str(ROOT/'build'/'emu')); h.calibrate_ram_order(); h.boot_state=h.save_state()
STAGES={'0-0':0,'0-1':1,'0-2':2,'0-3':3,'0-5':4,'1-0':5,'1-1':6,'1-2':7,'1-3':8,'2-0':9,'2-1':10,'2-2':11,'2-3':12,
        **{f'3-{r}':13+r for r in range(10)},'4-0':23,'4-1':24,'4-2':25,'4-3':26,'5-0':27}
P=0xDC00
rows=[l for l in open(ROOT/'docs'/'enemies.md') if l.startswith('| `$')]
res={}
started={}
for l in rows:
    t=int(l.split('`$')[1][:2],16); rounds=l.split('|')[3].split()
    out='not found'
    for rnd in rounds:
        if rnd=='0-4': continue
        d=json.load(open(ROOT/'extracted'/'levels'/rnd/'round.json'))
        recs=[r for g in d['objects']['spawn_list']['groups'].values() for r in g['records'] if r['type']==t]
        recs+= [r for r in d['objects'].get('start_objects',[]) if isinstance(r,dict) and r.get('type')==t]
        if not recs: continue
        st=STAGES[rnd]
        if st not in started:
            assert oc.reach_gameplay_at(h,st); started[st]=h.save_state()
        tried=0
        for r in recs[:4]:
            h.load_state(started[st])
            oc.teleport(h,r['x'],max(16,r['y']-90))
            found=None
            for f in range(90):
                oc.keep_alive(h); h.run(1)
                rr=h.ram(); s=[x for x in oc.SLOTS if x!=P and oc.u16(rr,x)==t and not rr[x+2]&4]
                if s: found=s[0]; break
            if found is None: continue
            tried+=1
            base=h.save_state(); outcome=None
            for dy in (40,60,80):
                h.load_state(base); rr=h.ram()
                oc.teleport(h,oc.s32(rr[found+0x10:found+0x12]),oc.s32(rr[found+0x14:found+0x16])-dy)
                for f in range(50):
                    oc.keep_alive(h); h.run(1,{'C'} if f<2 else {'DOWN'})
                    if h.u16(found)!=t: break
                if h.u16(found)==3: outcome='bounced'; break
            out=outcome or 'not bounced'
            if outcome: break
        if tried: break
    res[t]=out
    print(f'${t:02X}', out, flush=True)
