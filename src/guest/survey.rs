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

pub(super) fn bake() -> &'static [u8] {
    // The ZIP baker can populate this data slot after compilation.
    static SLOT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/roads.bin"));
    let data = std::hint::black_box(SLOT);
    let len = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;
    data[20..].get(..len).unwrap_or_default()
}

pub(super) fn atlas() -> Option<&'static crate::atlas::Atlas> {
    static ATLAS: std::sync::OnceLock<Option<crate::atlas::Atlas>> = std::sync::OnceLock::new();
    ATLAS
        .get_or_init(|| crate::atlas::Atlas::from_bake(bake()))
        .as_ref()
}

impl Survey {
    pub fn load(&mut self) {
        let lanes = bake();
        if lanes.is_empty() && !cfg!(feature = "debug-proxies") {
            let note = "A-Life: no baked map. Run mojave.py from the A-Life FNV GitHub page for better road traffic.";
            log::write(log::Level::Warn, note);
            if settings::get().notice {
                let _ = nvforever_codemod::ui::show_message(note);
            }
        }
        for (i, path) in self.paths.iter_mut().enumerate() {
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
        let t = ((p.progress as f32 + fraction) / f32::from(ROADS[p.road].2)).clamp(0., 1.);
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
            return "Use ALife_Road 0 through 9".into();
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
            .unwrap_or_else(|| "automatic".into());
        let state = self
            .recording
            .as_ref()
            .map(|(road, points)| format!("recording road {road}, {} points", points.len()))
            .unwrap_or_else(|| self.note.clone());
        let profile = if self.baked[i] {
            atlas()
                .and_then(|a| a.profiles[i])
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
