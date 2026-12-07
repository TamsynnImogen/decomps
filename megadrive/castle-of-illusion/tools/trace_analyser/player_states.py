#!/usr/bin/env python3
"""Player states under scripted input (docs/player.md, "States").

    player_states.py

Each line: a scenario and the sequence of distinct values the player's
state (+$03) took. Stages as in docs/levels.md; the player is kept alive
except in the death run.
"""
import sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]
from libretro_host import LibretroHost
from common.rom import find_rom
import object_census as oc
h=LibretroHost(find_rom(), workdir=str(ROOT / 'build' / 'emu')); h.calibrate_ram_order(); h.boot_state=h.save_state()
src=open(ROOT / 'tests' / 'integration' / 'test_emulator_frames.py').read()
ns={'pytest':None,'PLAYER':0xDC00}
exec(src[src.index('def _start_stage'):src.index('def _drop_player')],ns)
P=0xDC00
def seq(keys_per_frame,alive=True):
    out=[]
    for k in keys_per_frame:
        if alive: oc.keep_alive(h)
        h.run(1,k); s=h.u8(P+3)
        if not out or out[-1]!=s: out.append(s)
    return [hex(x) for x in out]
def tele(x,y): oc.teleport(h,x,y)
ns['_start_stage'](h,0)
for i in range(400):
    oc.keep_alive(h); h.run(1)
print('settled state',hex(h.u8(P+3)),'y',h.u16(P+0x14),'vy',h.u32(P+0x1C))
base=h.save_state()
def run(name,keys,alive=True,setup=None):
    h.load_state(base)
    if setup: setup()
    print(f'{name:28s}',seq(keys,alive))
N=set()
run('idle',[N]*60)
run('walk right',[{'RIGHT'}]*60)
run('walk left',[{'LEFT'}]*60)
run('crouch',[{'DOWN'}]*40)
run('jump',[{'C'}]*3+[N]*60)
run('jump left',[{'C','LEFT'}]*3+[{'LEFT'}]*60)
run('long jump hold',[{'C'}]*45+[N]*40)
run('bounce stance',[{'C'}]*3+[{'DOWN'}]*60)
run('throw standing',[{'A'}]*3+[N]*30)
run('throw air',[{'C'}]*3+[N]*5+[{'A'}]*3+[N]*40)
run('throw crouching',[{'DOWN'}]*10+[{'DOWN','A'}]*3+[{'DOWN'}]*30)
run('look up',[{'UP'}]*40)
for st,name,x,y,keys in [(9,'slide 2-0 type4',234*16+8,3*16-20,[N]*80),(24,'swim 4-1',2*16+8,18*16-20,[N]*60+[{'C'}]*10+[N]*30),(6,'sink 1-1',62*16+8,24*16-30,[N]*200),(21,'spikes 3-8',None,None,None)]:
    if x is None: continue
    ns['_start_stage'](h,st); h.run(200); tele(x,y); print(f'{name:28s}',seq(keys))
# hurt and death
ns['_start_stage'](h,2)
h.write(0xF322,(1).to_bytes(2,'big')); h.write(0xF324,(1).to_bytes(2,'big'))
tele(18*16+8,14*16-40); print(f'{"death (pit, last try)":28s}',seq([N]*300,alive=False))
# hurt by mushroom (stage 0)
ns['_start_stage'](h,0); tele(1400,140); h.run(60)
a=[0xD000+0x40*k for k in range(48) if h.u16(0xD000+0x40*k)==0x50][0]
tele(h.u16(a+0x10)-40,h.u16(a+0x14)-2); h.run(2)
def seqp(keys):
    out=[]
    for k in keys:
        h.run(1,k); s=h.u8(P+3)
        if not out or out[-1]!=s: out.append(s)
    return [hex(x) for x in out]
print(f'{"hurt (walk into mushroom)":28s}',seqp([{'RIGHT'}]*60), 'power',h.u16(0xF322))
ns['_start_stage'](h,9); h.run(200); tele(234*16+8,3*16-40)
print(f'{"slide 2-0 long":28s}',seqp([set()]*200+[{'RIGHT'}]*60+[{'C'}]*3+[set()]*60))
ns['_start_stage'](h,0); h.run(400)
print(f'{"walk 400 frames right":28s}',seqp([{'RIGHT'}]*400))

# trigger zones: $0F in 2-0 (state $29), $8F in 3-1 (state $2B)
import json
for rnd,st,t in (('2-0',9,0x0F),('3-1',14,0x8F)):
    d=json.load(open(ROOT / 'extracted' / 'levels' / rnd / 'round.json'))
    recs=[r for r in d['objects']['start_objects']['records'] if r['type']==t]
    print(rnd,hex(t),[(r['x'],r['y'],r['param']) for r in recs])
    for r in recs[:3]:
        ns['_start_stage'](h,st); h.run(100)
        oc.teleport(h,r['x']-60,r['y']-30)
        out=[]
        for f in range(200):
            oc.keep_alive(h); h.run(1,{'RIGHT'} if f<120 else set())
            s=(h.u8(P+3),h.u8(0xF44D),h.u8(0xF452),h.u8(0xF448+0x0) if False else 0)
            if not out or out[-1][1:]!=s: out.append((f,)+s)
        print('  zone at',r['x'],r['y'],'param',r['param'],'->',[(f,hex(a),b,c) for f,a,b,c,_ in out][:14],'pos',h.u16(P+0x10),h.u16(P+0x14),'gs',hex(h.u16(0xF300)))
