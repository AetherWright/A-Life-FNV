"""Run mod.wasm against a small Wasmtime host. No game files required."""
import json
import sys

from wasmtime import Config, Engine, Store, WasiConfig
from wasmtime.component import Component, FuncType, Linker, Variant

from roadside import Road, record

split = "--split" in sys.argv
CORE = "alife-fnv"
PATROLS = "alife-patrols"
RAIDERS = "alife-raiders"
owners = {}
workers = {}
exports = []
unreachable = set()
rpc_calls = []
road = Road()
agents = {}
saved = {}
subscriptions = set()
days = 0.0
menu = False
limit = 12
serial = 0
settings_values = {"live_party_limit":1, "native_pathing":False, "custom_trade":False} if "--quiet" in sys.argv else {}
notices = []


def register(spec, owner=CORE):
    global serial
    assert spec.kind in ("caravan", "squad")
    assert getattr(spec, "world-id") == 0xDA726
    assert getattr(spec, "stream-out-radius") >= getattr(spec, "stream-in-radius") + 128
    assert getattr(spec, "agent-key") not in [getattr(a, "agent-key") for a in agents.values()]
    if len(agents) >= limit:
        return Variant("err", record(code="failed", message="quota"))
    serial += 1
    spec.handle = record(token=serial, kind="sim-agent")
    spec.state = "virtual-offscreen"
    spec.yaw = 0.0
    setattr(spec, "waypoint-index", 0)
    setattr(spec, "materialized-ref", None)
    agents[serial] = spec
    owners[serial] = owner
    return Variant("ok", spec.handle)


def remove_agent(handle, owner):
    assert owners.pop(handle.token) == owner
    del agents[handle.token]


def update(handle, pos, route, speed, payload, owner=CORE):
    assert owners[handle.token] == owner
    spec = agents[handle.token]
    assert 0 <= speed <= 2000
    spec.pos, spec.route, spec.speed = pos, route, speed
    if payload is not None:
        spec.payload = payload


def script(name, params, result):
    if name=="ALife_Actors": return 27
    if name=="ALife_Regional": return 24
    if name=="ALife_RegionalTraffic": return 25
    if name=="ALife_Worlds": return 26
    if name=="ALife_Logistics": return 23
    if name=="ALife_Atlas": return 22
    if name=="ALife_Approach":
        return 21
    if name == "ALife_Gates":
        return 20
    if name == "ALife_Modules":
        return 19
    if name in ("ALife_Record","ALife_Road"):
        return 17 if name=="ALife_Record" else 18
    if name in ("ALife_Shops","ALife_Deliveries"):
        assert len(params)==1 and params[0].optional == (name=="ALife_Deliveries")
        return 15 if name=="ALife_Shops" else 16
    if name in ("ALife_Trade","ALife_Talk"):
        return 11 if name == "ALife_Trade" else 12
    if name in ("ALife_Pass", "ALife_Buy"):
        return 13 if name == "ALife_Pass" else 14
    if name == "ALife_Meet":
        assert len(params) == 1 and params[0].kind == "int"
        return 9
    if name == "ALife_End":
        assert not params
        return 10
    if name == "ALife_Track":
        assert len(params) == 1 and params[0].kind == "int" and result == "text"
        return 8
    assert (name, params, result) == ("ALife_Status", [], "text")
    return 7


def remove(key):
    saved.pop(key, None)


def bindings(owner):
    def export(name, schema):
        assert owner != CORE and name == "traffic_v1"
        exports.append(record(mod_id=owner, fn_name=name, schema_hint=schema))
    return {
        "register-sim-agent": lambda spec: register(spec,owner),
        "unregister-sim-agent": lambda h: remove_agent(h,owner),
        "update-sim-agent": lambda *args: update(*args,owner=owner),
        "list-sim-agents": lambda: [a for k,a in agents.items() if owners[k]==owner],
        "export-function": export,
    }


def rpc(target, fn, data):
    rpc_calls.append((target,fn))
    if target in unreachable:
        return record(code="failed",message="offline")
    assert target in workers and len(data)<=8192
    result=workers[target]("on-interop-call",CORE,fn,data)
    if isinstance(result,bytes):
        assert len(result)<=8192
    return result


calls = {
    **bindings(CORE),
    "list-mod-exports": lambda target: [e for e in exports if target in (None,getattr(e,"mod-id"))],
    "call-mod": rpc,
    "subscribe": lambda f: subscriptions.add(f if isinstance(f, str) else f.kind),
    "subscribe-v03": subscriptions.add,
    "register": script,
    "write": print,
    "get": saved.get,
    "set": saved.__setitem__,

    **road.imports(),
    "remove": lambda *args: remove(*args) if len(args)==1 else road.remove(*args),
    "time-scale": lambda: 30.0,
    "game-days-passed": lambda: days,
    "in-menu-mode": lambda: menu,
    "get-int": settings_values.get,
    "get-bool": settings_values.get,
    "show-message": notices.append,
}

# Simulate a runtime load order that is deliberately not the bake order.
plugin_calls = []
if "--multi" in sys.argv or "--missing-plugin" in sys.argv:
    def plugin_resolve(plugin, local):
        plugin_calls.append((plugin, local))
        if plugin == "DLC.esm":
            if "--missing-plugin" in sys.argv:
                return record(code="not-loaded", message="plugin is not loaded")
            if local == 0x804:
                return 0x07000804
        if local == 0:
            return record(code="not-found", message="unknown form")
        return local
    calls["resolve"] = plugin_resolve

# A large regional bake with protected and candidate worldspaces. The mock
# player moves among DLC maps, but none has an eligible native spawn window.
regional_world = 0x01000011
if "--regional" in sys.argv or "--fuel-stress" in sys.argv:
    def regional_call(name, ref, args):
        if name=="GetParentWorldspace" and ref==20:
            return Variant("form",regional_world)
        return road.call(name,ref,args)
    calls["call"]=regional_call

if "--regional-live" in sys.argv or "--foreign-market" in sys.argv or "--regional" in sys.argv or "--fuel-stress" in sys.argv:
    # Bake slot 4 is deliberately engine slot 7. Foreign inventory later
    # remaps to slot 9 on a simulated save reload.
    current_slot=7
    def resolve_fixture(plugin,local):
        if local==0: return record(code="not-found",message="unknown form")
        if plugin.casefold()=="marines.esp":
            if current_slot and local in (0x801,0x802): return (current_slot<<24)|local
            return record(code="not-found",message="unknown form")
        if plugin.casefold()=="falloutnv.esm":
            return local
        return record(code="not-found",message="unknown form")
    calls["resolve"]=resolve_fixture
    original_type=calls["form-type"]
    calls["form-type"]=lambda f: "NPC_" if f in (0x07000801,0x09000801,0x1543E0) else "FACT" if f==0xA46E7 else "MISC" if f in (0x07000802,0x09000802) else original_type(f)
config = Config()
config.consume_fuel = True
engine = Engine(config)
fuel = []


def instantiate(path, imports):
    component = Component.from_file(engine, path)
    store = Store(engine)
    store.set_wasi(WasiConfig())
    linker = Linker(engine)
    linker.add_wasip2()
    with linker.root() as root:
        for name, interface in component.type.imports(engine).items():
            if not name.startswith("nvforever:"):
                continue
            with root.add_instance(name) as module:
                for key, item in interface.ty.exports(engine).items():
                    if isinstance(getattr(item, "ty", item), FuncType):
                        module.add_func(key, lambda _, *args, f=imports[key]: f(*args))

    store.set_fuel(200_000_000)
    instance = linker.instantiate(store, component)

    def call(name, *args):
        nested_start = len(fuel)
        store.set_fuel(10_000_000)
        f = instance.get_func(store, name)
        result = f(store, *args)
        f.post_return(store)
        # The game charges nested workers to the caller's budget.
        used = 10_000_000 - store.get_fuel() + sum(fuel[nested_start:])
        assert used <= 10_000_000, (name, used)
        fuel[nested_start:] = [used]
        return result
    return call


invoke = instantiate("mod.wasm", calls)


booting = False

def event(name, data=None):
    global booting
    assert (data[0] if name == "combat" else name) in subscriptions
    invoke("on-event", Variant(name, data))
    if name in ("game-loaded","new-game"):
        booting = True
        for worker in workers.values():
            worker("on-event", Variant(name, data))
    elif name == "tick" and booting and not menu and "--fuel-stress" not in sys.argv:
        ctx=record(calling_ref=None,self_ref=None,unit="console")
        for _ in range(80):
            status=invoke("call-function",7,[],ctx).payload
            if "initializing:" not in status:
                booting=False
                break
            invoke("on-event", Variant(name,data))
        else:
            raise AssertionError("initialization did not finish")


assert invoke("init") is None
if split:
    for role in ("patrols","raiders"):
        owner = "alife-" + role
        workers[owner] = instantiate(f"fragments/{role}/mod.wasm", {
            **bindings(owner), "subscribe": lambda _: None, "write": print,
        })
        assert workers[owner]("init") is None
    assert len(exports) == 2
    for caller, body, reason in [
        ("unknown",b'"List"',"denied"),
        (CORE,b'{"Retire":0}',"denied"),
        (CORE,b'{"Retire":9}',"denied"),
        (CORE,b'bad json',"invalid-arg"),
    ]:
        result = workers[PATROLS]("on-interop-call", caller, "traffic_v1", body)
        assert result.code == reason

