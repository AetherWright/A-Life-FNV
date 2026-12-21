//! NVForever 0.3 gameplay guest. All sim handles belong to this session only.
use super::*;
use nvforever_codemod::{
    events, export_codemod_v03, game_time, log, script, storage,
    types::Vec3,
    v02::spatial_query,
    v03::{events_v03, world_sim, CodeModV03, EventKindV03, EventV03, SimAgentKind, SimAgentSpec},
    CallCtx, Event, Value,
};
use std::cell::{Cell, RefCell};

const KEY: &str = "mojave";
const WASTELAND_NV: u32 = 0x000D_A726;

struct Mojave;
#[derive(Default)]
struct Session {
    world: Option<World>,
    blocked: bool,
    elapsed: f32,
    retry: f32,
    active: usize,
}

thread_local! {
    static TRACK_ID: Cell<u32> = const { Cell::new(0) };
    static SESSION: RefCell<Session> = RefCell::default();
}

impl CodeModV03 for Mojave {
    fn init() -> Result<(), String> {
        use events::Kind::*;
        for kind in [GameLoaded, NewGame, BeforeSave, Tick] {
            events::subscribe(events::Filter {
                kind,
                subject: None,
                form: None,
            })
            .map_err(|e| e.message)?;
        }
        events_v03::subscribe_v03(EventKindV03::SimAgentMaterialized);
        events_v03::subscribe_v03(EventKindV03::SimAgentDematerialized);
        script::register("ALife_Status", &[], script::ParamType::Text).map_err(|e| e.message)?;
        let id = script::register(
            "ALife_Track",
            &[script::Param {
                name: "party".into(),
                kind: script::ParamType::Int,
                optional: false,
            }],
            script::ParamType::Text,
        )
        .map_err(|e| e.message)?;
        TRACK_ID.set(id);
        Ok(())
    }

    fn on_event(event: Event) {
        SESSION.with_borrow_mut(|s| match event {
            Event::GameLoaded => s.reset(false),
            Event::NewGame => s.reset(true),
            Event::BeforeSave => s.save(),
            Event::Tick(dt) => s.tick(dt),
            _ => (),
        });
    }

    fn on_event_v03(event: EventV03) {
        let (action, agent) = match event {
            EventV03::SimAgentMaterialized(a) => ("nearby", a),
            EventV03::SimAgentDematerialized(a) => ("off-screen", a),
            _ => return,
        };
        log::write(
            log::Level::Info,
            &format!("A-Life {} {action}", agent.agent_key),
        );
    }

    fn call_function(id: u32, args: &[Value], _: &CallCtx) -> Result<Value, String> {
        if id == TRACK_ID.get() {
            let index = args
                .first()
                .and_then(Value::as_int)
                .and_then(|n| usize::try_from(n).ok());
            return SESSION.with_borrow(|s| {
                let Some(w) = &s.world else { return Ok(Value::Text(s.status())); };
                let Some(p) = index.and_then(|i| w.parties.get(i)) else {
                    return Ok(Value::Text("Use ALife_Track 0 through 11".into()));
                };
                let (from,to) = p.endpoints();
                Ok(Value::Text(format!("{:?} | {} to {} | {}/{} | cargo {} | road risk {}/10 | destination stock {}/{}",
                    p.role, TOWNS[from].0, TOWNS[to].0, p.progress, ROADS[p.road].2,
                    p.cargo,w.risk[p.road],w.stock[to],CAP)))
            });
        }
        Ok(Value::Text(SESSION.with_borrow(Session::status)))
    }
}

impl Session {
    fn status(&self) -> String {
        let Some(w) = &self.world else {
            return if self.blocked {
                "A-Life paused: unsupported save"
            } else {
                "A-Life awaiting first tick"
            }
            .into();
        };
        format!(
            "A-Life {}/{} agents | step {} | delivered {} | stolen {} | repelled {}",
            self.active,
            w.parties.len(),
            w.cursor,
            w.stats.delivered,
            w.stats.stolen,
            w.stats.repelled
        )
    }

