//! Local walking plans. Recorded turns take priority, then nearby road pieces,
//! then the strategic heading. Query the host only when promoting a party.
use super::*;
use crate::routes::{Point, Trail};

fn xyz(v: Vec3) -> Point {
    [v.x, v.y, v.z]
}
fn vec3([x, y, z]: Point) -> Vec3 {
    Vec3 { x, y, z }
}

#[derive(Default)]
pub(super) struct Walk {
    pub bends: Vec<Vec3>,
    pub mode: &'static str,
    pub terminal: bool,
    origin: Option<Vec3>,
    checkpoint: Option<Vec3>,
    retried: bool,
}

impl Walk {
    // Called every 10s of active walking. Retry once from the observed
    // leader position, preserving the bends after the blocked segment.
    pub fn stalled(&mut self, at: Vec3) -> bool {
        if self.retried
            || self
                .bends
                .last()
                .is_none_or(|&end| distance(at, end) < 130.)
        {
            return false;
        }
        let previous = self.checkpoint.replace(at).or(self.origin);
        if previous.is_none_or(|p| distance(p, at) > 60.) {
            return false;
        }
        self.retried = true;
        self.resume(at);
        let Ok(mut leg) = plan(&[at, self.bends[0]], "terrain") else {
            return false;
        };
        if leg.bends.len() + self.bends.len() > 65 {
            return false;
        }
        leg.bends.extend_from_slice(&self.bends[1..]);
        self.bends = leg.bends;
        true
    }

    // Keep the unvisited suffix when reissuing orders after dialogue or combat.
    pub fn resume(&mut self, at: Vec3) {
        let Some(mut prev) = self.origin else { return };
        let mut best = (f32::MAX, 0);
        for (i, &next) in self.bends.iter().enumerate() {
            let d = [next.x - prev.x, next.y - prev.y, next.z - prev.z];
            let l2 = d.iter().map(|x| x * x).sum::<f32>().max(1.);
            let t = (((at.x - prev.x) * d[0] + (at.y - prev.y) * d[1] + (at.z - prev.z) * d[2])
                / l2)
                .clamp(0., 1.);
            let near = Vec3 {
                x: prev.x + t * d[0],
                y: prev.y + t * d[1],
                z: prev.z + t * d[2],
            };
            let error = distance(near, at);
            if error < best.0 {
                best = (error, i + usize::from(distance(at, next) < 64.));
            }
            prev = next;
        }
        let skip = best.1.min(self.bends.len().saturating_sub(1));
        self.bends.drain(..skip);
        self.origin = Some(at);
        self.checkpoint = Some(at);
    }
}

fn road_piece(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "wastelandroad",
        "scolroad",
        "roadstraight",
        "roadcurve",
        "roadturn",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        && !["sign", "barrier", "debris", "rubble", "block", "rail"]
            .iter()
            .any(|s| name.contains(s))
}

// A road mesh's origin is only a hint. Require a chain near the player,
// ordered along the journey, with no long jumps across gaps or side streets.
fn nearby(here: Vec3, p: Party) -> Option<Trail> {
    let ids =
        spatial_query::refs_in_radius(here, 4800., &["STAT".into(), "SCOL".into()], 128).ok()?;
    let [dx, dy] = p.heading();
    let mut candidates = Vec::new();
    let mut bases = std::collections::BTreeMap::new();
    for id in ids {
        let Ok(base) = refs::base(id) else { continue };
        if !*bases
            .entry(base)
            .or_insert_with(|| forms::editor_id(base).is_some_and(|name| road_piece(&name)))
        {
            continue;
        }
        let Ok(pos) = refs::position(id) else {
            continue;
        };
        let x = pos.x - here.x;
        let y = pos.y - here.y;
        if (x * dy - y * dx).abs() > 1800. || (pos.z - here.z).abs() > 640. {
            continue;
        }
        let Some(z) = spatial_query::sample_terrain_height(pos.x, pos.y) else {
            continue;
        };
        if !z.is_finite() || (z - pos.z).abs() > 240. {
            continue;
        }
        candidates.push((x * dx + y * dy, Vec3 { z: z + 6., ..pos }));
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let pivot = candidates
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| distance(a.1, here).total_cmp(&distance(b.1, here)))?
        .0;
    let mut chain = vec![xyz(candidates[pivot].1)];
    for dir in [-1., 1.] {
        let mut prev = candidates[pivot];
        loop {
            let next = candidates
                .iter()
                .filter_map(|&(dot, q)| {
                    let advance = (dot - prev.0) * dir;
                    let gap = distance(q, prev.1);
                    ((160.0..=2600.0).contains(&gap)
                        && advance >= gap * 0.45
                        && (q.z - prev.1.z).abs() < gap * 0.32)
                        .then_some((gap + (gap - advance) * 2., dot, q))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, dot, q)) = next else { break };
            chain.push(xyz(q));
            prev = (dot, q);
        }
        if dir < 0. {
            chain.reverse();
        }
    }
    Trail::new(chain)
}

