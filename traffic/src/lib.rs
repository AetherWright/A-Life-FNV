//! The simulation sends road positions to the code mod that owns each group.
//! Engine handles are always looked up and used inside that owner's store.
#![cfg(target_arch = "wasm32")]
use nvforever_codemod::{
    types::Vec3,
    v03::{world_sim, SimAgentKind, SimAgentSnapshot, SimAgentSpec, SimAgentState},
};
use serde::{Deserialize, Serialize};

pub const WORLD: u32 = 0x000D_A726;
pub const STREAM_IN: f32 = 6144.;
pub const STREAM_OUT: f32 = 8192.;
pub const CORE: &str = "alife-fnv";
pub const PATROLS: &str = "alife-patrols";
pub const RAIDERS: &str = "alife-raiders";
pub const RPC: &str = "traffic_v1";

pub fn owner(id: usize) -> Option<&'static str> {
    match id {
        0..=5 => Some(CORE),
        6..=8 => Some(PATROLS),
        9..=11 => Some(RAIDERS),
        _ => None,
    }
}

pub fn coords(p: Vec3) -> [f32; 3] {
    [p.x, p.y, p.z]
}
pub fn point([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3 { x, y, z }
}

#[derive(Serialize, Deserialize)]
pub struct Projection {
    pub id: usize,
    pub pos: [f32; 3],
    pub dest: [f32; 3],
    pub speed: f32,
    pub label: String,
}

#[derive(Serialize, Deserialize)]
pub struct View {
    pub id: usize,
    pub pos: [f32; 3],
    pub online: bool,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    List,
    Sync {
        rows: Vec<Projection>,
        register: bool,
    },
    Stage(usize, [f32; 3]),
    Retire(usize),
}

#[derive(Default, Serialize, Deserialize)]
pub struct Reply {
    pub active: usize,
    pub error: Option<String>,
    pub views: Vec<View>,
}

fn valid(pos: [f32; 3]) -> bool {
    pos.iter().all(|v| v.is_finite() && v.abs() <= 500_000.)
}

impl Request {
    pub fn check(&self, module: &str) -> bool {
        let owns = |id| owner(id) == Some(module);
        match self {
            Self::List => true,
            Self::Sync { rows, .. } => {
                rows.len() <= 64
                    && rows.iter().enumerate().all(|(i, row)| {
                        owns(row.id)
                            && valid(row.pos)
                            && valid(row.dest)
                            && (0.0..=2000.).contains(&row.speed)
                            && row.label.len() <= 96
                            && !rows[..i].iter().any(|prev| prev.id == row.id)
                    })
            }
            Self::Stage(id, pos) => module == PATROLS && owns(*id) && valid(*pos),
            Self::Retire(id) => module == PATROLS && owns(*id),
        }
    }
}

fn key(id: usize) -> String {
    format!("mojave-{id:02}")
}

pub fn views(agents: &[SimAgentSnapshot]) -> Vec<View> {
    agents
        .iter()
        .filter_map(|a| {
            let id = a.agent_key.strip_prefix("mojave-")?.parse().ok()?;
            if owner(id).is_none() || a.agent_key != key(id) || a.world_id != WORLD {
                return None;
            }
            Some(View {
                id,
                pos: coords(a.pos),
                online: a.state == SimAgentState::MaterializedOnline,
            })
        })
        .collect()
}

pub fn clear() {
    for a in world_sim::list_sim_agents() {
        if let Err(e) = world_sim::unregister_sim_agent(a.handle) {
            nvforever_codemod::log::write(nvforever_codemod::log::Level::Warn, &e.message);
        }
    }
}

pub fn apply(agents: &[SimAgentSnapshot], request: Request) -> Result<Reply, String> {
    let mut reply = Reply::default();
    match request {
        Request::List => reply.views = views(agents),
        Request::Stage(id, _) | Request::Retire(id) => {
            let name = key(id);
            let a = agents
                .iter()
                .find(|a| a.agent_key == name)
                .ok_or("Party projection missing")?;
            if let Request::Stage(_, pos) = request {
                world_sim::update_sim_agent(a.handle, Some(point(pos)), Some(&[]), Some(0.), None)
            } else {
                world_sim::unregister_sim_agent(a.handle)
            }
            .map_err(|e| e.message)?;
        }
        Request::Sync { rows, register } => {
            for row in rows {
                let agent_key = key(row.id);
                let pos = point(row.pos);
                let route = [point(row.dest)];
                let payload = row.label.into_bytes();
                let result = if let Some(a) = agents.iter().find(|a| a.agent_key == agent_key) {
                    world_sim::update_sim_agent(
                        a.handle,
                        Some(pos),
                        Some(&route),
                        Some(row.speed),
                        Some(&payload),
                    )
                } else if register {
                    world_sim::register_sim_agent(&SimAgentSpec {
                        agent_key,
                        kind: if owner(row.id) == Some(CORE) {
                            SimAgentKind::Caravan
                        } else {
                            SimAgentKind::Squad
                        },
                        world_id: WORLD,
                        pos,
                        route: route.to_vec(),
                        speed: row.speed,
                        stream_in_radius: STREAM_IN,
                        stream_out_radius: STREAM_OUT,
                        tick_interval_secs: 60.,
                        faction_id: None,
                        actor_form: None,
                        payload,
                    })
                    .map(|_| ())
                } else {
                    continue;
                };
                match result {
                    Ok(()) => reply.active += 1,
                    Err(e) => reply.error = Some(e.message),
                }
            }
        }
    }
    Ok(reply)
}

pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let data = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if data.len() > 8192 {
        return Err("Traffic message exceeds 8192 bytes".into());
    }
    Ok(data)
}

pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    if bytes.len() > 8192 {
        return Err("Traffic message exceeds 8192 bytes".into());
    }
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}