if "--fuel-stress" in sys.argv:
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n,arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def boot():
        costs=[]
        phases=[]
        status=cmd(7)
        for i in range(80):
            phases.append(status)
            event("tick",0.5)
            costs.append(fuel[-1])
            status=cmd(7)
            if "initializing:" not in status:
                break
            # BeforeSave cannot overwrite a snapshot while initializing.
            prior=saved.get("mojave")
            event("before-save")
            assert saved.get("mojave")==prior, "partial initialization overwrote save"
        else:
            raise AssertionError("boot did not finish")
        print(f"Boot: {len(costs)} ticks; peak {max(costs):,} ({phases[costs.index(max(costs))]}); total {sum(costs):,}")
        return max(costs)
    road.mojave=False
    limit=0
    event("new-game")
    startup=boot()
    assert "512 reachable markers | 4096 connections | 8192 item IDs" in cmd(22),cmd(22)
    assert "768 screened actor candidates" in cmd(27),cmd(27)
    assert "512 worlds" in cmd(26),cmd(26)
    assert "96 sites / 384 routes" in cmd(24),cmd(24)
    assert all("baked" in cmd(18,i) for i in range(21)),[cmd(18,i) for i in range(21)]
    assert not agents and not road.actors
    begin=len(fuel)
    for day in range(1,9):
        days=float(day)
        for _ in range(30):event("tick",0.5)
        assert json.loads(saved["mojave"])["cursor"]==day*144
    advance=max(fuel[begin:])
    event("before-save")
    before=json.loads(saved["mojave"])
    event("game-loaded")
    reload_peak=boot()
    assert before==json.loads(saved["mojave"]), "cached reload changed state"
    print(f"Catch-up peak {advance:,}; cached reload peak {reload_peak:,}; overall peak {max(fuel):,}")
    assert max(fuel)<5_000_000, ("fuel headroom regression",max(fuel))
    sys.exit(0)

if "--regional" in sys.argv:
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n,arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n):event("tick",0.5)
    def state():return json.loads(saved["mojave"])
    limit=0
    unreachable.update([PATROLS,RAIDERS])
    road.mojave=False
    event("new-game");tick(2)
    report=cmd(24)
    assert "96 sites" in report,report
    assert "7 strategic commodities" in cmd(23),cmd(23)
    assert "2 protected" in cmd(26) and "1 candidates" in cmd(26),cmd(26)
    assert "protected" in cmd(26,1),cmd(26,1)
    assert "Zion example 3" in cmd(26,2) and "candidate" in cmd(26,2),cmd(26,2)
    initial=state()["regional"]
    assert len(initial["stocks"])==94
    for day,world in [(1,0x01000011),(2,0x03000011),(3,0x02000011)]:
        regional_world=world
        days=float(day)
        tick(26)
        assert not road.actors and not agents and not rpc_calls and not road.writes
        assert state()["cursor"]==day*144
    report=cmd(24)
    old=state()["regional"]
    assert old["stats"]["delivered"]>0 and old["stats"]["patrols"]>0,report
    assert old!=initial and len(old["freight"])<=16 and len(old["patrols"])<=8
    event("before-save"); event("game-loaded"); tick(2)
    assert old==state()["regional"],"region changed on reload"
    settings_values["regional_simulation"]=False
    invoke("on-config-changed","regional_simulation")
    days=4.0; tick(26)
    assert "paused" in cmd(24) and old==state()["regional"]
    settings_values["regional_simulation"]=True
    invoke("on-config-changed","regional_simulation")
    days=5.0; tick(26)
    assert "Regional on" in cmd(24) and old!=state()["regional"]
    assert not agents and not road.actors and not rpc_calls
    print(f"96 sites, 512 graph nodes, protected DLC isolation, zero WorldSim quota, regional delivery/patrol/reload/pause: {cmd(24)}. Peak fuel = {max(fuel):,}")
    sys.exit(0)

if "--regional-live" in sys.argv:
    from pathlib import Path
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n,arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n):event("tick",0.5)
    def state():return json.loads(saved["mojave"])
    road.mojave=False
    limit=0
    settings_values["live_party_limit"]=1
    invoke("on-config-changed","live_party_limit")
    event("new-game");tick(2)
    assert "1 screened actor" in cmd(27) and "Marines.esp:000801" in cmd(27,0),cmd(27)
    row=json.loads(Path("regional-live-input.json").read_text())
    w=state();r=w["regional"];a,b=row["from_key"],row["to_key"]
    d=row["duration"]
    r["patrols"]=[dict(from_=a,to=b,faction="falloutnv.esm:0a46e7",remaining=2*d,duration=2*d)]
    r["patrols"][0]["from"]=r["patrols"][0].pop("from_")
    saved["mojave"]=json.dumps(w).encode()
    event("game-loaded");tick(2)
    x,y,z=row["pos"]
    road.player=record(x=x,y=y+2700,z=z)
    road.terrain=z-6
    road.actual_poses=True
    road.probe=True
    road.mojave=True
    tick(14)
    assert road.actors and "Regional patrol" in cmd(7),cmd(7)
    assert all(getattr(road.bases[base],"clone-from")==0x07000801 and road.bases[base].female for base in road.actors.values())
    assert len(road.actors) in (2,3,4)
    for actor in list(road.actors):event("load-3d",actor)
    assert "queued" not in cmd(21,6)
    leader=next(iter(road.actors))
    event("death",record(actor=leader,killer=20));tick()
    assert state()["regional"]["stats"]["patrol_losses"]==1,state()["regional"]
    assert not state()["regional"]["patrols"]
    assert road.actors and road.attacks
    road.mojave=False;tick(2)
    assert not road.actors
    # Inject a known consignment backed by a debit to source stock.
    w=state();r=w["regional"]
    r["stocks"][a]["water"]-=5
    r["freight"]=[dict(to=b,remaining=d,duration=d,goods={"water":5},**{"from":a})]
    before=r["stocks"][b].get("water",0)
    saved["mojave"]=json.dumps(w).encode()
    event("game-loaded");tick(2)
    road.mojave=True;tick(14)
    assert road.actors and "Regional freight" in cmd(7),cmd(7)
    leader=next(iter(road.actors))
    for actor in list(road.actors):event("load-3d",actor)
    tick(2)
    assert road.kits[leader][0x151A3]==5
    road.kits[leader][0x151A3]=3
    event("before-save")
    assert state()["regional"]["freight"][0]["goods"]["water"]==3
    assert state()["regional"]["stats"]["lost"]==2
    # Follow the native target to the real destination. Offload the
    # remaining 3 units immediately while still in the loaded party.
    for _ in range(6):
        road.poses[leader]=next(p for actor,p in reversed(road.moves) if actor==leader)
        tick(2)
        if state()["regional"]["stats"]["delivered"]>=3:break
    assert state()["regional"]["stats"]["delivered"]==3,state()["regional"]["stats"]
    assert state()["regional"]["stocks"][b].get("water",0)==before+3
    assert road.kits[leader][0x151A3]==0 and road.actors
    road.mojave=False;tick(2)
    assert not road.actors
    days=(d+1)/144.;tick(8)
    assert state()["regional"]["stats"]["delivered"]==3
    assert not agents and not rpc_calls
    # Ordinary roster uses the same screened candidate table, mixing
    # variants with the established soldier template rather than replacing
    # every member or assigning an unrelated faction.
    road.player=record(x=-71680.,y=2048.,z=8370.)
    road.terrain=8364.
    road.mojave=True
    if "queued" not in cmd(13,6):
        raise AssertionError(cmd(8,6))
    tick(12)
    clones=[getattr(road.bases[base],"clone-from") for base in road.actors.values()]
    assert 0x07000801 in clones and 0x1543E0 in clones,(clones,cmd(7))
    print(f"Regional faction candidate (runtime slot 7), shared cap, physical freight and loss, native cleanup and delivery passed. Peak fuel = {max(fuel):,}")
    sys.exit(0)

if "--multi" in sys.argv or "--missing-plugin" in sys.argv:
    import math
    ctx = record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n, arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n): event("tick",0.5)
    road.mojave=False
    event("new-game")
    tick()
    report=cmd(22,-1)
    assert "FalloutNV.esm -> DLC.esm" in report,report
    if "--missing-plugin" in sys.argv:
        assert "disabled" in report and "automatic" in cmd(18,0), (report,cmd(18,0))
        assert ("DLC.esm",0) in plugin_calls
        print("Missing baked plugin disables combined data, automatic fallback passed.")
        sys.exit(0)
    assert "available" in report and "baked" in cmd(18,0), (report,cmd(18,0))
    dx,dy=4/math.hypot(4,14),-14/math.hypot(4,14)
    road.player=record(x=-71680.+8200*dx,y=2048.+8200*dy,z=8370.)
    road.mojave=True
    road.terrain=8364.
    road.indexed=0x07000804
    road.range=None
    road.actual_poses=True
    tick(4)
    assert ("DLC.esm",0x804) in plugin_calls,plugin_calls
    assert road.actors and road.moves,cmd(7)
    print(f"Multi-plugin baked cell resolved by origin at runtime slot 7. Peak fuel = {max(fuel):,}")
    sys.exit(0)

# The real guest reads both original creature references. Neither a single
# boss death nor a missing record may unlock the western corridor.
if "--quarry" in sys.argv:
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def track():
        return invoke("call-function",8,[Variant("int",1)],ctx).payload
    def check(step, expected):
        global days
        days=step/144 + 0.00001
        event("tick",0.5)
        assert expected in track(),track()
    event("new-game")
    check(0,"Quarry closed")
    road.dead.add(0xE601E)
    check(1,"Quarry closed")
    road.dead.add(0xE5CD1)
    check(2,"Quarry clear")
    event("before-save")
    event("game-loaded")
    check(2,"Quarry clear")
    road.dead.clear()
    event("game-loaded")
    check(2,"Quarry closed")
    print(f"Quarry original reference gate and reload passed. Peak shared fuel = {max(fuel):,}")
    sys.exit(0)


