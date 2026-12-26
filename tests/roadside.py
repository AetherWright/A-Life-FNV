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
        self.layers = {}
        self.attacks = []
        self.cell = 101
        self.dead = set()
        self.combat = set()
        self.stock = {}
        self.merchant_stocks = {}
        self.kits = {}
        self.bag = {15: 500}
        self.moves = []
        self.paths = []
        self.nav = lambda a,b: []
        self.mojave = False
        self.pavement = {}
        self.starts = {}
        self.poses = {}
        self.actual_poses = False
        self.sandboxes = []
        self.probe = False
        self.buffered = None
        self.indexed = None
        self.range = 300.
        self.vendors = {0x104C79:0x104C78,0xE2882:0xDA729,0x140DA9:0x13D6A7,0x8CD28:0x8CD27}
        self.boxes = dict(zip(self.vendors, [0x104C7A, 0x401, 0x402, 0x403]))
        self.vendor_cell = 0x512
        self.owners = dict(zip(self.boxes.values(), self.vendors.values()))
        self.owners[0x402] = None
        self.edids = {0x402: "VendorContainerLaceyREF"}
        self.scans = 0
        self.walk = []
        self.shelves = {c: {100: 73} for c in self.boxes.values()}
        self.writes = []
        self.named = {"NVVendorChestsCell":self.vendor_cell, "NCRFactionNV": 301,"VCaesarsLegionFaction": 302,
                      "LvlNCRTrooper": 303,"LvlLegionRaiderMelee": 304,
                      "Ammo9mm": 305, "Ammo556mm": 306}
        self.named["vMojave"]=998
        self.stage=25
        self.opened = []
        self.talked = []
        self.fights = []
        self.fail = None
        self.trader = None
        self.panels = {}
        self.panel_serial = 0
        self.item_names = {0x151A3:"Purified water",0x15169:"Stimpak",305:"9mm round",306:"5.56mm round",701:"Scrap metal",702:"Quest medicine",703:"Worn rifle",704:"Equipped ammo"}
        self.item_values = {305:4,306:8,701:10,702:20,703:100,704:2}
        self.item_types = {701:"MISC",703:"WEAP",704:"AMMO",0x4240:"AMMO",0x140A9F:"AMMO",0x8ED03:"AMMO",
                           0xEE692:"ARMO",0xEE68F:"ARMO",0xE9C3B:"WEAP",0xCE553:"ARMO",0x129254:"ARMO",0x145EC5:"ARMO"}
        self.item_names.update({0x8ED03:"9mm round",0x4240:"5.56mm round",0x140A9F:"5.56mm AP",
                                0x13D531:"Caravan lunch",0x140A68:"Weapon repair kit",
                                0xEE692:"NCR trooper armor",0xEE68F:"NCR trooper helmet",0xE9C3B:"Service rifle"})
        self.item_values.update({0x8ED03:4,0x4240:8,0x140A9F:12,0x13D531:15,0x140A68:20,
                                 0xEE692:300,0xEE68F:100,0xE9C3B:500})
        self.issued_equips = []
        self.equipped_items = set()
        self.panel_fail = False
        self.widget_fail = False
        self.market_write_fail = None
        self.market_writes=0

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
            self.kits.pop(value, None)
            self.poses.pop(value,None)
            self.merchant_stocks.pop(value,None)
        elif kind == "runtime-form":
            del self.bases[value]

    def define(self, spec):
        base = 0xFD000000 + self.serial
        self.bases[base] = spec
        handle = self.resource("runtime-form", base)
        return Variant("ok", record(handle=handle, form_id=base))

    def spawn(self, spec):
        assert spec.base in self.bases and spec.cell == (self.indexed or self.buffered or 101)
        if (self.fail == "guard" and self.actors) or (self.fail == "third" and len(self.actors) >= 2):
            return Variant("err", record(code="failed", message="guard rejected"))
        live = 0xFF000000 + self.serial
        self.starts[live] = spec.position
        self.poses[live] = spec.position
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
        assert (spec.name.startswith("roadside-confidence") or spec.name=="alife-regional") and value == 4
        self.layers.setdefault(spec.name,set()).add(self.resolve_alias(actor))
        self.confidence[self.resolve_alias(actor)] = value

    def clear_layer(self, name):
        assert name.startswith("roadside-confidence") or name=="alife-regional"
        for actor in self.layers.pop(name,set()): self.confidence.pop(actor,None)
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
        if getattr(self,'market_test',False): self.stock[15] = spec.caps
        self.merchant_stocks[self.trader] = self.stock
        return Variant("ok", self.resource("vendor"))

    def dialogue(self, target, node, greeting, choices):
        assert target == Variant("actor-ref", self.aliases[self.trader])
        assert node == "alife_stop" and len(choices) == 5
        if self.fail == "dialogue":
            return Variant("err", record(code="failed", message="dialogue rejected"))
        return Variant("ok", self.resource("dialogue-tree"))

    def patrol(self, actor, points, loop, speed, wait):
        assert speed == "walk" and not loop and wait == 0 and 1<len(points)<=64
        self.paths.append(points)
        return self.move(actor,points[-1],speed)

    def move(self, actor, dest, speed):
        assert speed == "walk"
        self.moves.append((self.resolve_alias(actor), dest))
        return self.order(actor)

    def call(self, name, ref, args):
        # Only the code-mod gameplay dispatcher is available, not the
        # game's full extender registry. Reject unsupported verbs.
        if name == "GetFirstRefInCell" and args[1] == Variant("int",200):
            assert args[0].payload in (101,102,self.indexed)
            self.walk = list(self.actors) if self.probe else []
            return Variant("form", 12)
        if name == "GetFirstRefInCell":
            assert args == [Variant("form", self.vendor_cell), Variant("int", 27)]
            self.scans += 1
            self.walk = list(self.shelves)
            if self.fail == "scan":
                return record(code="failed", message="unsupported")
            if self.fail == "foreign":
                self.walk = [0xFE000099]
            if self.fail == "missing":
                self.walk = []
            if self.fail == "ambiguous":
                self.walk.append(0x404)
            if self.fail == "limit":
                self.walk.extend([0xFE000099] * 256)
        if name in ("GetFirstRefInCell", "GetNextRef"):
            return Variant("form", self.walk.pop(0)) if self.walk else Variant("none")
        if name == "GetOwner":
            o = self.owners.get(ref, self.vendors[0xE2882])
            return Variant("form", o) if o else Variant("none")
        if name == "GetItemCount":
            assert ref in self.shelves and args == [Variant("form",0x151A3)]
            return Variant("number",float(self.count(ref,0x151A3)))
        if name == "GetParentWorldspace":
            return Variant("form",0xDA726) if ref==602 or (ref==20 and self.mojave) else Variant("none")
        raise AssertionError(f"unsupported code-mod function {name}")

    def refs_in_radius(self, pos, radius, types, limit):
        if types == ["STAT", "SCOL"]:
            return list(self.pavement)
        if types == ["STAT"]:
            self.anchor = pos
            return [600,601,602] if self.buffered else []
        return list(self.actors) if self.ref_visible else []

    def count(self, holder, item):
        if holder in self.shelves:
            return self.shelves[holder].get(item,0)
        assert self.live(holder) in (20, self.trader) or holder in self.actors
        return (self.bag if holder == 20 else self.merchant_stocks.get(holder) if holder in self.merchant_stocks else self.kits.setdefault(holder, {})).get(item,0)

    def add(self, holder, item, n, silent):
        if holder in self.shelves:
            assert item==0x151A3 and silent and 0<n<=2
            self.writes.append((holder,n))
            if self.fail == "vendor":
                return record(code="failed",message="addition refused")
            self.shelves[holder][item]=self.count(holder,item)+n
            return
        self.market_writes += 1
        if self.market_write_fail == self.market_writes:
            return record(code="failed",message="market mutation refused")
        if self.fail == "noop" and holder == self.trader and item == 0x151A3:
            return
        if self.fail == "grant" and item != 15 and holder==20:
            return record(code="failed",message="grant failed")
        bag = self.bag if holder == 20 else self.merchant_stocks.get(holder) if holder in self.merchant_stocks else self.kits.setdefault(holder, {})
        bag[item] = self.count(holder,item) + n

    def remove(self, holder, item, n, silent):
        assert holder in self.merchant_stocks or holder in self.actors or holder == 20
        self.market_writes += 1
        if self.market_write_fail == self.market_writes:
            return record(code="failed",message="market mutation refused")
        bag = self.bag if holder==20 else self.merchant_stocks.get(holder,self.kits.setdefault(holder,{}))
        assert bag[item]>=n
        if self.fail=="debit" and holder==self.trader:
            return record(code="failed",message="debit failed")
        bag[item] -= n

    def position(self,ref):
        return Variant("ok", self.anchor if ref in (601,602) else self.poses[ref] if self.actual_poses and ref in self.poses else self.pavement.get(ref,self.player))

    def distance(self,a,b):
        if self.range is not None:
            return self.range if self.nearby else 8000.
        import math
        u,v = self.position(a).payload,self.position(b).payload
        return math.dist([u.x,u.y,u.z],[v.x,v.y,v.z])

    def sandbox(self,actor,pos,radius):
        self.sandboxes.append((self.resolve_alias(actor),pos,radius))
        return self.order(actor)

    def create_panel(self, spec):
        assert spec.modal and spec.visible and spec.layout == "grid"
        if self.panel_fail: return Variant("err",record(code="failed",message="UI quota"))
        self.panel_serial += 1
        self.panels[self.panel_serial]=(spec,{})
        return Variant("ok",record(token=self.panel_serial,kind="ui-panel"))

    def upsert_widget(self, panel, widget):
        assert panel.kind == "ui-panel" and panel.token in self.panels
        if self.widget_fail: return record(code="failed",message="widget refused")
        self.panels[panel.token][1][getattr(widget,"widget-id")]=widget

    def destroy_panel(self,panel):
        assert panel.kind == "ui-panel"
        del self.panels[panel.token]

    def items(self,holder):
        bag=self.bag if holder == 20 else self.merchant_stocks.get(holder,self.kits.setdefault(holder,{}))
        return [record(item=item,count=qty) for item,qty in bag.items() if qty>0]

    def imports(self):
        return {
            "stage": lambda q: self.stage,
            "resolve": lambda plugin, local: local,
            "by-editor-id": self.named.get,
            "editor-id": lambda i: "WastelandRoadStraightLongB" if i == 0xBCDE else self.edids.get(i),
            "form-type": lambda f: ("NPC_" if f in (0x15C4DA, 0xED4D1,303,304,0x152CBE,0x179AFC) or f in self.vendors.values()
                                    else "ACRE" if f in (0xE601E,0xE5CD1)
                                    else "CELL" if f in (self.vendor_cell,self.indexed)
                                    else "CONT" if f==500
                                    else "FACT" if f in (301,302)
                                    else "AMMO" if f in (305,306) else self.item_types.get(f,"ALCH")),
            "order-move-to": self.move,
            "order-patrol": self.patrol,
            "find-navmesh-path": lambda a,b: self.nav(a,b),
            "call": self.call,
            "add": self.add,
            "remove": self.remove,
            "player": lambda: 20,
            "position": self.position,
            "cell": lambda ref: self.cell if ref == 20 else (self.vendor_cell if ref in self.shelves or ref == 0x404 else 102),
            "sample-terrain-height": lambda x, y: self.terrain,
            "is-dead": lambda a: self.live(a) in self.dead,
            "in-combat": lambda a: self.live(a) in self.combat,
            "is-disabled": lambda ref: False,
            "distance": self.distance,
            "actors-in-radius": self.nearby_ids,
            "refs-in-radius": self.refs_in_radius,
            "set-confidence": self.layer,
            "clear-layer": self.clear_layer,
            "base": lambda ref: (0xBCDE if ref in self.pavement else 500 if ref in self.shelves or ref == 0x404 else self.vendors.get(ref,self.actors.get(ref,0x15C4DA))),
            "define-faction": self.define,
            "define-npc": self.define,
            "spawn-world-ref": self.spawn,
            "order-guard": self.order,
            "order-sandbox": self.sandbox,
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
            "items": self.items,
            "name": self.item_names.get,
            "value": self.item_values.get,
            "keywords-or-flags": lambda item: ["Quest Item"] if item == 702 else [],
            "equipped": lambda actor: list(self.equipped_items) if actor == 20 else [],
            "equip": lambda actor,item,silent: self.issued_equips.append((actor,item)) ,
            "create-panel": self.create_panel,
            "upsert-widget": self.upsert_widget,
            "destroy-panel": self.destroy_panel,
            "set-panel-visible": lambda panel,visible: None,
        }
