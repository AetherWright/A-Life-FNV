//! One strategic clock. Each optional helper owns its own invisible projections.
//! Select owners once per load. Never spawn a local copy on a remote error.
use super::*;
use alife_traffic::{self as fleet, Projection, Reply, Request, CORE, PATROLS, RAIDERS, RPC};
#[cfg(not(feature = "debug-proxies"))]
use nvforever_codemod::refs;
use nvforever_codemod::v03::{mod_interop, SimAgentSnapshot};

const GROUPS: [&str; 3] = [CORE, PATROLS, RAIDERS];

fn remote(module: &str, request: &Request) -> Result<Reply, String> {
    let data = fleet::encode(request)?;
    let bytes = mod_interop::call_mod(module, RPC, &data).map_err(|e| e.message)?;
    fleet::decode(&bytes)
}

pub(super) struct Agent {
    pub id: usize,
    pub pos: Vec3,
    pub online: bool,
    helper: Option<&'static str>,
}

impl Agent {
    fn send(&self, request: Request) -> Result<(), String> {
        let reply = match self.helper {
            Some(module) => remote(module, &request)?,
            None => fleet::apply(&fleet::snapshots(), request)?,
        };
        reply.error.map_or(Ok(()), Err)
    }
    pub fn stage(&self, pos: Vec3) -> Result<(), String> {
        self.send(Request::Stage(self.id, fleet::coords(pos)))
    }
    pub fn retire(&self) -> Result<(), String> {
        self.send(Request::Retire(self.id))
    }
}

#[derive(Default)]
struct Group {
    helper: Option<&'static str>,
    active: usize,
    retry: f32,
    fault: Option<String>,
}

impl Group {
    fn warn(&mut self, message: String) {
        if self.retry == 0. {
            log::write(
                log::Level::Warn,
                &format!("A-Life {}: {message}", self.helper.unwrap_or(CORE)),
            );
            self.retry = 10.;
        }
        self.fault = Some(message);
    }
}

#[derive(Default)]
pub(super) struct Traffic([Group; 3]);

impl Traffic {
    pub fn discover(&mut self) {
        if !cfg!(feature = "debug-proxies") {
            return;
        }
        let exports = mod_interop::list_mod_exports(None);
        for (module, group) in GROUPS.into_iter().zip(&mut self.0).skip(1) {
            if exports
                .iter()
                .any(|e| e.mod_id == module && e.fn_name == RPC)
            {
                group.helper = Some(module);
            }
        }
    }

    pub fn strategic(&mut self, w: &World) -> usize {
        for g in &mut self.0 {
            g.active = 0;
        }
        for id in 0..w.parties.len() {
            if w.locked(id) || w.inactive(id) {
                continue;
            }
            let index = match fleet::owner(id) {
                Some(CORE) => 0,
                Some(PATROLS) => 1,
                Some(RAIDERS) => 2,
                _ => continue,
            };
            self.0[index].active += 1;
        }
        self.0.iter().map(|g| g.active).sum()
    }
    pub fn window(&mut self, rows: Vec<Projection>, staged: u16) {
        fleet::sync_window(rows, staged);
    }
    pub fn report(&self) -> String {
        if !cfg!(feature = "debug-proxies") {
            return format!("Caravans/core {} virtual | Patrols {} virtual | Raiders {} virtual | {} nearby projections | WorldSim gameplay 0",
                self.0[0].active, self.0[1].active, self.0[2].active, fleet::views(&[]).len());
        }
        let local: usize = self
            .0
            .iter()
            .filter(|g| g.helper.is_none())
            .map(|g| g.active)
            .sum();
        let mut parts = vec![if cfg!(feature = "debug-proxies") {
            format!("Caravans/core {local}/64")
        } else {
            format!("Caravans/core {local} virtual")
        }];
        for (name, group) in ["Patrols", "Raiders"].into_iter().zip(&self.0[1..]) {
            parts.push(if group.helper.is_some() {
                if cfg!(feature = "debug-proxies") {
                    format!("{name} {}/64", group.active)
                } else {
                    format!("{name} {} virtual", group.active)
                }
            } else {
                format!("{name} in core ({})", group.active)
            });
        }
        for (id, g) in GROUPS.iter().zip(&self.0) {
            if let Some(e) = &g.fault {
                parts.push(format!("{id} {e}"));
            }
        }
        parts.join(" | ")
    }

    pub fn advance(&mut self, dt: f32) {
        for g in &mut self.0 {
            g.retry = (g.retry - dt.max(0.)).max(0.);
        }
    }

