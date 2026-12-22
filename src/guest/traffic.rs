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

    pub fn report(&self) -> String {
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
