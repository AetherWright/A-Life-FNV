//! Compact, bounded offline facts. Dynamic hostility, supply, and quest state
//! remain in the world simulation; a marker icon is not proof of ownership.
use crate::map::{LEGACY_ROADS, LEGACY_TOWNS, TOWNS};

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: u32,
    pub cell: u32,
    pub position: [f32; 3],
    pub icon: u8,
    pub hub: Option<u8>,
    pub hub_distance: u32,
    pub name: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub a: u16,
    pub b: u16,
    pub length: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub length: u32,
    pub ascent: u32,
    pub descent: u32,
    pub grade_permille: u16,
    pub painted_percent: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Aid,
    Ammo,
    Misc,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HubRoute {
    pub next: u16,
    pub distance: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logistics {
    pub component: u16,
    pub cut: bool,
    pub bridge_end: bool,
    // Nearby explicitly factioned exterior actors, known merchant bases,
    // linked doors. These are static evidence, not current ownership.
    pub evidence: [u16; 4],
    pub hubs: [Option<HubRoute>; LEGACY_TOWNS],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldPolicy {
    Protected,
    Mojave,
    Candidate,
    Unmanaged,
}
impl WorldPolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Protected => "protected",
            Self::Mojave => "active Mojave",
            Self::Candidate => "candidate (evidence only)",
            Self::Unmanaged => "unmanaged",
        }
    }
}
#[derive(Clone, Debug)]
pub struct FactionInfo {
    pub id: u32,
    pub name: String,
}
pub type Presence = Vec<(u16, u16)>;
#[derive(Clone, Debug)]
pub struct WorldInfo {
    pub id: u32,
    pub editor: String,
    pub policy: WorldPolicy,
    pub factions: Presence,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    Transit,
    Market,
    Post,
    Hub(u8),
}
#[derive(Clone, Debug)]
pub struct RegionalNode {
    pub kind: SiteKind,
    pub actors: u16,
    pub factions: Presence,
}
#[derive(Clone, Debug)]
pub struct RegionalLink {
    pub a: u16,
    pub b: u16,
    pub length: u32,
    pub quarry: bool,
    pub path: Vec<u16>,
}
#[derive(Default, Debug)]
pub struct RegionalAtlas {
    pub factions: Vec<FactionInfo>,
    pub worlds: Vec<WorldInfo>,
    pub nodes: Vec<RegionalNode>,
    pub links: Vec<RegionalLink>,
}
pub const REGION_SITE_LIMIT: usize = 96;
pub const REGION_LINK_LIMIT: usize = 384;
pub const REGION_PATH_LIMIT: usize = 64;