    pub fn visible(&mut self, local: &[SimAgentSnapshot]) -> Vec<Agent> {
        #[cfg(feature = "debug-proxies")]
        let mut result = Vec::new();
        let own = fleet::views(local);
        #[cfg(not(feature = "debug-proxies"))]
        let player = if matches!(
            script::call("GetParentWorldspace", Some(refs::player()), &[]),
            Ok(Value::Form(WASTELAND_NV))
        ) {
            refs::position(refs::player()).ok()
        } else {
            None
        };
        #[cfg(not(feature = "debug-proxies"))]
        {
            own.into_iter()
                .filter(|v| map::live_slot(v.id))
                .map(|v| Agent {
                    id: v.id,
                    pos: fleet::point(v.pos),
                    online: player
                        .is_some_and(|p| (p.x - v.pos[0]).hypot(p.y - v.pos[1]) <= fleet::PRELOAD),
                    helper: None,
                })
                .collect()
        }
        #[cfg(feature = "debug-proxies")]
        for (role, group) in GROUPS.into_iter().zip(&mut self.0).take(2) {
            // Raiders have no live stop yet, so no snapshot transfer is needed.
            let helper = group.helper;
            let from_owner = if let Some(module) = helper {
                match remote(module, &Request::List) {
                    Ok(reply) => reply.views,
                    Err(e) => {
                        group.warn(e);
                        continue;
                    }
                }
            } else {
                vec![]
            };
            let views = if helper.is_some() { &from_owner } else { &own };
            for v in views {
                if fleet::owner(v.id) == Some(role) && v.pos.iter().all(|n| n.is_finite()) {
                    result.push(Agent {
                        id: v.id,
                        pos: fleet::point(v.pos),
                        online: {
                            #[cfg(feature = "debug-proxies")]
                            {
                                v.online
                            }
                            #[cfg(not(feature = "debug-proxies"))]
                            {
                                player.is_some_and(|p| {
                                    (p.x - v.pos[0]).hypot(p.y - v.pos[1]) <= fleet::PRELOAD
                                })
                            }
                        },
                        helper,
                    });
                }
            }
        }
        #[cfg(feature = "debug-proxies")]
        result
    }

    pub fn sync(&mut self, local: &[SimAgentSnapshot], rows: Vec<Projection>) -> usize {
        let mut batches: [Vec<Projection>; 3] = Default::default();
        for row in rows {
            let index = match fleet::owner(row.id) {
                Some(CORE) => 0,
                Some(PATROLS) => 1,
                Some(RAIDERS) => 2,
                _ => continue,
            };
            batches[index].push(row);
        }
        for (rows, group) in batches.into_iter().zip(&mut self.0) {
            let count = rows.len();
            let request = Request::Sync {
                rows,
                register: group.retry == 0.,
            };
            let result = match group.helper {
                Some(module) => remote(module, &request),
                None => fleet::apply(local, request),
            };
            match result {
                Ok(reply) => {
                    group.active = reply.active.min(count);
                    if let Some(error) = reply.error {
                        group.warn(error);
                    } else if group.retry == 0. {
                        group.fault = None;
                    }
                }
                Err(e) => {
                    group.active = 0;
                    group.warn(e);
                }
            }
        }
        self.0.iter().map(|g| g.active).sum()
    }
}

/// Optional visualization: never read these handles to decide live eligibility.
/// The abstract tables and worker RPC remain authoritative even if the host
/// refuses every proxy due to another mod exhausting its WorldSim quota.
#[derive(Default)]
pub(super) struct DebugMarkers {
    enabled: bool,
    warned: bool,
    pub count: usize,
}

impl DebugMarkers {
    pub fn sync(&mut self, rows: &[Projection]) {
        if cfg!(feature = "debug-proxies") {
            return;
        }
        use nvforever_codemod::v03::{world_sim, SimAgentKind, SimAgentSpec};
        let enabled = settings::get().debug;
        if !enabled && !self.enabled {
            return;
        }
        let agents = world_sim::list_sim_agents();
        let key = |id| format!("alife-debug-{id:02}");
        let mut error = None;
        for a in agents
            .iter()
            .filter(|a| a.agent_key.starts_with("alife-debug-"))
        {
            if !enabled || !rows.iter().any(|r| key(r.id) == a.agent_key) {
                if let Err(e) = world_sim::unregister_sim_agent(a.handle) {
                    error = Some(e.message);
                }
            }
        }
        self.count = 0;
        if enabled {
            for r in rows {
                let agent_key = key(r.id);
                let pos = fleet::point(r.pos);
                let result = if let Some(a) = agents.iter().find(|a| a.agent_key == agent_key) {
                    world_sim::update_sim_agent(
                        a.handle,
                        Some(pos),
                        Some(&[]),
                        Some(0.),
                        Some(r.label.as_bytes()),
                    )
                } else {
                    world_sim::register_sim_agent(&SimAgentSpec {
                        agent_key,
                        kind: if r.id < 6 {
                            SimAgentKind::Caravan
                        } else {
                            SimAgentKind::Squad
                        },
                        world_id: WASTELAND_NV,
                        pos,
                        route: vec![],
                        speed: 0.,
                        stream_in_radius: fleet::PRELOAD,
                        stream_out_radius: fleet::STREAM_OUT,
                        tick_interval_secs: 60.,
                        faction_id: None,
                        actor_form: None,
                        payload: r.label.as_bytes().to_vec(),
                    })
                    .map(|_| ())
                };
                match result {
                    Ok(()) => self.count += 1,
                    Err(e) => error = Some(e.message),
                }
            }
        }
        // Keep retrying a failed unregister when debug mode is disabled.
        self.enabled = enabled || error.is_some();
        if let Some(e) = error {
            if !self.warned {
                log::write(
                    log::Level::Warn,
                    &format!("A-Life debug markers unavailable: {e}"),
                );
            }
            self.warned = true;
        } else {
            self.warned = false;
        }
    }
}
