//! Deterministic strategic simulation. Only the Wasm adapter calls NVForever.
pub mod atlas;
pub mod logistics;
pub mod map;
use logistics::{Catalog, Commodity, Goods, Ledger, SUPPLEMENTAL};
pub mod region;
pub mod routes;
use std::sync::Arc;
pub mod trade;
pub mod warehouse;
pub use map::Formation;
use map::{center, live_slot, LEGACY_ROADS, LEGACY_TOWNS, PARTY_COUNT, ROADS, TOWNS};
use serde::{Deserialize, Serialize};

#[cfg(target_arch = "wasm32")]
mod guest;

pub const STEPS_PER_DAY: u64 = 144;
pub const MAX_STEPS: u64 = 12;
const CAP: u8 = 40;
const RETAIL_TOWNS: [usize; 4] = [0, 1, 2, 4];
const DROP_LIMIT: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Retail {
    enabled: bool,
    // Delivery eligibility, not a second pool of goods. Only a successful
    // shop write can withdraw from the town, and the claim is used once.
    due: [u8; 4],
    sent: [u64; 4],
}
/// Stable procedural slot sizes, reconstructed from identity on old saves.
/// Neither base forms nor gameplay RNG are required to reproduce the roster.
pub fn party_size(id: usize) -> usize {
    if cfg!(feature = "debug-proxies") {
        return 2;
    }
    match Formation::of(id) {
        Formation::NcrSupply if id == 1 => 5,
        Formation::NcrSupply => 6,
        Formation::PatrolRanger => 3,
        Formation::VeteranRanger => 4,
        _ => 2 + ((id / 2 + id / 6) % 3),
    }
}
pub fn cargo_capacity(id: usize) -> u8 {
    if id < 6 {
        // Reinforcements are security, not extra freight. Preserve legacy cargo balances.
        (if cfg!(feature = "debug-proxies") {
            2
        } else {
            2 + ((id / 2 + id / 6) % 3)
        } * 3) as u8
    } else {
        0
    }
}
// Keep local supplies in town. Only the surplus can be loaded for export.
const RESERVE: u8 = 16;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Role {
    Caravan,
    Patrol,
    Raider,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Party {
    role: Role,
    road: usize,
    reverse: bool,
    progress: u8,
    cargo: u8,
    cooldown: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    duration: u8,
}
fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl Party {
    fn new(role: Role, road: usize, reverse: bool, cargo: u8) -> Self {
        Self {
            role,
            road,
            reverse,
            progress: 0,
            cargo,
            cooldown: 0,
            duration: 0,
        }
    }
    pub fn duration(&self) -> u8 {
        if self.duration == 0 {
            ROADS[self.road].2
        } else {
            self.duration
        }
    }
    pub fn role(&self) -> Role {
        self.role
    }
    pub fn cargo(&self) -> u8 {
        self.cargo
    }
    pub fn endpoints(&self) -> (usize, usize) {
        let (a, b, _) = ROADS[self.road];
        if self.reverse {
            (b, a)
        } else {
            (a, b)
        }
    }
    fn offset(&self) -> u8 {
        if self.reverse {
            self.duration() - self.progress
        } else {
            self.progress
        }
    }
    pub fn heading(&self) -> [f32; 2] {
        let (from, to) = self.endpoints();
        let [ax, ay] = center(from);
        let [bx, by] = center(to);
        let len = (bx - ax).hypot(by - ay);
        if len > 0. {
            [(bx - ax) / len, (by - ay) / len]
        } else {
            [0., 0.]
        }
    }

    /// Fractional motion is display-only. Arrivals spend a step at the hub.
    pub fn position(&self, fraction: f32) -> [f32; 2] {
        let (from, to) = self.endpoints();
        let a = center(from);
        let b = center(to);
        let t = ((self.progress as f32 + fraction) / self.duration() as f32).clamp(0., 1.);
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub delivered: u64,
    pub stolen: u64,
    pub repelled: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct World {
    version: u8,
    cursor: u64,
    // Legacy water views for save/API compatibility; all mutations run through the ledger.
    stock: [u8; TOWNS.len()],
    #[serde(default, skip_serializing_if = "Ledger::water_only")]
    ledger: Ledger,
    risk: [u8; ROADS.len()],
    traffic: [u8; ROADS.len()],
    parties: [Party; PARTY_COUNT],
    stats: Stats,
    #[serde(default, skip_serializing_if = "no_merchant_stock")]
    merchant_stock: [Option<warehouse::MerchantStock>; 6],
    // A single roadside stop per caravan leg. Older saves have none.
    #[serde(default)]
    visited: [bool; 6],
    #[serde(default)]
    patrol_seen: [bool; PARTY_COUNT - 6],
    #[serde(default, skip_serializing_if = "no_replacements")]
    replacement_at: [u64; PARTY_COUNT],
    #[serde(default, skip_serializing_if = "no_replacements")]
    hub_until: [u64; PARTY_COUNT],
    #[serde(default)]
    short: [bool; 2],
    #[serde(default)]
    retail: Retail,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gates: bool,
    // Convoy objective persists through intermediate hub visits and saves.
    #[serde(default = "convoy_targets")]
    convoy_targets: [usize; 2],
    #[serde(default)]
    convoy_west: [bool; 2],
    #[serde(default)]
    ranger_started: [bool; 4],
    #[serde(default)]
    veteran_hops: u8,
    #[serde(default)]
    hub_exports: [u64; 2],
    #[serde(default)]
    hub_imports: [u64; 2],
    #[serde(default)]
    accounts: Accounts,
    #[serde(skip)]
    network: Network,
    #[serde(default, skip_serializing_if = "region_empty")]
    regional: Arc<region::State>,
    #[serde(skip)]
    regional_plan: Option<Arc<region::Plan>>,
    #[serde(skip)]
    regional_enabled: bool,
    // Recompute from the loaded quest before advancing. Never persist quest state.
    #[serde(skip)]
    outpost_locked: bool,
}

fn region_empty(state: &region::State) -> bool {
    state.empty()
}

fn no_merchant_stock(values: &[Option<warehouse::MerchantStock>; 6]) -> bool {
    values.iter().all(Option::is_none)
}

fn no_replacements(values: &[u64; PARTY_COUNT]) -> bool {
    values.iter().all(|&n| n == 0)
}

fn convoy_targets() -> [usize; 2] {
    [5, 2]
}

// Abstract operational funds, separate from personal merchant inventories.
const BUY_PRICE: u32 = 6;
const SELL_PRICE: u32 = 8;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Accounts {
    town: [u32; LEGACY_TOWNS],
    convoy: [u32; 2],
}
impl Default for Accounts {
    fn default() -> Self {
        Self {
            town: [240; LEGACY_TOWNS],
            convoy: [120; 2],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Network {
    costs: [u32; ROADS.len()],
    east: [bool; LEGACY_ROADS],
    west: [bool; LEGACY_ROADS],
    quarry: Option<bool>,
    ranger_forms: [bool; 2],
    patrol_priority: [u8; ROADS.len()],
    reserves: [u8; LEGACY_TOWNS],
}
impl Default for Network {
    fn default() -> Self {
        Self {
            costs: [0; ROADS.len()],
            east: [false; LEGACY_ROADS],
            west: [false; LEGACY_ROADS],
            quarry: None,
            ranger_forms: [false; 2],
            patrol_priority: [0; ROADS.len()],
            reserves: [20; LEGACY_TOWNS],
        }
    }
}
impl World {
    pub fn new(cursor: u64) -> Self {
        use Role::*;
        let mut w = Self {
            version: 1,
            ledger: Ledger::default(),
            cursor,
            stock: [24, 8, 36, 6, 9, 30, 12, 12, 16, 16, 16, 16, 16, 16, 24],
            risk: [
                2, 1, 3, 5, 4, 2, 1, 2, 2, 7, 2, 3, 2, 3, 3, 2, 1, 1, 2, 2, 2,
            ],
            traffic: [0; ROADS.len()],
            parties: [
                Party::new(Caravan, 0, false, cargo_capacity(0)),
                Party::new(Caravan, 1, true, cargo_capacity(1)),
                Party::new(Caravan, 2, false, cargo_capacity(2)),
                Party::new(Caravan, 5, true, cargo_capacity(3)),
                Party::new(Caravan, 7, false, cargo_capacity(4)),
                Party::new(Caravan, 6, false, cargo_capacity(5)),
                Party::new(Patrol, 2, false, 0),
                Party::new(Patrol, 5, false, 0),
                Party::new(Patrol, 4, false, 0),
                Party::new(Raider, 0, true, 0),
                Party::new(Raider, 2, true, 0),
                Party::new(Raider, 4, false, 0),
                Party::new(Patrol, 10, false, 0),
                Party::new(Patrol, 12, false, 0),
                Party::new(Patrol, 14, false, 0),
                Party::new(Patrol, 16, false, 0),
            ],
            stats: Stats::default(),
            merchant_stock: std::array::from_fn(|_| None),
            visited: [false; 6],
            patrol_seen: [false; PARTY_COUNT - 6],
            replacement_at: [0; PARTY_COUNT],
            hub_until: [0; PARTY_COUNT],
            short: [false; 2],
            retail: Retail::default(),
            gates: false,
            outpost_locked: false,
            convoy_targets: convoy_targets(),
            convoy_west: [false; 2],
            ranger_started: [false; 4],
            veteran_hops: 0,
            hub_exports: [0; 2],
            hub_imports: [0; 2],
            network: Network::default(),
            accounts: Accounts::default(),
            regional: Arc::default(),
            regional_plan: None,
            regional_enabled: false,
        };
        w.ledger = Ledger::legacy(w.stock, &w.parties);
        w
    }
    pub fn configure_commodities(&mut self, catalog: &Catalog) {
        if !cfg!(feature = "debug-proxies") {
            self.ledger.configure(catalog);
        }
    }
    pub fn configure_region(&mut self, plan: Option<region::Plan>, enabled: bool) {
        self.configure_region_shared(plan.map(Arc::new), enabled);
    }
    pub(crate) fn configure_region_shared(
        &mut self,
        plan: Option<Arc<region::Plan>>,
        enabled: bool,
    ) {
        self.regional_plan = plan;
        self.regional_enabled = enabled;
        if let Some(p) = &self.regional_plan {
            if enabled {
                Arc::make_mut(&mut self.regional).configure(p, &self.ledger);
            }
        }
    }
    pub fn regional_enabled(&mut self, enabled: bool) {
        if enabled && !self.regional_enabled {
            if let Some(p) = &self.regional_plan {
                Arc::make_mut(&mut self.regional).configure(p, &self.ledger);
            }
        }
        self.regional_enabled = enabled;
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn regional_duties(&self) -> Vec<region::Duty> {
        if !self.regional_enabled {
            return vec![];
        }
        self.regional_plan.as_ref().map_or_else(Vec::new, |p| {
            self.regional
                .duties(p, self.network.quarry == Some(true), self.outpost_locked)
        })
    }
    pub fn regional_report(&self, site: Option<usize>) -> String {
        self.regional_plan.as_ref().map_or_else(||"Regional atlas unavailable; re-bake with 0.18 or newer. Existing stock is retained.".into(),
            |plan|self.regional.report(plan,&self.ledger,self.regional_enabled,site))
    }
    pub fn regional_traffic(&self, index: Option<usize>) -> String {
        self.regional_plan.as_ref().map_or_else(
            || "Regional atlas unavailable".into(),
            |plan| self.regional.traffic_report(plan, index),
        )
    }
    pub fn commodity_catalog(&self) -> &Catalog {
        &self.ledger.catalog
    }
    pub fn depot(&self, town: usize) -> Option<&Goods> {
        self.ledger.depots.get(town)
    }
    pub fn shipment(&self, id: usize) -> Option<&Goods> {
        self.ledger.shipments.get(id)
    }
    pub fn freight_report(&self, id: usize) -> String {
        self.shipment(id).map_or_else(String::new, |goods| {
            format!(" | freight {}", logistics::report(goods))
        })
    }
    pub fn logistics_report(&self, town: Option<usize>) -> String {
        if let Some(i) = town {
            return self.depot(i).map_or_else(
                || "Use ALife_Logistics 0 through 14".into(),
                |goods| format!("{} | {}", TOWNS[i].0, logistics::report(goods)),
            );
        }
        let mut lines = vec![format!(
            "{} strategic commodities | Water delivered {} lost {}",
            self.ledger.catalog.len(),
            self.stats.delivered,
            self.stats.stolen
        )];
        for (&g, f) in &self.ledger.flow {
            lines.push(format!(
                "{} loaded {} delivered {} lost {} | made {} used {}",
                g.label(),
                f.loaded,
                f.delivered,
                f.lost,
                f.produced,
                f.consumed
            ));
        }
        lines.join(" | ")
    }
    fn water_stock(&mut self, town: usize, n: u8) {
        logistics::set(&mut self.ledger.depots[town], Commodity::Water, n.into());
        self.stock[town] = n;
    }
    fn water_cargo(&mut self, id: usize, n: u8) {
        if id < 6 {
            logistics::set(&mut self.ledger.shipments[id], Commodity::Water, n.into());
        }
        self.parties[id].cargo = n;
    }
    fn sync_water(&mut self, id: usize, town: usize) {
        self.stock[town] = logistics::count(&self.ledger.depots[town], Commodity::Water) as u8;
        self.parties[id].cargo =
            logistics::count(&self.ledger.shipments[id], Commodity::Water) as u8;
    }
    pub fn withdraw_water(&mut self, town: usize, n: u8) {
        self.water_stock(town, self.stock[town].saturating_sub(n));
    }
    pub fn limit_freight(&mut self, id: usize, g: Commodity, left: u16) {
        if g == Commodity::Water || id >= 6 {
            return;
        }
        let old = logistics::count(&self.ledger.shipments[id], g);
        self.ledger.lose(id, g, old.saturating_sub(left));
    }
    pub fn extra_delivery(&self, id: usize, water: u8) -> Goods {
        let mut out = Goods::new();
        if id >= 6 {
            return out;
        }
        let town = self.parties[id].endpoints().1;
        let slot = Self::convoy_slot(id).filter(|_| self.through(id));
        let mut budget = slot.map_or(u32::MAX, |s| {
            self.accounts.town[town]
                .min(4096 - self.accounts.convoy[s])
                .saturating_sub(u32::from(water) * SELL_PRICE)
        });
        for &g in &SUPPLEMENTAL {
            let (_, price) = g.prices();
            let qty = logistics::count(&self.ledger.shipments[id], g)
                .min(
                    (g.depot_cap() * 3 / 4)
                        .saturating_sub(logistics::count(&self.ledger.depots[town], g)),
                )
                .min((budget / price).min(u16::MAX.into()) as u16);
            if qty > 0 {
                out.insert(g, qty);
                budget -= u32::from(qty) * price;
            }
        }
        out
    }
    fn load_extras(&mut self, id: usize, town: usize) {
        if id >= 6 {
            return;
        }
        let slot = Self::convoy_slot(id).filter(|_| self.through(id));
        for &g in &SUPPLEMENTAL {
            if !self.ledger.catalog.contains_key(&g) {
                continue;
            }
            let (price, _) = g.prices();
            let budget = slot.map_or(u32::MAX, |s| {
                self.accounts.convoy[s].min(4096 - self.accounts.town[town])
            });
            let qty = logistics::count(&self.ledger.depots[town], g)
                .saturating_sub(g.depot_cap() / 3)
                .min(
                    g.cargo_cap(id)
                        .saturating_sub(logistics::count(&self.ledger.shipments[id], g)),
                )
                .min((budget / price).min(u16::MAX.into()) as u16);
            if qty == 0 {
                continue;
            }
            self.ledger.load(id, town, g, qty);
            if let Some(s) = slot {
                self.accounts.convoy[s] -= u32::from(qty) * price;
                self.accounts.town[town] += u32::from(qty) * price;
            }
        }
    }
    pub fn refund_extra_load(&mut self, id: usize, g: Commodity, amount: u16) {
        if id >= 6 || g == Commodity::Water {
            return;
        }
        let town = self.parties[id].endpoints().0;
        let qty = amount
            .min(logistics::count(&self.ledger.shipments[id], g))
            .min(g.depot_cap() - logistics::count(&self.ledger.depots[town], g));
        self.ledger.refund(id, town, g, qty);
        if let Some(s) = Self::convoy_slot(id).filter(|_| self.through(id)) {
            let price = u32::from(qty) * g.prices().0;
            self.accounts.town[town] = self.accounts.town[town].saturating_sub(price);
            self.accounts.convoy[s] = (self.accounts.convoy[s] + price).min(4096);
        }
    }
    fn convoy_slot(id: usize) -> Option<usize> {
        match id {
            1 => Some(0),
            3 => Some(1),
            _ => None,
        }
    }
    fn through(&self, id: usize) -> bool {
        Self::convoy_slot(id).is_some() && self.has_corridor()
    }
    fn has_corridor(&self) -> bool {
        self.network.east.iter().any(|&b| b)
            || (self.network.quarry == Some(true) && self.network.west.iter().any(|&b| b))
    }
    pub fn apply_quarry_clearance(&mut self, cleared: Option<bool>) {
        self.network.quarry = cleared;
        // The current leg is never moved or cancelled. On the next departure
        // a convoy with a stale western assignment rejoins the eastern line.
        if cleared != Some(true) {
            self.convoy_west = [false; 2];
        }
    }
    fn use_west(&self, slot: usize) -> bool {
        self.network.quarry == Some(true)
            && self.network.west.iter().any(|&r| r)
            && (self.convoy_west[slot] || !self.network.east.iter().any(|&r| r))
    }
    fn selected_costs(&self, slot: usize) -> [u32; ROADS.len()] {
        let mask = if self.use_west(slot) {
            &self.network.west
        } else {
            &self.network.east
        };
        std::array::from_fn(|r| {
            if mask.get(r) == Some(&true) {
                self.network.costs[r]
            } else {
                0
            }
        })
    }
    fn choose_corridor(&mut self, id: usize) {
        let Some(slot) = Self::convoy_slot(id) else {
            return;
        };
        if self.network.quarry != Some(true) || !self.network.west.iter().any(|&r| r) {
            self.convoy_west[slot] = false;
            return;
        }
        if !self.network.east.iter().any(|&r| r) {
            self.convoy_west[slot] = true;
            return;
        }
        // Both safe alternatives remain possible. Distance and current road
        // conditions bias the choice, but only at the two terminal hubs.
        let weight = |mask: &[bool; LEGACY_ROADS]| -> u64 {
            mask.iter()
                .enumerate()
                .filter(|(_, b)| **b)
                .map(|(r, _)| {
                    u64::from(self.network.costs[r])
                        + 15 * u64::from(self.risk[r])
                        + 3 * u64::from(self.traffic[r])
                })
                .sum::<u64>()
        };
        let east = weight(&self.network.east);
        let west = weight(&self.network.west);
        let mut draw = self
            .cursor
            .wrapping_add((id as u64).wrapping_mul(0x9e3779b97f4a7c15));
        draw = (draw ^ (draw >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        draw = (draw ^ (draw >> 27)).wrapping_mul(0x94d049bb133111eb);
        draw ^= draw >> 31;
        self.convoy_west[slot] = draw % (east + west) < east;
    }
    pub fn delivery_amount(&self, id: usize) -> u8 {
        let p = &self.parties[id];
        let town = p.endpoints().1;
        let target: u8 = if self.through(id) {
            self.network.reserves[town]
        } else {
            CAP
        };
        let room = target.saturating_sub(self.stock[town]);
        let affordable = if self.through(id) {
            let slot = Self::convoy_slot(id).unwrap();
            (self.accounts.town[town] / SELL_PRICE)
                .min((4096 - self.accounts.convoy[slot]) / SELL_PRICE)
                .min(255) as u8
        } else {
            u8::MAX
        };
        p.cargo.min(room).min(affordable)
    }
    pub fn convoy_report(&self, id: usize) -> String {
        Self::convoy_slot(id).map_or(String::new(), |s| {
            format!(
                " | objective {} | route {} | Quarry {} | hub pickup {} drop {} | operating caps {}",
                if self.through(id) {
                    TOWNS[self.convoy_targets[s]].0
                } else {
                    "local route"
                },
                if !self.through(id) { "local" } else if self.use_west(s) { "western" } else { "via Novac" },
                match self.network.quarry { Some(true) => "clear", Some(false) => "closed", None => "unknown (closed)" },
                self.hub_exports[s],
                self.hub_imports[s],
                self.accounts.convoy[s]
            )
        })
    }
    pub fn ranger_available(&self, id: usize) -> bool {
        id >= 12 && !self.locked(id)
    }
    pub fn roster_count(&self) -> usize {
        12 + (12..PARTY_COUNT)
            .filter(|&id| self.ranger_available(id))
            .count()
    }
    fn ranger_seed(&self, id: usize) -> Option<Party> {
        let start = [8, 10, 12, 14][id - 12];
        let edges = (LEGACY_ROADS..ROADS.len()).filter(|&r| self.network.costs[r] != 0);
        let r = edges
            .clone()
            .filter(|&r| {
                let (a, b, _) = ROADS[r];
                a == start || b == start
            })
            .min_by_key(|&r| (self.network.costs[r], r))?;
        let (a, b, _) = ROADS[r];
        Some(Party {
            duration: self.ranger_duration(r),
            ..Party::new(Role::Patrol, r, b == start && a != start, 0)
        })
    }
    fn ranger_duration(&self, r: usize) -> u8 {
        (self.network.costs[r].saturating_mul(512).div_ceil(3000)).clamp(4, 96) as u8
    }
    fn convoy_seed(&self, id: usize) -> Option<Party> {
        let slot = Self::convoy_slot(id)?;
        if !self.through(id) {
            return None;
        }
        let (from, to) = if slot == 0 { (2, 5) } else { (5, 2) };
        let costs = self.selected_costs(slot);
        let r = map::next_road(from, to, &costs)?;
        Some(Party::new(
            Role::Caravan,
            r,
            ROADS[r].1 == from,
            cargo_capacity(id),
        ))
    }
    pub fn configure_reserves(&mut self, reserves: [u8; LEGACY_TOWNS]) {
        self.network.reserves = reserves.map(|r| r.clamp(20, 24));
    }
    pub fn seed_convoy_corridor(&mut self) {
        for id in [1, 3] {
            self.choose_corridor(id);
            if let Some(p) = self.convoy_seed(id) {
                self.parties[id] = p;
                self.water_cargo(id, p.cargo);
            }
        }
    }
    /// Transient, immutable map facts; strategic state and stock are saved.
    /// Zero = no verified connection. East and west are independent complete corridors.
    pub fn configure_network(
        &mut self,
        costs: [u32; ROADS.len()],
        ranger_forms: [bool; 2],
        priority: [u8; ROADS.len()],
    ) {
        if cfg!(feature = "debug-proxies") {
            return;
        }
        self.network = Network {
            costs,
            ranger_forms,
            patrol_priority: priority,
            ..Network::default()
        };
        self.network.east = Self::corridor(&costs, &[1, 2, 3, 4, 5]);
        self.network.west = Self::corridor(&costs, &[0, 1, 9]);
        for id in 12..PARTY_COUNT {
            if !self.ranger_started[id - 12] && ranger_forms[0] && (id != 15 || ranger_forms[1]) {
                if let Some(seed) = self.ranger_seed(id) {
                    self.parties[id] = seed;
                    self.ranger_started[id - 12] = true;
                }
            }
        }
    }
    fn corridor(costs: &[u32; ROADS.len()], allowed: &[usize]) -> [bool; LEGACY_ROADS] {
        let costs = std::array::from_fn(|r| if allowed.contains(&r) { costs[r] } else { 0 });
        let mut town = 2;
        let mut mask = [false; LEGACY_ROADS];
        for _ in 0..LEGACY_TOWNS {
            if town == 5 {
                return mask;
            }
            let Some(r) = map::next_road(town, 5, &costs) else {
                break;
            };
            if mask[r] {
                break;
            }
            mask[r] = true;
            let (a, b, _) = ROADS[r];
            town = if a == town { b } else { a };
        }
        [false; LEGACY_ROADS]
    }
    pub fn cursor(&self) -> u64 {
        self.cursor
    }
    pub fn parties(&self) -> &[Party] {
        &self.parties
    }
    pub fn stats(&self) -> &Stats {
        &self.stats
    }
    pub fn stock(&self) -> &[u8] {
        &self.stock
    }
    pub fn risk(&self) -> &[u8] {
        &self.risk
    }

    pub fn merchant_stock(&self, id: usize) -> Option<&warehouse::MerchantStock> {
        self.merchant_stock.get(id)?.as_ref()
    }

    pub fn set_merchant_stock(&mut self, id: usize, stock: warehouse::MerchantStock) -> bool {
        if id >= 6
            || self.inactive(id)
            || !stock.valid()
            || (stock.reserve.is_some() && Formation::of(id) != Formation::NcrSupply)
        {
            return false;
        }
        self.merchant_stock[id] = Some(stock);
        true
    }

    pub fn snapshot(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("fixed integer snapshot")
    }

    pub fn restore(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 262144 {
            return None;
        }
        let initial = Self::new(0);
        // v1 saves retain all original IDs and arrays. Append only the new
        // slots to exact legacy-sized arrays; malformed lengths still fail.
        let mut data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let defaults = serde_json::to_value(&initial).ok()?;
        for (key, old) in [
            ("stock", 8),
            ("risk", 10),
            ("traffic", 10),
            ("parties", 12),
            ("patrol_seen", 3),
            ("replacement_at", 9),
            ("hub_until", 9),
        ] {
            if let Some(a) = data.get_mut(key).and_then(|v| v.as_array_mut()) {
                if a.len() == old {
                    let extra = defaults.get(key).and_then(|v| v.as_array());
                    if let Some(extra) = extra {
                        a.extend_from_slice(&extra[old..]);
                    } else {
                        a.resize(PARTY_COUNT, 0.into());
                    }
                }
            }
        }
        let legacy_ledger = data.get("ledger").is_none();
        let mut w: Self = serde_json::from_value(data).ok()?;
        if legacy_ledger {
            w.ledger = Ledger::legacy(w.stock, &w.parties);
        }
        if !w.regional.valid()
            || !w.ledger.valid(&w.stock, &w.parties, &w.replacement_at)
            || w.version != 1
            || w.veteran_hops > 12
            || w.accounts
                .town
                .iter()
                .chain(&w.accounts.convoy)
                .any(|&c| c > 4096)
            || w.convoy_targets.iter().any(|&t| !matches!(t, 2 | 5))
            || w.merchant_stock.iter().enumerate().any(|(id, stock)| {
                stock.as_ref().is_some_and(|s| {
                    !s.valid()
                        || w.inactive(id)
                        || (s.reserve.is_some() && Formation::of(id) != Formation::NcrSupply)
                })
            })
            || w.stock.iter().any(|&s| s > CAP)
            || w.retail
                .due
                .iter()
                .any(|&n| n > DROP_LIMIT || (!w.retail.enabled && n != 0))
            || w.risk.iter().chain(&w.traffic).any(|&v| v > 10)
            || w.replacement_at
                .iter()
                .any(|&at| at > w.cursor.saturating_add(432))
            || w.hub_until.iter().enumerate().any(|(id, &at)| {
                at > w.cursor.saturating_add(12)
                    || (at != 0
                        && (w.inactive(id)
                            || w.parties[id].road >= ROADS.len()
                            || w.parties[id].progress != w.parties[id].duration()))
            })
            || w.parties
                .iter()
                .zip(initial.parties)
                .enumerate()
                .any(|(id, (p, seed))| {
                    p.role != seed.role
                        || p.road >= ROADS.len()
                        || (id < 12 && p.road >= LEGACY_ROADS)
                        || (id >= 12 && p.road < LEGACY_ROADS)
                        || (id < 12 && p.duration != 0)
                        || (id >= 12 && p.duration != 0 && !(4..=96).contains(&p.duration))
                        || p.progress > p.duration()
                        || p.cargo > cargo_capacity(id)
                        || (p.role != Role::Caravan && p.cargo != 0)
                        || p.cooldown > 6
                        || (w.inactive(id) && p.cargo != 0)
                })
        {
            return None;
        }
        Some(w)
    }

    /// A game-time jump leaves debt for subsequent calls, including across saves.
    pub fn advance(&mut self, target: u64) -> u64 {
        self.advance_with_stop(target, None)
    }

    pub fn locked(&self, id: usize) -> bool {
        (self.outpost_locked && (matches!(id, 1 | 6) || (id == 3 && self.through(id))))
            || (id >= 12
                && self.parties.get(id).is_none_or(|p| {
                    !self.ranger_started[id - 12]
                        || self.network.costs[p.road] == 0
                        || !self.network.ranger_forms[0]
                        || (id == 15 && !self.network.ranger_forms[1])
                }))
    }

    pub fn apply_outpost_stage(&mut self, enabled: bool, stage: Option<u16>) {
        self.gates = enabled;
        self.outpost_locked = enabled && stage.is_some_and(|n| !matches!(n, 35 | 40));
    }

    pub fn inactive(&self, id: usize) -> bool {
        self.replacement_at.get(id).is_some_and(|&n| n != 0)
    }
    pub fn replacement_due(&self, id: usize) -> Option<u64> {
        self.replacement_at.get(id).copied().filter(|&n| n != 0)
    }
    // A lost leader disbands the party; no phantom deliveries or abstract protection.
    pub fn destroy_party(&mut self, id: usize, delay: u64) {
        if !live_slot(id) || self.inactive(id) {
            return;
        }
        self.water_cargo(id, 0);
        if id < 6 {
            for g in SUPPLEMENTAL {
                self.ledger.lose(id, g, u16::MAX);
            }
        }
        if let Some(stock) = self.merchant_stock.get_mut(id) {
            *stock = None;
        }
        self.hub_until[id] = 0;
        self.replacement_at[id] = self.cursor.saturating_add(delay.clamp(1, 432));
    }
    fn replace_party(&mut self, id: usize) {
        self.choose_corridor(id);
        let seed = if id >= 12 {
            let Some(seed) = self.ranger_seed(id) else {
                return;
            };
            seed
        } else {
            self.convoy_seed(id)
                .unwrap_or_else(|| Self::new(0).parties[id])
        };
        if let Some(slot) = Self::convoy_slot(id) {
            self.convoy_targets[slot] = convoy_targets()[slot];
        }
        let town = seed.endpoints().0;
        let cargo = self.stock[town]
            .saturating_sub(RESERVE)
            .min(cargo_capacity(id));
        self.withdraw_water(town, cargo);
        self.parties[id] = Party { cargo, ..seed };
        self.water_cargo(id, cargo);
        self.load_extras(id, town);
        if id == 15 {
            self.veteran_hops = 0;
        }
        self.replacement_at[id] = 0;
        if id < 6 {
            self.visited[id] = false;
        } else {
            self.patrol_seen[id - 6] = false;
            if let Some(short) = self.short.get_mut(id - 6) {
                *short = false;
            }
        }
    }

    pub fn can_stop(&self, id: usize) -> bool {
        live_slot(id)
            && !self.locked(id)
            && !self.inactive(id)
            && self.visited.iter().chain(&self.patrol_seen).nth(id) == Some(&false)
            && self.parties[id].progress < self.parties[id].duration()
    }

    pub fn begin_stop(&mut self, id: usize) -> bool {
        if !self.can_stop(id) {
            return false;
        }
        if id < 6 {
            self.visited[id] = true;
        } else {
            self.patrol_seen[id - 6] = true;
        }
        true
    }

    /// The live shop can only consume its original shipment. Selling items
    /// back cannot inflate either the shipment or the town's stock.
    pub fn remaining_shipment(&mut self, id: usize, units: u8) {
        if self.visited.get(id) == Some(&true) {
            self.water_cargo(id, self.parties[id].cargo.min(units));
        }
    }

    pub fn advance_with_stop(&mut self, target: u64, stop: Option<usize>) -> u64 {
        self.advance_with_held(
            target,
            stop.filter(|&id| live_slot(id)).map_or(0, |id| 1 << id),
        )
    }

    /// Real parties own their movement and combat; hold all their strategic slots.
    pub fn advance_with_held(&mut self, target: u64, held: u16) -> u64 {
        // The procedural layer performs bounded depot updates hourly.
        // Catch up at most one such hour per callback to leave fuel
        // headroom for materialization, other mods and serialization.
        let batch = if self.regional_enabled && self.regional_plan.is_some() {
            6
        } else {
            MAX_STEPS
        };
        let count = target.saturating_sub(self.cursor).min(batch);
        for _ in 0..count {
            self.cursor += 1;
            self.step(held);
        }
        target.saturating_sub(self.cursor)
    }

    fn step(&mut self, held: u16) {
        if self.cursor.is_multiple_of(6) {
            // Net hourly production at suppliers and consumption at customers.
            for (town, delta) in [2, -1, 2, -1, -1, 3, -1, -1, 1, 1, 1, 1, 1, 1, 2]
                .into_iter()
                .enumerate()
            {
                self.water_stock(town, self.stock[town].saturating_add_signed(delta).min(CAP));
            }
            self.ledger.hourly();
            if self.has_corridor() {
                // Local economic income/expenses slowly restore a working
                // balance, preventing finite initial funds from halting trade.
                for wallet in &mut self.accounts.town {
                    if *wallet < 240 {
                        *wallet += 2;
                    } else if *wallet > 240 {
                        *wallet -= 2;
                    }
                }
            }
            for score in self.risk.iter_mut().chain(&mut self.traffic) {
                *score = score.saturating_sub(1);
            }
        }
        for id in 0..self.parties.len() {
            if held & (1 << id) != 0 || self.locked(id) {
                continue;
            }
            if self.inactive(id) {
                if self.replacement_at[id] <= self.cursor {
                    self.replace_party(id);
                }
                continue;
            }
            let p = &mut self.parties[id];
            p.cooldown = p.cooldown.saturating_sub(1);
            if p.progress == p.duration() {
                if self
                    .hub_until
                    .get(id)
                    .is_none_or(|&until| until <= self.cursor)
                {
                    self.depart(id);
                }
                continue;
            }
            p.progress += 1;
            if p.progress == p.duration() {
                let extra = self.extra_delivery(id, self.delivery_amount(id));
                self.arrive(id, u8::MAX, &extra);
                if (id >= 12 || self.through(id)) && !cfg!(feature = "debug-proxies") {
                    self.hub_until[id] =
                        self.cursor
                            .saturating_add(if self.through(id) { 6 } else { 3 });
                }
            }
        }
        self.encounters(held);
        if self.regional_enabled {
            if let Some(plan) = &self.regional_plan {
                Arc::make_mut(&mut self.regional).step(
                    self.cursor,
                    plan,
                    &mut self.ledger,
                    &mut self.stock,
                    self.network.quarry == Some(true),
                    self.outpost_locked,
                );
            }
        }
    }

    fn arrive(&mut self, id: usize, limit: u8, extra: &Goods) {
        let amount = self.delivery_amount(id).min(limit);
        let through = self.through(id);
        let town = self.parties[id].endpoints().1;
        if id < 6 {
            self.ledger
                .unload(id, town, Commodity::Water, amount.into());
            self.sync_water(id, town);
        }
        self.stats.delivered = self.stats.delivered.saturating_add(amount.into());
        if let Some(slot) = Self::convoy_slot(id) {
            self.hub_imports[slot] = self.hub_imports[slot].saturating_add(amount.into());
            if through {
                let payment = u32::from(amount) * SELL_PRICE;
                self.accounts.town[town] -= payment;
                self.accounts.convoy[slot] += payment;
            }
        }
        // Recalculate the allowed lot using the post-water account balance;
        // only the actually removed stacks may credit the destination.
        let allowed = self.extra_delivery(id, 0);
        for (&g, &want) in extra {
            if g == Commodity::Water {
                continue;
            }
            let qty = want.min(logistics::count(&allowed, g));
            if qty == 0 {
                continue;
            }
            self.ledger.unload(id, town, g, qty);
            if let Some(slot) = Self::convoy_slot(id).filter(|_| through) {
                let pay = u32::from(qty) * g.prices().1;
                self.accounts.town[town] -= pay;
                self.accounts.convoy[slot] += pay;
            }
        }
        if self.retail.enabled && amount > 0 {
            if let Some(slot) = RETAIL_TOWNS.iter().position(|&t| t == town) {
                self.retail.due[slot] = (self.retail.due[slot] + amount).min(DROP_LIMIT);
            }
        }
    }

    /// Project observed physical movement into the strategic leg; do not
    /// claim arrival until the leader really reaches the destination.
    pub fn observe_progress(&mut self, id: usize, fraction: f32) {
        if !live_slot(id) || self.locked(id) || self.inactive(id) || !fraction.is_finite() {
            return;
        }
        let p = &mut self.parties[id];
        let total = p.duration();
        if p.progress < total {
            p.progress = p
                .progress
                .max(((fraction.clamp(0., 1.) * total as f32).floor() as u8).min(total - 1));
        }
    }

    pub fn live_arrival(&mut self, id: usize, transferred: u8, dwell_steps: u64) -> bool {
        self.live_arrival_goods(id, transferred, &Goods::new(), dwell_steps)
    }
    pub fn live_arrival_goods(
        &mut self,
        id: usize,
        transferred: u8,
        extra: &Goods,
        dwell_steps: u64,
    ) -> bool {
        if !live_slot(id)
            || self.inactive(id)
            || self.parties[id].progress == self.parties[id].duration()
        {
            return false;
        }
        self.parties[id].progress = self.parties[id].duration();
        self.arrive(id, transferred, extra);
        self.hub_until[id] = self.cursor.saturating_add(dwell_steps.min(12));
        true
    }

    pub fn live_departure(&mut self, id: usize) -> bool {
        if !live_slot(id)
            || self.inactive(id)
            || self.hub_until[id] > self.cursor
            || self.parties[id].progress != self.parties[id].duration()
        {
            return false;
        }
        self.depart(id);
        self.begin_stop(id);
        true
    }

    // Return newly withdrawn cargo which could not be loaded onto the living actor.
    pub fn refund_live_load(&mut self, id: usize, amount: u8) {
        if id >= 6 {
            return;
        }
        let through = self.through(id);
        let amount = amount.min(self.parties[id].cargo);
        let town = self.parties[id].endpoints().0;
        let amount = amount.min(CAP - self.stock[town]);
        self.ledger
            .refund(id, town, Commodity::Water, amount.into());
        self.sync_water(id, town);
        if let Some(slot) = Self::convoy_slot(id) {
            self.hub_exports[slot] = self.hub_exports[slot].saturating_sub(amount.into());
            if through {
                let refund = u32::from(amount) * BUY_PRICE;
                self.accounts.town[town] = self.accounts.town[town].saturating_sub(refund);
                self.accounts.convoy[slot] =
                    self.accounts.convoy[slot].saturating_add(refund).min(4096);
            }
        }
    }

    fn depart(&mut self, id: usize) {
        if let Some(until) = self.hub_until.get_mut(id) {
            *until = 0;
        }
        let p = self.parties[id];
        let town = p.endpoints().1;
        let through = self.through(id);
        let mut available = self.stock[town].saturating_sub(if through {
            self.network.reserves[town]
        } else {
            RESERVE
        });
        if through {
            let slot = Self::convoy_slot(id).unwrap();
            available = available
                .min((self.accounts.convoy[slot] / BUY_PRICE).min(255) as u8)
                .min(((4096 - self.accounts.town[town]) / BUY_PRICE).min(255) as u8);
        }
        let mut best = i32::MIN;
        let mut next = p.road;
        for (r, &(a, b, _)) in ROADS.iter().enumerate() {
            if (id < 12 && r >= LEGACY_ROADS)
                || (id >= 12 && (r < LEGACY_ROADS || self.network.costs[r] == 0))
                || (Self::convoy_slot(id).is_some() && self.network.quarry != Some(true) && r == 9)
                || (town != a && town != b)
            {
                continue;
            }
            let dest = if a == town { b } else { a };
            let risk = i32::from(self.risk[r]);
            let traffic = i32::from(self.traffic[r]);
            // Avoid assigning identical jobs to every group at a junction.
            let competing = self
                .parties
                .iter()
                .enumerate()
                .filter(|(j, other)| {
                    *j != id
                        && !self.locked(*j)
                        && !self.inactive(*j)
                        && other.role == p.role
                        && other.road == r
                })
                .count() as i32;
            let score = match p.role {
                Role::Caravan => {
                    // Empty caravans seek supplies. Loaded ones seek customers.
                    let demand = if p.cargo == 0 && available == 0 {
                        1
                    } else {
                        -1
                    };
                    demand * i32::from(self.stock[dest]) - 3 * risk - traffic
                        + self.ledger.route_hint(id, dest)
                        + if self.network.costs[r] != 0 { 4 } else { 0 }
                }
                Role::Patrol => {
                    4 * risk
                        + traffic
                        + i32::from(self.network.patrol_priority.get(r).copied().unwrap_or(0))
                }
                Role::Raider => {
                    3 * traffic
                        + risk
                        + i32::from(self.network.patrol_priority.get(r).copied().unwrap_or(0)) / 2
                }
            } - 14 * competing
                - if r == p.road { 7 } else { 0 };
            if score > best {
                best = score;
                next = r;
            }
        }
        if self.through(id) {
            let slot = Self::convoy_slot(id).unwrap();
            if town == self.convoy_targets[slot] {
                self.convoy_targets[slot] = if town == 2 { 5 } else { 2 };
                self.choose_corridor(id);
            }
            let costs = self.selected_costs(slot);
            // Old saves can be outside the new corridor. Always route back
            // through a legal junction; never begin an uncleared western leg.
            let permitted =
                |r: usize| r < LEGACY_ROADS && (r != 9 || self.network.quarry == Some(true));
            let verified = std::array::from_fn(|r| {
                if permitted(r) {
                    self.network.costs[r]
                } else {
                    0
                }
            });
            let fallback = std::array::from_fn(|r| {
                if permitted(r) {
                    u32::from(ROADS[r].2)
                } else {
                    0
                }
            });
            let goal = self.convoy_targets[slot];
            next = map::next_road(town, goal, &costs)
                .or_else(|| map::next_road(town, goal, &verified))
                .or_else(|| map::next_road(town, goal, &fallback))
                .unwrap_or(next);
        } else if id < 12 {
            if let Some(r) = map::contract(id, town) {
                if r != 9 || Self::convoy_slot(id).is_none() || self.network.quarry == Some(true) {
                    next = r;
                }
            }
        } else if id == 15 {
            // Return to Camp Golf after three station legs; once returning,
            // keep that objective until home, even over several links.
            if town == 14 {
                self.veteran_hops = 0;
            } else {
                self.veteran_hops = self.veteran_hops.saturating_add(1).min(12);
                if self.veteran_hops >= 3 {
                    next = map::next_road(town, 14, &self.network.costs).unwrap_or(next);
                }
            }
        }
        let duration = if id >= 12 {
            self.ranger_duration(next)
        } else {
            0
        };
        let p = &mut self.parties[id];
        p.road = next;
        p.duration = duration;
        p.reverse = ROADS[next].1 == town;
        p.progress = 0;
        match p.role {
            Role::Caravan => {
                self.visited[id] = false;
                let amount = available.min(cargo_capacity(id) - p.cargo);
                self.ledger.load(id, town, Commodity::Water, amount.into());
                self.sync_water(id, town);
                if let Some(slot) = Self::convoy_slot(id) {
                    self.hub_exports[slot] = self.hub_exports[slot].saturating_add(amount.into());
                    if through {
                        let payment = u32::from(amount) * BUY_PRICE;
                        self.accounts.convoy[slot] -= payment;
                        self.accounts.town[town] += payment;
                    }
                }
                self.load_extras(id, town);
                self.traffic[next] = (self.traffic[next] + 3).min(10);
            }
            Role::Patrol => {
                self.patrol_seen[id - 6] = false;
                if let Some(short) = self.short.get_mut(id - 6) {
                    *short = self.stock[town] == 0;
                    if !*short {
                        self.withdraw_water(town, 1);
                    }
                }
                let ranger_short = id >= 12 && self.stock[town] == 0;
                if id >= 12 && !ranger_short {
                    self.withdraw_water(town, 1);
                }
                if matches!(
                    Formation::of(id),
                    Formation::NcrPatrol | Formation::PatrolRanger | Formation::VeteranRanger
                ) {
                    self.ledger.provision_patrol(town);
                }
                let reduction = if ranger_short || self.short.get(id - 6) == Some(&true) {
                    0
                } else {
                    2
                };
                self.risk[next] = self.risk[next].saturating_sub(reduction);
            }
            Role::Raider => self.risk[next] = (self.risk[next] + 1).min(10),
        }
    }

    fn encounters(&mut self, held: u16) {
        // Adjacent offsets include parties crossing between ticks on odd-length roads.
        for id in 0..self.parties.len() {
            let raider = self.parties[id];
            if raider.role != Role::Raider || raider.cooldown != 0 {
                continue;
            }
            let close =
                |p: &Party| p.road == raider.road && p.offset().abs_diff(raider.offset()) <= 1;
            let locked = self.outpost_locked;
            let corridor_available = self.has_corridor();
            let unavailable = self.replacement_at;
            let risk = &mut self.risk[raider.road];
            if self.parties.iter().enumerate().any(|(i, p)| {
                held & (1 << i) == 0
                    && unavailable.get(i).is_none_or(|&n| n == 0)
                    && !(locked && i == 6)
                    && (i < 12 || self.network.costs[p.road] != 0)
                    && p.role == Role::Patrol
                    && close(p)
                    && self.short.get(i - 6) != Some(&true)
            }) {
                self.stats.repelled = self.stats.repelled.saturating_add(1);
                *risk = risk.saturating_sub(3);
                let p = &mut self.parties[id];
                p.reverse = !p.reverse;
                p.progress = p.duration() - p.progress;
            } else if let Some((victim, _)) = self.parties.iter().enumerate().find(|(i, p)| {
                held & (1 << *i) == 0
                    && unavailable.get(*i).is_none_or(|&n| n == 0)
                    && !(locked && (*i == 1 || (*i == 3 && corridor_available)))
                    && close(p)
                    && (p.cargo > 0 || self.ledger.shipments.get(*i).is_some_and(|m| !m.is_empty()))
            }) {
                *risk = (*risk + 4).min(10);
                let taken = self.parties[victim].cargo.min(3);
                if taken > 0 {
                    self.water_cargo(victim, self.parties[victim].cargo - taken);
                    self.stats.stolen = self.stats.stolen.saturating_add(taken.into());
                } else if let Some((&g, _)) = self.ledger.shipments[victim].iter().next() {
                    self.ledger.lose(victim, g, 3);
                }
            } else {
                continue;
            }
            self.parties[id].cooldown = 6;
        }
    }
}