# Real component with a verified multi-commodity catalog. The mock has no
# WorldSim capacity; the helper modules may be unavailable entirely.
if "--freight" in sys.argv:
    import math
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n,arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n): event("tick",0.5)
    def world(): return json.loads(saved["mojave"])
    def install_fixture():
        # Bound, valid cargo already in transit. Seed destination demand and
        # debit the origin so the handoff can be tested in isolation.
        j=world()
        assert len(j["ledger"]["catalog"])==7,j["ledger"]["catalog"]
        for good,qty in [("ammo9mm",6),("stimpak",2)]:
            j["ledger"]["shipments"][0][good]=qty
            j["ledger"]["depots"][0][good]-=qty
            j["ledger"]["depots"][1].pop(good,None)
        saved["mojave"]=json.dumps(j).encode()
        event("game-loaded"); tick()
    limit=0
    unreachable.update([PATROLS,RAIDERS])
    road.market_test=True
    road.mojave=False
    event("new-game"); tick()
    assert "7 strategic commodities" in cmd(23),cmd(23)
    assert "0 nearby projections" in cmd(19) and "WorldSim gameplay 0" in cmd(19)
    before=world()["cursor"]
    days=1.0
    tick(20)
    assert world()["cursor"]>before and not agents and serial==0 and not rpc_calls
    assert "0 nearby projections" in cmd(19)
    days=0.0
    event("new-game");tick()
    install_fixture()
    assert "ammo9mm" in world()["ledger"]["shipments"][0]
    assert "queued" in cmd(9,0),cmd(7)
    road.mojave=True
    road.terrain=8364.
    tick(5)
    actor=road.trader
    assert actor in road.actors and not agents,cmd(7)
    assert road.merchant_stocks[actor][0x8ED03]==30,road.merchant_stocks[actor]
    event("before-save")
    personal=world()["merchant_stock"][0]["goods"]["584963"] # 0008ED03
    assert personal==24,personal
    road.merchant_stocks[actor][0x8ED03]-=2
    tick(2);event("before-save")
    assert world()["ledger"]["shipments"][0]["ammo9mm"]==4
    road.merchant_stocks[actor][0x8ED03]+=3
    tick(2);event("before-save")
    assert world()["ledger"]["shipments"][0]["ammo9mm"]==4
    j=world()
    saved_total=road.merchant_stocks[actor][0x8ED03]
    assert j["merchant_stock"][0]["goods"]["584963"]==27
    # Reset only the diagnostic once-per-leg flag to exercise restoration
    # of this same consignment without simulating another departure.
    j["visited"][0]=False
    saved["mojave"]=json.dumps(j).encode()
    road.mojave=False
    event("game-loaded");tick()
    assert not road.actors and not agents
    assert "queued" in cmd(9,0)
    road.mojave=True;tick(5)
    assert road.merchant_stocks[road.trader][0x8ED03]==saved_total
    # Natural hub delivery uses the exact physical stack removal.
    road.mojave=False
    event("new-game");tick()
    install_fixture()
    settings_values["native_pathing"]=True
    invoke("on-config-changed","native_pathing")
    dx,dy=4/math.hypot(4,14),-14/math.hypot(4,14)
    road.player=record(x=-71680.+8200*dx,y=2048.+8200*dy,z=8370.)
    road.mojave=True;road.terrain=8364.;road.buffered=102;road.range=None;road.actual_poses=True
    tick(5)
    actor=road.trader
    assert actor in road.actors and road.merchant_stocks[actor][0x8ED03]==30,cmd(7)
    for i in range(14):
        goal=next(p for a,p in reversed(road.moves) if a==actor)
        road.poses[actor]=goal
        road.player=record(x=goal.x-200*dx,y=goal.y-200*dy,z=goal.z)
        tick(2)
        if "loitering at Primm" in cmd(7):break
    assert "loitering at Primm" in cmd(7),cmd(7)
    assert road.merchant_stocks[actor][0x8ED03]==24
    assert world()["ledger"]["depots"][1]["ammo9mm"]==6
    assert world()["ledger"]["flow"]["ammo9mm"]["delivered"]==6
    assert "ammo9mm" not in world()["ledger"]["shipments"][0]
    assert not agents and serial==0 and not rpc_calls
    print(f"Zero WorldSim quota and offline helpers, bounded projection, physical freight, depletion, rematerialization and hub delivery passed. Peak fuel = {max(fuel):,}")
    sys.exit(0)

# Synthetic local bake with explicit Camp Golf and station geometry.
if "--rangers" in sys.argv:
    import math
    from pathlib import Path
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n,arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n): event("tick",0.5)
    event("new-game"); tick(2)
    assert "16/16 virtual parties" in cmd(7),cmd(7)
    assert "Patrols 7 virtual" in cmd(19),cmd(19)
    assert "NCR Veteran Ranger patrol" in cmd(8,15) and "Camp Golf" in cmd(8,15)
    assert "size 4" in cmd(8,15)
    saved_world=json.loads(saved["mojave"])
    p=saved_world["parties"][15]
    line=json.loads(Path("mojave.json").read_text())["ranger"]["lanes"][str(p["road"])]
    if p["reverse"]: line.reverse()
    start=line[0]
    goal=next(pt for pt in line if math.dist(pt,start)>3000)
    road.player=record(x=goal[0],y=goal[1],z=goal[2])
    road.terrain=8370.
    road.buffered=102
    road.range=3000.
    road.actual_poses=True
    assert "queued" in cmd(21,15),cmd(7)
    road.mojave=True
    tick(8)
    assert len(road.actors)==4,cmd(7)
    clones=[getattr(road.bases[base],"clone-from") for base in road.actors.values()]
    assert clones.count(0x179AFC)==1 and clones.count(0x152CBE)==3,clones
    assert all(road.kits[a].get(0x129254 if getattr(road.bases[base],"clone-from")==0x179AFC else 0xCE553)==1
        for a,base in road.actors.items())
    leader=next(a for a,base in road.actors.items() if getattr(road.bases[base],"clone-from")==0x179AFC)
    event("death",record(actor=leader,killer=20)); tick()
    assert "replacement due" in cmd(8,15),cmd(8,15)
    event("before-save"); event("game-loaded")
    road.mojave=False; tick(2)
    assert "replacement due" in cmd(8,15)
    assert not road.actors and not agents
    print(f"Ranger station projection, 1+3 clone/equipment, replacement and reload passed. Peak shared fuel = {max(fuel):,}")
    sys.exit(0)

