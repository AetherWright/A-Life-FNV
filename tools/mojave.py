"""Bake a local New Vegas plugin load order into a Mojave marker graph and travel lanes.
Python 3.11+, standard library only. No Bethesda data is shipped with the mod.
"""

import argparse
from collections import defaultdict
from heapq import heappop, heappush
import json
import hashlib
from math import ceil, dist, isfinite, floor, hypot, radians, tan
from pathlib import Path
import re
from struct import iter_unpack, pack, unpack_from
import os
import subprocess
import sys
import zlib
import zipfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
# Must match the stable indices in src/map.rs. The last three are approaches.
HUBS = [
    ("Goodsprings", -18, 0),
    ("Primm", -14, -14),
    ("Mojave Outpost", -21, -25),
    ("Nipton", -8, -23),
    ("Novac", 5, -9),
    ("Camp McCarran", -5, 18),
    ("Nellis Air Force Base", 6, 29),
    ("Jacobstown", -27, 22),
]
LANES = [(0, 1), (1, 2), (2, 3), (1, 3), (3, 4), (4, 5), (5, 6), (5, 7), (7, 0), (0, 5)]
RANGER_HUBS = [f"Ranger Station {name}" for name in ("Alpha","Bravo","Charlie","Delta","Echo","Foxtrot")] + ["Camp Golf"]
# Fixed IDs are save ABI; share with src/map.rs. Edges are activated only
# after a successful NAVM route, never by straight-line proximity.
RANGER_LANES = [(0,1),(1,2),(2,3),(3,4),(4,5),(5,0),(6,0),(6,1),(6,3),(6,4),(6,5)]
ICONS = "unknown city settlement encampment landmark cave factory monument military office town_ruins urban_ruins sewer metro vault".split()
ROAD = re.compile(r"asphalt|highway|pavement|(?:dirt|wasteland)?road(?!side)", re.I)
MAX_RECORD = 64 << 20
MAX_GRADE = tan(radians(25))

# Stable runtime role slots. Prefer exact editor IDs, with verified vanilla
# local IDs only where the old mod used those IDs. No guessing from display text.
FORM_ROLES = (
    ("merchant", b"NPC_", (), 0x15C4DA),
    ("escort", b"NPC_", (), 0xED4D1),
    ("water", b"ALCH", (), 0x151A3),
    ("stimpak", b"ALCH", (), 0x15169),
    ("ncr_faction", b"FACT", ("ncrfactionnv",), 0xA46E7),
    ("ncr_trooper", b"NPC_", ("lvlncrtrooper", "lvlncrtroopergun"), 0x1543E0),
    ("legion_faction", b"FACT", ("vcaesarslegionfaction",), 0),
    ("legion_scout", b"NPC_", ("lvllegionraidermelee",), 0),
    ("ammo_9mm", b"AMMO", ("ammo9mm",), 0),
    ("ammo_556", b"AMMO", ("ammo556mm",), 0),
    ("outpost_quest", b"QUST", ("vmojave",), 0),
    ("ammo_556_ap", b"AMMO", ("ammo556mmarmorpiercing",), 0x140A9F),
    ("caravan_lunch", b"ALCH", ("caravanlunch",), 0x13D531),
    ("weapon_repair_kit", b"ALCH", ("nvrepairkit",), 0x140A68),
    ("ncr_trooper_armor", b"ARMO", ("armornvncrtrooper",), 0xEE692),
    ("ncr_trooper_helmet", b"ARMO", ("helmetnvncrtrooper",), 0xEE68F),
    ("service_rifle", b"WEAP", ("weapnvservicerifle",), 0xE9C3B),
    ("patrol_ranger", b"NPC_", ("lvlncrrangerpatrol","lvlncrranger"), 0x152CBE),
    ("veteran_ranger", b"NPC_", ("lvlncrrangerveteran","lvlncrveteranranger"), 0x179AFC),
    ("patrol_armor", b"ARMO", ("armornvncrrangerpatrol",), 0xCE553),
    ("veteran_armor", b"ARMO", ("armornvncrrangercombat",), 0x129254),
    ("veteran_helmet", b"ARMO", ("helmetnvncrranger",), 0x145EC5),
    # The unmarked Claws Out objective uses these two ORIGINAL placed
    # Quarry Junction creatures, not a leveled deathclaw base or a kill count.
    ("quarry_alpha_ref", b"ACRE", (), 0xE601E),
    ("quarry_mother_ref", b"ACRE", (), 0xE5CD1),
)
ITEM_TAGS = {b'ALCH': 1, b'AMMO': 2, b'MISC': 3}
FORM_TAGS = {r[1] for r in FORM_ROLES} | set(ITEM_TAGS) | {b"DOOR"}


def generic_actor(editor, label):
    """Conservative role-name allowlist plus independent repeated sightings."""
    import re
    words=set(re.findall(r"[a-z]+",label.casefold()))
    roles={"trooper","soldier","guard","scout","ranger","marine","paratrooper",
           "commando","legionary","recruit","mercenary","raider","patroller",
           "patrol","warrior","tribesman","hunter","bandit","infantry","militia",
           "sagittarius","vexillarius","venator","beneficiarius","houndmaster"}
    denied={"president","general","colonel","major","captain","lieutenant","commander",
            "chief","leader","boss","doctor","king","queen","elder","unique","test",
            "companion","named","quest","dead","corpse","prisoner"}
    return bool(label and words & roles and not words & denied and
        not any(t in editor.casefold() for t in ("unique","quest","companion","dead","corpse","test")))


def catalog_forms(found):
    result = {}
    for slot, (role, tag, names, fixed) in enumerate(FORM_ROLES):
        options = []
        for name in names:
            matches = [fid for fid, (t, edid) in found.items() if fid <= 0xffffff and t == tag and edid == name]
            if len(matches) == 1:
                options = matches
                break
        if not options and fixed and found.get(fixed, (None, ""))[0] == tag:
            options = [fixed]
        if options:
            result[slot] = {"role": role, "id": options[0]}
    return result


def u32(data):
    return unpack_from("<I", data)[0]


def string(data):
    return data.split(b"\0", 1)[0].decode("cp1252", "replace")


def fields(data):
    pos = 0
    extended = None
    while pos < len(data):
        if len(data) - pos < 6:
            raise ValueError("truncated subrecord header")
        tag, size = unpack_from("<4sH", data, pos)
        pos += 6
        if extended is not None:
            size, extended = extended, None
        if pos + size > len(data):
            raise ValueError(f"truncated {tag!r}")
        if tag == b"XXXX":
            if size != 4:
                raise ValueError("invalid XXXX")
            extended = u32(data[pos:])
        else:
            yield tag, data[pos : pos + size]
        pos += size
    if extended is not None:
        raise ValueError("orphan XXXX")


def plugin_order(paths):
    """Read TES4 MAST slots in declared order, never use global raw FormIDs."""
    paths = [Path(paths)] if isinstance(paths, (Path, str)) else list(map(Path, paths))
    if not 1 <= len(paths) <= 254:
        raise ValueError("expected 1–254 ordered New Vegas plugins")
    names, indexes, maps = [], {}, []
    for path in paths:
        name = path.name
        key = name.casefold()
        if path.suffix.lower() not in (".esm", ".esp"):
            raise ValueError(f"{name}: expected .esm or .esp")
        if len(name.encode("utf8")) > 255 or key in indexes:
            raise ValueError(f"duplicate or oversized plugin name: {name}")
        with path.open("rb") as f:
            header = f.read(24)
            if len(header) != 24 or header[:4] != b"TES4":
                raise ValueError(f"{name}: expected a New Vegas master/plugin")
            size = u32(header[4:])
            if size > MAX_RECORD or size > path.stat().st_size - 24:
                raise ValueError(f"{name}: invalid TES4 header")
            masters = [string(d) for t, d in fields(f.read(size)) if t == b"MAST"]
        slots = []
        for master in masters:
            if master.casefold() not in indexes:
                raise ValueError(f"{name}: master {master} must be supplied before this plugin")
            slots.append(indexes[master.casefold()])
        if len(set(slots)) != len(slots):
            raise ValueError(f"{name}: duplicate MAST entries")
        slots.append(len(names))
        indexes[key] = len(names)
        names.append(name)
        maps.append(tuple(slots))
    if len(paths) > 1 and names[0].casefold() != "falloutnv.esm":
        raise ValueError("multi-plugin bakes must begin with FalloutNV.esm")
    # A single standalone fixture/master keeps the historical base-ID format.
    return paths, names, maps


def canonical(raw, slots):
    if raw == 0:
        return 0
    slot, local = raw >> 24, raw & 0xffffff
    if not local:
        raise ValueError(f"invalid plugin-local FormID {raw:08X}")
    # NVForever follows the game: an index beyond the MAST list also
    # denotes the originating plugin (e.g. GRA's 0x02000801).
    return (slots[min(slot, len(slots)-1)] << 24) | local


def world_policy(fid, names, target):
    if fid == target:
        return 1  # Mojave: only active regional simulation
    origin = names[fid >> 24].casefold()
    if origin in ("deadmoney.esm", "lonesomeroad.esm"):
        return 0  # protected stories; overrides cannot change this
    if origin == "honesthearts.esm":
        return 2  # Zion candidate: inventory local faction evidence only
    return 3      # unmanaged/opt-in later


