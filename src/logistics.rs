//! Bounded, load-order independent strategic depot and shipment manifests.
//! Units are actual item counts; policy is intentionally separate from forms.
use crate::{cargo_capacity, map::TOWNS, Formation, Party};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Commodity {
    Water,
    Stimpak,
    Ammo9mm,
    Ammo556,
    Ammo556Ap,
    CaravanLunch,
    RepairKit,
}
pub type Goods = BTreeMap<Commodity, u16>;
pub type Catalog = BTreeMap<Commodity, u32>;
pub const SUPPLEMENTAL: [Commodity; 6] = [
    Commodity::Stimpak,
    Commodity::Ammo9mm,
    Commodity::Ammo556,
    Commodity::Ammo556Ap,
    Commodity::CaravanLunch,
    Commodity::RepairKit,
];
impl Commodity {
    pub fn slot(self) -> u8 {
        match self {
            Self::Water => 2,
            Self::Stimpak => 3,
            Self::Ammo9mm => 8,
            Self::Ammo556 => 9,
            Self::Ammo556Ap => 11,
            Self::CaravanLunch => 12,
            Self::RepairKit => 13,
        }
    }
    pub fn tag(self) -> &'static str {
        match self {
            Self::Ammo9mm | Self::Ammo556 | Self::Ammo556Ap => "AMMO",
            _ => "ALCH",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Water => "water",
            Self::Stimpak => "stims",
            Self::Ammo9mm => "9mm",
            Self::Ammo556 => "5.56",
            Self::Ammo556Ap => "5.56 AP",
            Self::CaravanLunch => "food",
            Self::RepairKit => "repair kits",
        }
    }
    pub fn depot_cap(self) -> u16 {
        match self {
            Self::Water => 40,
            Self::Stimpak => 24,
            Self::Ammo9mm => 120,
            Self::Ammo556 => 180,
            Self::Ammo556Ap => 90,
            Self::CaravanLunch => 32,
            Self::RepairKit => 20,
        }
    }
    pub fn prices(self) -> (u32, u32) {
        match self {
            Self::Water => (6, 8),
            Self::Stimpak => (12, 16),
            Self::Ammo9mm | Self::Ammo556 => (1, 2),
            Self::Ammo556Ap => (2, 3),
            Self::CaravanLunch => (4, 6),
            Self::RepairKit => (8, 12),
        }
    }
    pub fn cargo_cap(self, id: usize) -> u16 {
        if id >= 6 {
            return 0;
        }
        let n = u16::from(cargo_capacity(id)) / 3;
        let ncr = Formation::of(id) == Formation::NcrSupply;
        match self {
            Self::Water => u16::from(cargo_capacity(id)),
            Self::Stimpak => n,
            Self::Ammo9mm if !ncr => 6 * n,
            Self::Ammo556 if ncr => 12 * n,
            Self::Ammo556Ap if ncr => 6 * n,
            Self::CaravanLunch => 2 * n,
            Self::RepairKit => n,
            _ => 0,
        }
    }
    // Rough initial supply/consumption model; not derived from actual game shops.
    // Major NCR hubs manufacture/receive materiel, civilian hubs provide aid,
    // and isolated Ranger stations consume local reserves.
    fn delta(self, town: usize) -> i16 {
        match self {
            Self::Water => 0,
            Self::Stimpak if matches!(town, 0 | 2 | 5) => 2,
            Self::Ammo9mm if matches!(town, 0 | 1 | 4) => 6,
            Self::Ammo556 | Self::Ammo556Ap if matches!(town, 2 | 5 | 14) => 8,
            Self::CaravanLunch if matches!(town, 0 | 2 | 5 | 7) => 3,
            Self::RepairKit if matches!(town, 1 | 2 | 5) => 1,
            Self::Ammo9mm | Self::Ammo556 | Self::Ammo556Ap => -2,
            _ => -1,
        }
    }
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub loaded: u64,
    pub delivered: u64,
    pub lost: u64,
    pub produced: u64,
    pub consumed: u64,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub catalog: Catalog,
    pub depots: [Goods; TOWNS.len()],
    pub shipments: [Goods; 6],
    pub flow: BTreeMap<Commodity, Flow>,
}
pub fn count(goods: &Goods, g: Commodity) -> u16 {
    goods.get(&g).copied().unwrap_or(0)
}
pub fn set(goods: &mut Goods, g: Commodity, n: u16) {
    if n == 0 {
        goods.remove(&g);
    } else {
        goods.insert(g, n);
    }
}
pub fn report(goods: &Goods) -> String {
    if goods.is_empty() {
        "empty".into()
    } else {
        goods
            .iter()
            .map(|(g, n)| format!("{} {n}", g.label()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}
impl Ledger {
    pub fn legacy(stock: [u8; TOWNS.len()], parties: &[Party]) -> Self {
        let mut l = Self::default();
        l.catalog.insert(Commodity::Water, 0x151A3);
        for (town, n) in stock.into_iter().enumerate() {
            set(&mut l.depots[town], Commodity::Water, n.into());
        }
        for (id, p) in parties.iter().take(6).enumerate() {
            set(&mut l.shipments[id], Commodity::Water, p.cargo().into());
        }
        l
    }
    pub fn water_only(&self) -> bool {
        self.catalog.len() <= 1
    }
    pub fn configure(&mut self, verified: &Catalog) {
        for g in SUPPLEMENTAL {
            let Some(&local) = verified.get(&g) else {
                continue;
            };
            if !(1..=0xffffff).contains(&local)
                || local == 15
                || self.catalog.contains_key(&g)
                || self.catalog.values().any(|&id| id == local)
            {
                continue;
            }
            self.catalog.insert(g, local);
            for (town, stock) in self.depots.iter_mut().enumerate() {
                let qty = if g.delta(town) > 0 {
                    g.depot_cap() * 3 / 4
                } else {
                    g.depot_cap() / 4
                };
                set(stock, g, qty);
            }
            self.flow.insert(g, Flow::default());
        }
    }
    pub fn valid(
        &self,
        stock: &[u8; TOWNS.len()],
        parties: &[Party],
        inactive: &[u64; crate::map::PARTY_COUNT],
    ) -> bool {
        self.catalog.get(&Commodity::Water) == Some(&0x151A3)
            && self
                .catalog
                .values()
                .all(|&id| (1..=0xffffff).contains(&id) && id != 15)
            && self
                .catalog
                .values()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.catalog.len()
            && self
                .flow
                .keys()
                .all(|g| *g != Commodity::Water && self.catalog.contains_key(g))
            && SUPPLEMENTAL
                .iter()
                .all(|g| self.catalog.contains_key(g) == self.flow.contains_key(g))
            && self.depots.iter().zip(stock).all(|(goods, &n)| {
                count(goods, Commodity::Water) == u16::from(n)
                    && goods
                        .iter()
                        .all(|(g, &q)| self.catalog.contains_key(g) && q > 0 && q <= g.depot_cap())
            })
            && self.shipments.iter().enumerate().all(|(id, goods)| {
                count(goods, Commodity::Water) == u16::from(parties[id].cargo())
                    && (inactive[id] == 0 || goods.is_empty())
                    && goods.iter().all(|(g, &q)| {
                        self.catalog.contains_key(g) && q > 0 && q <= g.cargo_cap(id)
                    })
            })
    }
    /// Modest normalized signal for civilian route selection. A loaded
    /// consignment seeks unmet demand; an empty compatible hold seeks surplus.
    pub fn route_hint(&self, id: usize, town: usize) -> i32 {
        if id >= 6 {
            return 0;
        }
        SUPPLEMENTAL
            .into_iter()
            .filter(|g| self.catalog.contains_key(g) && g.cargo_cap(id) > 0)
            .map(|g| {
                let stored = count(&self.depots[town], g);
                let cargo = count(&self.shipments[id], g);
                let good = if cargo > 0 {
                    (g.depot_cap() * 3 / 4).saturating_sub(stored)
                } else {
                    stored.saturating_sub(g.depot_cap() / 3)
                };
                i32::from(good) * 4 / i32::from(g.depot_cap())
            })
            .sum()
    }
    /// Limited strategic provisioning; this does not alter cloned NPC gear.
    /// Water continues to determine the legacy patrol readiness flag.
    pub fn provision_patrol(&mut self, town: usize) {
        for (g, qty) in [(Commodity::CaravanLunch, 1), (Commodity::Ammo556, 6)] {
            let Some(flow) = self.flow.get_mut(&g) else {
                continue;
            };
            let stock = count(&self.depots[town], g);
            let used = stock.min(qty);
            set(&mut self.depots[town], g, stock - used);
            flow.consumed = flow.consumed.saturating_add(used.into());
        }
    }
    pub fn hourly(&mut self) {
        for (&g, f) in &mut self.flow {
            for (town, goods) in self.depots.iter_mut().enumerate() {
                let before = count(goods, g);
                let after = before
                    .saturating_add_signed(g.delta(town))
                    .min(g.depot_cap());
                f.produced = f
                    .produced
                    .saturating_add(u64::from(after.saturating_sub(before)));
                f.consumed = f
                    .consumed
                    .saturating_add(u64::from(before.saturating_sub(after)));
                set(goods, g, after);
            }
        }
    }
    pub fn lose(&mut self, id: usize, g: Commodity, quantity: u16) {
        let Some(goods) = self.shipments.get_mut(id) else {
            return;
        };
        let old = count(goods, g);
        let lost = old.min(quantity);
        set(goods, g, old - lost);
        if let Some(f) = self.flow.get_mut(&g) {
            f.lost = f.lost.saturating_add(lost.into());
        }
    }
    pub fn unload(&mut self, id: usize, town: usize, g: Commodity, q: u16) {
        let cargo = count(&self.shipments[id], g);
        let stored = count(&self.depots[town], g);
        debug_assert!(q <= cargo && stored + q <= g.depot_cap());
        set(&mut self.shipments[id], g, cargo - q);
        set(&mut self.depots[town], g, stored + q);
        if let Some(f) = self.flow.get_mut(&g) {
            f.delivered = f.delivered.saturating_add(q.into());
        }
    }
    pub fn load(&mut self, id: usize, town: usize, g: Commodity, q: u16) {
        let cargo = count(&self.shipments[id], g);
        let stored = count(&self.depots[town], g);
        debug_assert!(q <= stored && cargo + q <= g.cargo_cap(id));
        set(&mut self.shipments[id], g, cargo + q);
        set(&mut self.depots[town], g, stored - q);
        if let Some(f) = self.flow.get_mut(&g) {
            f.loaded = f.loaded.saturating_add(q.into());
        }
    }
    pub fn refund(&mut self, id: usize, town: usize, g: Commodity, q: u16) {
        let cargo = count(&self.shipments[id], g);
        let stored = count(&self.depots[town], g);
        debug_assert!(q <= cargo && stored + q <= g.depot_cap());
        set(&mut self.shipments[id], g, cargo - q);
        set(&mut self.depots[town], g, stored + q);
        if let Some(f) = self.flow.get_mut(&g) {
            f.loaded = f.loaded.saturating_sub(q.into());
        }
    }
}