# Production integration tests with separate merchant inventories and observed
# actor poses. This exercises the actual component exports, not a scripted
# recreation of A-Life's algorithms.
if "--market" in sys.argv:
    road.market_test=True
    settings_values["native_pathing"]=False
    settings_values["live_party_limit"]=2
    settings_values["custom_trade"]=True
    invoke("on-config-changed","custom_trade")
    assert "ui-menu" in subscriptions
    ctx=record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n,arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n): event("tick",.5)
    def panel():
        assert len(road.panels)==1,road.panels
        return next(iter(road.panels))
    def widgets():
        return road.panels[panel()][1]
    def ui(widget,kind="clicked",item="",token=None):
        invoke("on-event-v03",Variant("ui-menu",record(
            panel=record(token=panel() if token is None else token,kind="ui-panel"),
            panel_key="alife-road-exchange", widget_id=widget, kind=kind,
            int_value=0,float_value=0.,text_value=str(item),from_slot=0,to_slot=0)))
    def select(widget,item): ui(widget,"list-selected",item)
    def rows(widget):
        return {int(x.id):x for x in widgets()[widget].kind.payload.items}
    def activate(actor):
        invoke("on-event-v02",Variant("custom-activate",record(target=actor,actor=20)))
        tick(2)
    def note():
        return widgets()["notice"].kind.payload.text
    event("new-game")
    tick()
    assert "queued" in cmd(9,0)
    road.mojave=True
    road.terrain=8364.
    tick(4)
    merchant=road.trader
    if "--foreign-market" in sys.argv:
        foreign=0x07000802
        road.item_values[foreign]=12
        road.item_names[foreign]="Fixture mod supplies"
        road.bag[foreign]=6
        activate(merchant)
        assert foreign in rows("pack")
        select("pack",foreign);ui("sell-5");ui("exchange")
        assert road.merchant_stocks[merchant][foreign]==5
        event("before-save")
        w=json.loads(saved["mojave"])
        assert w["merchant_stock"][0]["foreign_goods"]=={"marines.esp:000802":5}
        assert b'"marines.esp:000802":5' in saved["mojave"]
        ui("","panel-closed")
        cmd(10);tick(2)
        current_slot=9
        road.item_values[0x09000802]=12
        road.item_names[0x09000802]="Fixture mod supplies"
        road.mojave=False
        event("game-loaded");tick(2)
        for step in range(15,100,6):
            days=(step+.01)/144
            tick(6)
            if "queued" in cmd(9,0):break
        else: raise AssertionError(cmd(8,0))
        road.mojave=True;tick(6)
        assert road.merchant_stocks[road.trader].get(0x09000802)==5,road.merchant_stocks[road.trader]
        assert 0x07000802 not in road.merchant_stocks[road.trader]
        event("before-save")
        event("game-loaded")
        current_slot=0
        road.mojave=False
        tick(2)
        for step in range(step+15,step+100,6):
            days=(step+.01)/144
            tick(6)
            if "queued" in cmd(9,0):break
        else: raise AssertionError(cmd(8,0))
        road.mojave=True;tick(6)
        event("before-save")
        assert json.loads(saved["mojave"])["merchant_stock"][0]["foreign_goods"]=={"marines.esp:000802":5}
        activate(road.trader)
        assert not road.panels
        print(f"Foreign market sale + persisted origin identity, changed runtime slot and unavailable item retention passed. Peak fuel = {max(fuel):,}")
        sys.exit(0)
    road.bag.update({305:10,701:8,702:1,703:1,704:1})
    road.equipped_items={704}
    activate(merchant)
    t=panel()
    assert "road exchange open" in cmd(7),cmd(7)
    assert set(rows("pack"))=={305,701},rows("pack")
    std_ammo=306 if 306 in rows("stock") else 0x4240
    assert {0x151A3,0x15169,305,std_ammo} <= set(rows("stock"))
    assert road.panels[t][0].title.startswith("Road Exchange")
    assert len(widgets()) == 18
    assert "500 caps" in widgets()["pack-title"].kind.payload.text
    assert "300 caps" in widgets()["stock-title"].kind.payload.text

    # Build a combined offer in the modal menu: no real inventory mutations
    # occur until the one explicit confirmation. Even while menu_mode is true,
    # the UI event callback settles the exact bound merchant.
    menu=True
    initial=dict(road.bag)
    stock=dict(road.merchant_stocks[merchant])
    select("pack",305); ui("sell-5")
    select("stock",0x151A3); ui("buy-5"); ui("buy-1")
    select("requested",0x151A3); ui("buy-minus")
    assert road.bag==initial and road.merchant_stocks[merchant]==stock
    assert "You pay 35 caps" in widgets()["balance"].kind.payload.text
    assert "Finish or cancel" in cmd(14,0)
    ui("exchange")
    assert "Exchange complete" in note(),note()
    assert road.bag[15]==465 and road.bag[0x151A3]==5 and road.bag[305]==5
    assert road.merchant_stocks[merchant][15]==335
    assert road.merchant_stocks[merchant][0x151A3]==1 and road.merchant_stocks[merchant][305]==29
    assert json.loads(saved["mojave"])["parties"][0]["cargo"]==1
    before=dict(road.bag)
    ui("exchange")
    assert road.bag==before

    # Stale stock changes and a refused mid-exchange mutation leave the
    # other side's items and the caps unchanged.
    select("stock",0x151A3); ui("buy-1")
    road.merchant_stocks[merchant][0x151A3]=0
    ui("exchange")
    assert "Stock changed" in note() and road.bag==before,note()
    select("pack",701); ui("sell-5")
    old_player=dict(road.bag); old_stock=dict(road.merchant_stocks[merchant])
    road.market_write_fail=road.market_writes+3
    ui("exchange")
    assert "restored" in note(),note()
    assert {k:v for k,v in road.bag.items() if v}=={k:v for k,v in old_player.items() if v}
    assert {k:v for k,v in road.merchant_stocks[merchant].items() if v}=={k:v for k,v in old_stock.items() if v}
    road.market_write_fail=None
    select("pack",701); ui("sell-1")
    ui("exchange")
    assert road.bag[15]==old_player[15]+7 and road.bag[701]==7

    # A staged offer cancels on close, and an old panel token cannot commit
    # against a subsequent menu or another merchant.
    select("stock",std_ammo); ui("buy-5")
    before=dict(road.bag)
    ui("","panel-closed")
    assert not road.panels and road.bag==before
    menu=False
    activate(merchant)
    t2=panel()
    assert t!=t2
    select("stock",std_ammo); ui("buy-1")
    ui("exchange",token=t)
    assert road.bag==before
    ui("clear")
    assert not rows("requested")
    ui("","panel-closed")
    road.player.x+=600
    assert "queued" in cmd(9,4)
    tick(4)
    second=road.trader
    assert second != merchant
    activate(second)
    assert "450 caps" in widgets()["stock-title"].kind.payload.text
    first_stock=dict(road.merchant_stocks[merchant])
    select("stock",0x151A3); ui("buy-1"); ui("exchange")
    assert road.merchant_stocks[merchant]==first_stock
    assert road.merchant_stocks[second][0x151A3]==11
    select("stock",std_ammo); ui("buy-1")
    before=dict(road.bag)
    # Death closes the modal immediately, even before the gameplay tick.
    event("death",record(actor=second,killer=None))
    assert not road.panels
    ui("exchange",token=t2)
    assert road.bag==before
    tick(2)
    assert "replacement due" in cmd(8,4)
    # Missing panel quota safely falls back to direct dialogue.
    road.panel_fail=True
    activate(merchant)
    assert not road.panels and road.talked[-1]==merchant
    road.panel_fail=False
    road.widget_fail=True
    activate(merchant)
    assert not road.panels and road.talked[-1]==merchant
    road.widget_fail=False
    activate(merchant)
    assert road.panels
    settings_values["custom_trade"]=False
    invoke("on-config-changed","custom_trade")
    assert not road.panels
    activate(merchant)
    assert road.talked[-1]==merchant and not road.panels
    settings_values["custom_trade"]=True
    invoke("on-config-changed","custom_trade")
    activate(merchant)
    assert road.panels
    # Save while a merchant is live, reload, wait into the next leg and
    # re-materialize the same party. It must not regenerate its original purse
    # or ammunition. Strategic resupply may change water independently.
    event("before-save")
    ledger=json.loads(saved["mojave"])["merchant_stock"]
    assert ledger[0]["caps"]==road.merchant_stocks[merchant][15]
    assert ledger[0]["goods"]["701"]==1 and ledger[0]["goods"]["305"]==29
    assert ledger[4] is None
    event("game-loaded")
    assert not road.panels and not road.actors
    road.mojave=False
    days=15.01/144
    tick(4)
    assert "queued" in cmd(9,0),cmd(8,0)
    road.mojave=True
    tick(4)
    replacement=road.trader
    assert replacement!=merchant
    actual=road.merchant_stocks[replacement]
    assert actual[15]==ledger[0]["caps"] and actual[701]==1 and actual[305]==29,actual
    assert actual.get(0x151A3,0)==json.loads(saved["mojave"])["parties"][0]["cargo"]+ledger[0]["water_extra"]
    activate(replacement)
    assert 701 in rows("stock")
    ui("","panel-closed")
    # Major NCR convoy: real escort members and physically carried restricted
    # issue. Trade rows cannot contain military arms or uniforms.
    settings_values["live_party_limit"]=1
    invoke("on-config-changed","live_party_limit")
    days=0.
    road.mojave=False
    event("new-game")
    tick()
    assert "size 5 | capacity 6" in cmd(8,1)
    assert "size 6 | capacity 9" in cmd(8,3)
    assert "queued" in cmd(9,1),cmd(8,1)
    road.mojave=True
    tick(5)
    qm=road.trader
    assert len(road.actors)==5 and "group 5 (5 alive)" in cmd(7),cmd(7)
    assert len(set(road.actors.values()))==5
    assert all(road.kits[g][0xE9C3B]==1 and road.kits[g][0xEE692]==1
               for g in road.actors if g!=qm)
    armor,helmet,rifle,ap,lunch,repair=0xEE692,0xEE68F,0xE9C3B,0x140A9F,0x13D531,0x140A68
    stock=road.merchant_stocks[qm]
    assert [stock[i] for i in (armor,helmet,rifle,ap,lunch,repair)]==[2,2,1,36,8,3],stock
    activate(qm)
    assert {ap,lunch,repair} <= set(rows("stock"))
    assert not {armor,helmet,rifle} & set(rows("stock"))
    select("stock",lunch); ui("buy-1"); ui("exchange")
    assert "Exchange complete" in note(),note()
    assert stock[lunch]==7
    ui("","panel-closed")
    settings_values["custom_trade"]=False
    invoke("on-config-changed","custom_trade")
    n=len(road.opened)
    activate(qm)
    assert not road.panels and len(road.opened)==n
    cmd(11); tick(2)
    assert len(road.opened)==n
    settings_values["custom_trade"]=True
    invoke("on-config-changed","custom_trade")
    stock[helmet]=0 # simulate loss before stream-out; never recreate it
    event("before-save")
    qsave=json.loads(saved["mojave"])
    assert qsave["merchant_stock"][1]["reserve"][str(helmet)]==0
    event("game-loaded")
    road.mojave=False
    days=15.01/144
    tick(4)
    assert "queued" in cmd(9,1),cmd(8,1)
    road.mojave=True
    tick(5)
    actual=road.merchant_stocks[road.trader]
    assert len(road.actors)==5 and actual.get(helmet,0)==0 and actual[armor]==2 and actual[rifle]==1 and actual[lunch]==7,actual
    assert actual[15]==qsave["merchant_stock"][1]["caps"]
    # Migrate pre-0.13 stock without losing the owner's existing caps/scrap.
    days=0.
    road.mojave=False
    event("new-game")
    tick()
    event("before-save")
    old=json.loads(saved["mojave"])
    old["merchant_stock"]=[None,None,None,{"caps":123,"water_extra":0,"goods":{"701":3}},None,None]
    saved["mojave"]=json.dumps(old).encode()
    event("game-loaded")
    tick()
    assert "queued" in cmd(9,3),cmd(8,3)
    road.mojave=True
    tick(5)
    actual=road.merchant_stocks[road.trader]
    assert len(road.actors)==6 and "group 6 (6 alive)" in cmd(7),cmd(7)
    assert actual[15]==123 and actual[701]==3 and actual[armor]==3 and actual[helmet]==3 and actual[rifle]==2 and actual[lunch]==10,actual
    print(f"Road Exchange, NCR convoy size/issue restriction, save migration, persistence and rollback passed. Peak shared fuel = {max(fuel):,}")
    sys.exit(0)