def records(f, end, slots, world=None, cell=None, depth=0, target=lambda: None, candidate=lambda _world: False):
    """Walk bounded WRLD groups. Canonicalize only actual FormID fields."""
    if depth > 16:
        raise ValueError("excessive group depth")
    while f.tell() < end:
        start = f.tell()
        header = f.read(24)
        if len(header) != 24:
            raise ValueError(f"short header at {start}")
        tag, size, flags, form = unpack_from("<4sIII", header)
        if tag == b"GRUP":
            stop = start + size
            if size < 24 or stop > end:
                raise ValueError(f"bad group at {start}")
            if form == 0 and header[8:12] not in ({b"WRLD", b"CELL", b"LTEX", b"TXST"} | FORM_TAGS):
                f.seek(stop)
                continue
            yield from records(
                f, stop, slots,
                canonical(flags, slots) if form == 1 else world,
                canonical(flags, slots) if form in (6, 8, 9, 10) else cell,
                depth + 1, target, candidate,
            )
            continue
        stop = start + 24 + size
        if stop > end:
            raise ValueError(f"record crosses group at {start}")
        if tag not in ({
            b"WRLD", b"LTEX", b"TXST", b"CELL", b"REFR", b"ACHR", b"NAVM", b"LAND",
        } | FORM_TAGS):
            f.seek(stop)
            continue
        fid = canonical(form, slots)
        if tag == b"ACRE" and fid not in (0xE601E, 0xE5CD1):
            f.seek(stop)
            continue
        # Other worldspaces/interiors are inventoried, not navigated.
        # Still yield identity tombstones for references moved out of the
        # Mojave, but avoid decompressing their geometry and placements.
        if flags & 0x20 or (tag in (b"CELL",b"LAND",b"NAVM",b"ACHR",b"REFR")
                and (world is None or world != target())
                and not (tag == b"ACHR" and candidate(world))):
            f.seek(stop)
            yield tag, fid, flags, world, cell, []
            continue
        if size > MAX_RECORD:
            raise ValueError("oversized record")
        data = f.read(size)
        if flags & 0x40000:
            expected = u32(data)
            if expected > MAX_RECORD:
                raise ValueError("oversized compressed record")
            stream = zlib.decompressobj()
            data = stream.decompress(data[4:], expected + 1)
            if len(data) != expected or not stream.eof or stream.unused_data:
                raise ValueError(f"bad compression at {start}")
        # Ordinary references needn't be decoded. An override that loses
        # marker/door metadata still acts as a tombstone for old facts.
        if tag == b"REFR" and b"XMRK" not in data and b"XTEL" not in data:
            yield tag, fid, flags, world, cell, []
            continue
        yield tag, fid, flags, world, cell, list(fields(data))


def load(path, found=None, evidence=None, manifest=None):
    paths, names, maps = plugin_order(path)
    worlds, cells, textures, sets, lands, meshes, markers, placements = ({}
        for _ in range(8))
    target = None
    sources, labels, cell_world, candidate_actors = {}, {}, {}, {}
    for path, slots in zip(paths, maps):
        count = 0
        seen = set()
        def remap(raw):
            return canonical(raw, slots)
        def ref(data):
            return remap(u32(data))
        def ref_field(data):
            return pack("<I", ref(data)) + data[4:]
        with path.open("rb") as f:
            for tag, fid, flags, world, cell, subs in records(f, path.stat().st_size, slots, target=lambda: target,
                    candidate=lambda w: w in worlds and world_policy(w,names,target)==2):
                # Match the host: the first definition in a plugin wins
                # over duplicate definitions within that same file.
                if (tag, fid) in seen:
                    continue
                seen.add((tag, fid))
                count += 1
                deleted = bool(flags & 0x20)
                disabled = bool(flags & 0x800)
                s = dict(subs)
                name = string(s.get(b"EDID", b""))
                if tag == b"WRLD":
                    if deleted:
                        worlds.pop(fid, None)
                    else:
                        worlds[fid] = name
                        if target is None and fid <= 0xffffff and name.casefold() == "wastelandnv":
                            target = fid
                elif tag in FORM_TAGS:
                    if found is not None:
                        found.pop(fid, None)
                        sources.pop(fid, None)
                        if not deleted:
                            found[fid] = (tag, name.casefold())
                            sources[fid] = path.name
                    if tag == b"FACT":
                        labels.pop(fid,None)
                        if not deleted:
                            label=string(s.get(b"FULL",b"")).strip()
                            if label:
                                labels[fid]=label
                    if evidence is not None and tag == b"NPC_":
                        evidence["npc_factions"].pop(fid, None)
                        evidence.setdefault("npc_templates",{}).pop(fid,None)
                        if not deleted:
                            # Only explicit membership, not runtime allegiance.
                            evidence["npc_factions"][fid] = {ref(d) for t,d in subs
                                if t == b"SNAM" and len(d) >= 5 and d[4] < 128}
                            # Explicit, self-contained bases only. Host clones
                            # preserve original inventory/AI data; no scripts,
                            # inherited packages or essential/quest actors.
                            acbs=s.get(b"ACBS",b"")
                            label=string(s.get(b"FULL",b"")).strip()
                            if len(acbs)>=24 and not flags & 0xC00 and b"TPLT" not in s and not any(s.get(b"SCRI",b"")):
                                actor_flags=unpack_from("<I",acbs)[0]
                                level=unpack_from("<H",acbs,8)[0]
                                template_flags=unpack_from("<H",acbs,22)[0]
                                if actor_flags & 128:
                                    level=unpack_from("<H",acbs,10)[0] or 10
                                if not actor_flags & (2|4|256) and not template_flags and 1<=level<=40 and generic_actor(name,label):
                                    evidence["npc_templates"][fid]=dict(name=label,female=bool(actor_flags&1),level=level)
                elif tag == b"TXST":
                    sets.pop(fid, None)
                    if not deleted:
                        sets[fid] = name + " " + string(s.get(b"TX00", b""))
                elif tag == b"LTEX":
                    textures.pop(fid, None)
                    if not deleted:
                        textures[fid] = name, ref(s.get(b"TNAM", bytes(4)))
                elif tag == b"CELL":
                    cell_world.pop(fid,None)
                    if not deleted and world is not None:
                        cell_world[fid]=world
                    cells.pop(fid, None)
                    if not deleted and world == target and world is not None:
                        cells[fid] = unpack_from("<ii", s[b"XCLC"]) if b"XCLC" in s else None
                elif tag in (b"ACHR", b"REFR"):
                    markers.pop(fid, None)
                    placements.pop(fid, None)
                    candidate_actors.pop(fid,None)
                    if (tag == b"ACHR" and world in worlds and world_policy(world,names,target)==2
                            and not deleted and not disabled and b"XESP" not in s
                            and cell is not None and len(s.get(b"NAME",b""))==4):
                        candidate_actors[fid]=(world,cell,ref(s[b"NAME"]))
                    if deleted or world != target or world is None or cell is None:
                        continue
                    if tag == b"REFR" and b"XMRK" in s:
                        marker = dict(subs[next(i for i, v in enumerate(subs) if v[0] == b"XMRK")+1:])
                        label = string(marker.get(b"FULL", b"")).strip()
                        if label and marker.get(b"TNAM") and len(s.get(b"DATA", b"")) >= 12:
                            xyz = unpack_from("<fff", s[b"DATA"])
                            icon = marker[b"TNAM"][0]
                            if all(isfinite(x) and abs(x) <= 500000 for x in xyz):
                                markers[fid] = dict(name=label, editor=name, cell=cell, xyz=xyz,
                                    type=icon, icon=ICONS[icon] if icon < len(ICONS) else "unknown",
                                    disabled=disabled or b"XESP" in s, winner=path.name)
                    elif evidence is not None and not disabled and b"XESP" not in s:
                        if len(s.get(b"NAME", b"")) == 4 and len(s.get(b"DATA", b"")) >= 12:
                            xyz = unpack_from("<fff", s[b"DATA"])
                            destination = s.get(b"XTEL", b"")
                            if all(isfinite(v) and abs(v) <= 500000 for v in xyz) and (
                                tag == b"ACHR" or (len(destination) >= 4 and ref(destination))
                            ):
                                placements[fid] = (cell, tag, ref(s[b"NAME"]), xyz)
                elif tag == b"LAND":
                    lands.pop(fid, None)
                    if not deleted and world == target and world is not None:
                        lands[fid] = (cell, [(t, ref_field(d) if t != b"VTXT" else d)
                            for t,d in subs if t in (b"BTXT", b"ATXT", b"VTXT")])
                elif tag == b"NAVM":
                    meshes.pop(fid, None)
                    if deleted or disabled or world != target or world is None:
                        continue
                    parent, nv, nt, ne, _, _ = unpack_from("<6I", s[b"DATA"])
                    arrays = tuple(b"".join(d for t,d in subs if t == k)
                        for k in (b"NVVX", b"NVTR", b"NVEX"))
                    if remap(parent) != cell or tuple(map(len, arrays)) != (
                        12 * nv, 16 * nt, 10 * ne,
                    ):
                        raise ValueError(f"{path.name}: NAVM {fid:08X} count or parent mismatch")
                    # Only external mesh links hold a FormID. Triangle and
                    # vertex indexes are not FormIDs and must stay unchanged.
                    links = b"".join(pack("<IIH", kind, remap(link) if kind == 0 else link, edge)
                        for kind,link,edge in iter_unpack("<IIH", arrays[2]))
                    meshes[fid] = (cell, arrays[0], arrays[1], links)
        if manifest is not None:
            with path.open("rb") as f:
                digest = hashlib.file_digest(f, "sha256").hexdigest()
            manifest.setdefault("plugins", []).append(dict(name=path.name,
                masters=[names[i] for i in slots[:-1]], records=count,
                sha256=digest, size=path.stat().st_size))
    if target is None or target not in worlds or not meshes:
        raise ValueError("no WastelandNV exterior with NAVM data after overrides")
    roads = {i for i,(n,t) in textures.items() if ROAD.search(n + " " + sets.get(t, ""))}
    # Last LAND for each live cell, and no dangling geometry for removed cells.
    layers = {cell: parts for cell,parts in lands.values() if cell in cells}
    meshes = {fid: parts for fid,parts in meshes.items() if parts[0] in cells}
    marks = {i: m for i,m in markers.items() if m["cell"] in cells}
    if evidence is not None:
        # Named factions are evidence, never inferred political ownership.
        evidence["faction_names"]=labels
        evidence["world_factions"]=defaultdict(lambda: defaultdict(int))
        for world,cell,base in candidate_actors.values():
            if world not in worlds or cell_world.get(cell)!=world or (found or {}).get(base,(None,""))[0]!=b"NPC_":
                continue
            for fid in evidence["npc_factions"].get(base,set()):
                if (found or {}).get(fid,(None,""))[0]==b"FACT":
                    evidence["world_factions"][world][fid]+=1
        evidence["placements"] = [(fid,tag,base,xyz) for fid,(cell,tag,base,xyz)
            in placements.items() if cell in cells]
        world_bases=defaultdict(lambda: defaultdict(lambda: defaultdict(int)))
        def register_base(world,base):
            if (found or {}).get(base,(None,""))[0]!=b"NPC_":
                return
            for faction in evidence["npc_factions"].get(base,set()):
                if (found or {}).get(faction,(None,""))[0]==b"FACT":
                    world_bases[world][faction][base]+=1
        for _,tag,base,_ in evidence["placements"]:
            if tag==b"ACHR":
                register_base(target,base)
        for world,cell,base in candidate_actors.values():
            if world in worlds and cell_world.get(cell)==world:
                register_base(world,base)
        evidence["mojave_bases"]=world_bases.get(target,{})
        if manifest is not None:
            def identity(fid):
                return dict(id=fid,plugin=names[fid>>24],local_id=fid&0xffffff,
                    editor=(found or {}).get(fid,(None,""))[1])
            # These NPC bases are sightings, NOT safe spawn templates. A
            # unique named quest NPC may appear here and must never be
            # cloned automatically based on this evidence.
            manifest["faction_registry"]=[
                dict(world=world,**identity(faction),label=labels.get(faction,""),
                     sightings=sum(bases.values()),bases=[dict(**identity(base),sightings=count)
                         for base,count in sorted(bases.items())])
                for world,factions in sorted(world_bases.items())
                for faction,bases in sorted(factions.items())]
    if manifest is not None:
        manifest["worldspaces"] = [{"id": fid, "editor": name, "baked": fid == target,
            "policy": world_policy(fid,names,target), "policy_name": ("protected","mojave","candidate","unmanaged")[world_policy(fid,names,target)], "factions": dict((evidence or {}).get("world_factions",{}).get(fid,{}))}
            for fid,name in sorted(worlds.items())]
        if found is not None:
            manifest["item_catalog"] = [dict(id=fid, plugin=names[fid >> 24],
                local_id=fid & 0xffffff, winner=sources[fid], type=tag.decode("ascii"),
                editor=edid) for fid,(tag,edid) in sorted(found.items())
                if tag in ITEM_TAGS or tag in (b"WEAP",b"ARMO")]
    return cells, layers, roads, meshes, marks


