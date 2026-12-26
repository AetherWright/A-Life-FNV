//! Optional, per-save road surveys. Only explicitly completed walks are saved.
use super::*;
use crate::routes::{distance, near, Point, Trail, GAP, LIMIT};
use nvforever_codemod::refs;

#[derive(Default)]
pub(super) struct Survey {
    baked: [bool; ROADS.len()],
    paths: [Option<Trail>; ROADS.len()],
    recording: Option<(usize, Vec<Point>)>,
    note: String,
}

fn key(i: usize) -> String {
    format!("road-v1-{i}")
}
fn player() -> Option<Point> {
    let id = refs::player();
    if !matches!(
        script::call("GetParentWorldspace", Some(id), &[]),
        Ok(Value::Form(WASTELAND_NV))
    ) {
        return None;
    }
    let p = refs::position(id).ok()?;
    let point = [p.x, p.y, p.z];
    point.iter().all(|x| x.is_finite()).then_some(point)
}

fn raw_bake() -> &'static [u8] {
    // The ZIP baker can populate this data slot after compilation.
    static SLOT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/roads.bin"));
    let data = std::hint::black_box(SLOT);
    let len = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;
    data[20..].get(..len).unwrap_or_default()
}

/// The pinned forms API distinguishes an unloaded plugin from a loaded
/// plugin with no record at local ID zero. Never use zero as an actual form.
fn available() -> bool {
    use nvforever_codemod::{forms, types::ErrorCode};
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let data = raw_bake();
        let Some((names, _)) = crate::routes::plugin_table(data) else {
            log::write(log::Level::Warn, "A-Life: invalid baked plugin table");
            return false;
        };
        if names.len() == 1 {
            return true;
        }
        for name in names {
            if let Err(e) = forms::resolve(name, 0) {
                if e.code != ErrorCode::NotFound {
                    log::write(log::Level::Warn, &format!(
                        "A-Life: cannot verify baked plugin {name}: {}. Re-bake the active load order.", e.message));
                    return false;
                }
            }
        }
        true
    })
}

pub(super) fn bake() -> &'static [u8] {
    if available() {
        raw_bake()
    } else {
        &[]
    }
}

/// The legacy lane/role trailers contain only base IDs. Cache the
/// already-validated ALR2 body, rather than reparsing 85 plugin names for
/// every road, role, and game tick.
pub(super) fn base_bake() -> &'static [u8] {
    static BODY: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();
    BODY.get_or_init(|| crate::routes::plugin_table(bake()).map_or(&[][..], |(_, body)| body))
}
pub(super) fn plugin_report() -> String {
    if raw_bake().is_empty() {
        return "No baked plugin data".into();
    }
    let Some((names, _)) = crate::routes::plugin_table(raw_bake()) else {
        return "Invalid baked plugin table".into();
    };
    format!(
        "Baked plugin order ({}; {}): {}",
        names.len(),
        if available() {
            "available"
        } else {
            "disabled: missing/unverified plugin"
        },
        names.join(" -> ")
    )
}

pub(super) fn atlas() -> Option<&'static crate::atlas::Atlas> {
    static ATLAS: std::sync::OnceLock<Option<crate::atlas::Atlas>> = std::sync::OnceLock::new();
    ATLAS
        .get_or_init(|| crate::atlas::Atlas::from_bake(bake()))
        .as_ref()
}

impl Survey {
    pub fn load(&mut self) {
        let lanes = base_bake();
        if lanes.is_empty() && !cfg!(feature = "debug-proxies") {
            let note = if raw_bake().is_empty() {
                "A-Life: no baked map. Run mojave.py from the A-Life FNV GitHub page for better road traffic."
            } else {
                "A-Life: baked plugin data unavailable. Re-bake the active load order; using automatic roads."
            };
            log::write(log::Level::Warn, note);
            if settings::get().notice {
                let _ = nvforever_codemod::ui::show_message(note);
            }
        }
        let extra = crate::routes::ranger_trails(lanes);
        if let Some(extra) = extra {
            for (i, trail) in extra.into_iter().enumerate().skip(map::LEGACY_ROADS) {
                self.baked[i] = trail.is_some();
                self.paths[i] = trail;
            }
        }
        for (i, path) in self.paths.iter_mut().enumerate().take(map::LEGACY_ROADS) {
            if let Some(bytes) = storage::get(&key(i)) {
                *path = Trail::decode(i, &bytes);
                if path.is_none() {
                    log::write(log::Level::Warn, "A-Life ignored invalid road data");
                }
            }
            if path.is_none() {
                *path = crate::routes::baked(i, lanes);
                self.baked[i] = path.is_some();
            }
        }
    }

