//! Measured road geometry. Time, deliveries and encounters remain in ten-minute
//! units. The display maps that progress to distance along the same line both ways.
use crate::map::{center, LEGACY_ROADS, ROADS, TOWNS};

pub type Point = [f32; 3];
pub const LIMIT: usize = 1536;
pub const GAP: f32 = 1250.;
const HUB: f32 = 7200.;

pub fn distance(a: Point, b: Point) -> f32 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    let square = x * x + y * y + z * z;
    // Normal game coordinates fit comfortably in f32; sqrt compiles to
    // a single Wasm instruction instead of two software hypot calls.
    if square.is_finite() && square > 0. {
        square.sqrt()
    } else {
        x.hypot(y).hypot(z)
    }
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

    pub fn surveyed(road: usize, points: Vec<Point>) -> Option<Self> {
        Self::validate(road, points, 2.5)
    }

    fn validate(road: usize, mut points: Vec<Point>, detour: f32) -> Option<Self> {
        if road >= LEGACY_ROADS {
            return None;
        }
        let &(a, b, _) = ROADS.get(road)?;
        if near(*points.first()?, b) {
            points.reverse();
        }
        if !near(points[0], a) || !near(*points.last()?, b) {
            return None;
        }
        let line = Self::new(points)?;
        let [x, y] = center(a);
        let [u, v] = center(b);
        (line.length() <= detour * (x - u).hypot(y - v) && line.valid_gaps()).then_some(line)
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
        Self::from_bytes(road, bytes, 2.5)
    }
    fn from_bytes(road: usize, bytes: &[u8], detour: f32) -> Option<Self> {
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
        Self::validate(road, points, detour)
    }

    fn valid_gaps(&self) -> bool {
        self.points.windows(2).all(|p| distance(p[0], p[1]) <= GAP)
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

/// Bake-local IDs use a compact table, independent of the engine's load slots.
pub fn plugin_table(bytes: &[u8]) -> Option<(Vec<&str>, &[u8])> {
    let Some(mut data) = bytes.strip_prefix(b"ALP1") else {
        return Some((vec!["FalloutNV.esm"], bytes));
    };
    let (&count, tail) = data.split_first()?;
    if !(2..=254).contains(&count) {
        return None;
    }
    data = tail;
    let mut names = Vec::with_capacity(count as usize);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..count {
        let (&len, body) = data.split_first()?;
        let (raw, rest) = body.split_at_checked(len as usize)?;
        let name = std::str::from_utf8(raw).ok()?;
        if name.is_empty()
            || name.contains(['/', '\\', '\0'])
            || !seen.insert(name.to_ascii_lowercase())
        {
            return None;
        }
        names.push(name);
        data = rest;
    }
    if !names[0].eq_ignore_ascii_case("FalloutNV.esm") || !data.starts_with(b"ALR2") {
        return None;
    }
    Some((names, data))
}

pub(crate) fn valid_baked_id(id: u32, count: usize) -> bool {
    id & 0xffffff != 0 && ((id >> 24) as usize) < count
}

pub fn form_identity(bytes: &[u8], id: u32) -> Option<(&str, u32)> {
    let (names, _) = plugin_table(bytes)?;
    valid_baked_id(id, names.len()).then_some(())?;
    Some((names[(id >> 24) as usize], id & 0xffffff))
}

fn split_bake(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, bytes) = plugin_table(bytes)?;
    if let Some(v2) = bytes.strip_prefix(b"ALR2") {
        let (count, data) = v2.split_at_checked(4)?;
        let n = u32::from_le_bytes(count.try_into().ok()?) as usize;
        if n > 8192 {
            return None;
        }
        data.split_at_checked(n * 8)
    } else {
        Some((&[], bytes))
    }
}

/// Sorted exterior grid keys avoid scanning the master or allocating a map on load.
pub fn grid_cell(bytes: &[u8], x: i16, y: i16) -> Option<u32> {
    let (index, _) = split_bake(bytes)?;
    let rows = index.as_chunks::<8>().0;
    let i = rows
        .binary_search_by_key(&(x, y), |r| {
            (
                i16::from_le_bytes([r[0], r[1]]),
                i16::from_le_bytes([r[2], r[3]]),
            )
        })
        .ok()?;
    let id = u32::from_le_bytes(rows[i][4..].try_into().ok()?);
    form_identity(bytes, id).map(|_| id)
}

