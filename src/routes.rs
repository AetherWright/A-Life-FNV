//! Measured road geometry. Time, deliveries and encounters remain in ten-minute
//! units. The display maps that progress to distance along the same line both ways.
use crate::map::{center, ROADS};

pub type Point = [f32; 3];
pub const LIMIT: usize = 1536;
pub const GAP: f32 = 1250.;
const HUB: f32 = 7200.;

pub fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

pub fn near(p: Point, town: usize) -> bool {
    let [x, y] = center(town);
    (p[0] - x).hypot(p[1] - y) <= HUB
}

#[derive(Debug)]
pub struct Trail {
    points: Vec<Point>,
    offsets: Vec<f32>,
}

impl Trail {
    pub fn new(points: Vec<Point>) -> Option<Self> {
        if !(2..=LIMIT).contains(&points.len())
            || points
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 500_000.)
        {
            return None;
        }
        let mut offsets = vec![0.];
        for pair in points.windows(2) {
            let gap = distance(pair[0], pair[1]);
            if gap < 1. {
                return None;
            }
            offsets.push(offsets.last()? + gap);
        }
        Some(Self { points, offsets })
    }

    pub fn surveyed(road: usize, mut points: Vec<Point>) -> Option<Self> {
        let &(a, b, _) = ROADS.get(road)?;
        if near(*points.first()?, b) {
            points.reverse();
        }
        if !near(points[0], a)
            || !near(*points.last()?, b)
            || points.windows(2).any(|p| distance(p[0], p[1]) > GAP)
        {
            return None;
        }
        let line = Self::new(points)?;
        let [x, y] = center(a);
        let [u, v] = center(b);
        (line.length() <= 2.5 * (x - u).hypot(y - v)).then_some(line)
    }

    // Fixed-width, per-road save key. Avoid a large JSON parse on game load.
    pub fn encode(&self) -> Vec<u8> {
        self.points
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    pub fn decode(road: usize, bytes: &[u8]) -> Option<Self> {
        if bytes.len() > LIMIT * 12 || !bytes.len().is_multiple_of(12) {
            return None;
        }
        let points = bytes
            .as_chunks::<12>()
            .0
            .iter()
            .map(|chunk| {
                std::array::from_fn(|i| {
                    f32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap())
                })
            })
            .collect();
        Self::surveyed(road, points)
    }

    pub fn length(&self) -> f32 {
        *self.offsets.last().unwrap()
    }

    pub fn at(&self, units: f32) -> Point {
        let d = units.clamp(0., self.length());
        let i = self.offsets.partition_point(|&x| x < d).max(1);
        let t = (d - self.offsets[i - 1]) / (self.offsets[i] - self.offsets[i - 1]);
        std::array::from_fn(|k| {
            self.points[i - 1][k] + t * (self.points[i][k] - self.points[i - 1][k])
        })
    }

    pub fn closest(&self, p: Point) -> f32 {
        let mut best = (f32::MAX, 0.);
        for (i, pair) in self.points.windows(2).enumerate() {
            let [a, b] = [pair[0], pair[1]];
            let len = self.offsets[i + 1] - self.offsets[i];
            let along =
                ((0..3).map(|k| (p[k] - a[k]) * (b[k] - a[k])).sum::<f32>() / len).clamp(0., len);
            let q = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * along / len);
            let err = distance(q, p);
            if err < best.0 {
                best = (err, self.offsets[i] + along);
            }
        }
        best.1
    }

    /// Return the bends inside a local walking window, including both ends.
    pub fn section(&self, start: f32, end: f32) -> Vec<Point> {
        let mut out = vec![self.at(start)];
        let mut add = |i: usize| {
            let d = self.offsets[i];
            if d > start.min(end) + 48. && d < start.max(end) - 48. {
                out.push(self.points[i]);
            }
        };
        if end > start {
            (0..self.points.len()).for_each(&mut add);
        } else {
            (0..self.points.len()).rev().for_each(&mut add);
        }
        out.push(self.at(end));
        out
    }
}

/// Locate a lane in the versioned, little-endian local bake. Use the
/// exact same endpoint, length and continuity checks as completed surveys.
pub fn baked(road: usize, bytes: &[u8]) -> Option<Trail> {
    let mut data = bytes.strip_prefix(b"ALR1")?;
    let mut target = None;
    for i in 0..ROADS.len() {
        let (count, body) = data.split_at_checked(2)?;
        let n = u16::from_le_bytes(count.try_into().ok()?) as usize;
        if n > LIMIT {
            return None;
        }
        let (lane, rest) = body.split_at_checked(n * 12)?;
        if i == road && n > 0 {
            target = Some(lane)
        }
        data = rest;
    }
    if !data.is_empty() {
        return None;
    }
    Trail::decode(road, target?)
}