def paint(layers, roads):
    # One byte per 128-unit sample. Blend non-road paint back out too.
    grid = bytearray(4 * 289)
    offset = None
    for tag, data in layers:
        if tag in (b"BTXT", b"ATXT"):
            tex, quadrant = unpack_from("<IB", data)
            if quadrant > 3:
                raise ValueError("bad LAND quadrant")
            offset = quadrant * 289
            value = 255 if tex in roads else 0
            if tag == b"BTXT":
                grid[offset : offset + 289] = bytes([value]) * 289
                offset = None
        elif offset is not None:
            for pos, opacity in iter_unpack("<H2xf", data):
                if pos < 289 and 0 <= opacity <= 1:
                    i = offset + pos
                    grid[i] = round(grid[i] * (1 - opacity) + value * opacity)
            offset = None
    return grid


def painted(grid, xy, p):
    x, y = (min(32, max(0, round((p[i] - xy[i] * 4096) / 128))) for i in (0, 1))
    quadrant = (x >= 16) + 2 * (y >= 16)
    return grid[quadrant * 289 + (y - 16 * (y >= 16)) * 17 + x - 16 * (x >= 16)] >= 96


class Network:
    def __init__(self, cells, layers, roads, meshes):
        self.meshes = meshes
        self.pavement, self.steep = set(), set()
        self.points, self.cost, self.links = {}, {}, {}
        self.bins = defaultdict(list)
        self.preferred = self.painted = 0
        for fid, (cell, vertices, triangles, links) in meshes.items():
            if cells.get(cell) is None:
                continue
            grid = paint(layers.get(cell, []), roads)
            verts = list(iter_unpack("<fff", vertices))
            ports = list(iter_unpack("<IIH", links))
            for index, (a, b, c, *edges, flags, cover) in enumerate(
                iter_unpack("<3H3hHH", triangles)
            ):
                if flags & (8 | 512) or max(a, b, c) >= len(verts):
                    continue
                va, vb, vc = verts[a], verts[b], verts[c]
                area = (vb[0] - va[0]) * (vc[1] - va[1]) - (vc[0] - va[0]) * (
                    vb[1] - va[1]
                )
                if abs(area) < 0.01:
                    continue
                p = tuple((x + y + z) / 3 for x, y, z in zip(va, vb, vc))
                if not all(isfinite(v) and abs(v) <= 500000 for v in p):
                    continue
                key = (fid << 16) | index
                self.points[key] = p
                self.bins[floor(p[0] / 2048), floor(p[1] / 2048)].append(key)
                asphalt = painted(grid, cells[cell], p)
                if asphalt:
                    self.pavement.add(key)
                else:
                    # Horizontal components of the normal divided by its Z
                    # component measure the grade of the face, including side slope.
                    dx, dy, dz = (b - a for a, b in zip(va, vb))
                    ex, ey, ez = (c - a for a, c in zip(va, vc))
                    if (
                        hypot(dy * ez - dz * ey, dz * ex - dx * ez)
                        > abs(area) * MAX_GRADE
                    ):
                        self.steep.add(key)
                self.painted += asphalt
                self.preferred += bool(flags & 64)
                self.cost[key] = 0.45 if flags & 64 else 0.6 if asphalt else 1.0
                neighbors = []
                for side, edge in enumerate(edges):
                    if edge < 0:
                        continue
                    target = fid
                    if flags & (1 << side):
                        if edge >= len(ports) or ports[edge][0] != 0:
                            continue
                        _, target, edge = ports[edge]
                    neighbors.append((target << 16) | edge)
                self.links[key] = neighbors
        # A return trip must be possible on every seam. Drop one-way and broken links.
        raw = self.links
        self.links = {}
        for k, adjacent in raw.items():
            self.links[k] = [
                (
                    v,
                    dist(self.points[k], self.points[v])
                    * (self.cost[k] + self.cost[v])
                    / 2,
                )
                for v in adjacent
                if v > k and k in raw.get(v, ())
            ]
        for k, adjacent in self.links.items():
            for v, w in adjacent:
                if v > k:
                    self.links[v].append((k, w))

    def snap(self, point):
        x, y = (floor(v / 2048) for v in point[:2])
        candidates = (
            k
            for i in range(x - 1, x + 2)
            for j in range(y - 1, y + 2)
            for k in self.bins.get((i, j), ())
            if self.links[k]
        )

        def gap(k):
            return dist(point, self.points[k][: len(point)])

        key = min(candidates, key=gap, default=None)
        return key if key is not None and gap(key) <= 2048 else None

    def walkable_distance(self, k, v):
        """Exactly the edge predicate used by road-first and distance modes."""
        a, b = self.points[k], self.points[v]
        w = dist(a, b)
        if k not in self.pavement or v not in self.pavement:
            if k in self.steep or v in self.steep:
                return None
            if abs(b[2] - a[2]) > MAX_GRADE * hypot(b[0]-a[0], b[1]-a[1]):
                return None
        if w > 1250 and self.portal(k, v) is None:
            return None
        return w

    def approach_candidates(self, point, radius=12288, vertical=1536):
        """Actual nearby triangles; never invent a connection across a gap."""
        x, y = (floor(v / 2048) for v in point[:2])
        bins = ceil(radius/2048)
        for i in range(x-bins,x+bins+1):
            for j in range(y-bins,y+bins+1):
                for k in self.bins.get((i,j),()):
                    if not self.links[k]:
                        continue
                    p=self.points[k]
                    if abs(p[2]-point[2])<=vertical and dist(p[:2],point[:2])<=radius:
                        yield dist(p,point), k

    def walkable_component(self, start, labels, sizes):
        """Label each reached safe component once, independent of travel cost."""
        if start in labels:
            return labels[start]
        root=start
        labels[start]=root
        stack=[start]
        count=0
        while stack:
            k=stack.pop()
            count+=1
            for v,_ in self.links[k]:
                if v not in labels and self.walkable_distance(k,v) is not None:
                    labels[v]=root
                    stack.append(v)
        sizes[root]=count
        return root

    def paths(self, start, targets, budget=float("inf")):
        for k, chain in self.chains(start, targets, budget):
            yield k, [self.points[i] for i in chain]

    def chains(self, start, targets, budget=float("inf"), *, mode="preferred"):
        pending = set(targets)
        seen, prev, queue = {start: 0.0}, {}, [(0.0, start)]
        while queue and pending:
            d, k = heappop(queue)
            if seen[k] < d:
                continue
            if k in pending:
                path = [k]
                while path[-1] != start:
                    path.append(prev[path[-1]])
                yield k, path[::-1]
                pending.remove(k)
            for v, w in self.links[k]:
                if mode != "preferred":
                    w = self.walkable_distance(k, v)
                    if w is None:
                        continue
                    if mode == "road-first":
                        w *= (self.travel_cost(k) + self.travel_cost(v)) * 0.5
                nd = d + w
                if nd <= budget and nd < seen.get(v, float("inf")):
                    seen[v], prev[v] = nd, k
                    heappush(queue, (nd, v))

    def travel_cost(self, key):
        if key in self.pavement:
            return 0.50
        return 0.85 if self.cost[key] < 1 else 1.0

    def road_share(self, chain):
        total = paint = 0.0
        for u, v in zip(chain, chain[1:]):
            length = dist(self.points[u], self.points[v])
            total += length
            paint += length * ((u in self.pavement) + (v in self.pavement)) / 2
        return round(100 * paint / total, 1) if total else 0.0

    def portal(self, k, v):
        # Recover an actual shared side, never infer one from proximity.
        def corners(key):
            _, vertices, triangles, _ = self.meshes[key >> 16]
            ids = unpack_from("<3H", triangles, 16 * (key & 65535))
            return {unpack_from("<fff", vertices, 12 * i) for i in ids}

        common = corners(k) & corners(v)
        if len(common) != 2:
            return None
        a, b = common
        return tuple((x + y) * 0.5 for x, y in zip(a, b))

    def corridor(self, chain):
        # Within a triangle the segment between two side midpoints lies
        # inside that triangle. Keep original centers at mismatched seams.
        points = [self.points[chain[0]]]
        for k, v in zip(chain, chain[1:]):
            mid = self.portal(k, v)
            if mid is None:
                a, b = self.points[k], self.points[v]
                if dist(a, b) > 1250:
                    raise ValueError(f"unverified seam {dist(a,b):.1f} > 1250 at {a}")
                points.extend((a, b))
            else:
                points.append(mid)
        points.append(self.points[chain[-1]])
        return points


