"""Small NVForever test double. Spawn aliases intentionally differ from live refs."""
from wasmtime.component import Record, Variant


def record(**fields):
    obj = Record()
    vars(obj).update({k.replace("_", "-"): v for k, v in fields.items()})
    return obj


class Road:
    def __init__(self):
        self.serial = 100
        self.resources = {}
        self.actors = {}
        self.aliases = {}
        self.bases = {}
        self.player = record(x=-71680., y=2048., z=8370.)
        self.terrain = None
        self.nearby = True
        self.visible = True
        self.dead = set()
        self.combat = set()
        self.stock = {}
        self.opened = []
        self.talked = []
        self.fights = []
        self.fail = None
        self.trader = None

    def resource(self, kind, value=None):
        self.serial += 1
        self.resources[self.serial] = (kind, value)
        return record(kind=kind, token=self.serial)

    def release(self, handle):
        kind, value = self.resources.pop(handle.token)
        assert handle.kind == kind
        if kind == "world-reference":
            del self.actors[value]
            del self.aliases[value]
        elif kind == "runtime-form":
            del self.bases[value]

    def define(self, spec):
        base = 0xFD000000 + self.serial
        self.bases[base] = spec
        handle = self.resource("runtime-form", base)
        return Variant("ok", record(handle=handle, form_id=base))

    def spawn(self, spec):
        assert spec.base in self.bases and spec.cell == 101
        if self.fail == "guard" and self.actors:
            return Variant("err", record(code="failed", message="guard rejected"))
        live = 0xFF000000 + self.serial
        self.actors[live] = spec.base
        self.aliases[live] = live + 0x1000
        handle = self.resource("world-reference", live)
        return Variant("ok", record(handle=handle, ref_id=live + 0x1000))

    def nearby_ids(self, *_):
        # A placed vanilla merchant with the same source template is present.
        return [12] + (list(self.actors) if self.visible else [])

    def order(self, actor, *args):
        assert actor in self.actors
        return Variant("ok", self.resource("ai-order"))

    def vendor(self, spec):
        assert spec.npc in self.actors
        assert getattr(self.bases[self.actors[spec.npc]], "clone-from") == 0x15C4DA
        assert getattr(spec, "restock-hours") == 0
        self.trader = spec.npc
        self.stock = {s.item: s.count for s in spec.stock}
        return Variant("ok", self.resource("vendor"))

    def dialogue(self, target, node, greeting, choices):
        assert target == Variant("actor-ref", self.trader)
        assert node == "alife_stop" and len(choices) == 3
        if self.fail == "dialogue":
            return Variant("err", record(code="failed", message="dialogue rejected"))
        return Variant("ok", self.resource("dialogue-tree"))

    def imports(self):
        return {
            "resolve": lambda plugin, local: local,
            "form-type": lambda f: "NPC_" if f in (0x15C4DA, 0xED4D1) else "ALCH",
            "player": lambda: 20,
            "position": lambda ref: Variant("ok", self.player),
            "cell": lambda ref: 101,
            "sample-terrain-height": lambda x, y: self.terrain,
            "is-dead": self.dead.__contains__,
            "in-combat": self.combat.__contains__,
            "is-disabled": lambda ref: False,
            "distance": lambda a, b: 300. if self.nearby else 4100.,
            "actors-in-radius": self.nearby_ids,
            "base": lambda ref: self.actors.get(ref, 0x15C4DA),
            "define-faction": self.define,
            "define-npc": self.define,
            "spawn-world-ref": self.spawn,
            "order-guard": self.order,
            "order-follow": self.order,
            "order-attack": self.order,
            "start-combat": lambda actor, target: self.fights.append((actor,target)),
            "open-dialogue": lambda trader, node: self.talked.append(trader),
            "register-activator-prompt": lambda *args: Variant("ok",self.resource("activator-prompt")),
            "register-vendor": self.vendor,
            "register-dialogue-root": self.dialogue,
            "release-handle": self.release,
            "open-barter": self.opened.append,
            "count": lambda ref, item: self.stock.get(item, 0),
        }