if "--pool" in sys.argv:
    import math
    ctx = record(calling_ref=None,self_ref=None,unit="console")
    def cmd(n, arg=None):
        return invoke("call-function",n,[] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n): event("tick",0.5)
    def config_set(key,value):
        settings_values[key] = value
        invoke("on-config-changed",key)
    def fresh():
        global days
        days = 0.0
        road.mojave = False
        road.terrain = None
        road.buffered = None
        road.range = 300.
        road.actual_poses = False
        road.player = record(x=-71680.,y=2048.,z=8370.)
        event("new-game")
        tick()
        assert not road.actors and "12/12 virtual parties" in cmd(7),cmd(7)
    limit = 0
    fresh()
    assert not agents
    # Even a quota exhausted by other mods cannot prevent virtual simulation.
    config_set("debug_markers",True)
    tick()
    assert not agents and "12/12 virtual parties" in cmd(7),cmd(7)
    limit = 12
    tick(2)
    assert len(agents)==12 and all(getattr(a,"agent-key").startswith("alife-debug-") for a in agents.values())
    config_set("debug_markers",False)
    tick()
    assert not agents and "12/12 virtual parties" in cmd(7)
    limit = 0

    # Two independently owned merchants; a dialogue on the first cannot
    # change the second's stock. Shrinking the configured cap drains naturally.
    config_set("live_party_limit",2)
    config_set("replacement_hours",1)
    assert "queued" in cmd(9,0)
    road.mojave=True
    road.terrain=8364.
    tick(4)
    first=road.trader
    assert len(road.actors)==2
    road.player.x += 600
    assert "queued" in cmd(9,4)
    tick(4)
    second=road.trader
    assert first!=second and len(road.actors)==6 and len(set(road.actors.values()))==6,cmd(7)
    assert "live 2/2" in cmd(7),cmd(7)
    assert road.merchant_stocks[first][0x151A3]==6 and road.merchant_stocks[second][0x151A3]==12
    reply=invoke("on-dialogue-choice",record(npc=first,node_id="alife_stop",choice_id="water",check_passed=True))
    assert "Bought" in reply.text and road.merchant_stocks[first][0x151A3]==5 and road.merchant_stocks[second][0x151A3]==12
    config_set("live_party_limit",1)
    tick(2)
    assert len(road.actors)==6 and "live 2/1" in cmd(7),cmd(7)
    event("death",record(actor=first,killer=None))
    tick(2)
    assert "replacement due" in cmd(8,0)
    assert road.merchant_stocks[second][0x151A3]==12
    old=json.loads(saved["mojave"])
    assert old["replacement_at"][0]==6 and old["parties"][0]["cargo"]==0
    # Retire first, then load the replacement from its source after an hour.
    cmd(10)
    road.mojave=False
    tick(2)
    assert not road.actors and not road.confidence
    event("game-loaded")
    tick()
    assert "replacement due" in cmd(8,0)
    days=6.01/144
    tick(2)
    assert "replacement due" not in cmd(8,0),cmd(8,0)
    assert not agents

    # Real native move orders to a far target; follow the caravan through
    # multiple segments without removing/recreating its leader. At the true
    # destination, the same actor loiters and departs on another road.
    fresh()
    config_set("native_pathing",True)
    config_set("hub_stop_minutes",60)
    dx,dy=4/math.hypot(4,14),-14/math.hypot(4,14)
    road.player=record(x=-71680.+8200*dx,y=2048.+8200*dy,z=8370.)
    road.mojave=True
    road.terrain=8364.
    road.buffered=102
    road.range=None
    road.actual_poses=True
    tick(4)
    assert len(road.actors)==2 and "native-heading" in cmd(7),cmd(7)
    first=road.trader
    assert road.merchant_stocks[first][0x151A3]==6
    start=road.starts[first]
    first_goal=next(p for a,p in reversed(road.moves) if a==first)
    assert math.hypot(first_goal.x-road.player.x,first_goal.y-road.player.y)>8000
    for i in range(12):
        goal=next(p for a,p in reversed(road.moves) if a==first)
        road.poses[first]=goal
        road.player=record(x=goal.x-200*dx,y=goal.y-200*dy,z=goal.z)
        tick(2)
        assert first in road.actors,cmd(7)
        if "loitering at Primm" in cmd(7): break
    assert "loitering at Primm" in cmd(7),cmd(7)
    assert len(road.actors)==2 and road.sandboxes[-1][0]==first
    assert road.merchant_stocks[first][0x151A3]==0
    assert json.loads(saved["mojave"])["stats"]["delivered"]==6
    for step in range(1,6):
        days=(step+.01)/144
        tick(2)
        assert "loitering" in cmd(7),cmd(7)
    days=6.01/144
    tick(2)
    assert first in road.actors and "loitering" not in cmd(7),cmd(7)
    assert "continuing road" in cmd(7),cmd(7)
    # Walking onward without the player following takes us out of the bubble.
    goal=next(p for a,p in reversed(road.moves) if a==first)
    road.poses[first]=goal
    if math.hypot(goal.x-road.player.x,goal.y-road.player.y)<8800:
        road.player.x -= 14000
    tick(3)
    assert first not in road.actors and not agents,cmd(7)
    print(f"Pool, settings, replacement and native lifecycle passed. Peak shared fuel = {max(fuel):,}")
    sys.exit(0)

# Run against the shipping build; no simulator handles may be registered.
# Legacy renderer tests below use an explicitly enabled development feature.
if "--quiet" in sys.argv:
    import math
    ctx = record(calling_ref=None, self_ref=None, unit="console")
    def cmd(n, arg=None):
        return invoke("call-function", n, [] if arg is None else [Variant("int",arg)],ctx).payload
    def tick(n=1):
        for _ in range(n):
            event("tick",0.5)
    def fresh():
        road.mojave = False
        road.terrain = None
        road.buffered = None
        road.range = 300.
        road.player = record(x=-71680., y=2048., z=8370.)
        event("new-game")
        tick()
        assert not road.actors and not agents and serial == 0
        assert "12/12 virtual parties" in cmd(7)
    fresh()
    assert "size 4 | capacity 12" in cmd(8,4)
    assert "size 3 | capacity 0" in cmd(8,6)
    if split:
        assert "Patrols 3 virtual" in cmd(19)
        assert len(json.loads(workers[PATROLS]("on-interop-call", CORE, "traffic_v1", b'"List"'))["views"]) == 0
        assert "0 nearby projections" in cmd(19) and "WorldSim gameplay 0" in cmd(19)

    # Actual virtual party 0 is at Goodsprings. Approach from outside
    # legacy 6144 radius, using the real strategic heading and buffered cell.
    dx, dy = 4 / math.hypot(4,14), -14 / math.hypot(4,14)
    road.player = record(x=-71680.+9900*dx,y=2048.+9900*dy,z=8370.)
    road.mojave = True
    road.terrain = 8364.
    road.buffered = 102
    road.range = 9900.
    tick(2)
    assert not road.actors
    road.player = record(x=-71680.+8200*dx,y=2048.+8200*dy,z=8370.)
    road.range = 8200.
    tick(3)
    assert len(road.actors) == 2 and not agents, cmd(7)
    assert "natural start 8200" in cmd(7), cmd(7)
    assert "11/12 virtual parties" in cmd(7)
    assert road.stock[0x151A3] == 6
    assert min(math.hypot(pos.x-road.player.x,pos.y-road.player.y) for actor,pos in road.starts.items() if actor in road.actors) > 7900
    tick(4)
    assert len(road.actors) == 2 # old 7680-unit retention would remove it
    cmd(10)
    tick(2)
    assert not road.actors and not agents
    assert "12/12 virtual parties" in cmd(7)

    # A large caravan must really have four distinct actors, three follow
    # orders and a twelve-unit shipment. Injuries to escorts are recognized.
    fresh()
    assert "queued" in cmd(9,4)
    road.mojave = True
    road.terrain = 8364.
    tick(5)
    assert len(road.actors) == 4, cmd(7)
    assert len(set(road.actors.values())) == 4
    assert "group 4 (4 alive)" in cmd(7) and "cargo 12 water 5 stims (carried)" in cmd(7), cmd(7)
    assert "Bought" in cmd(14,0)
    assert road.stock[0x151A3] == 11 and "cargo 11 water" in cmd(7)
    assert json.loads(saved["mojave"])["parties"][4]["cargo"] == 11
    guard = next(actor for actor in road.actors if actor != road.trader)
    event("hit",record(target=guard, attacker=20, weapon=None, projectile=None, damage=1., body_part=None, critical=False, sneak=False))
    assert "defense requests 4" in cmd(7), cmd(7)
    event("death",record(actor=guard,killer=20))
    assert "group 4 (3 alive)" in cmd(7)
    cmd(10)
    tick(2)
    assert not road.actors and not agents

    # Failure halfway through formation cannot leak references.
    fresh()
    assert "queued" in cmd(9,4)
    road.mojave = True
    road.terrain = 8364.
    road.fail = "third"
    tick(5)
    assert not road.actors and "guard rejected" in cmd(7),cmd(7)
    road.fail = None

    # Patrols have no merchant UI; each member receives a single kit,
    # including escorts. Kits do not regenerate when looted.
    fresh()
    assert "queued" in cmd(13,8)
    road.mojave = True
    road.terrain = 8364.
    tick(5)
    assert len(road.actors) == 4 and "group 4 (4 alive)" in cmd(7),cmd(7)
    assert all(road.kits[a] == {0x151A3:1,0x15169:1} for a in road.actors)
    guard = next(iter(road.actors))
    road.kits[guard][0x15169]=0
    tick(5)
    assert road.kits[guard][0x15169]==0
    assert not any(kind in ("vendor","activator-prompt","dialogue-tree") for kind,_ in road.resources.values())
    event("game-loaded")
    assert not road.actors and not agents
    assert serial == 0
    if "--baked" in sys.argv:
        fresh()
        assert "baked" in cmd(18,1)
        if "--atlas" in sys.argv:
            assert "reachable markers" in cmd(22),cmd(22)
            assert "marker" in cmd(22,0),cmd(22,0)
            if "--logistics" in sys.argv:
                assert "hub routes baked" in cmd(22),cmd(22)
                assert "exterior NCR 1" in cmd(22,0),cmd(22,0)
                assert "doors 1" in cmd(22,0),cmd(22,0)
            assert "grade" in cmd(18,1),cmd(18,1)
        dx, dy = 7 / math.hypot(7,11), 11 / math.hypot(7,11)
        road.player = record(x=-83968.+8200*dx,y=-100352.+8200*dy,z=8376.)
        road.mojave = True
        road.terrain = 8370.
        road.buffered = 102
        road.range = 8200.
        tick(4)
        assert len(road.actors) == 5 and "baked" in cmd(7) and "natural start 8200" in cmd(7),cmd(7)
        assert not agents and serial == 0
    print(f"Invisible projection smoke test passed. Peak shared fuel = {max(fuel):,}")
    sys.exit(0)