// A deliberate test of the distant handoff. Never relocate a surveyed
// party off its route just to force the test to succeed.
pub(super) fn distant(here: Vec3, cell: u32, p: Party, line: Option<&Trail>) -> Option<Vec3> {
    let [dx, dy] = p.heading();
    let closest = line.map(|l| l.closest(xyz(here)));
    (if cfg!(feature = "debug-proxies") {
        vec![5600., 4800., 4000., 3200., 2400.]
    } else {
        vec![8400., 7200., 6400., 5600., 4800., 4000., 3200., 2400.]
    })
    .into_iter()
    .find_map(|d| {
        let start = if let (Some(l), Some(at)) = (line, closest) {
            if distance(here, vec3(l.at(at))) > 1100. {
                return None;
            }
            let off = at + if p.reverse { d } else { -d };
            if !(0. ..=l.length()).contains(&off) {
                return None;
            }
            vec3(l.at(off))
        } else {
            let x = here.x - d * dx;
            let y = here.y - d * dy;
            let z = spatial_query::sample_terrain_height(x, y)? + 6.;
            Vec3 { x, y, z }
        };
        if !(2400. ..=STREAM_IN).contains(&distance(start, here)) {
            return None;
        }
        let pair = positions(here, start)?;
        spawn_cell(here, cell, pair[0])?;
        Some(start)
    })
}

fn window(
    line: &Trail,
    reverse: bool,
    here: Vec3,
    anchor: Vec3,
    staged: bool,
) -> Option<Vec<Vec3>> {
    let dir = if reverse { -1. } else { 1. };
    let closest = line.closest(xyz(here));
    let offset = distance(here, vec3(line.at(closest)));
    if offset > if staged { 1100. } else { STREAM_IN + 256. } {
        return None;
    }
    let mut start = line.closest(xyz(anchor));
    if staged {
        start = closest - dir * 800.;
    } else if distance(here, vec3(line.at(start))) < MIN_START {
        // A late handoff must begin upstream, including on a bend.
        if (start - closest) * dir > 900. {
            return None;
        }
        start = [3400., 2800., 2200.]
            .into_iter()
            .map(|d| (closest - dir * d).clamp(0., line.length()))
            .find(|&d| distance(here, vec3(line.at(d))) >= MIN_START)?;
    }
    start = start.clamp(0., line.length());
    let (exit, cap) = if staged {
        (1500., 4900.)
    } else {
        (
            2800.,
            if cfg!(feature = "debug-proxies") {
                9400.
            } else {
                12500.
            },
        )
    };
    let end =
        (start + dir * ((closest - start) * dir + exit).clamp(800., cap)).clamp(0., line.length());
    let from = vec3(line.at(start));
    if distance(here, from) < 180.
        || distance(here, from) > STREAM_IN + 256.
        || (!staged && distance(from, anchor) > 4400.)
        || (end - start).abs() < 400.
    {
        return None;
    }
    Some(line.section(start, end).into_iter().map(vec3).collect())
}

// Retain visible corners and elevation changes. Only called for short
// sections (at most 56 samples), never on the full recorded route.
fn turns(points: &[Vec3], out: &mut Vec<Vec3>) {
    let a = points[0];
    let b = *points.last().unwrap();
    let axis = [b.x - a.x, b.y - a.y, b.z - a.z];
    let length2 = axis.iter().map(|n| n * n).sum::<f32>().max(1.);
    let mut split = None;
    let mut worst = 40.;
    for (i, p) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let t = (((p.x - a.x) * axis[0] + (p.y - a.y) * axis[1] + (p.z - a.z) * axis[2]) / length2)
            .clamp(0., 1.);
        let error = distance(
            *p,
            Vec3 {
                x: a.x + t * axis[0],
                y: a.y + t * axis[1],
                z: a.z + t * axis[2],
            },
        );
        if error > worst {
            worst = error;
            split = Some(i);
        }
    }
    if let Some(i) = split {
        turns(&points[..=i], out);
        turns(&points[i..], out);
    } else {
        out.push(b);
    }
}

