"""Synthetic records, no assets or coordinates read from a game installation."""

from pathlib import Path
from struct import pack, unpack_from
import tempfile
import unittest
import zipfile
import zlib
from tools import mojave as m


def sub(tag, data):
    return pack("<4sH", tag, len(data)) + data


def rec(tag, fid, data, flags=0):
    if flags & 0x40000:
        data = pack("<I", len(data)) + zlib.compress(data)
    return pack("<4sIIIIHH", tag, len(data), flags, fid, 0, 15, 0) + data


def group(label, kind, data):
    label = label if isinstance(label, bytes) else pack("<I", label)
    return pack("<4sI4sI8x", b"GRUP", len(data) + 24, label, kind) + data


def marker(fid, name, xy, flags=0):
    return rec(
        b"REFR",
        fid,
        sub(b"XMRK", b"")
        + sub(b"FULL", name + b"\0")
        + sub(b"TNAM", b"\x03\0")
        + sub(b"DATA", pack("<6f", *xy, 8376, 0, 0, 0)),
        flags,
    )


def mesh(fid, cell, points, neighbor, back, kind, water):
    verts = bytearray()
    triangles = bytearray()
    for j, (x, y) in enumerate(points):
        for dx, dy in [(-20, -10), (20, -10), (0, 20)]:
            verts.extend(pack("<fff", x + dx, y + dy, 8376))
        left, right = j - 1, j + 1 if j + 1 < len(points) else -1
        flags = 64 if j == 1 else 0
        if water and j == 5:
            flags |= 512
        if back and j == 0:
            left, flags = 0, flags | 1
        if not back and right < 0:
            right, flags = 0, flags | 2
        triangles.extend(
            pack("<3H3hHH", 3 * j, 3 * j + 1, 3 * j + 2, left, right, -1, flags, 0)
        )
    header = pack("<6I", cell, len(verts) // 12, len(points), 1, 0, 0)
    link = pack("<IIH", kind, neighbor, len(points) - 1 if back else 0)
    data = (
        sub(b"DATA", header)
        + sub(b"NVVX", verts)
        + sub(b"NVTR", triangles)
        + sub(b"NVEX", link)
    )
    return rec(b"NAVM", fid, data, 0x40000)


def fixture(kind=0, water=False, evidence=False, ranger=False, islands=False):
    a, b = m.center(m.HUBS[1]), m.center(m.HUBS[2])
    points = [tuple(x + (y - x) * j / 159 for x, y in zip(a, b)) for j in range(160)]
    marks = (
        marker(1, b"Primm", a)
        + marker(2, b"Mojave Outpost", b)
        + marker(3, b"Closed", a, 0x800)
    )
    marks += marker(4, b"Primm South", points[33]) + marker(5, b"North", points[90])
    if ranger:
        for j, name in enumerate(m.RANGER_HUBS):
            xy=points[10+20*j]
            if islands:
                xy=(xy[0],xy[1]+600)
            marks += marker(1000+j,name.encode(),xy)
        for fid in (0xE601E,0xE5CD1):
            marks += rec(b"ACRE",fid,sub(b"NAME",pack("<I",0x100)))
    if evidence:
        def placed(tag,fid,base,flags=0,extra=b""):
            return rec(tag,fid,sub(b"NAME",pack("<I",base))+sub(b"DATA",pack("<6f",*a,8376,0,0,0))+extra,flags)
        marks += placed(b"ACHR",0x902,0x901)
        marks += placed(b"ACHR",0x903,0x901,0x800)
        marks += placed(b"ACHR",0x904,0x901,extra=sub(b"XESP",pack("<II",1,0)))
        marks += placed(b"REFR",0x905,0x906,extra=sub(b"XTEL",pack("<I",0x907)))
    persistent = rec(b"CELL", 40, b"") + group(40, 6, group(40, 8, marks))
    ext = b""
    for i in range(2):
        cell = 41 + i
        land = rec(
            b"LAND",
            71 + i,
            b"".join(sub(b"BTXT", pack("<IB3x", 3, j)) for j in range(4)),
        )
        nav = mesh(101 - i, cell, points[i * 80 : i * 80 + 80], 100 + i, i, kind, water)
        if islands and i == 0:
            for j in range(7):
                x,y=points[10+20*j]
                nav += mesh(200+j,cell,[(x,y+600),(x+40,y+600)],9000+j,0,0,False)
        ext += rec(
            b"CELL", cell, sub(b"XCLC", pack("<ii", *[(-14, -14), (-18, -20)][i]))
        ) + group(cell, 6, group(cell, 9, land + nav))
    wrld = rec(b"WRLD", 11, sub(b"EDID", b"WastelandNV\0")) + group(
        11, 1, persistent + group(0, 4, group(0, 5, ext))
    )
    wrld += rec(b"WRLD", 12, sub(b"EDID", b"Elsewhere\0")) + group(
        12, 1, group(40, 6, marker(9, b"Ignore", a))
    )
    textures = group(b"LTEX", 0, rec(b"LTEX", 3, sub(b"TNAM", pack("<I", 99))))
    textures += group(b"TXST", 0, rec(b"TXST", 99, sub(b"TX00", b"asphalt.dds\0")))
    if evidence:
        textures += group(b"FACT",0,rec(b"FACT",0xA46E7,sub(b"EDID",b"NCRFactionNV\0")))
        textures += group(b"NPC_",0,rec(b"NPC_",0x901,sub(b"EDID",b"TestNPC\0")+sub(b"SNAM",pack("<IB3x",0xA46E7,0))))
        textures += group(b"DOOR",0,rec(b"DOOR",0x906,sub(b"EDID",b"TestDoor\0")))
    if ranger:
        for tag, fid, edid in [
            (b"NPC_",0x152CBE,b"FixturePatrolRanger"),(b"NPC_",0x179AFC,b"FixtureVeteranRanger"),
            (b"ARMO",0xCE553,b"ArmorNVNCRRangerPatrol"),(b"ARMO",0x129254,b"ArmorNVNCRRangerCombat"),
            (b"ARMO",0x145EC5,b"HelmetNVNCRRanger")]:
            textures += group(tag,0,rec(tag,fid,sub(b"EDID",edid+b"\0")))
    return rec(b"TES4", 0, b"") + textures + group(b"WRLD", 0, wrld)


class Graph(unittest.TestCase):
    def graph(self, data):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "Test.esm"
            path.write_bytes(data)
            return m.bake(path)

    def test_cross_cell(self):
        g = self.graph(fixture())
        self.assertEqual(g["stats"]["nodes"], 5)
        self.assertEqual(g["stats"]["snapped"], 4)
        self.assertEqual(g["stats"]["preferred"], 2)
        self.assertEqual(g["stats"]["painted"], 160)
        self.assertTrue(any(e["a"] == 4 and e["b"] == 5 for e in g["edges"]))
        self.assertEqual(set(g["lanes"]), {1})
        self.assertEqual(g["nodes"][1]["icon"], "encampment")
        data = m.binary(g["lanes"])
        self.assertEqual(data[:6], b"ALR1\0\0")
        self.assertEqual(unpack_from("<H", data, 6)[0], len(g["lanes"][1]))
        self.assertEqual(unpack_from("<fff", data, 8), (-55296, -55296, 8376))

    def test_ranger_network_and_base_catalog(self):
        g=self.graph(fixture(ranger=True))
        self.assertEqual(g["stats"]["ranger_anchors"],7)
        self.assertGreater(g["stats"]["ranger_lanes"],0)
        self.assertIn(b"ARGR\x01",m.payload(g))
        self.assertEqual(m.catalog_forms({0x152CBE:(b"NPC_","fixture"),0x179AFC:(b"NPC_","fixture")})[17]["id"],0x152CBE)
        self.assertNotIn(17,m.catalog_forms({0x152CBE:(b"WEAP","fixture")}))
        closed=self.graph(fixture())
        self.assertFalse(closed["ranger"]["lanes"])

    def test_ranger_approach_escapes_disconnected_marker_islands(self):
        g=self.graph(fixture(ranger=True,islands=True))
        self.assertEqual(g["stats"]["ranger_anchors"],7)
        self.assertEqual(g["stats"]["ranger_lanes"],11)
        self.assertTrue(all(a["component_triangles"]==160 for a in g["ranger"]["anchors"]))
        self.assertTrue(all(not a["nearest_marker_anchor"] for a in g["ranger"]["anchors"]))
        self.assertTrue(all(0<a["offset"]<1000 for a in g["ranger"]["anchors"]))
        self.assertEqual(g["forms"][22]["id"],0xE601E)
        self.assertEqual(g["forms"][23]["id"],0xE5CD1)

    def test_atlas(self):
        a = self.graph(fixture())["atlas"]
        self.assertEqual([n["id"] for n in a["nodes"]], [1, 2, 4, 5])
        self.assertEqual(a["nodes"][2]["hub"], 1)
        self.assertGreater(a["nodes"][2]["hub_distance"], 0)
        self.assertEqual(a["profiles"][1]["paint"], 100)
        self.assertEqual(a["profiles"][1]["ascent"], 0)
        disconnected = self.graph(fixture(water=True))["atlas"]
        node = next(n for n in disconnected["nodes"] if n["id"] == 4)
        self.assertEqual((node["hub"], node["degree"]), (255, 0))

    def test_logistics(self):
        a = self.graph(fixture(evidence=True))["atlas"]
        self.assertEqual(a["version"],4)
        data=a["logistics"]["nodes"]
        self.assertEqual(data[0]["evidence"]["ncr"],[0x902])
        self.assertEqual(data[0]["evidence"]["doors"],[0x905])
        self.assertTrue(data[2]["cut"])
        self.assertTrue(data[2]["bridge_end"])
        # Primm -> Outpost follows 0->2->3->1, not a direct false hop.
        self.assertEqual(data[0]["hub_routes"][2][0],2)
        self.assertGreater(data[0]["hub_routes"][2][1],0)
        self.assertEqual(data[1]["hub_routes"][2],(1,0))
        b=self.graph(fixture(water=True))["atlas"]
        self.assertEqual(b["logistics"]["nodes"][2]["hub_routes"][1],(65535,0))
        self.assertNotEqual(b["logistics"]["nodes"][2]["component"],b["logistics"]["nodes"][0]["component"])

    def test_no_shortcuts(self):
        for data in [fixture(1), fixture(3), fixture(water=True)]:
            self.assertEqual(self.graph(data)["missing"][1], "disconnected")

    def test_fields(self):
        self.assertEqual(
            list(m.fields(sub(b"XXXX", pack("<I", 3)) + b"TEST\0\0abc")),
            [(b"TEST", b"abc")],
        )
        for data in (b"x", fixture()[:-3], fixture().replace(b"TES4", b"JUNK", 1)):
            with self.assertRaises(ValueError):
                self.graph(data)

    def test_preferred_detour(self):
        # A longer chain of preferred triangles beats the short unpainted path.
        coords = [(0, 0), (100, 0), (200, 0), (50, 50), (150, 50)]
        adj = [(1, 3), (0, 2), (1, 4), (0, 4), (3, 2)]
        vertices = b"".join(
            pack("<fff", x + dx, y + dy, 0.0)
            for x, y in coords
            for dx, dy in [(-1, -1), (1, -1), (0, 2)]
        )
        for preferred, expected in [(False, 3), (True, 4)]:
            triangles = b"".join(
                pack(
                    "<3H3hHH",
                    3 * i,
                    3 * i + 1,
                    3 * i + 2,
                    a,
                    b,
                    -1,
                    64 if preferred and i >= 3 else 0,
                    0,
                )
                for i, (a, b) in enumerate(adj)
            )
            net = m.Network({1: (0, 0)}, {}, set(), {0: (1, vertices, triangles, b"")})
            self.assertEqual(len(next(net.paths(0, [2]))[1]), expected)

    def test_wide_triangles_use_shared_edge(self):
        vertices = b"".join(
            pack("<fff", x, y, 0)
            for x, y in [(-3000, 0), (0, -100), (0, 100), (3000, 0)]
        )
        triangles = pack("<3H3hHH", 0, 1, 2, -1, 1, -1, 0, 0) + pack(
            "<3H3hHH", 2, 1, 3, 0, -1, -1, 0, 0
        )
        net = m.Network({1: (0, 0)}, {}, set(), {0: (1, vertices, triangles, b"")})
        points, attempts = m.route(net, 0, 1, 2400)
        self.assertIn("2000.0 > 1250", attempts[0]["error"])
        self.assertEqual(attempts[-1]["mode"], "preferred-portals")
        self.assertIn((0.0, 0.0, 0.0), points)
        self.assertLessEqual(max(map(m.dist, points, points[1:])), 480)
        back, _ = m.route(net, 1, 0, 2400)
        self.assertEqual(m.binary({8: back}), m.binary({8: list(reversed(points))}))

    def test_unverified_gap_stays_closed(self):
        net = m.Network({1: (0, 0)}, {}, set(), {})
        net.points = {0: (0, 0, 0), 1: (1600, 0, 0)}
        net.links = {0: [(1, 1600)], 1: [(0, 1600)]}
        net.cost = dict.fromkeys(net.points, 1.0)
        net.portal = lambda *_: None
        points, attempts = m.route(net, 0, 1, 4000)
        self.assertFalse(points)
        self.assertIn("unverified seam", attempts[1]["error"])
        self.assertEqual(attempts[-1]["error"], "disconnected")

    def test_distance_retry_respects_detour_limit(self):
        net = m.Network({1: (0, 0)}, {}, set(), {})
        net.points = {0: (0, 0, 0), 1: (400, 450, 0), 2: (800, 0, 0)}
        net.links = {
            0: [(1, 350), (2, 800)],
            1: [(0, 350), (2, 350)],
            2: [(0, 800), (1, 350)],
        }
        net.cost = dict.fromkeys(net.points, 1.0)
        net.portal = lambda *_: None
        points, attempts = m.route(net, 0, 2, 1000)
        self.assertTrue(points)
        self.assertIn("detour", attempts[0]["error"])
        self.assertEqual(attempts[-1]["mode"], "road-first")
        self.assertFalse(m.route(net, 0, 2, 700)[0])

    def test_sample_limit_report(self):
        with self.assertRaisesRegex(ValueError, "point count 1537"):
            m.lane_points([(i * 250, 0, 0) for i in range(1537)])

    def test_gentle_cut_then_return_to_pavement(self):
        net = m.Network({1: (0, 0)}, {}, set(), {})
        net.points = {
            0: (0, 0, 0),
            1: (400, 0, 0),
            2: (800, 0, 0),
            3: (400, 200, 0),
            4: (1200, 0, 0),
        }
        net.links = {
            0: [(1, 400), (3, 447)],
            1: [(0, 400), (2, 400)],
            2: [(1, 400), (3, 447), (4, 400)],
            3: [(0, 447), (2, 447)],
            4: [(2, 400)],
        }
        net.cost = dict.fromkeys(net.points, 1.0)
        net.pavement = {0, 2, 3, 4}

        def run():
            return next(net.chains(0, [4], mode="road-first"), None)

        self.assertEqual(run()[1], [0, 3, 2, 4])
        net.points[3] = (400, 1100, 0)
        net.points[1] = (400, 0, 45)
        self.assertEqual(run()[1], [0, 1, 2, 4])
        self.assertGreater(net.road_share(run()[1]), 60)
        net.points[1] = (400, 0, 300)
        self.assertEqual(run()[1], [0, 3, 2, 4])
        net.points[1] = (400, 0, 0)
        net.steep.add(1)
        self.assertEqual(run()[1], [0, 3, 2, 4])

    def test_side_slope_on_actual_triangles(self):
        # Both centers are level but the ground slopes sharply across the path.
        verts = b"".join(
            pack("<fff", x, y, y) for x, y in [(-300, 0), (0, -100), (0, 100), (300, 0)]
        )
        tri = pack("<3H3hHH", 0, 1, 2, -1, 1, -1, 0, 0) + pack(
            "<3H3hHH", 2, 1, 3, 0, -1, -1, 0, 0
        )
        net = m.Network({1: (0, 0)}, {}, set(), {0: (1, verts, tri, b"")})
        self.assertTrue(m.route(net, 0, 1, 400)[0])
        self.assertFalse(m.route(net, 0, 1, 400, road_first=True)[0])

    def test_catalog(self):
        data = fixture()
        data += group(b"NPC_",0,rec(b"NPC_",0x15C4DA,sub(b"EDID",b"TravelMerchant\0")) + rec(b"NPC_",901,sub(b"EDID",b"LvlNCRTrooper\0")))
        data += group(b"ALCH",0,rec(b"ALCH",0x151A3,sub(b"EDID",b"Water\0")))
        # An unrelated record with the right name but wrong type cannot match.
        data += group(b"QUST",0,rec(b"QUST",902,sub(b"EDID",b"LvlLegionRaiderMelee\0")))
        data += group(b"MISC", 0, rec(b"MISC", 701, sub(b"EDID", b"ScrapMetal\0")))
        data += group(b"AMMO", 0, rec(b"AMMO", 305, sub(b"EDID", b"Ammo9mm\0")))
        g = self.graph(data)
        self.assertEqual(g["atlas"]["items"], [(305, 2), (701, 3), (0x151A3, 1)])
        self.assertEqual(g["forms"][0]["id"],0x15C4DA)
        self.assertEqual(g["forms"][2]["id"],0x151A3)
        self.assertEqual(g["forms"][5]["id"],901)
        self.assertNotIn(7,g["forms"])
        payload = m.payload(g)
        self.assertIn(b"AFID\x04",payload)
        self.assertIn(b"AIDX", payload)

    def test_template(self):
        with tempfile.TemporaryDirectory() as temp:
            src = Path(temp) / "original.zip"
            dest = Path(temp) / "local.zip"
            with zipfile.ZipFile(src, "w") as out:
                for name in ("alife-fnv", "alife-patrols", "alife-raiders"):
                    root = "NVForever/CodeMods/" + name + "/"
                    out.writestr(root + "codemod.toml", f'id="{name}"\nversion="0.19.0"')
                    out.writestr(root + "mod.wasm", b"prefix" + m.SLOT + b"end")
            with zipfile.ZipFile(src, "a") as out:
                out.writestr("NVForever/CodeMods/alife-fnv/config.toml", "[debug_markers]\ntype=\"bool\"\ndefault=false")
            data = m.payload(
                dict(grids=[(-18, -20, 102)], lanes={1: [(1.0, 2.0, 3.0)]})
            )
            m.personalize(src, dest, data)
            with zipfile.ZipFile(src) as a, zipfile.ZipFile(dest) as b:
                for key in a.namelist():
                    if key.endswith("alife-fnv/mod.wasm"):
                        self.assertEqual(len(a.read(key)), len(b.read(key)))
                        self.assertIn(data, b.read(key))
                    else:
                        self.assertEqual(a.read(key), b.read(key))
            with self.assertRaises(ValueError):
                m.personalize(dest, src, data)

    def test_multiple_plugins_merge_by_master_identity(self):
        a, b = m.center(m.HUBS[1]), m.center(m.HUBS[2])
        points = [tuple(x+(y-x)*j/159 for x,y in zip(a,b)) for j in range(160)]
        def header(*masters):
            return rec(b"TES4",0,b"".join(sub(b"MAST",name.encode()+b"\0")+sub(b"DATA",bytes(8)) for name in masters))
        def world(data):
            return group(b"WRLD",0,group(11,1,data))
        def cell(fid, data):
            return group(fid,6,group(fid,9,data))
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            base, unrelated, dlc, patch = [root/n for n in ("FalloutNV.esm","Other.esm","DLC.esm","Patch.esp")]
            base.write_bytes(fixture(evidence=True))
            # Both plugins have a new item with the very same local ID.
            unrelated.write_bytes(header("FalloutNV.esm")+
                group(b"ALCH",0,rec(b"ALCH",0x01000801,sub(b"EDID",b"OtherAid\0"))))
            # DLC uses GRA-like out-of-range self index 0x02.
            dlc.write_bytes(header("FalloutNV.esm")+
                group(b"ALCH",0,rec(b"ALCH",0x02000801,sub(b"EDID",b"DLCAid\0")))+
                group(b"LTEX",0,rec(b"LTEX",0x01000802,sub(b"EDID",b"dirtroad\0")))+
                world(cell(40,marker(0x01000803,b"DLC Camp",points[35])+
                    marker(4,b"Renamed",points[33]))+
                    cell(41,rec(b"LAND",71,sub(b"BTXT",pack("<IB3x",0x01000802,0))))+
                    # Replace the second mesh with a new DLC mesh at a new cell.
                    cell(42,rec(b"NAVM",100,b"",0x20))+
                    rec(b"CELL",0x01000804,sub(b"XCLC",pack("<ii",-18,-20)))+
                    cell(0x01000804,mesh(0x01000805,0x01000804,points[80:],101,True,0,False))+
                    cell(41,mesh(101,41,points[:80],0x01000805,False,0,False)))+
                group(b"WRLD",0,rec(b"WRLD",0x01000806,sub(b"EDID",b"DLCWorld\0"))+
                    group(0x01000806,1,rec(b"CELL",0x01000807,sub(b"XCLC",pack("<ii",-99,-99))))))
            # Patch uses its MAST index 1 for DLC even though DLC is the
            # third *loaded* plugin. Override DLC's marker & remove base data.
            patch.write_bytes(header("FalloutNV.esm","DLC.esm")+
                group(b"NPC_",0,rec(b"NPC_",0x901,sub(b"EDID",b"TestNPC\0")))+
                world(cell(40,marker(0x01000803,b"Patched camp",points[35])+
                    rec(b"REFR",5,b"",0x20)+rec(b"REFR",0x905,sub(b"NAME",pack("<I",0x906))))+
                    cell(41,rec(b"LAND",71,sub(b"BTXT",pack("<IB3x",0x01000802,0))))))
            paths=[base,unrelated,dlc,patch]
            forms, evidence, manifest={},dict(npc_factions={},placements=[]),{}
            cells,layers,roads,meshes,marks=m.load(paths,forms,evidence,manifest)
            self.assertIn(0x01000801,forms)
            self.assertIn(0x02000801,forms)
            self.assertEqual(marks[0x02000803]["name"],"Patched camp")
            self.assertEqual(marks[4]["name"],"Renamed")
            self.assertNotIn(5,marks)
            self.assertNotIn(100,meshes)
            self.assertEqual(m.u32(meshes[101][3][4:]),0x02000805)
            self.assertEqual(meshes[0x02000805][0],0x02000804)
            self.assertIn(0x02000802,roads)
            self.assertEqual(m.u32(layers[41][0][1]),0x02000802)
            self.assertNotIn(0x02000807,cells)
            self.assertEqual(evidence["npc_factions"][0x901],set())
            self.assertFalse(any(ref==0x905 for ref,*_ in evidence["placements"]))
            self.assertEqual([w["editor"] for w in manifest["worldspaces"]],["WastelandNV","Elsewhere","DLCWorld"])
            g=m.bake(paths)
            self.assertIn(1,g["lanes"])
            self.assertIn((-18,-20,0x02000804),g["grids"])
            self.assertIn((0x02000801,1),g["atlas"]["items"])
            self.assertTrue(any(n["id"]==0x02000803 for n in g["atlas"]["nodes"]))
            self.assertTrue(any(n["id"]==0x02000803 and g["atlas"]["region"]["nodes"][i]["kind"]>0
                for i,n in enumerate(g["atlas"]["nodes"])))
            blob=m.payload(g)
            names,body=m.split_plugins(blob)
            self.assertEqual(names,[p.name for p in paths])
            self.assertTrue(body.startswith(b"ALR2"))
            # Reordering two independent plugins changes the bake-local
            # index, NOT the plugin/local form identity or geometry.
            g2=m.bake([base,dlc,unrelated,patch])
            self.assertEqual(g["lanes"],g2["lanes"])
            self.assertEqual(g2["nodes"][0x01000803]["name"],"Patched camp")
            with self.assertRaisesRegex(ValueError,"must be supplied before"):
                m.bake([base,patch,dlc])
            with self.assertRaisesRegex(ValueError,"duplicate"):
                m.bake([base,dlc,dlc])
            order=root/"plugins.txt"
            order.write_text("# Exported order\n*Other.esm\n*dlc.ESM\nPatch.esp\n")
            self.assertEqual(m.load_order_file(base,order),[base,unrelated,dlc])
            order.write_text("FalloutNV.esm\nDLC.esm\nPatch.esp\n")
            self.assertEqual(m.load_order_file(base,order),[base,dlc,patch])
            order.write_text("Missing.esm\n")
            with self.assertRaisesRegex(ValueError,"exactly one"):
                m.load_order_file(base,order)

    def test_world_policy_and_zion_faction_evidence(self):
        def header(*names):
            return rec(b"TES4",0,b"".join(sub(b"MAST",n.encode()+b"\0") for n in names))
        def npc(fid,faction):
            return rec(b"NPC_",fid,sub(b"EDID",b"MockActor\0")+sub(b"SNAM",pack("<IB3x",faction,0)))
        def actor(fid,base,flags=0,extra=b""):
            return rec(b"ACHR",fid,sub(b"NAME",pack("<I",base))+sub(b"DATA",pack("<6f",100,100,8376,0,0,0))+extra,flags)
        def world(fid,edid,cell,actors):
            return group(b"WRLD",0,rec(b"WRLD",fid,sub(b"EDID",edid+b"\0"))+
                         group(fid,1,rec(b"CELL",cell,b"")+group(cell,6,group(cell,8,actors))))
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            base,dm,hh,lr,patch=[root/n for n in ("FalloutNV.esm","DeadMoney.esm","HonestHearts.esm","LonesomeRoad.esm","Patch.esp")]
            base.write_bytes(fixture(evidence=True))
            dm.write_bytes(header(base.name)+world(0x01000011,b"Sierra",0x01000012,actor(0x01000013,0x901)))
            lr.write_bytes(header(base.name)+world(0x01000011,b"Divide",0x01000012,actor(0x01000013,0x901)))
            hh.write_bytes(header(base.name)+
                group(b"FACT",0,rec(b"FACT",0x01000800,sub(b"EDID",b"LocalTribe\0")+sub(b"FULL",b"Local tribe\0")))+
                group(b"NPC_",0,npc(0x01000801,0x01000800))+
                world(0x01000011,b"Zion",0x01000012,
                    actor(0x01000013,0x01000801)+actor(0x01000014,0x01000801)+actor(0x01000015,0x901)+
                    actor(0x01000016,0x01000801,0x800)+actor(0x01000017,0x01000801,extra=sub(b"XESP",pack("<II",1,0)))))
            # Renaming a protected worldspace through a patch must not opt it in.
            patch.write_bytes(header(base.name,dm.name,hh.name)+group(b"WRLD",0,
                 rec(b"WRLD",0x01000011,sub(b"EDID",b"OtherName\0")))+
                 group(b"WRLD",0,group(0x02000011,1,group(0x02000012,6,actor(0x02000014,0x02000801,0x20)))))
            g=m.bake([base,dm,hh,lr,patch])
            region=g["atlas"]["region"]
            worlds={w["editor"]:w for w in region["worlds"]}
            self.assertEqual(worlds["OtherName"]["policy"],0)
            self.assertEqual(worlds["Divide"]["policy"],0)
            self.assertFalse(worlds["OtherName"]["factions"])
            self.assertFalse(worlds["Divide"]["factions"])
            self.assertEqual(worlds["Zion"]["policy"],2)
            self.assertEqual(dict(worlds["Zion"]["factions"]),{0x02000800:1,0xA46E7:1})
            zion=[r for r in g["faction_registry"] if r["world"]==0x02000011]
            self.assertEqual({r["plugin"] for r in zion},{"FalloutNV.esm","HonestHearts.esm"})
            local=next(r for r in zion if r["plugin"]=="HonestHearts.esm")
            self.assertEqual(local["bases"][0]["local_id"],0x801)
            self.assertEqual(local["bases"][0]["sightings"],1)
            self.assertFalse(any(r["world"] in (0x01000011,0x03000011) for r in g["faction_registry"]))
            self.assertEqual(worlds["WastelandNV"]["policy"],1)
            self.assertEqual(dict(worlds["WastelandNV"]["factions"]),{0xA46E7:1})
            self.assertFalse(any(n["id"]>>24 for n in g["atlas"]["nodes"]))
            self.assertIn(b"AIDX",m.payload(g))

    def test_region_routes_are_verified_graph_paths_and_quarry_gate(self):
        g=self.graph(fixture(evidence=True))
        a=g["atlas"]; r=a["region"]
        self.assertEqual(a["version"],4)
        self.assertGreater(len(r["links"]),0)
        self.assertEqual(sum(n["kind"]==3 for n in r["nodes"]),2)
        edges={(a,b):d for a,b,d in a["edges"]}
        for link in r["links"]:
            self.assertEqual(link["path"][0],link["a"])
            self.assertEqual(link["path"][-1],link["b"])
            self.assertEqual(sum(edges[tuple(sorted((u,v)))] for u,v in zip(link["path"],link["path"][1:])),link["length"])
        # Quarry policy uses real edge geometry even if the marker wasn't
        # snapped to a usable triangle itself.
        evidence=dict(faction_names={})
        g["nodes"][0x999]=dict(name="Quarry Junction",disabled=False,xyz=g["edges"][0]["path"][0])
        r2=m.regional_atlas(a,g["edges"],g["nodes"],g["ranger"],g["worldspaces"],evidence,g["forms"])
        self.assertTrue(any(link["quarry"] for link in r2["links"]))

    def test_actor_selection_winning_metadata_and_repeated_placements(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            base, mod, patch=[root/n for n in ("FalloutNV.esm","Marines.esp","Patch.esp")]
            base.write_bytes(fixture(evidence=True))
            def header(*names):
                return rec(b"TES4",0,b"".join(sub(b"MAST",n.encode()+b"\0") for n in names))
            def npc(fid, label, flags=0, extra=b""):
                acbs=bytearray(24)
                acbs[:4]=pack("<I",flags)
                acbs[8:10]=pack("<H",18)
                return rec(b"NPC_",fid,sub(b"EDID",b"MockMarine\0")+sub(b"FULL",label+b"\0")+
                    sub(b"ACBS",acbs)+sub(b"SNAM",pack("<IB3x",0xA46E7,0))+extra)
            def placement(fid,base,flags=0,extra=b""):
                xy=m.center(m.HUBS[1])
                return rec(b"ACHR",fid,sub(b"NAME",pack("<I",base))+sub(b"DATA",pack("<6f",*xy,8376,0,0,0))+extra,flags)
            rows=[npc(0x01000801,b"NCR Marine",1),npc(0x01000802,b"NCR Marine",2),
                  npc(0x01000803,b"NCR Marine",extra=sub(b"SCRI",pack("<I",1))),
                  npc(0x01000804,b"President NCR Trooper"),npc(0x01000805,b"NCR Marine",extra=sub(b"TPLT",pack("<I",0x901))),
                  npc(0x01000806,b"NCR Marine"),npc(0x01000807,b"NCR Marine")]
            actors=b"".join(placement(0x01001000+i*4+j,0x01000801+i,0x800 if i==5 and j==1 else 0)
                            for i in range(7) for j in range(2))
            mod.write_bytes(header(base.name)+group(b"NPC_",0,b"".join(rows))+
                group(b"WRLD",0,group(11,1,group(40,6,group(40,8,actors)))))
            patch.write_bytes(header(base.name,mod.name)+group(b"NPC_",0,npc(0x01000807,b"NCR Marine",2)))
            g=m.bake([base,mod,patch])
            candidates=g["atlas"]["live"]["actors"]
            self.assertEqual([(r["id"],r["faction"],r["female"],r["level"]) for r in candidates],[(0x01000801,0xA46E7,True,18)])
            self.assertTrue(g["atlas"]["live"]["paths"])
            self.assertIn(b"AIDX",m.payload(g))

    def test_plugin_table_rejects_corruption(self):
        names=["FalloutNV.esm","DLC.esm"]
        h=m.plugin_header(names)
        self.assertEqual(m.split_plugins(h+b"ALR2"),(names,b"ALR2"))
        for bad in (h[:-1],h+b"ALR1",b"ALP1\x02\x00",b"ALP1\xff"):
            with self.assertRaises(ValueError):
                m.split_plugins(bad)
        with self.assertRaises(ValueError):
            m.plugin_header(["FalloutNV.esm","falloutnv.ESM"])

    def test_alpha(self):
        data = [(b"ATXT", pack("<IB3x", 2, 3)), (b"VTXT", pack("<H2xf", 18, 0.8))]
        grid = m.paint(data, {2})
        self.assertTrue(m.painted(grid, (0, 0), (2176, 2176)))
        self.assertFalse(m.painted(grid, (0, 0), (2304, 2176)))


if __name__ == "__main__":
    unittest.main()