    fn reset(&mut self, fresh: bool) {
        *self = Self::default();
        if fresh {
            if let Err(e) = storage::remove(KEY) {
                log::write(log::Level::Warn, &e.message);
            }
        }
        // Remove only our own old visual projections on a same-session reload.
        for agent in world_sim::list_sim_agents() {
            if let Err(e) = world_sim::unregister_sim_agent(agent.handle) {
                log::write(log::Level::Warn, &e.message);
            }
        }
    }

    fn save(&self) {
        if let Some(w) = &self.world {
            if let Err(e) = storage::set(KEY, &w.snapshot()) {
                log::write(log::Level::Error, &e.message);
            }
        }
    }

    fn tick(&mut self, dt: f32) {
        if self.blocked || game_time::in_menu_mode() {
            return;
        }
        let time = game_time::game_days_passed() * STEPS_PER_DAY as f64;
        if !time.is_finite() || time < 0.0 {
            return;
        }
        let now = time as u64;
        let first = self.world.is_none();
        if first {
            self.world = match storage::get(KEY) {
                Some(data) => World::restore(&data),
                None => Some(World::new(now)),
            };
        }
        let Some(w) = self.world.as_mut() else {
            self.blocked = true;
            log::write(
                log::Level::Error,
                "A-Life invalid or unsupported snapshot. Preserving original data.",
            );
            return;
        };
        let changed = now > w.cursor;
        // Skip intermediate catch-up hops after sleep or fast travel.
        if w.advance(now) != 0 {
            return;
        }
        self.elapsed += dt.max(0.0);
        self.retry = (self.retry - dt.max(0.0)).max(0.0);
        if !first && !changed && self.elapsed < 0.5 {
            return;
        }
        self.elapsed = 0.0;
        let fraction = (time - w.cursor as f64).clamp(0.0, 1.0) as f32;
        let scale = game_time::time_scale();
        let agents = world_sim::list_sim_agents();
        let mut active = 0;
        let mut error = None;
        for (id, p) in w.parties.iter().enumerate() {
            let key = format!("mojave-{id:02}");
            let [x, y] = p.position(fraction);
            let z = spatial_query::sample_terrain_height(x, y)
                .filter(|z| z.is_finite())
                .unwrap_or(8370.);
            let pos = Vec3 { x, y, z };
            let (from, to) = p.endpoints();
            let [tx, ty] = center(to);
            let route = [Vec3 { x: tx, y: ty, z }];
            // Let the engine interpolate toward one endpoint between corrections.
            let [sx, sy] = center(from);
            let speed = ((tx - sx).hypot(ty - sy) * scale / (600.0 * f32::from(ROADS[p.road].2)))
                .clamp(0., 2000.);
            let payload = format!("{:?} {from}->{to} cargo={}", p.role, p.cargo).into_bytes();
            let result = if let Some(a) = agents.iter().find(|a| a.agent_key == key) {
                world_sim::update_sim_agent(
                    a.handle,
                    Some(pos),
                    Some(&route),
                    Some(speed),
                    Some(&payload),
                )
            } else if self.retry == 0.0 {
                world_sim::register_sim_agent(&SimAgentSpec {
                    agent_key: key,
                    kind: if p.role == Role::Caravan {
                        SimAgentKind::Caravan
                    } else {
                        SimAgentKind::Squad
                    },
                    world_id: WASTELAND_NV,
                    pos,
                    route: route.to_vec(),
                    speed,
                    stream_in_radius: 4096.,
                    stream_out_radius: 5120.,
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
                Ok(()) => active += 1,
                Err(e) => error = Some(e.message),
            }
        }
        if let Some(msg) = error {
            if self.retry == 0.0 {
                log::write(log::Level::Warn, &format!("A-Life projection: {msg}"));
                self.retry = 10.;
            }
        }
        self.active = active;
        if first || changed {
            self.save();
        }
        if first {
            log::write(log::Level::Info, &self.status());
        }
    }
}

export_codemod_v03!(Mojave);