def lane_points(path):
    if len(path) < 2:
        raise ValueError("both endpoints on one triangle")
    out = [path[0]]
    for p in path[1:-1]:
        if dist(p, out[-1]) >= 210:
            out.append(p)
    if len(out) > 1 and dist(out[-1], path[-1]) < 90:
        out.pop()
    out.append(path[-1])
    samples = [out[0]]
    for a, b in zip(out, out[1:]):
        length = dist(a, b)
        if length < 1:
            raise ValueError(f"collapsed segment {length:.2f} < 1")
        if length > 1250:
            raise ValueError(
                f"sample gap {length:.1f} > 1250 near {tuple(round(x) for x in a)}"
            )
        n = ceil(length / 480)
        samples.extend(
            tuple(x + (y - x) * i / n for x, y in zip(a, b)) for i in range(1, n + 1)
        )
    if len(samples) > 1536:
        raise ValueError(f"point count {len(samples)} > 1536")
    return samples


def route(net, start, end, limit, road_first=False):
    attempts = []
    modes = ["road-first"] if road_first else ["preferred", "road-first"]
    for mode in modes + ["distance"]:
        result = next(net.chains(start, [end], mode=mode), None)
        if result is None:
            attempts.append(dict(mode=mode, error="disconnected"))
            # Distance mode uses the same graph as road-first.
            break
        chain = result[1]
        centers = [net.points[i] for i in chain]
        # Only use the alternate sampler for a rejected route. Keep all
        # previously successful lanes byte-for-byte identical.
        for corridor in (False, True):
            detail = dict(
                mode=mode + ("-portals" if corridor else ""),
                triangles=len(chain),
                paint_pct=net.road_share(chain),
            )
            attempts.append(detail)
            try:
                line = net.corridor(chain) if corridor else centers
                if corridor:
                    # Check each transition BEFORE thinning so a discarded
                    # sample cannot disguise a long, unsupported jump.
                    line = densify(line)
                points = lane_points(line)
                length = sum(map(dist, points, points[1:]))
                detail.update(points=len(points), length=round(length, 1))
                if length > limit:
                    raise ValueError(f"detour {length:.1f} > {limit:.1f}")
                return points, attempts
            except ValueError as exc:
                detail["error"] = str(exc)
    return [], attempts


def densify(path):
    # Only called after corridor() validates the original transitions.
    out = [path[0]]
    for a, b in zip(path, path[1:]):
        n = max(1, ceil(dist(a, b) / 480))
        out.extend(
            tuple(x + (y - x) * i / n for x, y in zip(a, b)) for i in range(1, n)
        )
        out.append(b)
    return out


def center(hub):
    return tuple((c + 0.5) * 4096 for c in hub[1:])


def bake(path, road_first=False):
    forms = {}
    evidence = dict(npc_factions={}, placements=[])
    manifest = {}
    cells, layers, roads, meshes, marks = load(path, forms, evidence, manifest)
    catalog = catalog_forms(forms)
    net = Network(cells, layers, roads, meshes)
    if not net.points or not marks:
        raise ValueError("missing usable triangles or named WastelandNV markers")
    snaps = {}
    for fid, m in marks.items():
        k = net.snap(m["xyz"]) if not m["disabled"] else None
        if k is not None:
            snaps[fid] = k
            m["anchor"] = net.points[k]
    # Propose only nearby marker pairs, and require a real route for each.
    pairs = defaultdict(set)
    for i in snaps:
        neighbors = sorted(
            (dist(marks[i]["xyz"], marks[j]["xyz"]), j) for j in snaps if j != i
        )
        for d, j in neighbors[:4]:
            if d <= 30000:
                pairs[min(i, j)].add(max(i, j))
    edges = []
    for i, group in sorted(pairs.items()):
        targets = defaultdict(list)
        for j in sorted(group):
            targets[snaps[j]].append(j)
        for k, line in net.paths(snaps[i], targets, 40000):
            length = round(sum(map(dist, line, line[1:])), 1)
            for j in targets[k]:
                edges.append(
                    dict(
                        a=i,
                        b=j,
                        length=length,
                        path=[[round(x, 2) for x in p] for p in line],
                    )
                )
    # Use the closest correctly named marker within the save's hub bounds.
    # A localized master or a gate in another world may require an approach.
    hubs = []
    for hub in HUBS:
        xy = center(hub)
        options = [
            (dist(xy, net.points[k][:2]), fid, k)
            for fid, k in snaps.items()
            if marks[fid]["name"].casefold() == hub[0].casefold()
            and dist(xy, net.points[k][:2]) <= 7200
        ]
        _, fid, key = min(options) if options else (0, None, net.snap(xy))
        hubs.append(dict(name=hub[0], marker=fid, triangle=key))
    lanes, missing, attempts = {}, {}, {}
    for i, (a, b) in enumerate(LANES):
        start, end = hubs[a]["triangle"], hubs[b]["triangle"]
        if None in (start, end):
            missing[i] = "no nearby endpoint"
            continue
        # The mountain crossing from Jacobstown wraps around the range.
        limit = (3.5 if i == 8 else 2.5) * dist(center(HUBS[a]), center(HUBS[b]))
        points, attempts[i] = route(net, start, end, limit, road_first)
        if points:
            lanes[i] = points
        else:
            missing[i] = attempts[i][0]["error"]
    ranger = bake_rangers(net, marks, snaps, road_first, hubs)
    # Keep only exterior grids with NAVM. Skip ambiguous coordinates.
    index = {}
    for cell in {parts[0] for parts in meshes.values()}:
        xy = cells.get(cell)
        if xy is not None:
            index[xy] = cell if xy not in index else None
    grids = sorted((x, y, fid) for (x, y), fid in index.items() if fid)
    stats = dict(
        plugins=len(manifest["plugins"]),
        worldspaces=len(manifest["worldspaces"]),
        indexed_cells=len(grids),
        cells=len(cells),
        meshes=len(meshes),
        triangles=len(net.points),
        preferred=net.preferred,
        painted=net.painted,
        road_textures=len(roads),
        nodes=len(marks),
        snapped=len(snaps),
        edges=len(edges),
        baked=len(lanes),
    )
    baked_atlas = atlas(marks, snaps, edges, hubs, lanes, attempts, forms, evidence, catalog)
    baked_atlas["region"] = regional_atlas(baked_atlas, edges, marks, ranger, manifest["worldspaces"], evidence, catalog)
    baked_atlas["version"] = 4
    baked_atlas["live"] = live_atlas(baked_atlas, edges, evidence)
    rows=baked_atlas["logistics"]["nodes"]
    stats.update(regional_sites=sum(row["kind"]>0 for row in baked_atlas["region"]["nodes"]),
                 regional_links=len(baked_atlas["region"]["links"]),
                 regional_factions=len(baked_atlas["region"]["factions"]),
                 actor_candidates=len(baked_atlas["live"]["actors"]),
                 live_edges=len(baked_atlas["live"]["paths"]),
                 components=len({r["component"] for r in rows}),
                 cut_nodes=sum(r["cut"] for r in rows),
                 cut_edges=len(baked_atlas["logistics"]["bridges"]),
                 hub_routes=sum(hop != 65535 for r in rows for hop,_ in r["hub_routes"]),
                 ncr_placements=sum(len(r["evidence"]["ncr"]) for r in rows),
                 legion_placements=sum(len(r["evidence"]["legion"]) for r in rows),
                 linked_doors=sum(len(r["evidence"]["doors"]) for r in rows),
                 ranger_anchors=sum(a is not None for a in ranger["anchors"]),
                 ranger_lanes=len(ranger["lanes"]))
    return dict(
        version=2,
        **manifest,
        grids=grids,
        forms=catalog,
        world="WastelandNV",
        stats=stats,
        nodes=marks,
        edges=edges,
        hubs=hubs,
        lanes=lanes,
        missing=missing,
        attempts=attempts,
        atlas=baked_atlas,
        ranger=ranger,
    )