    pub fn configure(&self, w: &mut World) {
        let mut costs = [0; ROADS.len()];
        let mut priority = [0; ROADS.len()];
        let mut hub_cut = [0u32; TOWNS.len()];
        let mut hub_hostile = [0u32; TOWNS.len()];
        let mut hub_merchants = [0u32; map::LEGACY_TOWNS];
        let mut hub_doors = [0u32; map::LEGACY_TOWNS];
        if let Some(atlas) = atlas() {
            for (n, row) in atlas.nodes.iter().zip(&atlas.logistics) {
                if let Some(h) = n.hub {
                    let i = h as usize;
                    hub_cut[i] += u32::from(row.cut || row.bridge_end);
                    hub_hostile[i] += u32::from(row.evidence[1]);
                    if n.hub_distance <= 30000 {
                        hub_merchants[i] += u32::from(row.evidence[2]);
                        hub_doors[i] += u32::from(row.evidence[3]);
                    }
                }
                if let Some(i) = TOWNS
                    .iter()
                    .enumerate()
                    .skip(map::LEGACY_TOWNS)
                    .find_map(|(i, t)| n.name.eq_ignore_ascii_case(t.0).then_some(i))
                {
                    hub_cut[i] += u32::from(row.cut || row.bridge_end);
                    hub_hostile[i] += u32::from(row.evidence[1]);
                }
            }
        }
        for (r, (a, b, _)) in ROADS.iter().copied().enumerate() {
            let Some(line) = &self.paths[r] else { continue };
            let mut cost = (line.length() / 512.).ceil() as u32;
            let cut = (hub_cut[a] + hub_cut[b]).min(10);
            let hostile = (hub_hostile[a] + hub_hostile[b]).min(10);
            priority[r] = (cut + hostile).min(12) as u8;
            if r < map::LEGACY_ROADS {
                let merchants = (hub_merchants[a] + hub_merchants[b]).min(10);
                if let Some(p) = atlas().and_then(|a| a.profiles[r]) {
                    cost = cost
                        .saturating_add(u32::from(100 - p.painted_percent) / 5)
                        .saturating_add(u32::from(p.grade_permille) / 100);
                }
                cost = cost
                    .saturating_add(cut + hostile * 2)
                    .saturating_sub(merchants);
            }
            costs[r] = cost.max(1);
        }
        let ranger_forms = [17, 18].map(|slot| {
            crate::routes::baked_form(base_bake(), slot)
                .and_then(|id| nvforever_codemod::forms::resolve("FalloutNV.esm", id).ok())
                .is_some_and(|id| {
                    nvforever_codemod::forms::form_type(id).is_ok_and(|t| t == "NPC_")
                })
        });
        w.configure_network(costs, ranger_forms, priority);
        w.configure_reserves(std::array::from_fn(|i| {
            20 + (hub_merchants[i] / 2 + hub_doors[i] / 4).min(4) as u8
        }));
    }
    pub fn is_baked(&self, road: usize) -> bool {
        self.baked[road]
    }

    pub fn clear() {
        for i in 0..ROADS.len() {
            if let Err(e) = storage::remove(&key(i)) {
                log::write(log::Level::Warn, &e.message);
            }
        }
    }

    pub fn get(&self, p: Party) -> Option<&Trail> {
        self.paths[p.road].as_ref()
    }

