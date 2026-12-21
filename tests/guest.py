"""Run mod.wasm against a small Wasmtime host. No game files required."""
import json
from wasmtime import Config, Engine, Store, WasiConfig
from wasmtime.component import Component, FuncType, Linker, Record, Variant


def record(**fields):
    result = Record()
    vars(result).update({key.replace("_", "-"): val for key, val in fields.items()})
    return result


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
    spec.pos, spec.route, spec.speed, spec.payload = pos, route, speed, payload


def script(name, params, result):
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
    "subscribe": lambda f: subscriptions.add(f.kind),
    "subscribe-v03": subscriptions.add,
    "register": script,
    "write": print,
    "get": saved.get,
    "set": saved.__setitem__,
    "remove": remove,
    "sample-terrain-height": lambda x, y: None,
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
print(f"Guest smoke test passed. Peak Wasmtime fuel per call = {max(fuel):,}")