def bake_rangers(net, marks, snaps, road_first, hubs=()):
    # Map markers often sit on isolated camp/roof/navmesh islands. Require
    # an approach on a component which actually connects two named stations.
    # Cache components once across candidates (including failed tiny islands).
    anchors, keys, options, marker_ids = [None]*7, [None]*7, [], []
    labels, sizes = {}, {}
    hub_components = defaultdict(int)
    if any(m["name"].casefold() in {n.casefold() for n in RANGER_HUBS} for m in marks.values()):
        for hub in hubs:
            key=hub["triangle"]
            if key is not None:
                hub_components[net.walkable_component(key,labels,sizes)]+=1
    for name in RANGER_HUBS:
        matches = [fid for fid,m in marks.items()
                   if not m["disabled"] and m["name"].casefold()==name.casefold()]
        fid=matches[0] if len(matches)==1 else None
        marker_ids.append(fid)
        by_component={}
        if fid is not None:
            for gap,k in net.approach_candidates(marks[fid]["xyz"]):
                root=net.walkable_component(k,labels,sizes)
                candidate=(gap,k)
                if root not in by_component or candidate < by_component[root]:
                    by_component[root]=candidate
        options.append(by_component)
    # Pick a coherent shared network, not twelve independent nearest-point
    # guesses. Prioritize achievable ABI links, station coverage and links
    # to the established legacy travel network. Prefer nearer approaches.
    remaining=set(range(7))
    while remaining:
        components={root for i in remaining for root in options[i]}
        def score(root):
            covered={i for i in remaining if root in options[i]}
            links=sum(a in covered and b in covered and options[a][root][1]!=options[b][root][1]
                      for a,b in RANGER_LANES)
            return (links,len(covered),hub_components[root],
                    -sum(options[i][root][0] for i in covered),sizes[root],-root)
        if not components:
            break
        root=max(components,key=score)
        if score(root)[0]==0:
            break
        for i in sorted(remaining.copy()):
            if root not in options[i]:
                continue
            gap,key=options[i][root]
            fid=marker_ids[i]
            keys[i]=key
            anchors[i]=dict(id=fid,xyz=net.points[key],offset=round(gap,1),
                            component_triangles=sizes[root],
                            legacy_hubs=hub_components[root],
                            nearest_marker_anchor=key==snaps.get(fid))
            remaining.remove(i)
    lanes,missing,attempts={}, {}, {}
    for i,(a,b) in enumerate(RANGER_LANES,10):
        if None in (keys[a],keys[b]):
            missing[i]="no shared walkable station approach within 12288 units"
            continue
        if labels[keys[a]]!=labels[keys[b]]:
            missing[i]="different walkable components"
            continue
        if keys[a]==keys[b]:
            missing[i]="coincident approaches"
            continue
        limit=max(3000,3.9*dist(anchors[a]["xyz"],anchors[b]["xyz"]))
        # Ranger paths always use the safe slope/seam graph even if the
        # original ten lanes were baked with the legacy preferred mode.
        points,attempts[i]=route(net,keys[a],keys[b],limit,True)
        if points:
            lanes[i]=points
        else:
            missing[i]=attempts[i][-1]["error"]
    return dict(anchors=anchors,lanes=lanes,missing=missing,attempts=attempts,
                candidates={name:len(options[i]) for i,name in enumerate(RANGER_HUBS)},
                markers={name:marker_ids[i] for i,name in enumerate(RANGER_HUBS)})


def ranger_payload(r):
    body = bytearray(b"ARGR\x01")
    for a in r["anchors"]:
        body.extend(pack("<Ifff",a["id"],*a["xyz"]) if a else bytes(16))
    for i in range(10,10+len(RANGER_LANES)):
        lane = r["lanes"].get(i,[])
        body.extend(pack("<H",len(lane)))
        for p in lane:
            body.extend(pack("<fff",*p))
    return body


def path_profile(points):
    """Measured geometry, not estimated gameplay or faction danger."""
    length = ascent = descent = maxgrade = 0.0
    for a, b in zip(points, points[1:]):
        dz = b[2] - a[2]
        length += dist(a, b)
        ascent += max(0, dz)
        descent += max(0, -dz)
        maxgrade = max(maxgrade, abs(dz) / max(1, hypot(b[0]-a[0], b[1]-a[1])))
    return dict(length=round(length), ascent=round(ascent), descent=round(descent),
                grade=min(65535, round(maxgrade*1000)))


def atlas(marks, snaps, edges, hubs, lanes, attempts, forms, evidence=None, catalog=None):
    """Offline marker graph, network catchments, road profiles and item identity.
    The graph is sparse: no invented bridge between disconnected components."""
    fids = sorted(i for i in snaps if i & 0xffffff and marks[i]["cell"] & 0xffffff)
    if len(fids) > 512:
        raise ValueError("atlas exceeds 512 reachable marker nodes")
    indexes = {fid: i for i, fid in enumerate(fids)}
    adj = [[] for _ in fids]
    links = []
    for e in sorted(edges, key=lambda e: (e["a"], e["b"])):
        if e["a"] not in indexes or e["b"] not in indexes:
            continue
        a, b = indexes[e["a"]], indexes[e["b"]]
        length = max(1, round(e["length"]))
        if a == b:
            continue
        links.append((a, b, length))
        adj[a].append((b,length)); adj[b].append((a,length))
    if len(links) > 4096:
        raise ValueError("atlas exceeds 4096 connections")
    # Multi-source graph distance from actual matched hub markers. A missing
    # hub marker is not silently treated as a reachable place.
    best, queue = {}, []
    for hub, row in enumerate(hubs):
        if row["marker"] in indexes:
            a = indexes[row["marker"]]
            if a not in best or (0,hub) < best[a]:
                best[a] = (0,hub); heappush(queue,(0,hub,a))
    while queue:
        d,h,a = heappop(queue)
        if best[a] != (d,h):
            continue
        for b,w in adj[a]:
            v = (d+w,h)
            if b not in best or v < best[b]:
                best[b] = v; heappush(queue,(v[0],v[1],b))
    nodes = []
    for i,fid in enumerate(fids):
        m = marks[fid]
        distance, hub = best.get(i,(0,255))
        nodes.append(dict(id=fid, cell=m["cell"], name=m["name"], icon=m["type"],
                          xyz=m["anchor"], hub=hub, hub_distance=distance,
                          degree=len(adj[i])))
    profiles = {}
    for i,line in lanes.items():
        profiles[i] = path_profile(line)
        profiles[i]["paint"] = max(0,min(100,round(attempts[i][-1].get("paint_pct",0))))
    # Bake-scoped IDs include the origin plugin; the live market still uses vanilla local IDs.
    items = [(fid,ITEM_TAGS[tag]) for fid,(tag,_) in sorted(forms.items()) if tag in ITEM_TAGS]
    if len(items) > 8192:
        raise ValueError("atlas exceeds 8192 item IDs")
    network = logistics(nodes, adj, hubs, indexes, evidence or {}, catalog or {}, forms)
    return dict(version=2, nodes=nodes, edges=links, profiles=profiles, items=items, logistics=network)