assert {"sim-agent-materialized", "sim-agent-dematerialized"} <= subscriptions
event("game-loaded")
event("tick", 0.5)
assert len(agents) == 12
assert agents[1].pos.x == -71680 and agents[1].pos.y == 2048
for kind in ("sim-agent-materialized", "sim-agent-dematerialized"):
    invoke("on-event-v03", Variant(kind, agents[1]))
event("before-save")
start = saved["mojave"]
menu = True
days = 1.0
event("tick", 0.5)
assert saved["mojave"] == start
menu = False
event("tick", 0.5)
event("before-save")
assert json.loads(saved["mojave"])["cursor"] == 12
for _ in range(11):
    event("tick", 0.5)
end = saved["mojave"]
assert json.loads(end)["cursor"] == 144
assert json.loads(end)["stats"] == {"delivered": 141, "stolen": 27, "repelled": 15}
ctx = record(calling_ref=None, self_ref=None, unit="console")
status = invoke("call-function", 7, [], ctx)
print(status)
assert "12/12" in status.payload
def modules():
    return invoke("call-function",19,[],ctx).payload

if split:
    print(modules())
    assert modules() == "Caravans/core 6/64 | Patrols 3/64 | Raiders 3/64"
    assert list(owners.values())==[CORE]*6+[PATROLS]*3+[RAIDERS]*3
else:
    assert "12/64" in modules() and "Patrols in core" in modules()
detail = invoke("call-function", 8, [Variant("int", 0)], ctx)
assert "Caravan" in detail.payload and "road risk" in detail.payload
print(detail)
assert "Use ALife_Track" in invoke("call-function", 8, [Variant("int", -1)], ctx).payload
saved["mojave"] = start
limit = 3
event("game-loaded")
assert not agents
for _ in range(12):
    event("tick", 0.5)
assert saved["mojave"] == end and len(agents) == 3
limit = 12
event("tick", 10.0)
assert len(agents) == 12
saved["mojave"] = b"future version"
event("game-loaded")
event("tick", 0.5)
event("before-save")
assert not agents and saved["mojave"] == b"future version"
event("new-game")
event("tick", 0.5)
assert len(agents) == 12 and json.loads(saved["mojave"])["stats"]["stolen"] == 0

def tick(count=1):
    for _ in range(count):
        event("tick", 0.5)


def wagon():
    return next(a for a in agents.values() if getattr(a, "agent-key") == "mojave-00")


def talk(npc, option):
    return invoke("on-dialogue-choice", record(
        npc=npc, node_id="alife_stop", choice_id=option, check_passed=True))


def meet():
    return invoke("call-function", 9, [Variant("int", 0)], ctx).payload


def status_text():
    return invoke("call-function", 7, [], ctx).payload


def activate(target):
    invoke("on-event-v02", Variant("custom-activate",record(target=target,actor=20)))


def hit(target, attacker):
    event("hit",record(target=target,attacker=attacker,weapon=None,projectile=None,
                       damage=3.,body_part=None,critical=False,sneak=False))


# Reproduce the 0.2.1 timeout. Neither spatial query sees a single owned NPC.
assert {"custom-activate", "load-3d", "combat-start"} <= subscriptions
road.terrain = 8370.
wagon().state = "materialized-online"
road.visible = False
tick(18)
assert len(agents) == 11 and len(road.actors) == 2 and len(road.resources) == 10
assert "0.12.0" in status_text() and "trader alias escort alias" in status_text()
assert road.confidence == dict.fromkeys(road.actors, 4)
guard = next(a for a in road.actors if a != road.trader)
alias = road.aliases[road.trader]
assert talk(12, "trade").close
activate(12)
tick()
assert not road.opened
activate(alias)
tick()
assert road.talked == [road.trader] and "dialogue requested" in status_text()
assert not road.opened
road.talked.clear()
# Direct purchases work while the native merchant inventory is unreadable.
water, stim = 0x151A3, 0x15169
assert water not in road.stock and {305,306} <= road.stock.keys()
assert "Bought" in talk(alias,"water").text
assert road.bag == {15:490,water:1}
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 5
road.fail = "grant"
assert "failed" in talk(alias,"water").text
assert road.bag == {15:490,water:1}
road.fail = None
road.bag[15] = 34
assert "need" in talk(alias,"stim").text
assert road.bag[15] == 34
road.bag[15] = 490
assert "Bought" in invoke("call-function",14,[Variant("int",1)],ctx).payload
assert road.bag == {15:455,water:1,stim:1}
assert "trader alias escort alias" in status_text()
assert "paused" in status_text()
moves = len(road.moves)
tick(24)
assert len(road.moves) == moves+1 and "pass" in status_text()
invoke("call-function", 12, [], ctx)
tick()
assert road.talked == [road.trader]
answer = talk(alias, "road")
assert "Primm" in answer.text and getattr(answer, "duration-secs") > 0
assert talk(alias, "trade").close
tick()
invoke("call-function", 11, [], ctx)
tick()
assert road.opened == [road.trader]*2
road.opened.clear()
road.player.x += 800.
invoke("call-function", 11, [], ctx)
tick()
assert not road.opened and "closer" in status_text()
road.player.x -= 800.
hit(12, 20)
hit(alias, road.aliases[guard])
hit(alias, None)
assert not road.attacks
hit(alias, 20)
balance = road.bag.copy()
assert "combat" in talk(alias,"water").text and balance==road.bag
assert road.attacks == [(road.trader, 20), (guard, 20)] and not road.fights
hit(guard, 20)
assert len(road.attacks) == 2 and "escort live" in status_text()
activate(alias)
tick()
assert not road.opened
tick(9)
assert len(road.resources) == 10
# Unknown inventory before the first sale must never zero the manifest.
road.stock[0x151A3] = 0
event("load-3d", road.trader)
tick()
assert "cargo 5 water 2 stims (carried)" in status_text()
assert road.stock[water]==5 and road.stock[stim]==3 and road.stock[15]==45
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 5
# Kill between activation and tick. Keep the corpse, retire all UI immediately.
activate(alias)
old_talk = list(road.talked)
event("death",record(actor=road.trader,killer=None))
assert not any(k in ("activator-prompt","dialogue-tree","vendor") for k,_ in road.resources.values())
assert road.stock[water] == 5 and road.stock[stim] == 3 and road.stock[15] == 45
assert talk(alias,"water").close
event("death",record(actor=road.trader,killer=None))
tick()
assert road.stock[water] == 5 and len(road.actors) == 2
assert road.talked == old_talk and not road.opened
event("new-game")
assert not road.confidence and not road.resources

# No spatial results, an actual world id in a combat-start event, then a
# fatal hit with no killer. Only the first participant is observable.
tick()
wagon().state = "materialized-online"
tick(2)
guard = next(a for a in road.actors if a != road.trader)
road.combat.add(road.trader)
event("combat", ("combat-start", road.trader, 20))
assert road.attacks[-2:] == [(road.trader, 20), (guard, 20)]
assert road.fights == [(road.trader, 20)]
assert "trader combat escort alias" in status_text()
event("death", record(actor=road.aliases[road.trader], killer=None))
event("before-save")
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 0
road.combat.clear()
road.fights.clear()
road.attacks.clear()
event("new-game")
tick()
wagon().state = "materialized-online"
tick(3)
# The actual hit may carry a world ID, with no prior load event.
guard = next(a for a in road.actors if a != road.trader)
hit(guard, 20)
assert road.attacks == [(road.trader, 20), (guard, 20)]
assert road.fights == [(guard, 20)]
assert "trader alias escort live" in status_text()
road.fights.clear()
road.attacks.clear()
road.cell = 222
tick()
assert not road.actors and not road.confidence
road.cell = 101
event("new-game")
tick()

# Raw reference fallback succeeds even with no actor classification and
# a different reported cell for the actor. Check inventory and native combat.
road.ref_visible = True
wagon().state = "materialized-online"
tick(3)
assert "trader live escort live" in status_text()
assert "cargo 6 water" in status_text()
assert road.stock[water]==6 and road.stock[stim]==4
for failure in ("grant","debit"):
    before = (road.stock.copy(),road.bag.copy())
    road.fail=failure
    assert "Bought" not in talk(road.trader,"water").text
    assert (road.stock,road.bag)==before