#[derive(Clone, Debug)]
pub struct ActorCandidate {
    pub faction: u32,
    pub id: u32,
    pub sightings: u16,
    pub female: bool,
    pub level: u8,
    pub name: String,
}
/// Raw verified edge geometry is parsed lazily. A large bake can hold
/// hundreds of paths, while a typical frame needs only the current edges
/// of a few projected duties. Invalid geometry never becomes a live order.
#[derive(Debug)]
pub struct EdgeGeometry {
    bytes: Vec<u8>,
    pub length: u32,
    trail: std::sync::OnceLock<Option<crate::routes::Trail>>,
}
impl EdgeGeometry {
    fn point(bytes: &[u8]) -> Option<[f32; 3]> {
        let mut r = Reader(bytes);
        let p = [r.f32()?, r.f32()?, r.f32()?];
        p.iter()
            .all(|x| x.is_finite() && x.abs() <= 500000.)
            .then_some(p)
    }
    pub fn trail(&self) -> Option<&crate::routes::Trail> {
        self.trail
            .get_or_init(|| {
                let points = self
                    .bytes
                    .as_chunks::<12>()
                    .0
                    .iter()
                    .map(|p| Self::point(p))
                    .collect::<Option<Vec<_>>>()?;
                let trail = crate::routes::Trail::new(points)?;
                (trail.length() <= self.length as f32 + 32.).then_some(trail)
            })
            .as_ref()
    }
}
#[derive(Default, Debug)]
pub struct Atlas {
    pub plugins: Vec<String>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub items: Vec<(u32, ItemKind)>,
    pub profiles: [Option<Profile>; LEGACY_ROADS],
    pub logistics: Vec<Logistics>,
    pub region: Option<RegionalAtlas>,
    pub actors: Vec<ActorCandidate>,
    pub paths: std::collections::BTreeMap<(u16, u16), EdgeGeometry>,
}
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn read<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (a, b) = self.0.split_at_checked(N)?;
        self.0 = b;
        a.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.read::<1>()?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.read()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.read()?))
    }
    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.read()?))
    }
    fn text(&mut self, n: usize) -> Option<String> {
        if !(1..=64).contains(&n) {
            return None;
        }
        let (s, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(std::str::from_utf8(s).ok()?.to_owned())
    }
}
/// Dense, bounded, temporary edge index. One zero-filled allocation instead
/// of multiple tree builds and thousands of allocator-heavy lookups.
/// Zero denotes absence; valid edge lengths are strictly positive.
struct EdgeIndex {
    n: usize,
    lengths: Vec<u32>,
}
impl EdgeIndex {
    fn new(n: usize) -> Self {
        Self {
            n,
            lengths: vec![0; n * n],
        }
    }
    fn get(&self, a: u16, b: u16) -> Option<u32> {
        if a as usize >= self.n || b as usize >= self.n {
            return None;
        }
        let v = self.lengths[a.min(b) as usize * self.n + a.max(b) as usize];
        (v != 0).then_some(v)
    }
    fn set(&mut self, a: u16, b: u16, v: u32) {
        self.lengths[a as usize * self.n + b as usize] = v;
    }
}

