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
        self.ref_visible = False
        self.confidence = {}
        self.attacks = []
        self.cell = 101
        self.dead = set()
        self.combat = set()
        self.stock = {}
        self.bag = {15: 500}
        self.moves = []
        self.starts = {}
        self.look = None
        self.probe = False
        self.buffered = None
        self.vendors = {0x104C79:0x104C78,0xE2882:0xDA729,0x140DA9:0x13D6A7,0x8CD28:0x8CD27}
        self.boxes = {vendor: 0x400+i for i,vendor in enumerate(self.vendors)}
        self.shelves = {c: {100: 73} for c in self.boxes.values()}
        self.writes = []
        self.named = {"NCRFactionNV": 301,"VCaesarsLegionFaction": 302,
                      "LvlNCRTrooper": 303,"LvlLegionRaiderMelee": 304,
                      "Ammo9mm": 305, "Ammo556mm": 306}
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
        assert spec.base in self.bases and spec.cell == (self.buffered or 101)
        if self.fail == "guard" and self.actors:
            return Variant("err", record(code="failed", message="guard rejected"))
        live = 0xFF000000 + self.serial
        self.starts[live] = spec.position
        self.actors[live] = spec.base
        self.aliases[live] = live + 0x1000
        handle = self.resource("world-reference", live)
        return Variant("ok", record(handle=handle, ref_id=live + 0x1000))

    def nearby_ids(self, *_):
        # A placed vanilla merchant with the same source template is present.
        return [12] + (list(self.actors) if self.visible else [])

    def resolve_alias(self, alias):
        assert alias in self.aliases.values()
        return next(i for i, val in self.aliases.items() if alias == val)

    def live(self, actor):
        assert actor not in self.aliases.values()
        return actor

    def order(self, actor, *args):
        self.resolve_alias(actor)
        return Variant("ok", self.resource("ai-order"))

    def attack(self, actor, enemy):
        self.attacks.append((self.resolve_alias(actor), enemy))
        return self.order(actor)

    def layer(self, spec, actor, value):
        assert spec.mode == "override" and spec.weight == 1.0
        assert spec.name == "roadside-confidence" and value == 4
        self.confidence[self.resolve_alias(actor)] = value

    def clear_layer(self, name):
        assert name == "roadside-confidence"
        self.confidence.clear()
        return True

    def prompt(self, target, name, verb):
        assert target == Variant("world-ref", self.aliases[self.trader])
        assert name in ("Road Trader","NCR Quartermaster") and verb == "Trade"
        return Variant("ok", self.resource("activator-prompt"))

    def vendor(self, spec):
        self.trader = self.resolve_alias(spec.npc)
        assert getattr(self.bases[self.actors[self.trader]], "clone-from") == 0x15C4DA
        assert getattr(spec, "restock-hours") == 0
        self.stock = {s.item: s.count for s in spec.stock}
        return Variant("ok", self.resource("vendor"))

    def dialogue(self, target, node, greeting, choices):
        assert target == Variant("actor-ref", self.aliases[self.trader])
        assert node == "alife_stop" and len(choices) == 5
        if self.fail == "dialogue":
            return Variant("err", record(code="failed", message="dialogue rejected"))
        return Variant("ok", self.resource("dialogue-tree"))

    def move(self, actor, dest, speed):
        assert speed == "walk"
        self.moves.append((self.resolve_alias(actor), dest))
        return self.order(actor)

    def call(self, name, ref, args):
        if name == "GetMerchantContainer":
            assert ref in self.vendors
            if self.fail == "missing":
                return Variant("none")
            return Variant("form", 0xFF000099 if self.fail=="foreign" else self.boxes[ref])
        if name == "GetItemCount":
            assert ref in self.shelves and args == [Variant("form",0x151A3)]
            return Variant("number",float(self.count(ref,0x151A3)))
        if name == "GetParentWorldspace":
            return Variant("none")
        if name == "GetExteriorCell":
            assert args == [Variant("form",0xDA726),Variant("int",-18),Variant("int",1)]
            return Variant("form",self.buffered) if self.buffered else Variant("none")
        if name == "FindClosestActor":
            assert len(args)==6 and args[-1].payload==384.
            if self.probe:
                return Variant("form", next(i for i in self.actors if
                    self.starts[i].x==args[0].payload and self.starts[i].y==args[1].payload))
            return Variant("form",12)  # vanilla bystander
        assert name == "GetCrosshairRef"
        return Variant("form", self.look) if self.look else Variant("none")

    def count(self, holder, item):
        if holder in self.shelves:
            return self.shelves[holder].get(item,0)
        assert self.live(holder) in (20, self.trader)
        return (self.bag if holder == 20 else self.stock).get(item,0)

    def add(self, holder, item, n, silent):
        if holder in self.shelves:
            assert item==0x151A3 and silent and 0<n<=2
            self.writes.append((holder,n))
            if self.fail == "vendor":
                return record(code="failed",message="addition refused")
            self.shelves[holder][item]=self.count(holder,item)+n
            return
        if self.fail == "noop" and holder == self.trader and item == 0x151A3:
            return
        if self.fail == "grant" and item != 15 and holder==20:
            return record(code="failed",message="grant failed")
        bag = self.bag if holder == 20 else self.stock
        bag[item] = self.count(holder,item) + n

    def remove(self, holder, item, n, silent):
        assert holder == self.trader or (holder == 20 and item == 15)
        bag = self.bag if holder==20 else self.stock
        assert bag[item]>=n
        if self.fail=="debit" and holder==self.trader:
            return record(code="failed",message="debit failed")
        bag[item] -= n

    def imports(self):
        return {
            "resolve": lambda plugin, local: local,
            "by-editor-id": self.named.get,
            "form-type": lambda f: ("NPC_" if f in (0x15C4DA, 0xED4D1,303,304) or f in self.vendors.values()
                                    else "CONT" if f==500
                                    else "FACT" if f in (301,302)
                                    else "AMMO" if f in (305,306) else "ALCH"),
            "order-move-to": self.move,
            "call": self.call,
            "add": self.add,
            "remove": self.remove,
            "player": lambda: 20,
            "position": lambda ref: Variant("ok", self.player),
            "cell": lambda ref: self.cell if ref == 20 else 102,
            "sample-terrain-height": lambda x, y: self.terrain,
            "is-dead": lambda a: self.live(a) in self.dead,
            "in-combat": lambda a: self.live(a) in self.combat,
            "is-disabled": lambda ref: False,
            "distance": lambda a, b: 300. if self.nearby else 4100.,
            "actors-in-radius": self.nearby_ids,
            "refs-in-radius": lambda *args: list(self.actors) if self.ref_visible else [],
            "set-confidence": self.layer,
            "clear-layer": self.clear_layer,
            "base": lambda ref: (500 if ref in self.shelves else self.vendors.get(ref,self.actors.get(ref,0x15C4DA))),
            "define-faction": self.define,
            "define-npc": self.define,
            "spawn-world-ref": self.spawn,
            "order-guard": self.order,
            "order-follow": self.order,
            "order-attack": self.attack,
            "start-combat": lambda actor, target: self.fights.append((self.live(actor),target)),
            "open-dialogue": lambda trader, node: self.talked.append(self.resolve_alias(trader)),
            "register-activator-prompt": self.prompt,
            "register-vendor": self.vendor,
            "register-dialogue-root": self.dialogue,
            "release-handle": self.release,
            "open-barter": lambda actor: self.opened.append(self.resolve_alias(actor)),
            "count": self.count,
        }
