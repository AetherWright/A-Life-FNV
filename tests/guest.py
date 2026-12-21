"""Run mod.wasm against a small Wasmtime host. No game files required."""
import json
from wasmtime import Config, Engine, Store, WasiConfig
from wasmtime.component import Component, FuncType, Linker, Variant


from roadside import Road, record

road = Road()
agents = {}
saved = {}
subscriptions = set()
days = 0.0
menu = False
limit = 12
serial = 0


def register(spec):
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
    return Variant("ok", spec.handle)


def update(handle, pos, route, speed, payload):
    spec = agents[handle.token]
    assert 0 <= speed <= 2000
    spec.pos, spec.route, spec.speed = pos, route, speed
    if payload is not None:
        spec.payload = payload


def script(name, params, result):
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


calls = {
    "register-sim-agent": register,
    "unregister-sim-agent": lambda h: agents.__delitem__(h.token),
    "update-sim-agent": update,
    "list-sim-agents": lambda: list(agents.values()),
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
}

config = Config()
config.consume_fuel = True
engine = Engine(config)
component = Component.from_file(engine, "mod.wasm")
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
                    module.add_func(key, lambda _, *args, f=calls[key]: f(*args))

store.set_fuel(200_000_000)
instance = linker.instantiate(store, component)


fuel = []


def invoke(name, *args):
    store.set_fuel(10_000_000)
    f = instance.get_func(store, name)
    result = f(store, *args)
    f.post_return(store)
    fuel.append(10_000_000 - store.get_fuel())
    return result


def event(name, data=None):
    assert (data[0] if name == "combat" else name) in subscriptions
    invoke("on-event", Variant(name, data))


assert invoke("init") is None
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
assert "0.4.1" in status_text() and "trader alias escort alias" in status_text()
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
road.player.x += 6400.
tick()
assert len(agents) == 12
road.player.x -= 6400.
assert "Choose" in meet()
event("game-loaded")
assert not road.resources
tick()
assert "Choose" in meet()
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
assert getattr(wagon(),"stream-in-radius")==3200.
wagon().state = "materialized-online"
wagon().pos = record(x=road.player.x,y=road.player.y+2860.,z=8370.)
invoke("on-event-v03",Variant("sim-agent-materialized",wagon()))
event("tick",0.016)
assert len(road.actors)==2 and len(agents)==11
tick()
assert "trader live escort live" in status_text() and "(carried)" in status_text()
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
print(f"Guest smoke test passed. Peak Wasmtime fuel per call = {max(fuel):,}")