/// Work is explicitly divided into gameplay-sized batches. No incomplete
/// atlas is published. Native/offline callers may drive all steps immediately.
pub struct AtlasDecoder<'a> {
    r: Reader<'a>,
    out: Atlas,
    index: EdgeIndex,
    version: u8,
    counts: [usize; 4],
    stage: u8,
    remaining: usize,
    seen_links: Vec<bool>,
}
impl<'a> AtlasDecoder<'a> {
    pub fn from_bake(bytes: &'a [u8]) -> Option<Self> {
        let (names, body) = crate::routes::plugin_table(bytes)?;
        Self::new(crate::routes::atlas_data(body)?, &names)
    }
    fn new(bytes: &'a [u8], plugins: &[&str]) -> Option<Self> {
        let mut r = Reader(bytes);
        let version = r.u8()?;
        if !matches!(version, 1..=4) {
            return None;
        }
        let (n, e, i, p) = (
            r.u16()? as usize,
            r.u16()? as usize,
            r.u16()? as usize,
            r.u8()? as usize,
        );
        if n > 512 || e > 4096 || i > 8192 || p > LEGACY_ROADS {
            return None;
        }
        let out = Atlas {
            plugins: plugins.iter().map(|n| (*n).to_owned()).collect(),
            nodes: Vec::with_capacity(n),
            edges: Vec::with_capacity(e),
            items: Vec::with_capacity(i),
            ..Atlas::default()
        };
        Some(Self {
            r,
            out,
            index: EdgeIndex::new(n),
            version,
            counts: [n, e, i, p],
            stage: 0,
            remaining: 0,
            seen_links: Vec::new(),
        })
    }
    pub fn phase(&self) -> &'static str {
        [
            "markers",
            "edges",
            "items and profiles",
            "hub routes",
            "hub validation",
            "regional evidence",
            "regional links",
            "actor catalog",
            "edge geometry",
            "complete",
        ][self.stage as usize]
    }
    pub fn step(&mut self) -> Option<bool> {
        let [n, e, i, p] = self.counts;
        let r = &mut self.r;
        let out = &mut self.out;
        let index = &mut self.index;
        let plugin_count = out.plugins.len();
        let valid_id = |id| crate::routes::valid_baked_id(id, plugin_count);
        match self.stage {
            0 => {
                let mut last = 0;
                for _ in 0..n {
                    let (id, cell) = (r.u32()?, r.u32()?);
                    let position = [r.f32()?, r.f32()?, r.f32()?];
                    let (icon, hub, distance, len) = (r.u8()?, r.u8()?, r.u32()?, r.u8()?);
                    if id <= last
                        || !valid_id(id)
                        || !valid_id(cell)
                        || position.iter().any(|v| !v.is_finite() || v.abs() > 500000.)
                        || (hub != 255 && hub as usize >= LEGACY_TOWNS)
                        || (hub == 255 && distance != 0)
                    {
                        return None;
                    }
                    let name = r.text(len as usize)?;
                    out.nodes.push(Node {
                        id,
                        cell,
                        position,
                        icon,
                        hub: (hub != 255).then_some(hub),
                        hub_distance: distance,
                        name,
                    });
                    last = id;
                }
            }
            1 => {
                for _ in 0..e {
                    let (a, b, length) = (r.u16()?, r.u16()?, r.u32()?);
                    if a as usize >= n
                        || b as usize >= n
                        || a >= b
                        || length == 0
                        || index.get(a, b).is_some()
                    {
                        return None;
                    }
                    index.set(a, b, length);
                    out.edges.push(Edge { a, b, length });
                }
            }
            2 => {
                let mut last = 0;
                for _ in 0..i {
                    let id = r.u32()?;
                    let kind = match r.u8()? {
                        1 => ItemKind::Aid,
                        2 => ItemKind::Ammo,
                        3 => ItemKind::Misc,
                        _ => return None,
                    };
                    if !valid_id(id) || id <= last {
                        return None;
                    }
                    last = id;
                    out.items.push((id, kind));
                }
                for _ in 0..p {
                    let index = r.u8()? as usize;
                    let profile = Profile {
                        length: r.u32()?,
                        ascent: r.u32()?,
                        descent: r.u32()?,
                        grade_permille: r.u16()?,
                        painted_percent: r.u8()?,
                    };
                    if index >= LEGACY_ROADS
                        || out.profiles[index].is_some()
                        || profile.length == 0
                        || profile.painted_percent > 100
                    {
                        return None;
                    }
                    out.profiles[index] = Some(profile);
                }
            }
            3 => {
                if self.version >= 2 {
                    for _ in 0..n {
                        let component = r.u16()?;
                        let flags = r.u8()?;
                        if component as usize >= n || flags > 3 {
                            return None;
                        }
                        let evidence = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
                        let mut hubs = [None; LEGACY_TOWNS];
                        for route in &mut hubs {
                            let (next, distance) = (r.u16()?, r.u32()?);
                            if next == u16::MAX {
                                if distance != 0 {
                                    return None;
                                }
                            } else {
                                if next as usize >= n {
                                    return None;
                                }
                                *route = Some(HubRoute { next, distance });
                            }
                        }
                        out.logistics.push(Logistics {
                            component,
                            cut: flags & 1 != 0,
                            bridge_end: flags & 2 != 0,
                            evidence,
                            hubs,
                        });
                    }
                }
            }
            4 => {
                if self.version >= 2 {
                    for e in &out.edges {
                        if out.logistics[e.a as usize].component
                            != out.logistics[e.b as usize].component
                        {
                            return None;
                        }
                    }
                    let mut roots = [None; LEGACY_TOWNS];
                    // Each step must be an actual graph edge with a strictly
                    // decreasing distance. Reject an invented or cyclic jump.
                    for (i, row) in out.logistics.iter().enumerate() {
                        let closest = row
                            .hubs
                            .iter()
                            .enumerate()
                            .filter_map(|(h, r)| r.map(|r| (r.distance, h as u8)))
                            .min();
                        if closest != out.nodes[i].hub.map(|h| (out.nodes[i].hub_distance, h)) {
                            return None;
                        }
                        for (h, route) in row.hubs.iter().enumerate() {
                            let Some(route) = route else { continue };
                            let j = route.next as usize;
                            if j == i {
                                if route.distance != 0 || roots[h].replace(i).is_some() {
                                    return None;
                                }
                            } else {
                                let next = &out.logistics[j];
                                let next_distance = next.hubs[h]?.distance;
                                if next.component != row.component
                                    || index
                                        .get(i as u16, j as u16)
                                        .and_then(|w| next_distance.checked_add(w))
                                        != Some(route.distance)
                                {
                                    return None;
                                }
                            }
                        }
                    }
                }
            }
            5 => {
                if self.version >= 3 {
                    out.region = Some(RegionalAtlas::read_header(r, out)?);
                    self.remaining = r.u16()? as usize;
                    if self.remaining > REGION_LINK_LIMIT {
                        return None;
                    }
                    self.seen_links = vec![false; n * n];
                }
            }
            6 => {
                if self.version >= 3 {
                    let lc = self.remaining.min(32);
                    let seen = &mut self.seen_links;
                    let out = out.region.as_mut()?;
                    for _ in 0..lc {
                        let (a, b, length, gate, n) =
                            (r.u16()?, r.u16()?, r.u32()?, r.u8()?, r.u8()? as usize);
                        if a >= b
                            || b as usize >= out.nodes.len()
                            || gate > 1
                            || length == 0
                            || length > 120000
                            || !(2..=REGION_PATH_LIMIT).contains(&n)
                            || [a, b]
                                .iter()
                                .any(|&v| out.nodes[v as usize].kind == SiteKind::Transit)
                            || seen[a as usize * index.n + b as usize]
                        {
                            return None;
                        }
                        seen[a as usize * index.n + b as usize] = true;
                        let mut path = Vec::with_capacity(n);
                        let mut visited = [0u64; 8];
                        let mut measured = 0u32;
                        for _ in 0..n {
                            let v = r.u16()?;
                            if v as usize >= index.n {
                                return None;
                            }
                            let word = &mut visited[v as usize / 64];
                            let bit = 1u64 << (v % 64);
                            if *word & bit != 0 {
                                return None;
                            }
                            *word |= bit;
                            if let Some(&prev) = path.last() {
                                measured = measured.checked_add(index.get(prev, v)?)?;
                            }
                            path.push(v);
                        }
                        if path.first() != Some(&a) || path.last() != Some(&b) {
                            return None;
                        }
                        if measured != length {
                            return None;
                        }
                        out.links.push(RegionalLink {
                            a,
                            b,
                            length,
                            quarry: gate == 1,
                            path,
                        });
                    }
                    self.remaining -= lc;
                    if self.remaining > 0 {
                        return Some(false);
                    }
                    self.seen_links = Vec::new();
                }
            }
            7 => {
                if self.version >= 4 {
                    let count = r.u16()? as usize;
                    if count > 768 {
                        return None;
                    }
                    let region = out.region.as_ref()?;
                    let mut keys = Vec::with_capacity(count);
                    for _ in 0..count {
                        let (faction, id, sightings, female, level, n) =
                            (r.u32()?, r.u32()?, r.u16()?, r.u8()?, r.u8()?, r.u8()?);
                        if region
                            .factions
                            .binary_search_by_key(&faction, |f| f.id)
                            .is_err()
                            || !valid_id(id)
                            || sightings < 2
                            || female > 1
                            || !(1..=40).contains(&level)
                        {
                            return None;
                        }
                        let name = r.text(n as usize)?;
                        keys.push((faction, id));
                        out.actors.push(ActorCandidate {
                            faction,
                            id,
                            sightings,
                            female: female == 1,
                            level,
                            name,
                        });
                    }
                    keys.sort_unstable();
                    if keys.windows(2).any(|p| p[0] == p[1]) {
                        return None;
                    }
                    self.remaining = r.u16()? as usize;
                    if self.remaining > 768 {
                        return None;
                    }
                }
            }
            8 => {
                if self.version >= 4 {
                    let count = self.remaining.min(96);
                    for _ in 0..count {
                        let (a, b, n) = (r.u16()?, r.u16()?, r.u8()? as usize);
                        if a >= b {
                            return None;
                        }
                        let length = index.get(a, b)?;
                        if !(2..=40).contains(&n) {
                            return None;
                        }
                        let (raw, rest) = r.0.split_at_checked(n * 12)?;
                        r.0 = rest;
                        if crate::routes::distance(
                            EdgeGeometry::point(raw)?,
                            out.nodes[a as usize].position,
                        ) > 16.
                            || crate::routes::distance(
                                EdgeGeometry::point(&raw[(n - 1) * 12..])?,
                                out.nodes[b as usize].position,
                            ) > 16.
                        {
                            return None;
                        }
                        let geometry = EdgeGeometry {
                            bytes: raw.to_vec(),
                            length,
                            trail: std::sync::OnceLock::new(),
                        };
                        if out.paths.insert((a, b), geometry).is_some() {
                            return None;
                        }
                    }
                    self.remaining -= count;
                    if self.remaining > 0 {
                        return Some(false);
                    }
                }
            }
            9 => return Some(true),
            _ => return None,
        }
        self.stage += 1;
        if self.stage == 9 && !r.0.is_empty() {
            return None;
        }
        Some(self.stage == 9)
    }
    pub fn finish(self) -> Option<Atlas> {
        (self.stage == 9 && self.r.0.is_empty()).then_some(self.out)
    }
}

