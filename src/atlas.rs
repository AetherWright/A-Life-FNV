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
#[derive(Default, Debug)]
pub struct Atlas {
    pub plugins: Vec<String>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub items: Vec<(u32, ItemKind)>,
    pub profiles: [Option<Profile>; LEGACY_ROADS],
    pub logistics: Vec<Logistics>,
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
impl Atlas {
    pub fn from_bake(bytes: &[u8]) -> Option<Self> {
        let (names, _) = crate::routes::plugin_table(bytes)?;
        Self::decode_with_plugins(crate::routes::atlas_data(bytes)?, &names)
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Self::decode_with_plugins(bytes, &["FalloutNV.esm"])
    }
    fn decode_with_plugins(bytes: &[u8], plugins: &[&str]) -> Option<Self> {
        let valid_id = |id| crate::routes::valid_baked_id(id, plugins.len());
        let mut r = Reader(bytes);
        let version = r.u8()?;
        if !matches!(version, 1 | 2) {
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
        let mut out = Self {
            plugins: plugins.iter().map(|n| (*n).to_owned()).collect(),
            ..Self::default()
        };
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
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..e {
            let (a, b, length) = (r.u16()?, r.u16()?, r.u32()?);
            if a as usize >= n || b as usize >= n || a >= b || length == 0 || !seen.insert((a, b)) {
                return None;
            }
            out.edges.push(Edge { a, b, length });
        }
        last = 0;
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
        if version == 2 {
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
            // Build adjacency once: scanning every edge for all next hops
            // costs too much guest fuel on a real map.
            let mut links = vec![Vec::new(); n];
            for e in &out.edges {
                let (a, b) = (e.a as usize, e.b as usize);
                if out.logistics[a].component != out.logistics[b].component {
                    return None;
                }
                links[a].push((b, e.length));
                links[b].push((a, e.length));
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
                            || !links[i].iter().any(|&(b, w)| {
                                b == j && next_distance.checked_add(w) == Some(route.distance)
                            })
                        {
                            return None;
                        }
                    }
                }
            }
        }
        r.0.is_empty().then_some(out)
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
    fn label(&self, id: u32) -> String {
        self.identity(id).map_or_else(
            || format!("invalid {id:08X}"),
            |(plugin, local)| format!("{plugin}:{local:06X}"),
        )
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
            format!(
                "Node {index} {} | marker {} | cell {} | type {} | {} links | {hub}{detail}{hop}",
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