    pub fn projection(&self, p: Party, fraction: f32) -> Option<(Point, Point, f32)> {
        let path = self.get(p)?;
        let t = ((p.progress as f32 + fraction) / f32::from(p.duration())).clamp(0., 1.);
        let dir = if p.reverse { -1. } else { 1. };
        let d = path.length() * if p.reverse { 1. - t } else { t };
        Some((path.at(d), path.at(d + dir * 240.), path.length()))
    }

    pub fn sample(&mut self, jumped: bool) {
        let Some((_, points)) = &mut self.recording else {
            return;
        };
        let failure = match player() {
            None => "left the Mojave",
            Some(p) => {
                let gap = distance(*points.last().unwrap(), p);
                if jumped || gap > GAP {
                    "travel gap"
                } else if gap < 240. {
                    return;
                } else if points.len() >= LIMIT {
                    "route too long"
                } else {
                    points.push(p);
                    return;
                }
            }
        };
        self.recording = None;
        self.note = format!("Survey cancelled ({failure})");
        log::write(log::Level::Warn, &self.note);
    }

    pub fn report(&self, i: usize) -> String {
        let Some(&(a, b, _)) = ROADS.get(i) else {
            return "Use ALife_Road 0 through 20".into();
        };
        let mode = self.paths[i]
            .as_ref()
            .map(|t| {
                format!(
                    "{} {:.0} units",
                    if self.baked[i] { "baked" } else { "recorded" },
                    t.length()
                )
            })
            .unwrap_or_else(|| {
                if i >= map::LEGACY_ROADS {
                    "unavailable (bake required)".into()
                } else {
                    "automatic".into()
                }
            });
        let state = self
            .recording
            .as_ref()
            .map(|(road, points)| format!("recording road {road}, {} points", points.len()))
            .unwrap_or_else(|| self.note.clone());
        let profile = if self.baked[i] {
            atlas()
                .and_then(|a| a.profiles.get(i).copied().flatten())
                .map_or(String::new(), |p| {
                    format!(
                        " | mapped climb {} / descent {} | max grade {:.1}% | road paint {}%",
                        p.ascent,
                        p.descent,
                        p.grade_permille as f32 / 10.,
                        p.painted_percent
                    )
                })
        } else {
            String::new()
        };
        format!(
            "Road {i} {} - {} | {mode} | {state}{profile}",
            TOWNS[a].0, TOWNS[b].0
        )
    }

    pub fn command(&mut self, n: i32) -> String {
        if n == -2 {
            self.recording = None;
            self.note.clear();
            return "Recording cancelled, saved roads unchanged".into();
        }
        if n == -1 {
            let Some((i, points)) = &self.recording else {
                return format!("No recording. {}", self.note);
            };
            let i = *i;
            let Some(p) = player() else {
                return "Finish in the Mojave".into();
            };
            if distance(*points.last().unwrap(), p) > GAP {
                return "Gap too large to finish".into();
            }
            let mut data = points.clone();
            if distance(*data.last().unwrap(), p) > 24. {
                data.push(p);
            }
            let Some(path) = Trail::surveyed(i, data) else {
                return "Walk to the opposite town before finishing".into();
            };
            if let Err(e) = storage::set(&key(i), &path.encode()) {
                return e.message;
            }
            self.baked[i] = false;
            self.paths[i] = Some(path);
            self.recording = None;
            self.note = "Survey complete".into();
            return self.report(i);
        }
        let i = n as usize;
        if i >= map::LEGACY_ROADS {
            return "Only roads 0-9 can be surveyed; Ranger links are baked.".into();
        }
        let Some(&(a, b, _)) = ROADS.get(i) else {
            return "Use 0-9 to start, -1 to finish, -2 to cancel".into();
        };
        if self.recording.is_some() {
            return "Already recording. Use -1 to finish or -2 to cancel".into();
        }
        let Some(p) = player() else {
            return "Start outdoors in the Mojave".into();
        };
        if !near(p, a) && !near(p, b) {
            return format!("Start near {} or {}", TOWNS[a].0, TOWNS[b].0);
        }
        self.recording = Some((i, vec![p]));
        self.note.clear();
        self.report(i)
    }
}