def logistics(nodes, adj, hubs, indexes, evidence, catalog, forms):
    """Precompute graph routing and cautious exterior settlement evidence."""
    n = len(nodes)
    # Tarjan articulation vertices/bridges on the sparse strategic graph,
    # not on individual NAVM triangles (a graph cut is not proof of a bridge).
    component = [-1]*n
    low, depth = [0]*n, [-1]*n
    cuts, bridges = set(), set()
    clock = 0
    def visit(a, parent, root):
        nonlocal clock
        component[a] = root
        depth[a] = low[a] = clock
        clock += 1
        children = 0
        for b,w in adj[a]:
            if depth[b] < 0:
                children += 1
                visit(b,a,root)
                low[a] = min(low[a],low[b])
                if low[b] > depth[a]:
                    bridges.add((min(a,b),max(a,b)))
                if parent != -1 and low[b] >= depth[a]:
                    cuts.add(a)
            elif b != parent:
                low[a] = min(low[a],depth[b])
        if parent == -1 and children > 1:
            cuts.add(a)
    for a in range(n):
        if component[a] < 0:
            visit(a,-1,a)
    bridge_nodes = {v for pair in bridges for v in pair}
    # Precompute next hop and cost from each marker to each matched hub.
    # 65535 means unreachable; zero cost is the hub itself.
    routes = [[(65535,0) for _ in hubs] for _ in nodes]
    for h,row in enumerate(hubs):
        if row["marker"] not in indexes:
            continue
        start = indexes[row["marker"]]
        best = {start:0}
        routes[start][h] = (start,0)
        queue = [(0,start)]
        while queue:
            d,a = heappop(queue)
            if best[a] != d:
                continue
            for b,w in adj[a]:
                nd = d+w
                if nd < best.get(b,float("inf")):
                    best[b] = nd
                    routes[b][h] = (a,nd)
                    heappush(queue,(nd,b))
                elif nd == best[b] and a < routes[b][h][0]:
                    routes[b][h] = (a,nd)
    # Evidence is near a marker, not territorial ownership, door safety,
    # current population, a verified merchant chest or an indoor path.
    facts = [dict(ncr=[],legion=[],known_merchants=[],doors=[],actors=[],factions=defaultdict(list)) for _ in nodes]
    faction = {key:catalog.get(slot,{}).get("id") for key,slot in [("ncr",4),("legion",6)]}
    known = {0x104C78,0xDA729,0x13D6A7,0x8CD27}
    for ref,tag,base,xyz in evidence.get("placements",[]):
        base_type = forms.get(base,(None,""))[0]
        if tag == b"ACHR" and base_type == b"NPC_":
            memberships=evidence.get("npc_factions",{}).get(base,set())
            labels=[key for key,fid in faction.items() if fid is not None and fid in memberships]
            if base in known: labels.append("known_merchants")
            labels.append("actors")
        elif tag == b"REFR" and base_type == b"DOOR":
            labels=["doors"]
        else:
            continue
        if not labels:
            continue
        nearby = [(dist(xyz[:2],m["xyz"][:2]),i) for i,m in enumerate(nodes)
                  if abs(xyz[2]-m["xyz"][2]) <= 512]
        if nearby:
            d,i=min(nearby)
            if d <= 4096:
                for label in labels:
                    facts[i][label].append(ref)
                if "actors" in labels:
                    names=evidence.get("faction_names",{})
                    for f in memberships:
                        if forms.get(f,(None,""))[0]==b"FACT" and (f in names or f in faction.values()):
                            facts[i]["factions"][f].append(ref)
    rows = []
    for i in range(n):
        rows.append(dict(component=component[i],cut=i in cuts,bridge_end=i in bridge_nodes,
                         hub_routes=routes[i],evidence={k:sorted(set(v)) for k,v in facts[i].items() if k!="factions"},
                         factions={f:len(set(refs)) for f,refs in facts[i]["factions"].items()}))
    return dict(nodes=rows, bridges=sorted(bridges))


# Bounded regional market/camp planner. All travel routes below consist only
# of the existing verified sparse marker graph, never straight-line gaps.
REGION_SITE_LIMIT = 96
REGION_LINK_LIMIT = 384
REGION_PATH_LIMIT = 64


def regional_atlas(a, physical_edges, marks, ranger, worlds, evidence, catalog):
    nodes, network = a["nodes"], a["logistics"]["nodes"]
    known_factions={catalog[slot]["id"]:label for slot,label in ((4,"NCR"),(6,"Legion")) if slot in catalog}
    names={**evidence.get("faction_names",{}),**known_factions}
    def top(facts):
        return sorted(((int(f),min(65535,n)) for f,n in facts.items() if f in names and n>0),
                      key=lambda x:(x[0] not in known_factions,-x[1],x[0]))[:8]
    rows = [dict(kind=0,hub=255,actors=min(65535,len(r["evidence"]["actors"])),
                 factions=top(r["factions"])) for r in network]
    station={fid:i+8 for i,fid in enumerate(ranger["markers"].values()) if fid is not None}
    # Use the confirmed legacy hub marker (not every marker in its catchment).
    used_hubs=set()
    candidates=[]
    for i,(n,r) in enumerate(zip(nodes,network)):
        root = next((h for h,(hop,d) in enumerate(r["hub_routes"]) if hop==i and d==0),None)
        root=station.get(n["id"],root)
        if root is not None and root not in used_hubs:
            rows[i].update(kind=3,hub=root)
            used_hubs.add(root)
        elif n["icon"] in (1,2,3,8) or r["evidence"]["known_merchants"]:
            kind=1 if n["icon"] in (1,2) or r["evidence"]["known_merchants"] else 2
            candidates.append((-len(r["evidence"]["known_merchants"]),-rows[i]["actors"],n["id"],i,kind))
    for _,__,___,i,kind in sorted(candidates)[:max(0,REGION_SITE_LIMIT-len(used_hubs))]:
        rows[i]["kind"]=kind
    sites={i for i,r in enumerate(rows) if r["kind"]}
    # Explicitly keep Quarry travel closed until the existing runtime gate
    # clears both bosses. Test each verified edge's geometry, not its name.
    quarry=[m["xyz"] for m in marks.values() if not m["disabled"] and m["name"].casefold()=="quarry junction"]
    blocked=set()
    if quarry:
        for e in physical_edges:
            if any(dist(p[:2],q[:2])<=8192 for p in e["path"] for q in quarry):
                blocked.add((e["a"],e["b"]))
    adj=[[] for _ in nodes]
    for u,v,d in a["edges"]:
        gate=(nodes[u]["id"],nodes[v]["id"]) in blocked
        adj[u].append((v,d,gate)); adj[v].append((u,d,gate))
    links={}
    for start in sorted(sites):
        # Precompute a few nearby market destinations and one hub. Stop
        # paths at the length/hop bounds; they do not shortcut obstacles.
        best={start:0}; parent={}; heap=[(0,start)]; matches=[]; hub=None
        while heap:
            d,u=heappop(heap)
            if d!=best[u] or d>120000: continue
            if u!=start and u in sites:
                if len(matches)<3: matches.append(u)
                if rows[u]["kind"]==3 and hub is None: hub=u
                if len(matches)>=3 and hub is not None: break
            for v,w,gate in adj[u]:
                nd=d+w
                if nd<best.get(v,120001) and nd<=120000:
                    best[v]=nd;parent[v]=(u,gate);heappush(heap,(nd,v))
        for end in sorted(set(matches+([hub] if hub is not None else []))):
            path=[end]; gate=False
            while path[-1]!=start:
                prev,closed=parent[path[-1]]
                gate|=closed;path.append(prev)
            if len(path)>REGION_PATH_LIMIT: continue
            if start<end:path.reverse()
            key=(min(start,end),max(start,end))
            links.setdefault(key,dict(a=key[0],b=key[1],length=best[end],quarry=gate,path=path))
    # World policy is inventoried even for protected maps. No actors from
    # those maps enter the Mojave graph or stock planning.
    world_rows=[dict(id=w["id"],editor=w["editor"] or "Unnamed",policy=w["policy"],
                     factions=top(w["factions"])) for w in worlds]
    # Count distinct nearby Mojave sightings from this atlas only.
    mojave=defaultdict(int)
    for r in network:
        for f,n in r["factions"].items():mojave[f]+=n
    for w in world_rows:
        if w["policy"]==1:w["factions"]=top(mojave)
    used={f for row in rows+world_rows for f,_ in row["factions"]}
    if len(used)>1024 or len(world_rows)>512 or len(links)>REGION_LINK_LIMIT:
        raise ValueError("regional atlas exceeds bounded world/faction/link limits")
    return dict(nodes=rows,factions=[(f,names[f]) for f in sorted(used)],worlds=world_rows,
                links=[links[k] for k in sorted(links)])


