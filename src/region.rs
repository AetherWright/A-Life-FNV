//! Procedural regional freight and security, independent of WorldSim.
//! Validated baked edges and transient live holds reconcile the same duties.
use crate::{
    atlas::{Atlas, SiteKind, WorldPolicy},
    logistics::{count, set, Commodity, Goods, Ledger},
    map::TOWNS,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_STOCKS: usize = 192; // include dormant sites from previous bakes
const MAX_FREIGHT: usize = 16;
const MAX_PATROLS: usize = 8;
const LOAD: u16 = 12;
const SCAN: usize = 24;
const MAX_KEY: usize = 264;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub key: String,
    pub name: String,
    pub kind: SiteKind,
    size: u16,
    seed: u32,
    faction: Option<String>,
    faction_name: Option<String>,
    contested: bool,
}

fn stable_id(atlas: &Atlas, id: u32) -> Option<String> {
    let (plugin, local) = atlas.identity(id)?;
    Some(format!("{}:{local:06x}", plugin.to_ascii_lowercase()))
}
fn hash(key: &str) -> u32 {
    key.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    })
}
impl Site {
    fn hub(&self) -> Option<usize> {
        match self.kind {
            SiteKind::Hub(h) => Some(h as usize),
            _ => None,
        }
    }
    fn cap(&self, g: Commodity) -> u16 {
        g.depot_cap() * if self.hub().is_some() { 1 } else { self.size }
    }
    fn rate(&self, g: Commodity) -> i16 {
        // Model estimates, not actual ownership or vanilla vendor records.
        let supplies = match self.kind {
            SiteKind::Market => match g {
                Commodity::Water => self.seed.is_multiple_of(2),
                Commodity::CaravanLunch => !self.seed.is_multiple_of(2),
                Commodity::Stimpak | Commodity::RepairKit => self.seed.is_multiple_of(3),
                Commodity::Ammo9mm => self.seed.is_multiple_of(5),
                _ => false,
            },
            // An outpost is normally supplied externally.
            _ => false,
        };
        if supplies {
            2 * self.size as i16
        } else {
            -1
        }
    }
    fn seed_stock(&self, g: Commodity) -> u16 {
        if self.rate(g) > 0 {
            self.cap(g) * 3 / 4
        } else {
            self.cap(g) / 3
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    a: usize,
    b: usize,
    duration: u8,
    quarry: bool,
    outpost: bool,
    risk: u8,
    path: Vec<u16>,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Plan {
    pub sites: Vec<Site>,
    routes: Vec<Route>,
    indexes: BTreeMap<String, usize>,
    ncr: Option<String>,
    legion: Option<String>,
}
impl Plan {
    pub fn from_atlas(atlas: &Atlas, ncr: Option<u32>, legion: Option<u32>) -> Option<Self> {
        let region = atlas.region.as_ref()?;
        if !region
            .worlds
            .iter()
            .any(|w| w.policy == WorldPolicy::Mojave)
        {
            return None;
        }
        let ncr_key = ncr.and_then(|id| stable_id(atlas, id));
        let legion_key = legion.and_then(|id| stable_id(atlas, id));
        let mut slots = Vec::new();
        for (i, row) in region.nodes.iter().enumerate() {
            if row.kind == SiteKind::Transit {
                continue;
            }
            let n = atlas.nodes.get(i)?;
            let key = match row.kind {
                SiteKind::Hub(h) => format!("hub:{h}"),
                _ => stable_id(atlas, n.id)?,
            };
            // One explicit actor may be a quest NPC; need two sightings and
            // an unambiguous plurality before scheduling a virtual patrol.
            let max = row.factions.iter().map(|(_, n)| *n).max().unwrap_or(0);
            let mut strongest = row.factions.iter().filter(|(_, n)| *n == max);
            let f = strongest
                .next()
                .filter(|_| max >= 2 && strongest.next().is_none())
                .and_then(|(f, _)| region.factions.get(*f as usize));
            let political = |id: Option<u32>| {
                row.factions.iter().find_map(|&(f, count)| {
                    let item = region.factions.get(f as usize)?;
                    (Some(item.id) == id).then_some((item, count))
                })
            };
            let (ncr_evidence, legion_evidence) = (political(ncr), political(legion));
            let contested = ncr_evidence.is_some() && legion_evidence.is_some();
            let f = match (ncr_evidence, legion_evidence) {
                (Some((item, count)), None) | (None, Some((item, count))) if count >= 2 => {
                    Some(item)
                }
                _ => f,
            };
            let faction = f.and_then(|f| stable_id(atlas, f.id));
            let site = Site {
                seed: hash(&key),
                key,
                name: n.name.clone(),
                kind: row.kind,
                size: (1 + row.actors / 6 + atlas.logistics.get(i)?.evidence[2] / 2).clamp(1, 3),
                faction,
                faction_name: f.map(|f| f.name.clone()),
                contested,
            };
            slots.push((i, site));
        }
        slots.sort_by(|(_, a), (_, b)| a.key.cmp(&b.key));
        let mut by_node = vec![None; atlas.nodes.len()];
        let mut out = Self {
            ncr: ncr_key,
            legion: legion_key,
            ..Self::default()
        };
        for (i, s) in slots {
            let j = out.sites.len();
            if out.indexes.insert(s.key.clone(), j).is_some() {
                return None;
            }
            by_node[i] = Some(j);
            out.sites.push(s);
        }
        for link in &region.links {
            let (a, b) = (by_node[link.a as usize]?, by_node[link.b as usize]?);
            let cuts = link
                .path
                .iter()
                .filter(|&&i| atlas.logistics[i as usize].cut)
                .count();
            out.routes.push(Route {
                a: a.min(b),
                b: a.max(b),
                duration: link.length.div_ceil(2048).clamp(1, 59) as u8,
                quarry: link.quarry,
                outpost: link
                    .path
                    .iter()
                    .any(|&i| region.nodes[i as usize].kind == SiteKind::Hub(2)),
                path: if a < b {
                    link.path.clone()
                } else {
                    link.path.iter().rev().copied().collect()
                },
                risk: (cuts.min(3) as u8
                    + u8::from(out.sites[a].contested || out.sites[b].contested) * 2)
                    .min(5),
            });
        }
        out.routes.sort_by_key(|r| (r.a, r.b));
        Some(out)
    }
    fn route(&self, a: &str, b: &str) -> Option<&Route> {
        let (a, b) = (*self.indexes.get(a)?, *self.indexes.get(b)?);
        self.routes
            .binary_search_by_key(&(a.min(b), a.max(b)), |r| (r.a, r.b))
            .ok()
            .map(|i| &self.routes[i])
    }
    fn site(&self, key: &str) -> Option<&Site> {
        self.indexes.get(key).map(|&i| &self.sites[i])
    }
    fn opposing(&self, a: &Site, b: &Site) -> bool {
        match (&self.ncr, &self.legion, &a.faction, &b.faction) {
            (Some(n), Some(l), Some(x), Some(y)) => (x == n && y == l) || (x == l && y == n),
            _ => false,
        }
    }
    fn open(&self, r: &Route, quarry: bool, outpost: bool) -> bool {
        (!r.quarry || quarry) && (!outpost || !r.outpost)
    }
}

/// Identity stable for the lifetime of a duty; no vector index or engine
/// handle is persisted. A live duty is temporarily held by the guest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DutyKey {
    pub from: String,
    pub to: String,
    pub freight: bool,
}
#[derive(Clone, Debug)]
pub struct Duty {
    pub key: DutyKey,
    pub faction: Option<String>,
    pub title: String,
    pub path: Vec<u16>,
    pub phase: f32,
    pub size: usize,
}
impl Duty {
    pub fn line(&self, atlas: &Atlas) -> Option<crate::routes::Trail> {
        let mut points = Vec::new();
        for pair in self.path.windows(2) {
            let trail = atlas
                .paths
                .get(&(pair[0].min(pair[1]), pair[0].max(pair[1])))?
                .trail()?;
            let (a, b) = if pair[0] < pair[1] {
                (0., trail.length())
            } else {
                (trail.length(), 0.)
            };
            let segment = trail.section(a, b);
            let skip = usize::from(!points.is_empty());
            points.extend(segment.into_iter().skip(skip));
        }
        crate::routes::Trail::new(points)
    }
    /// Cheap projection without allocating a concatenated polyline for
    /// every offscreen duty. Only candidates near the player get a line.
    pub fn position(&self, atlas: &Atlas) -> Option<[f32; 3]> {
        let mut edges = Vec::new();
        for p in self.path.windows(2) {
            let geometry = atlas.paths.get(&(p[0].min(p[1]), p[0].max(p[1])))?;
            edges.push((geometry, p[0] > p[1]));
        }
        let phase = if self.key.freight {
            self.phase
        } else {
            1. - (1. - 2. * self.phase).abs()
        };
        let mut remain = edges.iter().map(|(g, _)| g.length as f32).sum::<f32>() * phase;
        for (i, (g, reverse)) in edges.iter().enumerate() {
            if remain <= g.length as f32 || i + 1 == edges.len() {
                let t = g.trail()?;
                let d = (remain / g.length as f32).clamp(0., 1.) * t.length();
                return Some(t.at(if *reverse { t.length() - d } else { d }));
            }
            remain -= g.length as f32;
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Shipment {
    from: String,
    to: String,
    remaining: u8,
    #[serde(default)]
    duration: u8,
    goods: Goods,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Patrol {
    from: String,
    to: String,
    faction: String,
    remaining: u8,
    #[serde(default)]
    duration: u8,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Statistics {
    pub produced: u64,
    pub consumed: u64,
    pub loaded: u64,
    pub delivered: u64,
    pub patrols: u64,
    #[serde(default)]
    pub lost: u64,
    #[serde(default)]
    pub patrol_losses: u64,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct State {
    stocks: BTreeMap<String, Goods>,
    catalog: BTreeSet<Commodity>,
    freight: Vec<Shipment>,
    patrols: Vec<Patrol>,
    scan: u16,
    #[serde(skip)]
    held: Option<DutyKey>,
    pub stats: Statistics,
}
impl State {
    pub fn empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn valid(&self) -> bool {
        let key = |s: &str| !s.is_empty() && s.len() <= MAX_KEY && !s.contains('\0');
        let goods = |g: &Goods| {
            g.iter()
                .all(|(k, &v)| v > 0 && self.catalog.contains(k) && v <= 3 * k.depot_cap())
        };
        self.stocks.len() <= MAX_STOCKS
            && self.freight.len() <= MAX_FREIGHT
            && self.patrols.len() <= MAX_PATROLS
            && self.scan < 384
            && self
                .stocks
                .iter()
                .all(|(k, g)| key(k) && !k.starts_with("hub:") && goods(g))
            && self.freight.iter().all(|f| {
                key(&f.from)
                    && key(&f.to)
                    && f.from != f.to
                    && f.remaining <= 64
                    && f.duration <= 64
                    && (f.duration == 0 || f.remaining <= f.duration)
                    && !f.goods.is_empty()
                    && goods(&f.goods)
                    && f.goods.values().map(|&n| u32::from(n)).sum::<u32>() <= u32::from(LOAD)
            })
            && self.patrols.iter().all(|p| {
                key(&p.from)
                    && key(&p.to)
                    && key(&p.faction)
                    && p.from != p.to
                    && (1..=128).contains(&p.remaining)
                    && p.duration <= 128
                    && (p.duration == 0 || p.remaining <= p.duration)
            })
    }
    pub fn configure(&mut self, plan: &Plan, ledger: &Ledger) {
        // Re-baking preserves stocks by stable local identity; no automatic
        // deletion of orphaned stocks or teleportation of in-flight cargo.
        let new = ledger
            .catalog
            .keys()
            .filter(|g| !self.catalog.contains(g))
            .copied()
            .collect::<Vec<_>>();
        for s in &plan.sites {
            if s.hub().is_some() {
                continue;
            }
            if let Some(goods) = self.stocks.get_mut(&s.key) {
                for &g in &new {
                    set(goods, g, s.seed_stock(g));
                }
            } else if self.stocks.len() < MAX_STOCKS {
                self.stocks.insert(
                    s.key.clone(),
                    ledger
                        .catalog
                        .keys()
                        .map(|&g| (g, s.seed_stock(g)))
                        .collect(),
                );
            }
        }
        self.catalog.extend(ledger.catalog.keys().copied());
    }
    fn store<'a>(&'a self, s: &Site, ledger: &'a Ledger) -> Option<&'a Goods> {
        if let Some(h) = s.hub() {
            ledger.depots.get(h)
        } else {
            self.stocks.get(&s.key)
        }
    }
    fn quantity(&self, s: &Site, ledger: &Ledger, g: Commodity) -> u16 {
        self.store(s, ledger).map_or(0, |stock| count(stock, g))
    }
    fn change(
        &mut self,
        s: &Site,
        ledger: &mut Ledger,
        water: &mut [u8; TOWNS.len()],
        g: Commodity,
        delta: i16,
    ) -> u16 {
        let Some(goods) = (if let Some(h) = s.hub() {
            ledger.depots.get_mut(h)
        } else {
            self.stocks.get_mut(&s.key)
        }) else {
            return 0;
        };
        let before = count(goods, g);
        // A new bake may shrink a site. Do not discard old excess; it can
        // be exported or consumed before accepting another delivery.
        let after = if delta > 0 {
            before + (delta as u16).min(s.cap(g).saturating_sub(before))
        } else {
            before.saturating_sub(delta.unsigned_abs())
        };
        set(goods, g, after);
        if let Some(h) = s.hub() {
            if g == Commodity::Water {
                water[h] = after as u8;
            }
        }
        before.abs_diff(after)
    }
    fn can_trade(&self, p: &Plan, r: &Route) -> bool {
        let (a, b) = (&p.sites[r.a], &p.sites[r.b]);
        // Do not invent trade between incompatible military camps. Civilian
        // trade stays possible; generic faction labels imply no hostility.
        (a.hub().is_none() || b.hub().is_none())
            && !p.opposing(a, b)
            && !a.contested
            && !b.contested
    }
    fn active_link(&self, p: &Plan, from: &str, to: &str, quarry: bool, outpost: bool) -> bool {
        p.route(from, to)
            .is_some_and(|r| p.open(r, quarry, outpost))
    }
    pub fn step(
        &mut self,
        t: u64,
        plan: &Plan,
        ledger: &mut Ledger,
        water: &mut [u8; TOWNS.len()],
        quarry: bool,
        outpost: bool,
    ) {
        if plan.sites.is_empty() {
            return;
        }
        // Movement occurs in ten-minute steps. Absent route or closed gate
        // holds the physical manifest until a verified route is available.
        for i in (0..self.freight.len()).rev() {
            let f = &self.freight[i];
            if self
                .held
                .as_ref()
                .is_some_and(|k| k.freight && k.from == f.from && k.to == f.to)
            {
                continue;
            }
            if !plan
                .route(&f.from, &f.to)
                .is_some_and(|r| plan.open(r, quarry, outpost) && self.can_trade(plan, r))
            {
                continue;
            }
            if f.remaining > 0 {
                self.freight[i].remaining -= 1;
            }
            if self.freight[i].remaining != 0 {
                continue;
            }
            let Some(to) = plan.site(&self.freight[i].to) else {
                continue;
            };
            let lot = self.freight[i].goods.clone();
            for (g, n) in lot {
                // A verified catalog can lose entries only on explicit
                // future migrations; never issue a now-unsupported good.
                if !ledger.catalog.contains_key(&g) {
                    continue;
                }
                let moved = self.change(to, ledger, water, g, n as i16);
                self.stats.delivered = self.stats.delivered.saturating_add(moved.into());
                set(&mut self.freight[i].goods, g, n - moved);
            }
            if self.freight[i].goods.is_empty() {
                self.freight.remove(i);
            }
        }
        for i in (0..self.patrols.len()).rev() {
            let p = &self.patrols[i];
            if self
                .held
                .as_ref()
                .is_some_and(|k| !k.freight && k.from == p.from && k.to == p.to)
            {
                continue;
            }
            if self.active_link(plan, &p.from, &p.to, quarry, outpost)
                && plan
                    .site(&p.from)
                    .zip(plan.site(&p.to))
                    .is_some_and(|(a, b)| {
                        a.kind == SiteKind::Post
                            && !a.contested
                            && !b.contested
                            && a.faction.as_ref() == Some(&p.faction)
                            && b.faction.as_ref().is_none_or(|f| f == &p.faction)
                    })
            {
                self.patrols[i].remaining -= 1;
                if self.patrols[i].remaining == 0 {
                    self.patrols.remove(i);
                    self.stats.patrols = self.stats.patrols.saturating_add(1);
                }
            }
        }
        if !t.is_multiple_of(6) {
            return;
        }
        let supported = ledger.catalog.keys().copied().collect::<Vec<_>>();
        for s in &plan.sites {
            if s.hub().is_some() {
                continue;
            }
            // Resolve this depot once, rather than searching the string-keyed
            // tree twice per commodity. Zero quantities still remain absent.
            let Some(goods) = self.stocks.get_mut(&s.key) else {
                continue;
            };
            for &g in &supported {
                let rate = s.rate(g);
                let before = count(goods, g);
                let after = if rate > 0 {
                    before + (rate as u16).min(s.cap(g).saturating_sub(before))
                } else {
                    before.saturating_sub(rate.unsigned_abs())
                };
                if before != after {
                    set(goods, g, after);
                }
                let n = before.abs_diff(after);
                let total = if rate > 0 {
                    &mut self.stats.produced
                } else {
                    &mut self.stats.consumed
                };
                *total = total.saturating_add(n.into());
            }
        }
        if plan.routes.is_empty() {
            return;
        }
        let start = self.scan as usize % plan.routes.len();
        let window =
            (0..SCAN.min(plan.routes.len())).map(|i| &plan.routes[(start + i) % plan.routes.len()]);
        self.scan = ((start + SCAN.min(plan.routes.len())) % plan.routes.len()) as u16;
        // Resolve shipment destinations once and accumulate manifests in a
        // transient dense table, not a string scan for every candidate good.
        let mut incoming = vec![[0u16; 7]; plan.sites.len()];
        for f in &self.freight {
            if let Some(&i) = plan.indexes.get(&f.to) {
                for (&g, &q) in &f.goods {
                    incoming[i][g as usize] = incoming[i][g as usize].saturating_add(q);
                }
            }
        }
        // One bounded search per hour. Most stock requests don't need a
        // host call, a Dijkstra or a live WorldSim resource.
        let mut best: Option<(u32, usize, usize, Goods, u8)> = None;
        for r in window.clone() {
            if !plan.open(r, quarry, outpost)
                || !self.can_trade(plan, r)
                || self.freight.len() >= MAX_FREIGHT
            {
                continue;
            }
            let (a, b) = (&plan.sites[r.a], &plan.sites[r.b]);
            if self
                .freight
                .iter()
                .any(|f| (f.from == a.key && f.to == b.key) || (f.from == b.key && f.to == a.key))
            {
                continue;
            }
            for (from, to) in [(r.a, r.b), (r.b, r.a)] {
                let (a, b) = (&plan.sites[from], &plan.sites[to]);
                let (Some(src), Some(dst)) = (self.store(a, ledger), self.store(b, ledger)) else {
                    continue;
                };
                let mut lot = Goods::new();
                let mut left = LOAD;
                let mut score = 0u32;
                for &g in &supported {
                    let available = count(src, g).saturating_sub(a.cap(g) / 2);
                    let need = (b.cap(g) * 3 / 4)
                        .saturating_sub(count(dst, g))
                        .saturating_sub(incoming[to][g as usize]);
                    let q = left.min(available).min(need);
                    if q > 0 {
                        left -= q;
                        lot.insert(g, q);
                        score += u32::from(q) * 100 / u32::from(b.cap(g)).max(1);
                    }
                }
                if lot.is_empty() {
                    continue;
                }
                let escorted = self.patrols.iter().any(|p| {
                    (p.from == a.key && p.to == b.key) || (p.from == b.key && p.to == a.key)
                });
                let duration = r.duration + if escorted { 0 } else { r.risk };
                let score = score * 64 / (u32::from(duration) + 4)
                    + u32::from(a.faction.is_some() && a.faction == b.faction);
                if best.as_ref().is_none_or(|x| score > x.0) {
                    best = Some((score, from, to, lot, duration));
                }
            }
        }
        if let Some((_, from, to, lot, duration)) = best {
            let (a, b) = (&plan.sites[from], &plan.sites[to]);
            for (&g, &q) in &lot {
                self.change(a, ledger, water, g, -(q as i16));
                self.stats.loaded = self.stats.loaded.saturating_add(q.into());
            }
            self.freight.push(Shipment {
                from: a.key.clone(),
                to: b.key.clone(),
                remaining: duration,
                duration,
                goods: lot,
            });
        }
        // Procedural regional patrols are virtual duties, not extra native
        // actor spawns or invented faction war. A local post needs evidence,
        // supplies and a compatible route; no faction spreads into DLC yet.
        if self.patrols.len() >= MAX_PATROLS {
            return;
        }
        for r in window {
            if !plan.open(r, quarry, outpost) {
                continue;
            }
            for (a, b) in [(r.a, r.b), (r.b, r.a)] {
                let (a, b) = (&plan.sites[a], &plan.sites[b]);
                let Some(faction) = &a.faction else {
                    continue;
                };
                if a.kind != SiteKind::Post
                    || a.contested
                    || b.contested
                    || plan.opposing(a, b)
                    || b.faction.as_ref().is_some_and(|f| f != faction)
                    || self
                        .patrols
                        .iter()
                        .any(|p| p.from == a.key || (p.from == b.key && p.to == a.key))
                    || self.quantity(a, ledger, Commodity::Water) < 2
                {
                    continue;
                }
                let used = self.change(a, ledger, water, Commodity::Water, -1);
                self.stats.consumed = self.stats.consumed.saturating_add(used.into());
                self.patrols.push(Patrol {
                    from: a.key.clone(),
                    to: b.key.clone(),
                    faction: faction.clone(),
                    remaining: r.duration * 2,
                    duration: r.duration * 2,
                });
                return;
            }
        }
    }
    pub fn duties(&self, plan: &Plan, quarry: bool, outpost: bool) -> Vec<Duty> {
        let mut out = Vec::new();
        let mut make = |key: DutyKey, faction: Option<String>, remaining: u8, duration: u8| {
            let Some(r) = plan.route(&key.from, &key.to) else {
                return;
            };
            if !plan.open(r, quarry, outpost) || (key.freight && !self.can_trade(plan, r)) {
                return;
            }
            let (Some(a), Some(b)) = (plan.site(&key.from), plan.site(&key.to)) else {
                return;
            };
            if !key.freight
                && (a.contested
                    || b.contested
                    || a.faction != faction
                    || b.faction
                        .as_ref()
                        .is_some_and(|f| Some(f) != faction.as_ref()))
            {
                return;
            }
            let duration = if duration == 0 {
                if key.freight {
                    r.duration + r.risk
                } else {
                    2 * r.duration
                }
            } else {
                duration
            };
            let phase = 1. - f32::from(remaining.min(duration)) / f32::from(duration.max(1));
            let path = if plan.indexes[&key.from] == r.a {
                r.path.clone()
            } else {
                r.path.iter().rev().copied().collect()
            };
            if path.len() < 2 {
                return;
            }
            let title = format!(
                "{} {} -> {}",
                if key.freight {
                    "Regional freight"
                } else {
                    "Regional patrol"
                },
                a.name,
                b.name
            );
            let size = if key.freight {
                (2 + a.size as usize).min(5)
            } else {
                (1 + a.size as usize).clamp(2, 4)
            };
            out.push(Duty {
                key,
                faction,
                title,
                path,
                phase,
                size,
            });
        };
        for f in &self.freight {
            if f.remaining == 0 {
                continue;
            }
            let faction = plan.site(&f.from).and_then(|s| s.faction.clone());
            make(
                DutyKey {
                    from: f.from.clone(),
                    to: f.to.clone(),
                    freight: true,
                },
                faction,
                f.remaining,
                f.duration,
            );
        }
        for p in &self.patrols {
            make(
                DutyKey {
                    from: p.from.clone(),
                    to: p.to.clone(),
                    freight: false,
                },
                Some(p.faction.clone()),
                p.remaining,
                p.duration,
            );
        }
        out
    }
    pub fn hold(&mut self, key: DutyKey) {
        self.held = Some(key);
    }
    pub fn cargo(&self, key: &DutyKey) -> Option<&Goods> {
        self.freight
            .iter()
            .find(|f| key.freight && key.from == f.from && key.to == f.to)
            .map(|f| &f.goods)
    }
    pub fn reduce(&mut self, key: &DutyKey, g: Commodity, removed: u16) {
        if let Some(f) = self
            .freight
            .iter_mut()
            .find(|f| key.freight && key.from == f.from && key.to == f.to)
        {
            let before = count(&f.goods, g);
            let lost = before.min(removed);
            set(&mut f.goods, g, before - lost);
            self.stats.lost = self.stats.lost.saturating_add(lost.into());
        }
    }
    /// Update progress conservatively from observed native movement. Only
    /// whole strategic ticks are committed; never advance on a failed bind.
    pub fn checkpoint(
        &mut self,
        plan: &Plan,
        key: &DutyKey,
        phase: f32,
        dead: bool,
        finished: bool,
    ) {
        let Some(r) = plan.route(&key.from, &key.to) else {
            self.held = None;
            return;
        };
        if key.freight {
            if let Some(i) = self
                .freight
                .iter()
                .position(|f| key.from == f.from && key.to == f.to)
            {
                let f = &mut self.freight[i];
                if dead || f.goods.is_empty() {
                    self.stats.lost = self
                        .stats
                        .lost
                        .saturating_add(f.goods.values().map(|&n| u64::from(n)).sum::<u64>());
                    self.freight.remove(i);
                } else {
                    if f.duration == 0 {
                        f.duration = (r.duration + r.risk).max(f.remaining);
                    }
                    let remaining =
                        (f32::from(f.duration) * (1. - phase.clamp(0., 1.))).ceil() as u8;
                    f.remaining = f.remaining.min(remaining);
                }
            }
        } else if let Some(i) = self
            .patrols
            .iter()
            .position(|p| key.from == p.from && key.to == p.to)
        {
            let p = &mut self.patrols[i];
            if dead {
                self.patrols.remove(i);
                self.stats.patrol_losses = self.stats.patrol_losses.saturating_add(1);
            } else {
                if p.duration == 0 {
                    p.duration = (r.duration * 2).max(p.remaining);
                }
                let remaining = (f32::from(p.duration) * (1. - phase.clamp(0., 1.))).ceil() as u8;
                if remaining == 0 && finished {
                    self.patrols.remove(i);
                    self.stats.patrols = self.stats.patrols.saturating_add(1);
                } else {
                    p.remaining = p.remaining.min(remaining.max(1));
                }
            }
        }
    }
    pub fn delivery_capacity(
        &self,
        plan: &Plan,
        key: &DutyKey,
        ledger: &Ledger,
        quarry: bool,
        outpost: bool,
    ) -> Goods {
        if !plan
            .route(&key.from, &key.to)
            .is_some_and(|r| plan.open(r, quarry, outpost) && self.can_trade(plan, r))
        {
            return Goods::new();
        }
        let Some(site) = plan.site(&key.to) else {
            return Goods::new();
        };
        if self.store(site, ledger).is_none() {
            return Goods::new();
        }
        self.cargo(key).map_or_else(Goods::new, |goods| {
            goods
                .iter()
                .filter_map(|(&g, &n)| {
                    let q = n.min(site.cap(g).saturating_sub(self.quantity(site, ledger, g)));
                    (q > 0).then_some((g, q))
                })
                .collect()
        })
    }
    /// Called only after the guest has physically removed the consignment
    /// from the carrier. Never credit extra items or more than free capacity.
    pub fn deliver_live(
        &mut self,
        plan: &Plan,
        key: &DutyKey,
        ledger: &mut Ledger,
        water: &mut [u8; TOWNS.len()],
        removed: &Goods,
    ) {
        let Some(i) = self
            .freight
            .iter()
            .position(|f| key.freight && key.from == f.from && key.to == f.to)
        else {
            return;
        };
        let Some(to) = plan.site(&key.to) else {
            return;
        };
        for (&g, &qty) in removed {
            let cargo = count(&self.freight[i].goods, g);
            let moved = self.change(to, ledger, water, g, qty.min(cargo) as i16);
            set(&mut self.freight[i].goods, g, cargo - moved);
            self.stats.delivered = self.stats.delivered.saturating_add(moved.into());
        }
        if self.freight[i].goods.is_empty() {
            self.freight.remove(i);
        }
    }
    pub fn has_duty(&self, key: &DutyKey) -> bool {
        if key.freight {
            self.freight
                .iter()
                .any(|f| f.from == key.from && f.to == key.to)
        } else {
            self.patrols
                .iter()
                .any(|p| p.from == key.from && p.to == key.to)
        }
    }
    pub fn release(&mut self) {
        self.held = None;
    }

    pub fn report(
        &self,
        plan: &Plan,
        ledger: &Ledger,
        enabled: bool,
        index: Option<usize>,
    ) -> String {
        if let Some(i) = index {
            let Some(s) = plan.sites.get(i) else {
                return format!(
                    "Choose regional site 0-{}",
                    plan.sites.len().saturating_sub(1)
                );
            };
            let goods = self
                .store(s, ledger)
                .map_or_else(|| "unavailable".into(), crate::logistics::report);
            let links = plan.routes.iter().filter(|r| r.a == i || r.b == i).count();
            return format!(
                "Site {i} {} | {:?} | size {} | faction evidence {}{} | {} regional routes | {}",
                s.name,
                s.kind,
                s.size,
                s.faction_name.as_deref().unwrap_or("no dominant faction"),
                if s.contested { " (contested)" } else { "" },
                links,
                goods
            );
        }
        let dormant = self
            .stocks
            .keys()
            .filter(|k| !plan.indexes.contains_key(*k))
            .count();
        format!("Regional {} | {} sites / {} routes | freight {}/{} | patrols {}/{} | delivered {} loaded {} made {} used {} | patrols completed {} | dormant depots {} | freight lost {} patrol losses {}",
            if enabled{"on"}else{"paused"},plan.sites.len(),plan.routes.len(),self.freight.len(),MAX_FREIGHT,self.patrols.len(),MAX_PATROLS,
            self.stats.delivered,self.stats.loaded,self.stats.produced,self.stats.consumed,self.stats.patrols,dormant,self.stats.lost,self.stats.patrol_losses)
    }
    pub fn traffic_report(&self, plan: &Plan, index: Option<usize>) -> String {
        let name = |key: &str| {
            plan.site(key)
                .map_or_else(|| key.to_owned(), |s| s.name.clone())
        };
        if let Some(i) = index {
            if let Some(f) = self.freight.get(i) {
                return format!(
                    "Freight {i} {} -> {} | {} steps | {}",
                    name(&f.from),
                    name(&f.to),
                    f.remaining,
                    crate::logistics::report(&f.goods)
                );
            }
            if let Some(p) = i
                .checked_sub(self.freight.len())
                .and_then(|i| self.patrols.get(i))
            {
                return format!(
                    "Patrol {i} {} -> {} and back | {} steps | {}",
                    name(&p.from),
                    name(&p.to),
                    p.remaining,
                    p.faction
                );
            }
            return "No such regional duty".into();
        }
        let stale = self
            .freight
            .iter()
            .filter(|f| plan.route(&f.from, &f.to).is_none())
            .count()
            + self
                .patrols
                .iter()
                .filter(|p| plan.route(&p.from, &p.to).is_none())
                .count();
        format!("{} virtual regional freight + {} patrol duties | {stale} held by changed topology | use ALife_RegionalTraffic <index>",self.freight.len(),self.patrols.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::World;

    fn site(key: &str, kind: SiteKind, faction: Option<&str>) -> Site {
        Site {
            key: key.into(),
            name: key.into(),
            kind,
            size: 1,
            seed: 0,
            faction: faction.map(str::to_owned),
            faction_name: faction.map(str::to_owned),
            contested: false,
        }
    }
    fn plan() -> Plan {
        let sites = vec![
            site("base.esm:000001", SiteKind::Market, None),
            site("base.esm:000002", SiteKind::Post, Some("base.esm:000009")),
            site("hub:2", SiteKind::Hub(2), None),
        ];
        let indexes = sites
            .iter()
            .enumerate()
            .map(|(i, s)| (s.key.clone(), i))
            .collect();
        Plan {
            sites,
            indexes,
            routes: vec![
                Route {
                    a: 0,
                    b: 1,
                    duration: 3,
                    quarry: false,
                    outpost: false,
                    risk: 2,
                    path: vec![],
                },
                Route {
                    a: 1,
                    b: 2,
                    duration: 4,
                    quarry: true,
                    outpost: true,
                    risk: 1,
                    path: vec![],
                },
            ],
            ..Plan::default()
        }
    }
    fn total(s: &State, l: &Ledger) -> u64 {
        s.stocks
            .values()
            .chain(l.depots.iter())
            .chain(s.freight.iter().map(|f| &f.goods))
            .flat_map(|g| g.values().map(|&n| u64::from(n)))
            .sum()
    }

    #[test]
    fn embodied_duty_holds_without_duplicate_delivery_and_loss_is_accounted() {
        let mut w = World::new(0);
        let p = plan();
        let mut s = State::default();
        s.configure(&p, &w.ledger);
        let a = &p.sites[1];
        let b = &p.sites[2];
        s.change(a, &mut w.ledger, &mut w.stock, Commodity::Water, -5);
        s.freight.push(Shipment {
            from: a.key.clone(),
            to: b.key.clone(),
            remaining: 3,
            duration: 3,
            goods: [(Commodity::Water, 5)].into(),
        });
        let key = DutyKey {
            from: a.key.clone(),
            to: b.key.clone(),
            freight: true,
        };
        s.hold(key.clone());
        let before = total(&s, &w.ledger);
        s.step(1, &p, &mut w.ledger, &mut w.stock, true, false);
        assert_eq!(s.freight[0].remaining, 3);
        s.reduce(&key, Commodity::Water, 2);
        s.checkpoint(&p, &key, 0.5, false, false);
        assert_eq!(s.freight[0].remaining, 2);
        let saved = serde_json::to_vec(&s).unwrap();
        let restored: State = serde_json::from_slice(&saved).unwrap();
        assert!(restored.held.is_none() && restored.valid());
        assert_eq!(restored.freight[0].goods[&Commodity::Water], 3);
        assert_eq!(total(&s, &w.ledger) + s.stats.lost, before);
        s.checkpoint(&p, &key, 1., false, true);
        s.release();
        s.step(2, &p, &mut w.ledger, &mut w.stock, true, false);
        assert!(!s.has_duty(&key));
        assert_eq!(s.stats.delivered, 3);
        assert_eq!(total(&s, &w.ledger) + s.stats.lost, before);
    }

    #[test]
    fn freight_moves_actual_stock_and_bounded_patrols_use_supplies() {
        let mut w = World::new(0);
        w.ledger.configure(
            &[
                (Commodity::Stimpak, 0x15169),
                (Commodity::CaravanLunch, 0x13d531),
            ]
            .into(),
        );
        let mut state = State::default();
        let p = plan();
        state.configure(&p, &w.ledger);
        let initial = total(&state, &w.ledger);
        for t in 1..=1440 {
            state.step(t, &p, &mut w.ledger, &mut w.stock, true, false);
            assert!(state.valid());
            assert_eq!(
                initial + state.stats.produced,
                total(&state, &w.ledger) + state.stats.consumed
            );
            assert_eq!(
                count(&w.ledger.depots[2], Commodity::Water),
                u16::from(w.stock[2])
            );
        }
        assert!(
            state.stats.loaded > 0 && state.stats.delivered > 0 && state.stats.patrols > 0,
            "delivered {}",
            state.stats.delivered
        );
        assert_eq!(
            state.stats.loaded - state.stats.delivered,
            state
                .freight
                .iter()
                .flat_map(|f| f.goods.values())
                .map(|&q| u64::from(q))
                .sum::<u64>()
        );
        let bytes = serde_json::to_vec(&state).unwrap();
        assert_eq!(serde_json::from_slice::<State>(&bytes).unwrap(), state);
    }

    #[test]
    fn deleted_route_and_quest_gate_hold_cargo_without_duplication() {
        let mut w = World::new(0);
        let mut s = State::default();
        let mut p = plan();
        s.configure(&p, &w.ledger);
        let a = &p.sites[1];
        let b = &p.sites[2];
        s.change(a, &mut w.ledger, &mut w.stock, Commodity::Water, -3);
        s.freight.push(Shipment {
            from: a.key.clone(),
            to: b.key.clone(),
            remaining: 2,
            duration: 2,
            goods: [(Commodity::Water, 3)].into(),
        });
        let before = s.freight.clone();
        s.step(1, &p, &mut w.ledger, &mut w.stock, false, false);
        s.step(2, &p, &mut w.ledger, &mut w.stock, true, true);
        assert_eq!(s.freight, before);
        let route = p.routes.pop().unwrap();
        s.step(3, &p, &mut w.ledger, &mut w.stock, true, false);
        assert_eq!(s.freight, before);
        p.routes.push(route);
        let initial = w.stock[2];
        s.step(4, &p, &mut w.ledger, &mut w.stock, true, false);
        s.step(5, &p, &mut w.ledger, &mut w.stock, true, false);
        assert!(s.freight.is_empty());
        assert_eq!(w.stock[2], initial + 3);
    }

    #[test]
    fn region_reconfiguration_retains_dormant_depots_and_atomic_save() {
        let mut w = World::new(0);
        let p = plan();
        w.configure_region(Some(p.clone()), true);
        for t in 1..=50 {
            w.advance_with_held(t, u16::MAX);
        }
        let old = w.regional.clone();
        let data = w.snapshot();
        let mut restored = World::restore(&data).unwrap();
        restored.configure_region(Some(p.clone()), true);
        assert_eq!(restored.snapshot(), data);
        let mut changed = p;
        changed.routes.clear();
        changed.sites.remove(0);
        changed.indexes = changed
            .sites
            .iter()
            .enumerate()
            .map(|(i, s)| (s.key.clone(), i))
            .collect();
        restored.configure_region(Some(changed), true);
        assert_eq!(restored.regional, old);
        restored.regional_enabled(false);
        restored.advance_with_held(62, u16::MAX);
        assert_eq!(restored.regional, old);
        assert!(old.valid());
    }

    #[test]
    fn opposing_explicit_factions_do_not_dispatch_together() {
        let mut p = plan();
        p.ncr = Some("ncr".into());
        p.legion = Some("legion".into());
        p.sites[0].faction = p.ncr.clone();
        p.sites[1].faction = p.legion.clone();
        p.routes.truncate(1);
        let mut w = World::new(0);
        let mut s = State::default();
        s.configure(&p, &w.ledger);
        for t in 1..=144 {
            s.step(t, &p, &mut w.ledger, &mut w.stock, true, false);
        }
        assert!(s.freight.is_empty() && s.patrols.is_empty());
    }
}
