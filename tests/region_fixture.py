"""Build a capacity-scale ATLAS v4 test bake, not game assets."""
from pathlib import Path
import sys
import json
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from tools import mojave as m

def make():
    # A 512-node connected chain, with markets and posts every few nodes.
    # 96 selected depots incl. legacy hubs. Edges all explicit/verified by
    # fixture construction, not asserted against any real game geography.
    marks = {}
    evidence = dict(npc_factions={0x901:{0xA46E7}}, faction_names={0xA46E7:"NCR",0x02000800:"Zion example"},
                    placements=[])
    for i in range(512):
        fid=i+1
        p=(-200000.+i*750,1000.,8370.)
        kind=2 if i%5==0 else (3 if i%7==0 else 4)
        marks[fid]=dict(cell=7000+i,name=f"Fixture {i}",type=kind,xyz=p,anchor=p,disabled=False)
        if kind==3:
            for j in range(2):
                evidence["placements"].append((0x100000+i*2+j,b"ACHR",0x901,p))
    edges=[dict(a=i,b=i+1,length=750.,path=[marks[i]["xyz"],marks[i+1]["xyz"]]) for i in range(1,512)]
    hubs=[dict(marker=None) for _ in m.HUBS]
    hubs[0]["marker"]=1
    hubs[2]["marker"]=512
    forms={r[3]:(r[1],r[2][0] if r[2] else r[0]) for r in m.FORM_ROLES if r[3]}
    forms[0x901]=(b"NPC_","fixture")
    forms[0x02000800]=(b"FACT","zionexample")
    forms[0x8ED03]=(b"AMMO","ammo9mm")
    forms[0x4240]=(b"AMMO","ammo556mm")
    catalog=m.catalog_forms(forms)
    a=m.atlas(marks,dict.fromkeys(marks,0),edges,hubs,{}, {},forms,evidence,catalog)
    worlds=[dict(id=0xDA726,editor="WastelandNV",policy=1,factions={}),
            dict(id=0x01000011,editor="Sierra",policy=0,factions={}),
            dict(id=0x02000011,editor="Zion",policy=2,factions={0x02000800:3}),
            dict(id=0x03000011,editor="Divide",policy=0,factions={})]
    a["region"]=m.regional_atlas(a,edges,marks,{"markers":{}},worlds,evidence,catalog)
    a["version"]=4
    a["live"]=m.live_atlas(a,edges,evidence)
    a["live"]["actors"]=[dict(faction=0xA46E7,id=0x04000801,count=3,female=True,level=18,name="Fixture NCR Marine")]
    # Exercise a realistic large load order, with a different engine slot
    # for the mod candidate and its commodity. Stress dense regional edges.
    for edge in a["live"]["paths"]:
        p,q=edge["points"][0],edge["points"][-1]
        edge["points"]=[tuple(x+(y-x)*k/23 for x,y in zip(p,q)) for k in range(24)]
    # A deterministic patrol route and freight route, far from default
    # classic lanes, for the live guest handoff.
    r=a["region"]
    path=next(l for l in r["links"] if r["nodes"][l["a"]]["kind"]==2 and l["length"]>=1500 and r["nodes"][l["b"]]["kind"]!=3)
    def key(i):return f"falloutnv.esm:{a['nodes'][i]['id']:06x}"
    data=dict(from_key=key(path["a"]),to_key=key(path["b"]),pos=a["nodes"][path["a"]]["xyz"],duration=(path["length"]+2047)//2048)
    Path(sys.argv[1]).with_name("regional-live-input.json").write_text(json.dumps(data))

    p,q=m.center(m.HUBS[0]),m.center(m.HUBS[1])
    line=[(p[0]+(q[0]-p[0])*j/159,p[1]+(q[1]-p[1])*j/159,8370.) for j in range(160)]
    return m.payload(dict(plugins=[dict(name=n) for n in ["FalloutNV.esm","DeadMoney.esm","HonestHearts.esm","LonesomeRoad.esm","Marines.esp"]+[f"Fixture{i}.esp" for i in range(80)]],
                          grids=[],lanes={0:line},forms=catalog,atlas=a))
if __name__=="__main__":
    Path(sys.argv[1]).write_bytes(make())
