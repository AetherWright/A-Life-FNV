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
    if name in ("ALife_Trade","ALife_Talk"):
        return 11 if name == "ALife_Trade" else 12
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
    "remove": remove,
    **road.imports(),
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
    assert name in subscriptions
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
assert json.loads(end)["stats"] == {"delivered": 154, "stolen": 33, "repelled": 18}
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


# Start a natural encounter, let the engine defer its actual spawn.
road.terrain = 8370.
wagon().state = "materialized-online"
road.visible = False
tick(3)
assert len(agents) == 11 and len(road.actors) == 2 and not road.trader
road.visible = True
tick()
assert road.trader and len(road.resources) == 10
assert "Primm" in talk(road.trader, "road").text
assert talk(12, "trade").close and not road.opened
# NVForever activate.rs passes the alias even when the root matched a real actor.
assert "custom-activate" in subscriptions
def activate(target):
    invoke("on-event-v02", Variant("custom-activate",record(target=target,actor=20)))

activate(12)
tick()
assert not road.opened
activate(road.aliases[road.trader])
tick()
assert road.opened == [road.trader]
assert "barter requested" in invoke("call-function",7,[],ctx).payload
invoke("call-function",12,[],ctx)
tick()
assert road.talked == [road.trader]
assert talk(road.aliases[road.trader], "trade").close
tick()
invoke("call-function",11,[],ctx)
tick()
assert road.opened == [road.trader]*3
road.opened.clear()
road.stock[0x151A3] -= 2
event("before-save")
assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 4
def hit(target, attacker):
    event("hit",record(target=target,attacker=attacker,weapon=None,projectile=None,
                       damage=3.,body_part=None,critical=False,sneak=False))
guard = next(a for a in road.actors if a!=road.trader)
hit(12,20)
hit(road.trader,guard)
hit(road.trader,None)
assert not road.fights
hit(road.aliases[road.trader],20)
hit(guard,20)
assert road.fights == [(road.trader,20),(guard,20)]
activate(road.trader)
tick()
assert not road.opened
tick()
assert "attack orders 2" in invoke("call-function",7,[],ctx).payload
tick(8)
assert len(road.resources)==10
road.nearby = False
road.combat.add(road.trader)
tick()
assert len(road.actors) == 2
road.combat.clear()
tick()
assert len(agents) == 12 and not road.actors and len(road.resources) == 3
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

for failure in ("guard", "dialogue", "timeout", None):
    road.fail = failure
    road.visible = failure != "timeout"
    assert "queued" in meet()
    tick()
    wagon().state = "materialized-online"
    tick(14 if failure == "timeout" else 2)
    if failure:
        assert len(agents) == 12 and len(road.resources) == 3 and not road.actors
        assert not json.loads(saved["mojave"])["visited"][0]
    else:
        assert len(road.actors) == 2
        guard = next(a for a in road.actors if a!=road.trader)
        road.dead.add(road.trader)
        event("death",record(actor=road.trader,killer=20))
        assert road.fights[-1]==(guard,20) and len(road.fights)==3
        tick()
        assert json.loads(saved["mojave"])["parties"][0]["cargo"] == 0
        invoke("call-function", 10, [], ctx)
        tick()
        assert len(agents) == 12 and not road.actors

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
    assert len(road.actors) == 2 and len(road.resources) == 10
    assert talk(old_trader, "trade").close and not road.opened
    invoke("call-function", 10, [], ctx)
    tick()
    assert len(agents) == 12 and len(road.resources) == 3
    assert not road.actors and not road.aliases
event("game-loaded")
assert not road.resources and not road.bases
print(f"Guest smoke test passed. Peak Wasmtime fuel per call = {max(fuel):,}")
