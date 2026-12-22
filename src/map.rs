//! Exterior cell centers from NVForever's v0.10.1 tools/stress/stress/tour.py.
//! Links are strategic abstractions. None of these lines are walkable paths.
pub const LEGACY_TOWNS: usize = 8;
pub const LEGACY_ROADS: usize = 10;
pub const PARTY_COUNT: usize = 16;
pub const TOWNS: [(&str, i32, i32); 15] = [
    ("Goodsprings", -18, 0),
    ("Primm", -14, -14),
    ("Mojave Outpost", -21, -25),
    ("Nipton", -8, -23),
    ("Novac", 5, -9),
    ("McCarran Gate", -5, 18),
    ("Nellis Approach", 6, 29),
    ("Jacobstown", -27, 22),
    // These labels have no guessed coordinates. Only baked geometry can
    // activate the Ranger network.
    ("Ranger Station Alpha", 0, 0),
    ("Ranger Station Bravo", 0, 0),
    ("Ranger Station Charlie", 0, 0),
    ("Ranger Station Delta", 0, 0),
    ("Ranger Station Echo", 0, 0),
    ("Ranger Station Foxtrot", 0, 0),
    ("Camp Golf", 0, 0),
];

// Endpoint indices, travel time in ten-minute steps. Order is part of save v1.
pub const ROADS: [(usize, usize, u8); 21] = [
    (0, 1, 12),
    (1, 2, 10),
    (2, 3, 11),
    (1, 3, 8),
    (3, 4, 16),
    (4, 5, 24),
    (5, 6, 13),
    (5, 7, 21),
    (7, 0, 19),
    (0, 5, 18),
    (8, 9, 12),
    (9, 10, 20),
    (10, 11, 12),
    (11, 12, 12),
    (12, 13, 20),
    (13, 8, 16),
    (14, 8, 10),
    (14, 9, 10),
    (14, 11, 10),
    (14, 12, 16),
    (14, 13, 18),
];

pub fn center(town: usize) -> [f32; 2] {
    let (_, x, y) = TOWNS[town];
    [x, y].map(|cell| (cell as f32 + 0.5) * 4096.0)
}

/// Slots are stable in v1 saves. Military contracts take effect at departure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Formation {
    Civilian,
    NcrSupply,
    NcrPatrol,
    LegionPatrol,
    Raider,
    PatrolRanger,
    VeteranRanger,
}

impl Formation {
    pub fn of(id: usize) -> Self {
        match id {
            1 | 3 => Self::NcrSupply,
            6 | 7 => Self::NcrPatrol,
            8 => Self::LegionPatrol,
            12..=14 => Self::PatrolRanger,
            15 => Self::VeteranRanger,
            0..=5 => Self::Civilian,
            _ => Self::Raider,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Civilian => "Road traders",
            Self::NcrSupply => "NCR supply",
            Self::NcrPatrol => "NCR patrol",
            Self::LegionPatrol => "Legion patrol",
            Self::Raider => "Raiders",
            Self::PatrolRanger => "NCR Ranger patrol",
            Self::VeteranRanger => "NCR Veteran Ranger patrol",
        }
    }
    pub fn merchant(self) -> bool {
        matches!(self, Self::Civilian | Self::NcrSupply)
    }
}

/// Travel from a legacy assignment to the nearer end of a contracted road.
/// Unit edges are sufficient on this small unweighted graph.
pub fn contract(id: usize, town: usize) -> Option<usize> {
    let lane = match id {
        1 | 6 => 1, // Mojave Outpost to Primm
        3 | 7 => 5, // McCarran to Novac
        8 => 4,     // Nipton to Novac
        _ => return None,
    };
    let (a, b, _) = ROADS[lane];
    if town == a || town == b {
        return Some(lane);
    }
    let mut reached = [false; TOWNS.len()];
    reached[a] = true;
    reached[b] = true;
    for _ in 0..TOWNS.len() {
        let prev = reached;
        for (i, &(x, y, _)) in ROADS[..LEGACY_ROADS].iter().enumerate() {
            if prev[x] {
                reached[y] = true;
            }
            if prev[y] {
                reached[x] = true;
            }
            if reached[town] {
                return Some(i);
            }
        }
    }
    None
}

pub const fn live_slot(id: usize) -> bool {
    id < 9 || (id >= 12 && id < PARTY_COUNT)
}

/// Deterministic shortest path over validated edges only.
pub fn next_road(from: usize, to: usize, costs: &[u32; ROADS.len()]) -> Option<usize> {
    if from == to {
        return None;
    }
    let mut distance = [u32::MAX; TOWNS.len()];
    let mut used = [false; TOWNS.len()];
    let mut first = [None; TOWNS.len()];
    distance[from] = 0;
    for _ in TOWNS {
        let node = (0..TOWNS.len())
            .filter(|&i| !used[i] && distance[i] != u32::MAX)
            .min_by_key(|&i| (distance[i], i))?;
        if node == to {
            return first[node];
        }
        used[node] = true;
        for (i, &(a, b, _)) in ROADS.iter().enumerate() {
            if costs[i] == 0 {
                continue;
            }
            let n = if a == node {
                b
            } else if b == node {
                a
            } else {
                continue;
            };
            let d = distance[node].saturating_add(costs[i]);
            if d < distance[n] {
                distance[n] = d;
                first[n] = if node == from { Some(i) } else { first[node] };
            }
        }
    }
    None
}