impl Atlas {
    pub fn from_bake(bytes: &[u8]) -> Option<Self> {
        let mut decoder = AtlasDecoder::from_bake(bytes)?;
        while !decoder.step()? {}
        decoder.finish()
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut decoder = AtlasDecoder::new(bytes, &["FalloutNV.esm"])?;
        while !decoder.step()? {}
        decoder.finish()
    }
    pub fn route_to_hub(&self, node: usize, hub: usize) -> Option<HubRoute> {
        *self.logistics.get(node)?.hubs.get(hub)?
    }
    pub fn item(&self, local: u32) -> Option<ItemKind> {
        self.items
            .binary_search_by_key(&local, |r| r.0)
            .ok()
            .map(|i| self.items[i].1)
    }
    pub fn neighbors(&self, node: usize) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.edges.iter().filter_map(move |e| {
            if e.a as usize == node {
                Some((e.b as usize, e.length))
            } else if e.b as usize == node {
                Some((e.a as usize, e.length))
            } else {
                None
            }
        })
    }
    pub fn identity(&self, id: u32) -> Option<(&str, u32)> {
        if !crate::routes::valid_baked_id(id, self.plugins.len()) {
            return None;
        }
        Some((&self.plugins[(id >> 24) as usize], id & 0xffffff))
    }
    pub fn label(&self, id: u32) -> String {
        self.identity(id).map_or_else(
            || format!("invalid {id:08X}"),
            |(plugin, local)| format!("{plugin}:{local:06X}"),
        )
    }
    pub fn worlds_report(&self, index: Option<usize>) -> String {
        let Some(region) = &self.region else {
            return "No world policy metadata: re-bake with 0.18 or newer".into();
        };
        if let Some(i) = index {
            let Some(w) = region.worlds.get(i) else {
                return format!("Choose world 0-{}", region.worlds.len().saturating_sub(1));
            };
            let evidence = if w.factions.is_empty() {
                "none verified".into()
            } else {
                w.factions
                    .iter()
                    .filter_map(|&(i, n)| {
                        region
                            .factions
                            .get(i as usize)
                            .map(|f| format!("{} {} ({})", f.name, n, self.label(f.id)))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!(
                "World {i} {} | {} | {} | faction sightings: {evidence}",
                w.editor,
                self.label(w.id),
                w.policy.label()
            )
        } else {
            format!("{} worlds | Mojave active | {} protected | {} candidates | {} unmanaged | use ALife_Worlds <index>", region.worlds.len(),
                region.worlds.iter().filter(|w|w.policy==WorldPolicy::Protected).count(),
                region.worlds.iter().filter(|w|w.policy==WorldPolicy::Candidate).count(),
                region.worlds.iter().filter(|w|w.policy==WorldPolicy::Unmanaged).count())
                + &region.worlds.iter().enumerate().filter(|(_,w)|w.policy!=WorldPolicy::Unmanaged).take(24)
                    .map(|(i,w)|format!(" | {i}: {} ({})",w.editor,w.policy.label())).collect::<String>()
        }
    }
    pub fn actors_report(&self, index: Option<usize>) -> String {
        if let Some(i) = index {
            let Some(c) = self.actors.get(i) else {
                return "No such screened actor candidate".into();
            };
            return format!(
                "Candidate {i} {} | {} | faction {} | {} exterior sightings | level {} | {}",
                c.name,
                self.label(c.id),
                self.label(c.faction),
                c.sightings,
                c.level,
                if c.female { "female" } else { "male" }
            );
        }
        let factions = self
            .actors
            .iter()
            .map(|c| c.faction)
            .collect::<std::collections::BTreeSet<_>>();
        let mods = self.actors.iter().filter(|c| c.id >> 24 != 0).count();
        format!("{} screened actor candidates | {} mod/DLC origin | {} factions | {} regional walkable edges | use ALife_Actors <index>",self.actors.len(),mods,factions.len(),self.paths.len())
    }
    pub fn report(&self, node: Option<usize>) -> String {
        if let Some(index) = node {
            let Some(n) = self.nodes.get(index) else {
                return format!("Choose atlas node 0-{}", self.nodes.len().saturating_sub(1));
            };
            let hub = n.hub.map_or_else(
                || "no confirmed hub connection".into(),
                |h| format!("{} {} units by graph", TOWNS[h as usize].0, n.hub_distance),
            );
            let detail=self.logistics.get(index).map_or_else(String::new, |l| {
                format!(" | component {}{}{} | exterior NCR {} Legion {} vendor {} doors {} | {} reachable hubs",
                    l.component, if l.cut {" cut-node"} else {""}, if l.bridge_end {" bridge-end"} else {""},
                    l.evidence[0], l.evidence[1], l.evidence[2], l.evidence[3], l.hubs.iter().flatten().count())
            });
            let hop = n
                .hub
                .and_then(|h| self.route_to_hub(index, h as usize))
                .filter(|r| r.next as usize != index)
                .map_or_else(String::new, |r| {
                    format!(" | next: {}", self.nodes[r.next as usize].name)
                });
            let regional = self
                .region
                .as_ref()
                .and_then(|r| r.nodes.get(index).map(|p| (r, p)))
                .map_or_else(String::new, |(r, p)| {
                    format!(
                        " | {:?}, {} nearby actors | factions {}",
                        p.kind,
                        p.actors,
                        r.presence_report(&p.factions)
                    )
                });
            format!(
                "Node {index} {} | marker {} | cell {} | type {} | {} links | {hub}{detail}{hop}{regional}",
                n.name,
                self.label(n.id),
                self.label(n.cell),
                n.icon,
                self.neighbors(index).count()
            )
        } else {
            let detail = if self.logistics.is_empty() {
                String::new()
            } else {
                let components = self
                    .logistics
                    .iter()
                    .map(|l| l.component)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                let cuts = self.logistics.iter().filter(|l| l.cut).count();
                format!(" | {components} components | {cuts} cut-nodes | hub routes baked")
            };
            format!(
                "Atlas: {} reachable markers | {} connections | {} item IDs | {} lane profiles | {} baked plugins{detail}",
                self.nodes.len(),
                self.edges.len(),
                self.items.len(),
                self.profiles.iter().flatten().count(),
                self.plugins.len()
            )
        }
    }
}

impl RegionalAtlas {
    fn read_header(r: &mut Reader<'_>, atlas: &Atlas) -> Option<Self> {
        let fc = r.u16()? as usize;
        if fc > 1024 {
            return None;
        }
        let valid = |id| crate::routes::valid_baked_id(id, atlas.plugins.len());
        let mut out = RegionalAtlas::default();
        let mut last = 0;
        for _ in 0..fc {
            let id = r.u32()?;
            let len = r.u8()? as usize;
            if !valid(id) || id <= last {
                return None;
            }
            last = id;
            out.factions.push(FactionInfo {
                id,
                name: r.text(len)?,
            });
        }
        let presence = |r: &mut Reader<'_>| -> Option<Presence> {
            let n = r.u8()?;
            if n > 8 {
                return None;
            }
            let mut out = Vec::with_capacity(n as usize);
            for _ in 0..n {
                let (f, count) = (r.u16()?, r.u16()?);
                if f as usize >= fc || count == 0 || out.iter().any(|&(id, _)| id == f) {
                    return None;
                }
                out.push((f, count));
            }
            Some(out)
        };
        let wc = r.u16()? as usize;
        if wc == 0 || wc > 512 {
            return None;
        }
        last = 0;
        let mut mojave = 0;
        for _ in 0..wc {
            let id = r.u32()?;
            if !valid(id) || id <= last {
                return None;
            }
            last = id;
            let mode = r.u8()?;
            let len = r.u8()? as usize;
            let editor = r.text(len)?;
            let origin = &atlas.plugins[(id >> 24) as usize];
            let policy = match mode {
                0 if origin.eq_ignore_ascii_case("DeadMoney.esm")
                    || origin.eq_ignore_ascii_case("LonesomeRoad.esm") =>
                {
                    WorldPolicy::Protected
                }
                1 if id >> 24 == 0 && editor.eq_ignore_ascii_case("WastelandNV") => {
                    mojave += 1;
                    WorldPolicy::Mojave
                }
                2 if origin.eq_ignore_ascii_case("HonestHearts.esm") => WorldPolicy::Candidate,
                3 if !["DeadMoney.esm", "LonesomeRoad.esm", "HonestHearts.esm"]
                    .iter()
                    .any(|n| origin.eq_ignore_ascii_case(n)) =>
                {
                    WorldPolicy::Unmanaged
                }
                _ => return None,
            };
            let factions = presence(r)?;
            if matches!(policy, WorldPolicy::Protected | WorldPolicy::Unmanaged)
                && !factions.is_empty()
            {
                return None;
            }
            out.worlds.push(WorldInfo {
                id,
                editor,
                policy,
                factions,
            });
        }
        if mojave != 1 {
            return None;
        }
        let mut hubs = [false; TOWNS.len()];
        let mut sites = 0;
        for _ in &atlas.nodes {
            let (kind, hub, actors) = (r.u8()?, r.u8()?, r.u16()?);
            let kind = match (kind, hub) {
                (0, 255) => SiteKind::Transit,
                (1, 255) => SiteKind::Market,
                (2, 255) => SiteKind::Post,
                (3, h)
                    if (h as usize) < TOWNS.len()
                        && !std::mem::replace(&mut hubs[h as usize], true) =>
                {
                    SiteKind::Hub(h)
                }
                _ => return None,
            };
            sites += usize::from(kind != SiteKind::Transit);
            let factions = presence(r)?;
            if factions.iter().any(|&(_, count)| count > actors) {
                return None;
            }
            out.nodes.push(RegionalNode {
                kind,
                actors,
                factions,
            });
        }
        if sites > REGION_SITE_LIMIT {
            return None;
        }
        Some(out)
    }

    pub fn presence_report(&self, evidence: &Presence) -> String {
        if evidence.is_empty() {
            return "none verified".into();
        }
        evidence
            .iter()
            .filter_map(|&(f, n)| {
                self.factions
                    .get(f as usize)
                    .map(|f| format!("{} {n}", f.name))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}
