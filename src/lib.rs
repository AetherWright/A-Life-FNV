//! Deterministic strategic simulation. Only the Wasm adapter calls NVForever.
pub mod map;
pub mod routes;
pub use map::Formation;
use map::{center, ROADS, TOWNS};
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
    2 + ((id / 2 + id / 6) % 3)
}
pub fn cargo_capacity(id: usize) -> u8 {
    if id < 6 {
        (party_size(id) * 3) as u8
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
            ROADS[self.road].2 - self.progress
        } else {
            self.progress
        }
    }
    pub fn heading(&self) -> [f32; 2] {
        let (from, to) = self.endpoints();
        let [ax, ay] = center(from);
        let [bx, by] = center(to);
        let len = (bx - ax).hypot(by - ay);
        [(bx - ax) / len, (by - ay) / len]
    }

    /// Fractional motion is display-only. Arrivals spend a step at the hub.
    pub fn position(&self, fraction: f32) -> [f32; 2] {
        let (from, to) = self.endpoints();
        let a = center(from);
        let b = center(to);
        let t = ((self.progress as f32 + fraction) / ROADS[self.road].2 as f32).clamp(0., 1.);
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
    stock: [u8; TOWNS.len()],
    risk: [u8; ROADS.len()],
    traffic: [u8; ROADS.len()],
    parties: [Party; 12],
    stats: Stats,
    // A single roadside stop per caravan leg. Older saves have none.
    #[serde(default)]
    visited: [bool; 6],
    #[serde(default)]
    patrol_seen: [bool; 3],
    #[serde(default)]
    short: [bool; 2],
    #[serde(default)]
    retail: Retail,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gates: bool,
    // Recompute from the loaded quest before advancing. Never persist quest state.
    #[serde(skip)]
    outpost_locked: bool,
}

impl World {
    pub fn new(cursor: u64) -> Self {
        use Role::*;
        Self {
            version: 1,
            cursor,
            stock: [24, 8, 36, 6, 9, 30, 12, 12],
            risk: [2, 1, 3, 5, 4, 2, 1, 2, 2, 7],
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
            ],
            stats: Stats::default(),
            visited: [false; 6],
            patrol_seen: [false; 3],
            short: [false; 2],
            retail: Retail::default(),
            gates: false,
            outpost_locked: false,
        }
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

    pub fn snapshot(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("fixed integer snapshot")
    }