/// The longer mountain detour is allowed only for baked road 8.
pub fn baked(road: usize, bytes: &[u8]) -> Option<Trail> {
    let mut data = split_bake(bytes)?.1.strip_prefix(b"ALR1")?;
    let mut target = None;
    for i in 0..LEGACY_ROADS {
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
    trailer_parts(data)?;
    Trail::from_bytes(road, target?, if road == 8 { 3.5 } else { 2.5 })
}

// Local FalloutNV.esm IDs, not load-order-dependent runtime form IDs.
// A valid optional AFID trailer follows the ten ALR1 lanes.
fn trailer_parts(data: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (forms, tail) = if let Some(body) = data.strip_prefix(b"AFID") {
        let (&count, rows) = body.split_first()?;
        if count > 24 {
            return None;
        }
        let (entries, tail) = rows.split_at_checked(count as usize * 5)?;
        let mut seen = 0u32;
        for row in entries.as_chunks::<5>().0 {
            let (slot, id) = (row[0], u32::from_le_bytes(row[1..].try_into().ok()?));
            if slot >= 24 || seen & (1 << slot) != 0 || !(1..=0x00ff_ffff).contains(&id) {
                return None;
            }
            seen |= 1 << slot;
        }
        (entries, tail)
    } else {
        (&[][..], data)
    };
    if tail.is_empty() {
        return Some((forms, tail, tail));
    }
    let body = tail.strip_prefix(b"AIDX")?;
    let (size, payload) = body.split_at_checked(4)?;
    let (atlas, rest) =
        payload.split_at_checked(u32::from_le_bytes(size.try_into().ok()?) as usize)?;
    if !rest.is_empty() && !rest.starts_with(b"ARGR") {
        return None;
    }
    Some((forms, atlas, rest))
}

fn trailers(bytes: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let mut data = split_bake(bytes)?.1.strip_prefix(b"ALR1")?;
    for _ in 0..LEGACY_ROADS {
        let (count, body) = data.split_at_checked(2)?;
        let n = u16::from_le_bytes(count.try_into().ok()?) as usize;
        if n > LIMIT {
            return None;
        }
        data = body.get(n * 12..)?;
    }
    trailer_parts(data)
}

pub fn baked_form(bytes: &[u8], role: u8) -> Option<u32> {
    let (forms, _, _) = trailers(bytes)?;
    forms
        .as_chunks::<5>()
        .0
        .iter()
        .find(|r| r[0] == role)
        .map(|r| u32::from_le_bytes(r[1..].try_into().unwrap()))
}

/// Independent optional atlas. Old ALR2 files have no extension.
pub fn atlas_data(bytes: &[u8]) -> Option<&[u8]> {
    let (_, data, _) = trailers(bytes)?;
    (!data.is_empty()).then_some(data)
}

/// Station anchors and lane geometry are generated together. Fail closed on
/// absent markers, unmatched endpoints, excessive gaps or trailing data.
pub struct RangerBake<'a> {
    anchors: [Option<Point>; TOWNS.len()],
    lanes: [&'a [u8]; ROADS.len()],
}
impl<'a> RangerBake<'a> {
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let (_, _, data) = trailers(bytes)?;
        let mut d = data.strip_prefix(b"ARGR")?;
        let (&version, rest) = d.split_first()?;
        if version != 1 {
            return None;
        }
        d = rest;
        let mut anchors = [None; TOWNS.len()];
        for anchor in &mut anchors[crate::map::LEGACY_TOWNS..] {
            let (row, rest) = d.split_at_checked(16)?;
            d = rest;
            let id = u32::from_le_bytes(row[..4].try_into().ok()?);
            let p: Point = std::array::from_fn(|i| {
                f32::from_le_bytes(row[4 + i * 4..8 + i * 4].try_into().unwrap())
            });
            if id == 0 {
                continue;
            }
            if form_identity(bytes, id).is_none()
                || p.iter().any(|v| !v.is_finite() || v.abs() > 500000.)
            {
                return None;
            }
            *anchor = Some(p);
        }
        let mut lanes = [&[][..]; ROADS.len()];
        for lane in &mut lanes[LEGACY_ROADS..] {
            let (count, rest) = d.split_at_checked(2)?;
            let n = u16::from_le_bytes(count.try_into().ok()?) as usize;
            if n == 1 || n > LIMIT {
                return None;
            }
            let (raw, rest) = rest.split_at_checked(n * 12)?;
            d = rest;
            *lane = raw;
        }
        d.is_empty().then_some(Self { anchors, lanes })
    }
    /// None is invalid, Some(None) is an intentionally absent lane.
    pub fn trail(&self, i: usize) -> Option<Option<Trail>> {
        let raw = *self.lanes.get(i)?;
        if raw.is_empty() {
            return Some(None);
        }
        let points: Vec<Point> = raw
            .as_chunks::<12>()
            .0
            .iter()
            .map(|r| {
                std::array::from_fn(|j| f32::from_le_bytes(r[j * 4..j * 4 + 4].try_into().unwrap()))
            })
            .collect();
        let (a, b, _) = ROADS[i];
        let (a, b) = (self.anchors[a]?, self.anchors[b]?);
        if distance(points[0], a) > 300. || distance(*points.last()?, b) > 300. {
            return None;
        }
        let trail = Trail::new(points)?;
        if !trail.valid_gaps() || trail.length() > (distance(a, b) * 4.).max(3000.) {
            return None;
        }
        Some(Some(trail))
    }
}
pub fn ranger_trails(bytes: &[u8]) -> Option<[Option<Trail>; ROADS.len()]> {
    let bake = RangerBake::read(bytes)?;
    let mut out = std::array::from_fn(|_| None);
    for (i, lane) in out.iter_mut().enumerate().skip(LEGACY_ROADS) {
        *lane = bake.trail(i)?;
    }
    Some(out)
}