// Empty is the SDK's no-provider response. An explicit path error or
// incomplete route must never turn into an order through a wall.
fn plan(points: &[Vec3], source: &'static str) -> Result<Walk> {
    let mut bends = Vec::new();
    let mut prev = points[0];
    let mut mesh = false;
    // Bound host work even for dense recorded lines. The actor AI also
    // pathfinds between patrol anchors.
    for &goal in points.iter().skip(1) {
        if distance(prev, goal) < 40. {
            continue;
        }
        let path = spatial_query::find_navmesh_path(prev, goal).map_err(message)?;
        if path.is_empty() {
            if source == "terrain" {
                let n = (distance(prev, goal) / 240.).ceil() as usize;
                let mut last = prev;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let x = prev.x + (goal.x - prev.x) * t;
                    let y = prev.y + (goal.y - prev.y) * t;
                    let z = spatial_query::sample_terrain_height(x, y)
                        .ok_or("Terrain unavailable")?
                        + 6.;
                    if !z.is_finite() || (z - last.z).abs() > 100. {
                        return Err("Unsafe slope".into());
                    }
                    last = Vec3 { x, y, z };
                }
            }
            bends.push(goal);
            prev = goal;
        } else {
            if path
                .iter()
                .any(|p| !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite())
                || distance(path[0], prev) > 220.
                || distance(*path.last().unwrap(), goal) > 220.
            {
                return Err("Incomplete navmesh path".into());
            }
            mesh = true;
            let mut travelled = 0.;
            let limit = distance(prev, goal) * 2.5 + 400.;
            for q in path {
                let step = distance(q, prev);
                if step < 40. {
                    continue;
                }
                travelled += step;
                if travelled > limit || (q.z - prev.z).abs() > step * 0.65 + 48. {
                    return Err("Unsafe navmesh detour".into());
                }
                bends.push(q);
                prev = q;
            }
        }
        if bends.len() > 64 {
            return Err("Too many local turns".into());
        }
    }
    if bends.is_empty() {
        return Err("No forward path".into());
    }
    let mode = match (source, mesh) {
        ("recorded", true) => "recorded+mesh",
        ("road", true) => "road+mesh",
        (_, true) => "navmesh",
        _ => source,
    };
    Ok(Walk {
        origin: Some(points[0]),
        bends,
        mode,
        ..Walk::default()
    })
}

pub(super) fn passage(
    here: Vec3,
    cell: u32,
    anchor: Vec3,
    p: Party,
    recorded: Option<&Trail>,
    staged: bool,
    native: bool,
) -> Result<([Vec3; 2], u32, Walk)> {
    let saved = recorded.and_then(|line| window(line, p.reverse, here, anchor, staged));
    let (source, path) = if let Some(points) = saved {
        ("recorded", Some(points))
    } else if recorded.is_some() && (!staged || p.road >= map::LEGACY_ROADS) {
        return Err("Waiting for recorded road".into());
    } else {
        (
            "road",
            nearby(here, p).and_then(|line| window(&line, false, here, anchor, staged)),
        )
    };
    if let Some(points) = path {
        let start = points[0];
        if let (Some(mut pair), Some(actor_cell)) =
            (positions(here, start), spawn_cell(here, cell, start))
        {
            // Preserve a measured road deck above the sampled LAND.
            if source == "recorded" && (start.z - pair[0].z).abs() < 192. {
                let dz = start.z - pair[0].z;
                pair[0] = start;
                pair[1].z += dz;
            }
            if native {
                return Ok((
                    pair,
                    actor_cell,
                    native_goal(here, pair[0], p, recorded, 22000.)?,
                ));
            }
            if points.len()
                > if cfg!(feature = "debug-proxies") {
                    56
                } else {
                    96
                }
            {
                return Err("Road section too dense".into());
            }
            let mut route = vec![pair[0]];
            turns(&points, &mut route);
            return Ok((pair, actor_cell, plan(&route, source)?));
        }
        if source == "recorded" {
            return Err("Recorded road not loaded".into());
        }
    }
    let anchor = if !staged && distance(here, anchor) < MIN_START {
        let [dx, dy] = p.heading();
        if (anchor.x - here.x) * dx + (anchor.y - here.y) * dy > 900. {
            return Err("Party already passing".into());
        }
        [3400., 2700., 2200., 2000.]
            .into_iter()
            .find_map(|d| {
                let x = here.x - dx * d;
                let y = here.y - dy * d;
                let z = spatial_query::sample_terrain_height(x, y)? + 6.;
                let q = Vec3 { x, y, z };
                if (z - here.z).abs() > d * 0.35 {
                    return None;
                }
                spawn_cell(here, cell, q).map(|_| q)
            })
            .ok_or("Waiting for distant approach")?
    } else {
        anchor
    };
    let pair = positions(here, anchor).ok_or("No safe ground for escort")?;
    let actor_cell = spawn_cell(here, cell, pair[0]).ok_or("Waiting for road cell")?;
    if native {
        return Ok((
            pair,
            actor_cell,
            native_goal(here, pair[0], p, recorded, 22000.)?,
        ));
    }
    let goal = destination(here, pair[0], p, staged).ok_or("No safe onward terrain")?;
    Ok((pair, actor_cell, plan(&[pair[0], goal], "terrain")?))
}