def live_atlas(a, edges, evidence):
    # Only factions observed in the regional atlas, only repeated exterior
    # bases. Per-faction limits retain plugin diversity before additional types.
    candidates=[]
    for faction,_ in a["region"]["factions"]:
        bases=evidence.get("mojave_bases",{}).get(faction,{})
        pool=[(fid,n,evidence["npc_templates"][fid]) for fid,n in bases.items()
              if n>=2 and fid in evidence.get("npc_templates",{})]
        pool.sort(key=lambda r:(r[0]>>24==0,-r[1],r[0]))
        chosen=[]; seen=set()
        for row in pool:
            plugin=row[0]>>24
            if plugin not in seen:
                seen.add(plugin);chosen.append(row)
        chosen.extend(row for row in pool if row not in chosen)
        candidates.extend(dict(faction=faction,id=fid,count=min(n,65535),**meta)
                          for fid,n,meta in chosen[:24])
    # Preserve genuine NAVM geometry per sparse edge. Bounded sampling;
    # paths with extreme simplification error are not eligible for live handoff.
    lookup={(e["a"],e["b"]):e["path"] for e in edges}
    used={tuple(sorted((u,v))) for link in a["region"]["links"]
          for u,v in zip(link["path"],link["path"][1:])}
    paths=[]
    for u,v in sorted(used):
        path=lookup.get((a["nodes"][u]["id"],a["nodes"][v]["id"]))
        if not path or len(path)<2: continue
        points=[tuple(p) for p in path]
        # Keep bends via recursive largest-error simplification. This
        # is a projection aid, never a replacement for host navmesh.
        keep={0,len(points)-1}
        def worst(l,r):
            p,q=points[l],points[r]
            delta=[q[k]-p[k] for k in range(3)]
            norm=sum(d*d for d in delta)
            best=(0,None)
            for i in range(l+1,r):
                t=max(0,min(1,sum((points[i][k]-p[k])*delta[k] for k in range(3))/max(norm,1)))
                error=dist(points[i],tuple(p[k]+t*delta[k] for k in range(3)))
                if error>best[0]: best=(error,i)
            return best
        heap=[]
        def add(l,r):
            error,i=worst(l,r)
            if i is not None:heappush(heap,(-error,l,r,i))
        add(0,len(points)-1)
        while heap and -heap[0][0]>96 and len(keep)<40:
            _,l,r,i=heappop(heap);keep.add(i);add(l,i);add(i,r)
        if heap and -heap[0][0]>384: continue
        line=[points[i] for i in sorted(keep)]
        if any(dist(p,q)<1 for p,q in zip(line,line[1:])): continue
        paths.append(dict(a=u,b=v,points=line))
    return dict(actors=candidates[:768],paths=paths[:768])


def live_payload(live):
    body=bytearray(pack("<H",len(live["actors"])))
    for row in live["actors"]:
        name=row["name"].encode("utf8")[:64].decode("utf8","ignore").encode("utf8")
        body.extend(pack("<IIHBBB",row["faction"],row["id"],row["count"],row["female"],row["level"],len(name))+name)
    body.extend(pack("<H",len(live["paths"])))
    for row in live["paths"]:
        body.extend(pack("<HHB",row["a"],row["b"],len(row["points"])))
        for p in row["points"]:body.extend(pack("<fff",*p))
    return body


def regional_payload(region):
    def label(s):
        data=s.encode("utf8")[:64].decode("utf8","ignore").encode("utf8")
        return bytes([len(data)])+data
    factions=region["factions"]; index={f:i for i,(f,_) in enumerate(factions)}
    def evidence(rows):
        return bytes([len(rows)])+b"".join(pack("<HH",index[f],count) for f,count in rows)
    body=bytearray(pack("<H",len(factions)))
    for f,name in factions:body.extend(pack("<I",f)+label(name))
    body.extend(pack("<H",len(region["worlds"])))
    for w in region["worlds"]:
        body.extend(pack("<IB",w["id"],w["policy"])+label(w["editor"])+evidence(w["factions"]))
    for row in region["nodes"]:
        body.extend(pack("<BBH",row["kind"],row["hub"],row["actors"])+evidence(row["factions"]))
    body.extend(pack("<H",len(region["links"])))
    for link in region["links"]:
        body.extend(pack("<HHIBB",link["a"],link["b"],link["length"],link["quarry"],len(link["path"])))
        body.extend(b"".join(pack("<H",i) for i in link["path"]))
    return body


def atlas_payload(a):
    nodes, edges, profiles, items = a["nodes"], a["edges"], a["profiles"], a["items"]
    body = bytearray(pack("<BHHHB", a["version"],len(nodes),len(edges),len(items),len(profiles)))
    for n in nodes:
        # Cap the UTF-8 byte count, preserving a whole codepoint.
        label = n["name"].encode("utf8")[:64].decode("utf8","ignore").encode("utf8")
        body.extend(pack("<IIfffBBIB",n["id"],n["cell"],*n["xyz"],n["icon"],n["hub"],n["hub_distance"],len(label)))
        body.extend(label)
    for left,right,length in edges:
        body.extend(pack("<HHI",left,right,length))
    for fid,kind in items:
        body.extend(pack("<IB",fid,kind))
    for i,r in sorted(profiles.items()):
        body.extend(pack("<BIIIHB",int(i),r["length"],r["ascent"],r["descent"],r["grade"],r["paint"]))
    if a["version"] >= 2:
        for row in a["logistics"]["nodes"]:
            bits = int(row["cut"]) | (int(row["bridge_end"]) << 1)
            counts = [min(65535,len(row["evidence"][key])) for key in ("ncr","legion","known_merchants","doors")]
            body.extend(pack("<HB4H",row["component"],bits,*counts))
            for hop,cost in row["hub_routes"]:
                body.extend(pack("<HI",hop,cost))
    if a["version"]>=3:
        body.extend(regional_payload(a["region"]))
    if a["version"]>=4:
        body.extend(live_payload(a["live"]))
    return b"AIDX" + pack("<I",len(body)) + body


def binary(lanes):
    data = bytearray(b"ALR1")
    for index in range(len(LANES)):
        points = lanes.get(index, [])
        data.extend(pack("<H", len(points)))
        for p in points:
            data.extend(pack("<fff", *p))
    return data


def plugin_header(names):
    """Bake-local namespace. Byte indexes are never game runtime slots."""
    if len(names) <= 1:
        return b""
    if not 2 <= len(names) <= 254 or names[0].casefold() != "falloutnv.esm":
        raise ValueError("invalid plugin table")
    if len({n.casefold() for n in names}) != len(names):
        raise ValueError("duplicate plugin name")
    encoded = [n.encode("utf8") for n in names]
    if any(not 1 <= len(n) <= 255 or b"/" in n or b"\\" in n or b"\0" in n for n in encoded):
        raise ValueError("invalid plugin name")
    return b"ALP1" + bytes([len(names)]) + b"".join(bytes([len(n)])+n for n in encoded)


def split_plugins(data):
    if not data.startswith(b"ALP1"):
        return ["FalloutNV.esm"], data
    if len(data) < 5 or not 2 <= data[4] <= 254:
        raise ValueError("invalid plugin table")
    pos, names = 5, []
    for _ in range(data[4]):
        if pos >= len(data) or not data[pos] or pos+1+data[pos] > len(data):
            raise ValueError("truncated plugin table")
        end = pos+1+data[pos]
        names.append(data[pos+1:end].decode("utf8"))
        pos = end
    if plugin_header(names) != data[:pos] or not data[pos:].startswith(b"ALR2"):
        raise ValueError("invalid plugin table or missing ALR2 body")
    return names, data[pos:]


def load_order_file(base, file, data_dir=None):
    """An explicit ordered plugins.txt/loadorder.txt; no guessing active mods."""
    root = data_dir or base.parent
    try:
        lines = file.read_text(encoding="utf-8-sig").splitlines()
    except UnicodeDecodeError:
        lines = file.read_text(encoding="cp1252").splitlines()
    lines = [line.strip() for line in lines if line.strip() and not line.lstrip().startswith(("#", ";"))]
    starred = any(line.startswith("*") for line in lines)
    names = [line.removeprefix("*").strip() for line in lines if not starred or line.startswith("*")]
    available = defaultdict(list)
    for p in root.iterdir():
        if p.is_file() and p.suffix.lower() in (".esm", ".esp"):
            available[p.name.casefold()].append(p)
    paths = []
    for name in names:
        if name.casefold() == base.name.casefold():
            if paths:
                raise ValueError("FalloutNV.esm must be first in the load order")
            paths.append(base)
            continue
        matches = available[name.casefold()]
        if len(matches) != 1:
            raise ValueError(f"{name}: expected exactly one plugin in {root}")
        paths.append(matches[0])
    if not paths or paths[0] != base:
        paths.insert(0, base)
    return paths


