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
    graph=dict(plugins=[dict(name=n) for n in ["FalloutNV.esm","DeadMoney.esm","HonestHearts.esm","LonesomeRoad.esm","Marines.esp"]+[f"Fixture{i}.esp" for i in range(80)]],
               grids=[],lanes={0:line},forms=catalog,atlas=a)
    if "--heavy" in sys.argv:
        # Exercise every major decoding dimension at its format ceiling.
        # Keep the original chain/hub routes valid and add longer edges
        # (same or greater distance) and long regional paths.
        def line(p,q,n):
            return [tuple(x+(y-x)*k/(n-1) for x,y in zip(p,q)) for k in range(n)]
        legacy=[(*m.center(h),8370.) for h in m.HUBS]
        graph["lanes"]={i:line(legacy[u],legacy[v],1536) for i,(u,v) in enumerate(m.LANES)}
        stations=[(-120000.+i*16000,22000.+(i%2)*5000,8370.) for i in range(7)]
        graph["ranger"]=dict(anchors=[dict(id=0x150000+i,xyz=p) for i,p in enumerate(stations)],
            lanes={i:line(stations[u],stations[v],1536) for i,(u,v) in enumerate(m.RANGER_LANES,10)})
        existing={(u,v) for u,v,_ in a["edges"]}
        for span in range(2,32):
            for u in range(512-span):
                v=u+span
                if (u,v) not in existing and len(a["edges"])<4096:
                    a["edges"].append((u,v,span*750))
                    existing.add((u,v))
        a["edges"].sort()
        items={fid:kind for fid,kind in a["items"]}
        for fid in range(0x100000,0x102100):
            if len(items)==8192:break
            items[fid]=1+fid%3
        a["items"]=sorted(items.items())
        factions=dict(r["factions"])
        for i in range(1024-len(factions)):
            factions[0x04010000+i]=f"Stress faction {i}"
        r["factions"]=sorted(factions.items())
        presence=[(0xA46E7,12)]+[(fid,2) for fid in list(factions)[2:9]]
        for row in r["nodes"]:
            row["actors"]=max(row["actors"],26)
            row["factions"]=presence
        for i in range(508):
            r["worlds"].append(dict(id=0x04001000+i,editor=f"Unmanaged{i}",policy=3,factions=[]))
        r["worlds"][0]["factions"]=presence
        r["worlds"].sort(key=lambda w:w["id"])
        sites=[i for i,row in enumerate(r["nodes"]) if row["kind"]!=0]
        pairs={(l["a"],l["b"]) for l in r["links"]}
        for u in sites:
            for v in sites:
                if 30<=v-u<=63 and (u,v) not in pairs and len(r["links"])<384:
                    r["links"].append(dict(a=u,b=v,length=(v-u)*750,quarry=False,path=list(range(u,v+1))))
                    pairs.add((u,v))
        assert len(r["links"])==384
        r["links"].sort(key=lambda l:(l["a"],l["b"]))
        a["live"]["actors"].extend(dict(faction=0xA46E7,id=0x04010000+i,count=3,female=bool(i%2),level=18,name=f"Stress candidate {i}") for i in range(767))
        a["live"]["paths"]=[dict(a=u,b=v,points=line(a["nodes"][u]["xyz"],a["nodes"][v]["xyz"],40)) for u,v,_ in a["edges"][:768]]
        # Include all original chain edges for the live-geometry cache.
        print("Stress fixture:",len(a["nodes"]),len(a["edges"]),len(a["items"]),len(r["factions"]),len(r["worlds"]),len(r["links"]),len(a["live"]["actors"]),len(a["live"]["paths"]))
    return m.payload(graph)
if __name__=="__main__":
    Path(sys.argv[1]).write_bytes(make())