road.fail=None
activate(road.trader)
tick()
assert road.talked[-1] == road.trader
assert "Bought" in talk(road.trader,"water").text
assert "Bought" in talk(road.trader,"water").text
event("before-save")
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 4
assert road.stock[water]==4 and road.stock[15]==20
guard = next(a for a in road.actors if a != road.trader)
hit(road.trader, guard)
assert not road.fights and not road.attacks
hit(road.trader, 20)
hit(guard, 20)
assert road.fights == road.attacks == [(road.trader, 20),(guard, 20)]
assert "defense requests 2" in status_text()
tick(10)
assert len(road.resources) == 10
road.ref_visible = False
road.visible = True
road.nearby = False
road.combat.add(road.trader)
tick()
assert len(road.actors) == 2
road.combat.clear()
tick()
assert len(agents) == 11 and not road.actors and len(road.resources) == 3
road.player.x += 9200.
tick()
assert len(agents) == 12
road.player.x -= 9200.
assert "already" in meet()
event("game-loaded")
assert not road.resources
tick()
assert "already" in meet()
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 4
road.nearby = True

# Explicit meetings still require a world-sim confirmation.
event("new-game")
tick()
assert "queued" in meet()
tick(12)
assert not road.actors and len(agents) == 12

for failure in ("guard", "dialogue", None):
    road.fail = failure
    assert "queued" in meet()
    tick()
    wagon().state = "materialized-online"
    tick(2)
    if failure:
        assert len(agents) == 12 and len(road.resources) == 3 and not road.actors
        assert not road.confidence
        assert not json.loads(saved["mojave"])["visited"][0]
    else:
        assert len(road.actors) == 2
        guard = next(a for a in road.actors if a!=road.trader)
        road.dead.add(road.trader)
        event("death",record(actor=road.trader,killer=20))
        assert road.fights[-1] == (guard, 20) and len(road.fights) == 3
        assert road.attacks == road.fights
        tick()
        assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 0
        invoke("call-function", 10, [], ctx)
        tick()
        assert len(agents) == 12 and not road.actors

event("game-loaded")
assert not road.resources
# Death with no world reference must release the prompt immediately.
event("new-game")
tick()
road.visible = False
wagon().state = "materialized-online"
tick(2)
alias = road.aliases[road.trader]
event("death", record(actor=alias,killer=None))
assert not any(k in ("activator-prompt","dialogue-tree","vendor") for k,_ in road.resources.values())
assert water not in road.stock
assert "crosshair-target" in subscriptions
invoke("on-event-v02", Variant("crosshair-target",record(previous=None,current=road.trader)))
tick(5)
assert road.stock[water] == 6
road.visible = True
event("game-loaded")

# An accepted write without an inventory delta must retain the fallback.
event("new-game")
tick()
road.fail = "noop"
wagon().state = "materialized-online"
tick(3)
assert "cargo 6 water 3 stims (partial)" in status_text()
assert road.stock.get(water, 0) == 0 and road.stock[stim] == 4
road.fail = None
assert "Bought" in talk(road.trader, "water").text
event("death", record(actor=road.trader, killer=None))
tick(2)
assert road.stock[water] == 5 and road.stock[stim] == 4
event("game-loaded")

# Natural crossing from an adjacent exterior cell. A streaming event wakes
# the next ordinary frame. Actor queries in the cell see the pair before the physics snapshot.
event("new-game")
tick()
road.visible = False
road.buffered = 102
road.probe = True
road.range=5800.
assert getattr(wagon(),"stream-in-radius")==6144.
wagon().state = "materialized-online"
wagon().pos = record(x=road.player.x,y=road.player.y+5800.,z=8370.)
invoke("on-event-v03",Variant("sim-agent-materialized",wagon()))
event("tick",0.016)
assert len(road.actors)==2 and len(agents)==11
tick()
assert "trader live escort live" in status_text() and "(carried)" in status_text()
assert "natural start 5800" in status_text()
assert min(road.starts[i].y-road.player.y for i in road.actors)>5500
road.range=300.
assert road.stock[water]==6
# Native purchases/theft are one-way deductions. Returning goods cannot
# produce extra strategic stock. Death never unpacks the goods a second time.
road.stock[water] -= 3
road.stock[stim] -= 1
tick(2)
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 3
road.stock[water]+=1
tick()
assert "cargo 3 water 2 stims" in status_text()
before=road.stock.copy()
event("death",record(actor=road.trader,killer=None))
tick(2)
assert road.stock==before
road.buffered=None
road.probe=False
road.visible=True
event("game-loaded")

# Deliberate approach from a neighboring loaded cell. It must not fall
# back to a nearby spawn or disappear at the old 4000-unit cutoff.
event("new-game")
tick()
road.buffered = 102
road.range = 5600.
assert "queued" in invoke("call-function",21,[Variant("int",6)],ctx).payload
tick()
patrol=next(a for a in agents.values() if getattr(a,"agent-key")=="mojave-06")
patrol.state="materialized-online"
tick(5)
assert "approach start 5600" in status_text(),status_text()
assert len(road.actors)==2 and len(agents)==11
invoke("call-function",10,[],ctx)
tick()
road.buffered=None
road.range=300.

# A worker can acknowledge a staged position while still reporting virtual.
def stage_patrol():
    event("new-game")
    tick()
    assert "queued" in invoke("call-function",13,[Variant("int",6)],ctx).payload
    tick(6)

road.mojave = False
stage_patrol()
assert not road.actors
tick(7)
assert "timeout" in status_text()
road.mojave = True
previous_x=road.player.x
road.player.x=-73728.
road.buffered=102
stage_patrol()
assert len(road.actors)==2 and all(road.starts[i].x < road.player.x for i in road.actors)
road.buffered=None
road.player.x=previous_x
stage_patrol()
assert len(road.actors)==2 and len(agents)==11
invoke("call-function",10,[],ctx)
tick(2)
assert not road.actors and len(agents)==12
assert "already" in invoke("call-function",13,[Variant("int",6)],ctx).payload
event("new-game")
tick()
def gate(*args):
    return invoke("call-function",20,[Variant("int",n) for n in args],ctx).payload

assert "off" in gate()
assert "locked" in gate(1)
assert "Locked" in invoke("call-function",13,[Variant("int",1)],ctx).payload
tick()
assert len(agents)==10 and "Locked" in invoke("call-function",13,[Variant("int",6)],ctx).payload
event("before-save")
event("game-loaded")
tick()
assert len(agents)==10 and "locked" in gate()
for stage, active in [(35,12),(40,12),(66,10),(0,10)]:
    road.stage=stage
    tick()
    assert len(agents)==active
del road.named["vMojave"]
tick()
assert len(agents)==12 and "fail open" in gate()
assert "off" in gate(0)
event("game-loaded")

road.mojave = False
# Test a passage for each formation. A path goes across the player's
# location and the two private bases carry the same real faction.
for party, faction in [(1,301),(6,301),(7,301),(8,302)]:
    event("new-game")
    tick()
    assert "queued" in invoke("call-function",13,[Variant("int",party)],ctx).payload
    tick()
    agent = next(a for a in agents.values() if getattr(a,"agent-key")==f"mojave-{party:02}")
    agent.state="materialized-online"
    tick(2)
    assert len(road.actors)==2 and len(agents)==11
    assert all(road.bases[b].factions[0].faction == faction for b in road.actors.values())
    leader,dest = road.moves[-1]
    start_pos = road.starts[leader]
    dx,dy = start_pos.x-road.player.x,start_pos.y-road.player.y
    assert dx*(dest.x-road.player.x)+dy*(dest.y-road.player.y) < 0
    if party >= 6:
        if split:
            assert "Patrols 2/64" in modules()
            assert list(owners.values()).count(PATROLS)==2
        assert "No living trader" in invoke("call-function",11,[],ctx).payload
        assert not any(k=="vendor" for k,_ in road.resources.values())
        assert "patrol" in status_text()
    else:
        assert "NCR supply" in status_text()
        for i in range(6):
            assert "Bought" in talk(road.trader,"water").text
        before = road.bag.copy()
        assert "Out of" in talk(road.trader,"water").text and before==road.bag
    tick(152)
    assert not road.actors and not road.confidence and len(agents)==12
event("game-loaded")
assert not road.resources
# Reuse the same definitions across many stops. No ended actor or order
# may survive, and no stale dialogue may reach a subsequent trader.
event("new-game")
tick()
for cycle in range(100):
    if cycle:
        days += 1
        tick(13)
    current = json.loads(saved["mojave"])
    party = next(i for i, p in enumerate(current["parties"][:6])
                 if not current["visited"][i] and
                 p["progress"] < (12, 10, 11, 8, 16, 24, 13, 21, 19, 18)[p["road"]])
    old_trader = road.trader
    assert "queued" in invoke("call-function", 9, [Variant("int", party)], ctx).payload
    tick()
    agent = next(a for a in agents.values() if getattr(a, "agent-key") == f"mojave-{party:02}")
    agent.state = "materialized-online"
    tick(2)
    assert len(road.actors) == 2 and len(road.resources) == len(road.bases) + 7
    assert talk(old_trader, "trade").close and not road.opened
    invoke("call-function", 10, [], ctx)
    tick()
    assert len(agents) == 12 and len(road.resources) == len(road.bases) <= 5
    assert not road.actors and not road.aliases and not road.confidence
event("game-loaded")
assert not road.resources and not road.bases
# Four completed shipments. Merchants are opt-in and stock is drawn only
# from successful arrivals. A failed delivery cannot re-run on the next frame.
assert not road.writes
event("new-game")
tick()
assert "Shops off" in invoke("call-function",16,[],ctx).payload
def inspect_shop(i):
    return invoke("call-function", 16, [Variant("int", i)], ctx).payload