    pub fn restore(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 8192 {
            return None;
        }
        let w: Self = serde_json::from_slice(bytes).ok()?;
        let initial = Self::new(0);
        if w.version != 1
            || w.stock.iter().any(|&s| s > CAP)
            || w.retail
                .due
                .iter()
                .any(|&n| n > DROP_LIMIT || (!w.retail.enabled && n != 0))
            || w.risk.iter().chain(&w.traffic).any(|&v| v > 10)
            || w.parties
                .iter()
                .zip(initial.parties)
                .enumerate()
                .any(|(id, (p, seed))| {
                    p.role != seed.role
                        || p.road >= ROADS.len()
                        || p.progress > ROADS[p.road].2
                        || p.cargo > cargo_capacity(id)
                        || (p.role != Role::Caravan && p.cargo != 0)
                        || p.cooldown > 6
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
        self.outpost_locked && matches!(id, 1 | 6)
    }

    pub fn apply_outpost_stage(&mut self, enabled: bool, stage: Option<u16>) {
        self.gates = enabled;
        self.outpost_locked = enabled && stage.is_some_and(|n| !matches!(n, 35 | 40));
    }

    pub fn can_stop(&self, id: usize) -> bool {
        !self.locked(id)
            && self.visited.iter().chain(&self.patrol_seen).nth(id) == Some(&false)
            && self.parties[id].progress < ROADS[self.parties[id].road].2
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
            let p = &mut self.parties[id];
            p.cargo = p.cargo.min(units);
        }
    }

    pub fn advance_with_stop(&mut self, target: u64, stop: Option<usize>) -> u64 {
        let stop = stop.filter(|&i| i < 9);
        let count = target.saturating_sub(self.cursor).min(MAX_STEPS);
        for _ in 0..count {
            self.cursor += 1;
            self.step(stop);
        }
        target.saturating_sub(self.cursor)
    }

    fn step(&mut self, stop: Option<usize>) {
        if self.cursor.is_multiple_of(6) {
            // Net hourly production at suppliers and consumption at customers.
            for (s, delta) in self.stock.iter_mut().zip([2, -1, 2, -1, -1, 3, -1, -1]) {
                *s = s.saturating_add_signed(delta).min(CAP);
            }
            for score in self.risk.iter_mut().chain(&mut self.traffic) {
                *score = score.saturating_sub(1);
            }
        }
        for id in 0..self.parties.len() {
            if Some(id) == stop || self.locked(id) {
                continue;
            }
            let p = &mut self.parties[id];
            p.cooldown = p.cooldown.saturating_sub(1);
            if p.progress == ROADS[p.road].2 {
                self.depart(id);
                continue;
            }
            p.progress += 1;
            if p.progress == ROADS[p.road].2 {
                let town = p.endpoints().1;
                let amount = p.cargo.min(CAP - self.stock[town]);
                self.stock[town] += amount;
                p.cargo -= amount;
                self.stats.delivered = self.stats.delivered.saturating_add(amount.into());
                if self.retail.enabled && amount > 0 {
                    if let Some(slot) = RETAIL_TOWNS.iter().position(|&t| t == town) {
                        self.retail.due[slot] = (self.retail.due[slot] + amount).min(DROP_LIMIT);
                    }
                }
            }
        }
        self.encounters(stop);
    }

    fn depart(&mut self, id: usize) {
        let p = self.parties[id];
        let town = p.endpoints().1;
        let available = self.stock[town].saturating_sub(RESERVE);
        let mut best = i32::MIN;
        let mut next = p.road;
        for (r, &(a, b, _)) in ROADS.iter().enumerate() {
            if town != a && town != b {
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
                    *j != id && !self.locked(*j) && other.role == p.role && other.road == r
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
                }
                Role::Patrol => 4 * risk + traffic,
                Role::Raider => 3 * traffic + risk,
            } - 14 * competing
                - if r == p.road { 7 } else { 0 };
            if score > best {
                best = score;
                next = r;
            }
        }
        next = map::contract(id, town).unwrap_or(next);
        let p = &mut self.parties[id];
        p.road = next;
        p.reverse = ROADS[next].1 == town;
        p.progress = 0;
        match p.role {
            Role::Caravan => {
                self.visited[id] = false;
                let amount = available.min(cargo_capacity(id) - p.cargo);
                self.stock[town] -= amount;
                p.cargo += amount;
                self.traffic[next] = (self.traffic[next] + 3).min(10);
            }
            Role::Patrol => {
                self.patrol_seen[id - 6] = false;
                if let Some(short) = self.short.get_mut(id - 6) {
                    *short = self.stock[town] == 0;
                    if !*short {
                        self.stock[town] -= 1;
                    }
                }
                let reduction = if self.short.get(id - 6) == Some(&true) {
                    0
                } else {
                    2
                };
                self.risk[next] = self.risk[next].saturating_sub(reduction);
            }
            Role::Raider => self.risk[next] = (self.risk[next] + 1).min(10),
        }
    }

    fn encounters(&mut self, stop: Option<usize>) {
        // Adjacent offsets include parties crossing between ticks on odd-length roads.
        for id in 0..self.parties.len() {
            let raider = self.parties[id];
            if raider.role != Role::Raider || raider.cooldown != 0 {
                continue;
            }
            let close =
                |p: &Party| p.road == raider.road && p.offset().abs_diff(raider.offset()) <= 1;
            let locked = self.outpost_locked;
            let risk = &mut self.risk[raider.road];
            if self.parties.iter().enumerate().any(|(i, p)| {
                Some(i) != stop
                    && !(locked && i == 6)
                    && p.role == Role::Patrol
                    && close(p)
                    && self.short.get(i - 6) != Some(&true)
            }) {
                self.stats.repelled = self.stats.repelled.saturating_add(1);
                *risk = risk.saturating_sub(3);
                let p = &mut self.parties[id];
                p.reverse = !p.reverse;
                p.progress = ROADS[p.road].2 - p.progress;
            } else if let Some((_, victim)) =
                self.parties.iter_mut().enumerate().find(|(i, p)| {
                    Some(*i) != stop && !(locked && *i == 1) && close(p) && p.cargo > 0
                })
            {
                let taken = victim.cargo.min(3);
                victim.cargo -= taken;
                self.stats.stolen = self.stats.stolen.saturating_add(taken.into());
                *risk = (*risk + 4).min(10);
            } else {
                continue;
            }
            self.parties[id].cooldown = 6;
        }
    }
}