def payload(graph):
    grids = graph["grids"]
    if len(grids) > 8192:
        raise ValueError("exterior index exceeds 8192 cells")
    catalog = graph.get("forms", {})
    trailer = (b"AFID" + bytes([len(catalog)]) + b"".join(pack("<BI", int(slot), row["id"]) for slot, row in sorted(catalog.items()))) if catalog else b""
    return (
        plugin_header([p["name"] for p in graph.get("plugins", [])])
        + b"ALR2"
        + pack("<I", len(grids))
        + b"".join(pack("<hhI", *row) for row in grids)
        + binary(graph["lanes"]) + trailer + (atlas_payload(graph["atlas"]) if "atlas" in graph else b"")
        + (ranger_payload(graph["ranger"]) if "ranger" in graph and "atlas" in graph else b"")
    )


CAPACITY = 184344 + 8 + 8192 * 8 + 128 + 163840 + 204800 + 65536 + 131072 + 524288
SLOT = b"ALIFE-ROADS-V2!!" + bytes([254]) * (4 + CAPACITY)


def personalize(template, dest, lanes):
    """Fill only the fixed-size data slot, retaining the original ZIP and code."""
    if template.resolve() == dest.resolve():
        raise ValueError("choose a separate destination")
    ids = ("alife-fnv", "alife-patrols", "alife-raiders")
    names = [
        f"NVForever/CodeMods/{i}/{file}"
        for i in ids
        for file in ("codemod.toml", "mod.wasm")
    ]
    names.append("NVForever/CodeMods/alife-fnv/config.toml")
    if not lanes or len(lanes) > CAPACITY or not split_plugins(lanes)[1].startswith(b"ALR2"):
        raise ValueError("invalid route data")
    with zipfile.ZipFile(template) as src:
        if sorted(src.namelist()) != sorted(names) or any(
            item.file_size > 8 << 20 for item in src.infolist()
        ):
            raise ValueError("expected the seven files of the A-Life FNV release ZIP")
        files = {key: src.read(key) for key in names}
    for i, mod in enumerate(ids):
        meta = tomllib.loads(files[names[2 * i]].decode())
        if meta["id"] != mod or meta["version"] != "0.19.0":
            raise ValueError("use the original 0.19.0 ZIP")
    core = files[names[1]]
    if core.count(SLOT) != 1:
        raise ValueError("expected exactly one empty road slot. Use a fresh template.")
    payload = pack("<I", len(lanes)) + lanes
    files[names[1]] = core.replace(
        SLOT, SLOT[:16] + payload.ljust(len(SLOT) - 16, bytes([254]))
    )
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        generated = Path(tmp) / dest.name
        with zipfile.ZipFile(generated, "w", compression=zipfile.ZIP_DEFLATED) as out:
            for key, data in files.items():
                out.writestr(key, data)
        with zipfile.ZipFile(generated) as check:
            if check.testzip() is not None:
                raise ValueError("local ZIP verification failed")
        generated.replace(dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("esm", type=Path, nargs="?")
    order = parser.add_mutually_exclusive_group()
    order.add_argument("--plugin", type=Path, action="append", default=[],
        help="append an active ESM/ESP in actual load order (repeatable)")
    order.add_argument("--load-order", type=Path,
        help="ordered plugins.txt or loadorder.txt; star-prefixed lists select active entries")
    parser.add_argument("--data-dir", type=Path,
        help="plugin directory for --load-order (defaults to the base master's directory)")
    parser.add_argument("--reuse-roads", type=Path, help="reuse a compatible ALR2 roads.bin (0.8.0 or newer) with a new template")
    parser.add_argument("--out", type=Path, default=Path("generated"))
    parser.add_argument(
        "--road-first",
        action="store_true",
        help="favor road paint with gentle cross-country links for all lanes",
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--template",
        type=Path,
        help="fill the data slot in a clean 0.19.0 ZIP (no Rust needed)",
    )
    mode.add_argument(
        "--package", action="store_true", help="compile local routes into a private ZIP"
    )
    args = parser.parse_args()
    if args.reuse_roads:
        if args.esm or args.road_first or args.plugin or args.load_order or args.data_dir or not args.template:
            parser.error("--reuse-roads requires --template and cannot be combined with an ESM or --road-first")
        if args.reuse_roads.stat().st_size > CAPACITY:
            parser.error("road file exceeds ALR2 capacity")
        original = args.reuse_roads.read_bytes()
        try:
            names, data = split_plugins(original)
        except ValueError as error:
            parser.error(str(error))
        if not data.startswith(b"ALR2") or len(data) < 12:
            parser.error("expected an ALR2 road file from 0.8.0 or newer")
        cells = u32(data[4:8])
        offset = 8 + cells * 8
        if cells > 8192 or data[offset:offset+4] != b"ALR1":
            parser.error("invalid exterior index")
        cursor = offset + 4
        count = 0
        for _ in LANES:
            if cursor + 2 > len(data):
                parser.error("truncated road data")
            n = unpack_from("<H", data, cursor)[0]
            if n == 1 or n > 1536:
                parser.error("invalid lane point count")
            count += bool(n)
            cursor += 2 + n * 12
        trailer = data[cursor:]
        if trailer.startswith(b"AFID"):
            if len(trailer)<5 or len(trailer)<5+trailer[4]*5:
                parser.error("invalid form catalog")
            end=5+trailer[4]*5
            forms=list(iter_unpack("<BI",trailer[5:end]))
            if len(forms)>len(FORM_ROLES) or len({slot for slot,_ in forms})!=len(forms) or any(slot>=len(FORM_ROLES) or not 0<fid<=0xffffff for slot,fid in forms):
                parser.error("invalid form catalog entry")
            trailer=trailer[end:]
        if trailer:
            if len(trailer)<9 or trailer[:4]!=b"AIDX" or u32(trailer[4:8])>len(trailer)-8 or trailer[8] not in (1,2,3,4):
                parser.error("invalid atlas extension")
            extension = trailer[8+u32(trailer[4:8]):]
            if extension and not extension.startswith(b"ARGR\x01"):
                parser.error("invalid Ranger extension")
        if cursor > len(data) or not count:
            parser.error("invalid or empty lane data")
        args.out.mkdir(exist_ok=True, parents=True)
        output = args.out / "ALife-FNV-0.19.0-local.zip"
        personalize(args.template, output, original)
        print("Baked plugin order", names, flush=True)
        print(f"Reused {count} baked lanes and {cells} indexed cells from {args.reuse_roads}")
        print(output)
        return
    if not args.esm:
        parser.error("provide FalloutNV.esm or --reuse-roads")
    if args.data_dir and not args.load_order:
        parser.error("--data-dir requires --load-order")
    try:
        paths = (load_order_file(args.esm, args.load_order, args.data_dir) if args.load_order
                 else [args.esm, *args.plugin])
        graph = bake(paths, args.road_first)
    except (ValueError, OSError) as error:
        parser.error(str(error))
    print("Baked plugin order", [p["name"] for p in graph["plugins"]], flush=True)
    print("Worldspaces indexed (Mojave routes only)", len(graph["worldspaces"]), flush=True)
    args.out.mkdir(exist_ok=True, parents=True)
    (args.out / "mojave.json").write_text(
        json.dumps(graph, ensure_ascii=False), encoding="utf-8"
    )
    dest = args.out / "roads.bin"
    dest.write_bytes(payload(graph))
    print(graph["stats"], "Missing lanes", graph["missing"], flush=True)
    print("Ranger station markers", graph["ranger"]["markers"], flush=True)
    print("Ranger approaches", {n: {k:a[k] for k in ("offset","component_triangles","legacy_hubs")}
        if a else None for n,a in zip(RANGER_HUBS,graph["ranger"]["anchors"])},
        "Missing Ranger lanes", graph["ranger"]["missing"], flush=True)
    print("Ranger candidate components", graph["ranger"]["candidates"], flush=True)
    for i, attempts in graph["ranger"]["attempts"].items():
        if i not in graph["ranger"]["lanes"]:
            print("Ranger lane",i,attempts,flush=True)
    print("Strategic commodity catalog", {row["role"]: f"{row['id']:08X}" for slot,row in graph["forms"].items() if int(slot) in (2,3,8,9,11,12,13)}, flush=True)
    print("Verified local form IDs", {row["role"]: f"{row['id']:08X}" for row in graph["forms"].values()})
    for i, attempts in graph["attempts"].items():
        if len(attempts) > 1:
            a, b = LANES[i]
            print(f"Road {i} {HUBS[a][0]} - {HUBS[b][0]}", flush=True)
            for row in attempts:
                print(" ", row, flush=True)
    print(
        "Approx. road paint % by lane",
        {i: graph["attempts"][i][-1]["paint_pct"] for i in graph["lanes"]},
    )
    if args.package or args.template:
        if not graph["lanes"]:
            raise SystemExit(
                "No lanes passed validation. Inspect mojave.json before building."
            )
        if args.template:
            output = args.out / "ALife-FNV-0.19.0-local.zip"
            personalize(args.template, output, dest.read_bytes())
            print(output)
            return
        subprocess.run(
            [sys.executable, str(ROOT / "tools/package.py")],
            check=True,
            env=dict(os.environ, ALIFE_ROADS=str(dest.resolve())),
        )


if __name__ == "__main__":
    main()
