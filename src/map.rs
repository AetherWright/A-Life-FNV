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