assert road.scans == 0
assert "00104C7A (placed)" in inspect_shop(0)
assert "00000401 (owner)" in inspect_shop(1)
assert "00000402 (ref)" in inspect_shop(2)
assert "00000403 (owner)" in inspect_shop(3)
assert "Use 0" in inspect_shop(4)
assert road.scans == 1 and not road.writes
assert "Shops on" in invoke("call-function",15,[Variant("int",1)],ctx).payload
seed=json.loads(saved["mojave"])
for i,(r,reverse,progress) in enumerate([(0,True,11),(1,True,9),(2,True,10),(5,True,23)]):
    seed["parties"][i].update(road=r,reverse=reverse,progress=progress,cargo=5)
seed["stock"]=[12]*8
seed["cursor"]-=1
def deliveries():
    saved["mojave"]=json.dumps(seed).encode()
    event("game-loaded")
    tick(2)
    return json.loads(saved["mojave"])
shelves=list(road.shelves)
road.shelves[shelves[0]][water]=7
road.shelves[shelves[1]][water]=8
result=deliveries()
assert result["retail"]["sent"]==[1,0,2,2]
assert "shelf full" in inspect_shop(1)
assert "Lacey received 2" in inspect_shop(2)
assert [result["stock"][t] for t in (0,1,2,4)]==[18,16,17,14]
assert all(b[100]==73 for b in road.shelves.values())
assert road.writes==[(shelves[0],1),(shelves[2],2),(shelves[3],2)]
road.writes.clear()
event("game-loaded")
tick(5)
assert not road.writes
assert "Shops off" in invoke("call-function",15,[Variant("int",0)],ctx).payload
assert not json.loads(saved["mojave"])["retail"]["enabled"]
# Even without enumeration, the independently known Chet chest is valid.
for failure in ("foreign","missing","scan","limit"):
    road.fail=failure
    for b in road.shelves.values(): b[water]=0
    result=deliveries()
    assert result["retail"]["sent"]==[2,0,0,0]
    assert road.writes == [(shelves[0],2)]
    road.writes.clear()
    assert "scanned" in inspect_shop(1)
road.fail="ambiguous"
result=deliveries()
assert "ambiguous" in inspect_shop(1) and result["retail"]["sent"][1]==0
road.writes.clear()
# The container EDID must never override a conflicting owner.
road.fail=None
road.owners[0x402] = road.vendors[0xE2882]
result=deliveries()
assert result["retail"]["sent"][2]==0
road.owners[0x402] = None
road.writes.clear()
road.fail = "vendor"
for b in road.shelves.values(): b[water] = 0
result = deliveries()
assert result["retail"]["sent"] == [0]*4
assert result["retail"]["due"] == [0]*4
assert [result["stock"][t] for t in (0,1,2,4)] == [19,16,19,16]
assert len(road.writes) == 4
road.writes.clear()
road.fail=None
seed["parties"][0]["cargo"]=0
road.dead.add(0x140DA9)
result=deliveries()
assert result["retail"]["sent"]==[0,2,0,2]
# Two hours of normal travel from a fresh simulation. The console probe
# must not trigger a delivery, even if the first scan is unavailable.
event("new-game")
days = 0.
tick()
road.writes.clear()
road.fail = "scan"
assert "cell scan failed" in inspect_shop(1)
road.fail = None
assert "Shops on" in invoke("call-function",15,[Variant("int",1)],ctx).payload
assert "Nash | chest" in inspect_shop(1) and not road.writes
days = 2 / 24
tick(3)
assert "Nash received 2" in inspect_shop(1)
assert road.writes == [(shelves[1], 2)]
road.shelves[shelves[1]][water] -= 1
event("before-save")
event("game-loaded")
tick(3)
assert "sent 2" in inspect_shop(1) and road.writes == [(shelves[1], 2)]
# Pathing. Reject a partial host path without spending a meeting or creating actors.
def command(number, arg):
    return invoke("call-function",number,[Variant("int",arg)],ctx).payload

def passage():
    event("new-game")
    tick()
    assert "queued" in command(13,1)
    tick()
    agent = next(a for a in agents.values() if getattr(a,"agent-key")=="mojave-01")
    agent.state="materialized-online"
    tick(2)

road.nav=lambda a,b: [a]
passage()
assert "Incomplete navmesh" in status_text()
assert not road.actors and not json.loads(saved["mojave"])["visited"][1]
road.nav=lambda a,b: record(code="failed",message="No route")
passage()
assert "No route" in status_text() and not road.actors
# Navigation mesh detours are preserved. Trading resumes ahead of the leader.
def around_rock(a,b):
    return [a,record(x=road.player.x-180.,y=road.player.y+190.,z=a.z),b]
road.nav=around_rock
passage()
assert "navmesh (2 targets)" in status_text()
assert len(road.paths[-1])==2
turn,finish=road.paths[-1]
assert turn.x==road.player.x-180.
old=road.player
road.player=turn
activate(road.trader)
tick()
assert "paused" in status_text()
tick(24)
assert "navmesh (1 targets)" in status_text()
assert road.moves[-1][1].x==finish.x
road.player=old
# Automatic mode. The road passes east of the player and turns north.
def pos(dx,dy):
    return record(x=road.player.x+dx,y=road.player.y+dy,z=8376.)
road.nav=lambda a,b:[a,b]
road.pavement={810:pos(-1300.,-900.),811:pos(120.,-80.),812:pos(240.,1750.)}
passage()
assert "road+mesh" in status_text()
assert any(q.x==road.player.x+120. and q.y==road.player.y-80. for q in road.paths[-1])
# The fake actor stays still. Only one recovery order is allowed.
tick(42)
assert "replanned stalled path" in status_text()
after_retry = len(road.moves)
tick(45)
assert len(road.moves) == after_retry
road.pavement.clear()
event("new-game")
days=0.
tick()
# Record from the Outpost to Primm. This synthetic route turns 90 degrees.
assert "outdoors" in command(17,1)
road.mojave=True
assert "Start near" in command(17,1)
road.player=record(x=-83968.,y=-100352.,z=8376.)
assert "recording road 1" in command(17,1)
assert "opposite town" in command(17,-1)
for _ in range(56):
    road.player.x+=512.
    tick()
for _ in range(88):
    road.player.y+=512.
    tick()
assert "Survey complete" in command(17,-1)
assert "recorded 73728 units" in command(18,1)
assert "road 1" in command(8,1)
measured = saved["road-v1-1"]
assert "recording" in command(17,1)
road.player.x += 8500.
tick()
assert "travel gap" in command(18,1) and measured == saved["road-v1-1"]
event("before-save")
event("game-loaded")
days=(3.888888888888889/144)
tick()
agent=next(a for a in agents.values() if getattr(a,"agent-key")=="mojave-01")
assert abs(agent.pos.x+55296.)<1. and abs(agent.pos.y+100352.)<1.
assert agent.route[0].y>agent.pos.y
road.player=record(x=-55296.,y=-100352.,z=8376.)
road.buffered=102
agent.state="materialized-online"
tick(2)
assert "recorded+mesh (2 targets)" in status_text(),status_text()
assert road.starts[road.trader].x < road.player.x-3000
road.buffered=None
assert road.paths[-1][-1].y > road.player.y
assert all(q.x<=road.player.x and (q.y==road.player.y or q.x==road.player.x) for q in road.paths[-1])
event("new-game")
tick()
assert "road-v1-1" not in saved and ("baked" if "--baked" in sys.argv else "automatic") in command(18,1)

if "--baked" in sys.argv:
    # tests.test_mojave.fixture bakes the reverse supply route at deck height.
    road.player=record(x=-69632.,y=-77824.,z=8376.)
    days=(int(days*144)+5)/144
    tick()
    agent=next(a for a in agents.values() if getattr(a,"agent-key")=="mojave-01")
    assert abs(agent.pos.z-8376)<1 and agent.route[0].x>agent.pos.x
    assert abs(agent.pos.x-road.player.x)<250
    agent.state="materialized-online"
    tick(2)
    assert not road.actors and "road not loaded" in status_text()
    # No static references nearby. Resolve the exterior ID from the bake.
    road.indexed=42
    tick(2)
    assert "baked+mesh" in status_text(),status_text()
    assert "natural start 3400" in status_text()
    road.indexed=None
    event("new-game")
    tick()

# Load ten maximum-size survey keys using the actual host call fuel limit.
import struct
towns = [(-18,0),(-14,-14),(-21,-25),(-8,-23),(5,-9),(-5,18),(6,29),(-27,22)]
roads = [(0,1),(1,2),(2,3),(1,3),(3,4),(4,5),(5,6),(5,7),(7,0),(0,5)]
for i,(src,dst) in enumerate(roads):
    x,y = towns[src]
    u,v = towns[dst]
    saved[f"road-v1-{i}"] = b"".join(
        struct.pack("<fff",(x+.5+(u-x)*j/1535)*4096,(y+.5+(v-y)*j/1535)*4096,8000.)
        for j in range(1536))
event("game-loaded")
tick(12)
for i in range(10):
    assert "recorded" in command(18,i)

if split:
    # A failed reply never permits a duplicate local registration.
    event("new-game")
    tick()
    unreachable.add(PATROLS)
    tick(3)
    assert "offline" in modules() and len(agents)==12
    unreachable.clear()
    event("tick",11.)
    assert "Patrols 3/64" in modules() and "offline" not in modules()
    # Load with just one helper. The save stays authoritative in the core.
    exports[:] = [e for e in exports if getattr(e,"mod-id")==RAIDERS]
    event("game-loaded")
    tick()
    assert list(owners.values())==[CORE]*9+[RAIDERS]*3
    assert "Patrols in core" in modules() and "Raiders 3/64" in modules()
print(f"Guest smoke test passed. Peak Wasmtime fuel per call = {max(fuel):,}")