/// The game chooses the walkable path. A-Life chooses only a forward route
/// target at the edge of currently available terrain, or the actual hub.
pub(super) fn native_goal(
    here: Vec3,
    at: Vec3,
    p: Party,
    line: Option<&Trail>,
    max_segment: f32,
) -> Result<Walk> {
    let (_, to) = p.endpoints();
    let dir = if p.reverse { -1. } else { 1. };
    let end = center(to);
    let [dx, dy] = p.heading();
    let along = line.map(|l| l.closest(xyz(at)));
    let remain = if let (Some(l), Some(a)) = (line, along) {
        if p.reverse {
            a
        } else {
            l.length() - a
        }
    } else {
        ((end[0] - at.x) * dx + (end[1] - at.y) * dy).max(0.)
    };
    let cap = remain.min(max_segment);
    let mut best = None;
    // Measure only forward sections, never jump to a later branch across
    // a bend. Query at most 45 candidates; use the furthest loaded target.
    let n = (cap / 512.).ceil().clamp(1., 45.) as usize;
    for i in 1..=n {
        let advance = cap * i as f32 / n as f32;
        let terminal = remain - advance < 1.;
        let mut goal = if let (Some(l), Some(a)) = (line, along) {
            vec3(l.at((a + dir * advance).clamp(0., l.length())))
        } else if terminal {
            Vec3 {
                x: end[0],
                y: end[1],
                z: at.z,
            }
        } else {
            Vec3 {
                x: at.x + dx * advance,
                y: at.y + dy * advance,
                z: at.z,
            }
        };
        if (goal.x - here.x).hypot(goal.y - here.y) > fleet::STREAM_OUT - 512. {
            break;
        }
        let Some(z) =
            spatial_query::sample_terrain_height(goal.x, goal.y).filter(|v| v.is_finite())
        else {
            continue;
        };
        if line.is_none() {
            goal.z = z + 6.;
        } else if (goal.z - z).abs() > 192. {
            continue;
        }
        if !terminal && distance(goal, at) < 180. {
            continue;
        }
        best = Some((goal, terminal));
    }
    let (goal, terminal) = best.ok_or("Waiting for next loaded road target")?;
    Ok(Walk {
        bends: vec![goal],
        mode: if line.is_some() {
            "road+native"
        } else {
            "native-heading"
        },
        terminal,
        origin: Some(at),
        checkpoint: Some(at),
        ..Walk::default()
    })
}

pub(super) fn observed_fraction(p: Party, line: Option<&Trail>, at: Vec3) -> Option<f32> {
    if let Some(l) = line {
        let offset = l.closest(xyz(at));
        if distance(at, vec3(l.at(offset))) > 1800. {
            return None;
        }
        let t = offset / l.length();
        return Some(if p.reverse { 1. - t } else { t });
    }
    let (from, to) = p.endpoints();
    let a = center(from);
    let b = center(to);
    let d = [b[0] - a[0], b[1] - a[1]];
    let length2 = d[0] * d[0] + d[1] * d[1];
    let t = ((at.x - a[0]) * d[0] + (at.y - a[1]) * d[1]) / length2;
    let near = [a[0] + d[0] * t, a[1] + d[1] * t];
    ((at.x - near[0]).hypot(at.y - near[1]) <= 1800.).then_some(t.clamp(0., 1.))
}
