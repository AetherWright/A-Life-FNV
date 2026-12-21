//! Exterior cell centers from NVForever's v0.10.1 tools/stress/stress/tour.py.
//! Links are strategic abstractions. None of these lines are walkable paths.
pub const TOWNS: [(&str, i32, i32); 8] = [
    ("Goodsprings", -18, 0),
    ("Primm", -14, -14),
    ("Mojave Outpost", -21, -25),
    ("Nipton", -8, -23),
    ("Novac", 5, -9),
    ("McCarran Gate", -5, 18),
    ("Nellis Approach", 6, 29),
    ("Jacobstown", -27, 22),
];

// Endpoint indices, travel time in ten-minute steps. Order is part of save v1.
pub const ROADS: [(usize, usize, u8); 10] = [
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
}

impl Formation {
    pub fn of(id: usize) -> Self {
        match id {
            1 | 3 => Self::NcrSupply,
            6 | 7 => Self::NcrPatrol,
            8 => Self::LegionPatrol,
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
        for (i, &(x, y, _)) in ROADS.iter().enumerate() {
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
