//! NVForever 0.3 gameplay guest. All sim handles belong to this session only.
mod roadside;
mod settings;
mod shops;
mod survey;
mod traffic;
use super::*;
use alife_traffic::{self as fleet, PRELOAD as STREAM_IN, WORLD as WASTELAND_NV};
use nvforever_codemod::{
    events, export_codemod_v03, game_time, log, script, storage,
    types::Vec3,
    v02::{
        events_v02, spatial_query, DialogueChoiceEvent, DialogueResponse, EventKindV02, EventV02,
    },
    v03::{events_v03, CodeModV03, EventKindV03, EventV03},
    CallCtx, Event, Value,
};
use std::cell::{Cell, RefCell};

const KEY: &str = "mojave";

// The host owns one shared iterator. Never carry it across callbacks or
// invoke another walk inside it. Reject truncated results as ambiguous.
fn cell_refs(cell: u32, kind: i32, limit: usize) -> Result<Vec<u32>, &'static str> {
    let mut ids = Vec::new();
    let mut next = script::call(
        "GetFirstRefInCell",
        None,
        &[Value::Form(cell), Value::Int(kind)],
    );
    loop {
        match next {
            Ok(Value::None | Value::Form(0)) => return Ok(ids),
            Ok(Value::Form(id)) if ids.len() < limit => ids.push(id),
            Ok(Value::Form(_)) => return Err("cell scan limit"),
            Err(e) => {
                log::write(
                    log::Level::Warn,
                    &format!("A-Life cell scan: {}", e.message),
                );
                return Err("cell scan failed");
            }
            _ => return Err("unexpected scan result"),
        }
        next = script::call("GetNextRef", None, &[]);
    }
}

struct Mojave;
#[derive(Default)]
struct Session {
    world: Option<World>,
    blocked: bool,
    regional_pending: bool,
    boot_stage: u8,
    checkpoint_pending: bool,
    elapsed: f32,
    traffic: traffic::Traffic,
    markers: traffic::DebugMarkers,
    active: usize,
    road: roadside::Roadside,
    shops: shops::Shops,
    survey: survey::Survey,
}

thread_local! {
    static REGIONAL_ID: Cell<u32> = const {Cell::new(0)};
    static REGIONAL_TRAFFIC_ID: Cell<u32> = const {Cell::new(0)};
    static ACTORS_ID: Cell<u32> = const {Cell::new(0)};
    static WORLDS_ID: Cell<u32> = const {Cell::new(0)};
    static LOGISTICS_ID: Cell<u32> = const {Cell::new(0)};
    static GATES_ID: Cell<u32> = const {Cell::new(0)};
    static MODULES_ID: Cell<u32> = const {Cell::new(0)};
    static ATLAS_ID: Cell<u32> = const { Cell::new(0) };
    static ROAD_ID: Cell<u32> = const {Cell::new(0)};
    static RECORD_ID: Cell<u32> = const {Cell::new(0)};
    static SHOPS_ID: Cell<u32> = const { Cell::new(0) };
    static DELIVERIES_ID: Cell<u32> = const { Cell::new(0) };
    static BUY_ID: Cell<u32> = const { Cell::new(0) };
    static APPROACH_ID:Cell<u32>=const{Cell::new(0)};
    static PASS_ID: Cell<u32> = const { Cell::new(0) };
    static MEET_ID: Cell<u32> = const { Cell::new(0) };
    static TRADE_ID: Cell<u32> = const { Cell::new(0) };
    static TALK_ID: Cell<u32> = const { Cell::new(0) };
    static END_ID: Cell<u32> = const { Cell::new(0) };
    static TRACK_ID: Cell<u32> = const { Cell::new(0) };
    static SESSION: RefCell<Session> = RefCell::default();
}

impl CodeModV03 for Mojave {
    fn init() -> Result<(), String> {
        settings::reload();
        use events::Kind::*;
        for kind in [
            GameLoaded,
            NewGame,
            BeforeSave,
            Tick,
            Hit,
            Death,
            Load3d,
            CombatStart,
        ] {
            events::subscribe(events::Filter {
                kind,
                subject: None,
                form: None,
            })
            .map_err(|e| e.message)?;
        }
        events_v02::subscribe(EventKindV02::CrosshairTarget).map_err(|e| e.message)?;
        events_v02::subscribe(EventKindV02::CustomActivate).map_err(|e| e.message)?;
        TRADE_ID.set(
            script::register("ALife_Trade", &[], script::ParamType::Text).map_err(|e| e.message)?,
        );
        TALK_ID.set(
            script::register("ALife_Talk", &[], script::ParamType::Text).map_err(|e| e.message)?,
        );
        events_v03::subscribe_v03(EventKindV03::UiMenu);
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
        MODULES_ID.set(
            script::register("ALife_Modules", &[], script::ParamType::Text)
                .map_err(|e| e.message)?,
        );
        MEET_ID.set(
            script::register(
                "ALife_Meet",
                &[script::Param {
                    name: "party".into(),
                    kind: script::ParamType::Int,
                    optional: false,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        APPROACH_ID.set(
            script::register(
                "ALife_Approach",
                &[script::Param {
                    name: "party".into(),
                    kind: script::ParamType::Int,
                    optional: false,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        PASS_ID.set(
            script::register(
                "ALife_Pass",
                &[script::Param {
                    name: "party".into(),
                    kind: script::ParamType::Int,
                    optional: false,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        BUY_ID.set(
            script::register(
                "ALife_Buy",
                &[script::Param {
                    name: "item".into(),
                    kind: script::ParamType::Int,
                    optional: false,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        let road_command = |name: &str| {
            script::register(
                name,
                &[script::Param {
                    name: "road".into(),
                    kind: script::ParamType::Int,
                    optional: false,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)
        };
        for (name, id) in [
            ("ALife_Regional", &REGIONAL_ID),
            ("ALife_RegionalTraffic", &REGIONAL_TRAFFIC_ID),
            ("ALife_Worlds", &WORLDS_ID),
            ("ALife_Actors", &ACTORS_ID),
        ] {
            id.set(
                script::register(
                    name,
                    &[script::Param {
                        name: "index".into(),
                        kind: script::ParamType::Int,
                        optional: true,
                    }],
                    script::ParamType::Text,
                )
                .map_err(|e| e.message)?,
            );
        }
        LOGISTICS_ID.set(
            script::register(
                "ALife_Logistics",
                &[script::Param {
                    name: "hub".into(),
                    kind: script::ParamType::Int,
                    optional: true,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        GATES_ID.set(
            script::register(
                "ALife_Gates",
                &[script::Param {
                    name: "enabled".into(),
                    kind: script::ParamType::Int,
                    optional: true,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        ROAD_ID.set(road_command("ALife_Road")?);
        ATLAS_ID.set(
            script::register(
                "ALife_Atlas",
                &[script::Param {
                    name: "node".into(),
                    kind: script::ParamType::Int,
                    optional: true,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        RECORD_ID.set(road_command("ALife_Record")?);
        SHOPS_ID.set(
            script::register(
                "ALife_Shops",
                &[script::Param {
                    name: "enabled".into(),
                    kind: script::ParamType::Int,
                    optional: false,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        DELIVERIES_ID.set(
            script::register(
                "ALife_Deliveries",
                &[script::Param {
                    name: "shop".into(),
                    kind: script::ParamType::Int,
                    optional: true,
                }],
                script::ParamType::Text,
            )
            .map_err(|e| e.message)?,
        );
        END_ID.set(
            script::register("ALife_End", &[], script::ParamType::Text).map_err(|e| e.message)?,
        );
        Ok(())
    }

    fn on_config_changed(_key: &str) {
        settings::reload();
        SESSION.with_borrow_mut(|s| {
            s.road.check_market();
            s.elapsed = 0.5;
        });
    }

    fn on_event(event: Event) {
        SESSION.with_borrow_mut(|s| match event {
            Event::GameLoaded => s.reset(false),
            Event::NewGame => s.reset(true),
            Event::BeforeSave => {
                if let Some(w) = &mut s.world {
                    s.road.reconcile(w);
                }
                s.save();
            }
            Event::Load3d(id) => s.road.loaded(id),
            Event::Combat((events::Kind::CombatStart, actor, target)) => {
                s.road.defend(actor, target, false)
            }
            Event::Hit(h) => s.road.defend(h.target, h.attacker, false),
            Event::Death(d) => s.road.defend(d.actor, d.killer, true),
            Event::Tick(dt) => s.tick(dt),
            _ => (),
        });
    }

    fn on_event_v02(event: EventV02) {
        if let EventV02::CrosshairTarget(e) = event {
            if let Some(id) = e.current {
                SESSION.with_borrow_mut(|s| s.road.loaded(id));
            }
        } else if let EventV02::CustomActivate(e) = event {
            if e.actor == nvforever_codemod::refs::player() {
                SESSION.with_borrow_mut(|s| {
                    s.road
                        .request_trade(Some(e.target), !settings::get().custom_trade);
                });
            }
        }
    }

    fn on_event_v03(event: EventV03) {
        let (action, agent) = match event {
            EventV03::UiMenu(e) => {
                SESSION.with_borrow_mut(|s| {
                    s.road.market_event(s.world.as_mut(), e);
                    s.save();
                });
                return;
            }
            EventV03::SimAgentMaterialized(a) => {
                // Check the online snapshot on the next gameplay frame.
                SESSION.with_borrow_mut(|s| s.elapsed = 0.5);
                ("nearby", a)
            }
            EventV03::SimAgentDematerialized(a) => ("off-screen", a),
            _ => return,
        };
        log::write(
            log::Level::Info,
            &format!("A-Life {} {action}", agent.agent_key),
        );
    }

    fn on_dialogue_choice(event: DialogueChoiceEvent) -> DialogueResponse {
        SESSION.with_borrow_mut(|s| {
            let response = s.road.dialogue(s.world.as_mut(), event);
            s.save();
            response
        })
    }

    fn call_function(id: u32, args: &[Value], _: &CallCtx) -> Result<Value, String> {
        // Commands must never mutate an incompletely restored world.
        if SESSION.with_borrow(|s| s.boot_stage != 0 && s.boot_stage < 6) {
            return Ok(Value::Text(SESSION.with_borrow(Session::status)));
        }
        if id == ACTORS_ID.get() {
            let index = args
                .first()
                .and_then(Value::as_int)
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX));
            return Ok(Value::Text(survey::atlas().map_or_else(
                || "No baked actor metadata".into(),
                |a| a.actors_report(index),
            )));
        }
        if id == WORLDS_ID.get() || id == REGIONAL_ID.get() || id == REGIONAL_TRAFFIC_ID.get() {
            let index = args
                .first()
                .and_then(Value::as_int)
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX));
            let report = if id == WORLDS_ID.get() {
                survey::atlas().map_or_else(
                    || "No baked world metadata".into(),
                    |a| a.worlds_report(index),
                )
            } else {
                SESSION.with_borrow(|s| {
                    s.world.as_ref().map_or_else(
                        || s.status(),
                        |w| {
                            if id == REGIONAL_ID.get() {
                                w.regional_report(index)
                            } else {
                                w.regional_traffic(index)
                            }
                        },
                    )
                })
            };
            return Ok(Value::Text(report));
        }
        if id == LOGISTICS_ID.get() {
            let town = args
                .first()
                .and_then(Value::as_int)
                .map(|i| usize::try_from(i).unwrap_or(usize::MAX));
            return Ok(Value::Text(SESSION.with_borrow(|s| {
                s.world
                    .as_ref()
                    .map_or_else(|| s.status(), |w| w.logistics_report(town))
            })));
        }
        if id == GATES_ID.get() {
            return SESSION.with_borrow_mut(|s| {
                let Some(w) = s.world.as_mut() else {
                    return Ok(Value::Text(s.status()));
                };
                if !args.is_empty() {
                    let Some(n @ (0 | 1)) = args[0].as_int() else {
                        return Ok(Value::Text("Use ALife_Gates 1 or 0".into()));
                    };
                    if s.road.busy() {
                        return Ok(Value::Text("End the encounter first".into()));
                    }
                    w.gates = n == 1;
                    s.elapsed = 0.5;
                }
                let stage = w.gates.then(outpost_stage).flatten();
                if !args.is_empty() {
                    w.apply_outpost_stage(w.gates, stage);
                }
                let text = if !w.gates {
                    "Quest gates off".into()
                } else if let Some(n) = stage {
                    format!(
                        "vMojave {n} | Outpost supply 1 and patrol 6 {}",
                        if matches!(n, 35 | 40) {
                            "open"
                        } else {
                            "locked"
                        }
                    )
                } else {
                    "vMojave unavailable | fail open".into()
                };
                if !args.is_empty() {
                    s.save();
                }
                Ok(Value::Text(text))
            });
        }
        if id == MODULES_ID.get() {
            return Ok(Value::Text(SESSION.with_borrow(|s| {
                if s.world.is_some() {
                    s.traffic.report()
                } else {
                    s.status()
                }
            })));
        }
        if id == ATLAS_ID.get() {
            if args.first().and_then(Value::as_int) == Some(-1) {
                return Ok(Value::Text(survey::plugin_report()));
            }
            let node = args
                .first()
                .and_then(Value::as_int)
                .and_then(|n| usize::try_from(n).ok());
            return Ok(Value::Text(survey::atlas().map_or_else(
                || "No atlas: re-bake your plugin load order with mojave.py".into(),
                |a| a.report(node),
            )));
        }
        if id == ROAD_ID.get() || id == RECORD_ID.get() {
            let n = args.first().and_then(Value::as_int).unwrap_or(-3);
            return SESSION.with_borrow_mut(|s| {
                if s.world.is_none() {
                    return Ok(Value::Text(s.status()));
                }
                Ok(Value::Text(if id == RECORD_ID.get() {
                    s.survey.command(n)
                } else {
                    s.survey.report(n as usize)
                }))
            });
        }
        if id == SHOPS_ID.get() || id == DELIVERIES_ID.get() {
            return SESSION.with_borrow_mut(|s| {
                if id == SHOPS_ID.get() {
                    let Some(w) = s.world.as_mut() else {
                        return Ok(Value::Text(s.status()));
                    };
                    let Some(enabled @ (0 | 1)) = args.first().and_then(Value::as_int) else {
                        return Ok(Value::Text(
                            "Use ALife_Shops 1 to enable or 0 to disable".into(),
                        ));
                    };
                    w.retail.enabled = enabled == 1;
                    if !w.retail.enabled {
                        w.retail.due = [0; 4];
                    }
                    s.save();
                } else if let Some(shop) = args.first().and_then(Value::as_int) {
                    let Some(w) = &s.world else {
                        return Ok(Value::Text(s.status()));
                    };
                    return Ok(Value::Text(s.shops.inspect(w, shop as usize)));
                }
                Ok(Value::Text(
                    s.world
                        .as_ref()
                        .map(|w| s.shops.report(w))
                        .unwrap_or_else(|| s.status()),
                ))
            });
        }
        if id == BUY_ID.get() {
            let item = args.first().and_then(Value::as_int).unwrap_or(-1);
            return Ok(Value::Text(SESSION.with_borrow_mut(|s| {
                let result = s.road.buy(s.world.as_mut(), item);
                s.save();
                result
            })));
        }
        if id == TRADE_ID.get() || id == TALK_ID.get() {
            return Ok(Value::Text(SESSION.with_borrow_mut(|s| {
                s.road.request_trade(None, id == TALK_ID.get())
            })));
        }
        if id == MEET_ID.get() || id == PASS_ID.get() || id == APPROACH_ID.get() {
            let index = args.first().and_then(Value::as_int).unwrap_or(-1) as usize;
            return SESSION.with_borrow_mut(|s| {
                let Some(w) = &s.world else {
                    return Ok(Value::Text(s.status()));
                };
                if (12..map::PARTY_COUNT).contains(&index) && !w.ranger_available(index) {
                    return Ok(Value::Text(
                        "Ranger slot unavailable. Re-bake station links and Ranger NPC forms."
                            .into(),
                    ));
                }
                if w.locked(index) {
                    return Ok(Value::Text("Locked by vMojave. Check ALife_Gates".into()));
                }
                Ok(Value::Text(s.road.meet(
                    index,
                    w,
                    id != MEET_ID.get(),
                    id == APPROACH_ID.get(),
                )))
            });
        }
        if id == END_ID.get() {
            SESSION.with_borrow_mut(|s| s.road.end());
            return Ok(Value::Text(
                "Closing encounter on next gameplay tick".into(),
            ));
        }
        if id == TRACK_ID.get() {
            let index = args
                .first()
                .and_then(Value::as_int)
                .and_then(|n| usize::try_from(n).ok());
            return SESSION.with_borrow(|s| {
                let Some(w) = &s.world else { return Ok(Value::Text(s.status())); };
                let Some(p) = index.and_then(|i| w.parties.get(i)) else {
                    return Ok(Value::Text("Use ALife_Track 0 through 15".into()));
                };
                let (from,to) = p.endpoints();
                let i = index.unwrap();
                if i >= 12 && !w.ranger_available(i) { return Ok(Value::Text(format!("{} | unavailable (station geometry or NPC base missing)",Formation::of(i).label()))); }
                let supply = if let Some(at) = w.replacement_due(i) { return Ok(Value::Text(format!("{} | replacement due in {} game minutes", Formation::of(i).label(), at.saturating_sub(w.cursor)*10))); } else if w.locked(i) {" | locked by vMojave"} else if (6..8).contains(&i) && w.short[i-6] { " | short of supplies" } else { "" };
                let reserve = w.merchant_stock(i).and_then(|s|s.reserve.as_ref()).map_or_else(String::new, |r|format!(" | {} reserved issue items",r.values().sum::<u32>()));
                Ok(Value::Text(format!("{} {:?}{supply} | {} to {} | {}/{} | cargo {} | road risk {}/10 | destination stock {}/{} | road {} | size {} | capacity {}{reserve}{}",
                    Formation::of(i).label(), p.role, TOWNS[from].0, TOWNS[to].0, p.progress, p.duration(),
                    p.cargo,w.risk[p.road],w.stock[to],CAP,p.road,party_size(i),cargo_capacity(i),w.convoy_report(i)+&w.freight_report(i))))
            });
        }
        Ok(Value::Text(SESSION.with_borrow(Session::status)))
    }
}

fn outpost_stage() -> Option<u16> {
    use nvforever_codemod::{forms, quests};
    let q = crate::routes::baked_form(survey::base_bake(), 10)
        .and_then(|id| forms::resolve("FalloutNV.esm", id).ok())
        .filter(|&id| forms::form_type(id).is_ok_and(|s| s == "QUST"))
        .or_else(|| forms::by_editor_id("vMojave"))?;
    quests::stage(q).ok()
}

// Claws Out has no normal journal quest stages. The objective is satisfied
// only by the deaths of the two original placed Quarry Junction bosses.
fn quarry_clearance() -> Option<bool> {
    use nvforever_codemod::{actors, forms};
    let resolve = |role, fallback| {
        let local = crate::routes::baked_form(survey::base_bake(), role).unwrap_or(fallback);
        forms::resolve("FalloutNV.esm", local)
            .ok()
            .filter(|&id| forms::form_type(id).is_ok_and(|s| s == "ACRE"))
    };
    let alpha = resolve(22, 0x000E601E)?;
    let mother = resolve(23, 0x000E5CD1)?;
    Some(actors::is_dead(alpha) && actors::is_dead(mother))
}

impl Session {
    fn status(&self) -> String {
        if self.boot_stage != 0 && self.boot_stage < 6 {
            let phase = match self.boot_stage {
                1 => "road geometry",
                2 => survey::atlas_phase(),
                3 => "restore and configure legacy network",
                4 => "regional plan",
                _ => "publish world",
            };
            return format!(
                "A-Life {} | initializing: {phase}",
                env!("CARGO_PKG_VERSION")
            );
        }
        let Some(w) = &self.world else {
            return if self.blocked {
                "A-Life paused: unsupported save"
            } else {
                "A-Life awaiting first tick"
            }
            .into();
        };
        format!(
            "A-Life {} | {} | {}/{} {} | step {} | delivered {} | stolen {} | repelled {}",
            env!("CARGO_PKG_VERSION"),
            self.road.status(),
            self.active,
            w.roster_count(),
            fleet::PROJECTION_LABEL,
            w.cursor,
            w.stats.delivered,
            w.stats.stolen,
            w.stats.repelled
        ) + &format!(
            " | live {}/{}",
            self.road.live_count(),
            settings::get().limit
        ) + &if settings::get().debug {
            format!(" | debug markers {}", self.markers.count)
        } else {
            String::new()
        }
    }

    fn reset(&mut self, fresh: bool) {
        self.road.reset();
        *self = Self::default();
        if fresh {
            survey::Survey::clear();
            if let Err(e) = storage::remove(KEY) {
                log::write(log::Level::Warn, &e.message);
            }
        }
        fleet::clear();
    }

    fn save(&self) {
        if self.boot_stage != 6 {
            return;
        }
        if let Some(w) = &self.world {
            if let Err(e) = storage::set(KEY, &w.snapshot()) {
                log::write(log::Level::Error, &e.message);
            }
        }
    }

    fn tick(&mut self, dt: f32) {
        if self.road.market_open() {
            self.road.check_market();
        }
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
            if self.boot_stage <= 1 {
                self.boot_stage = 1;
                if !self.survey.load_step() {
                    return;
                }
                self.boot_stage = 2;
                // A populated bake gets an independent atlas budget.
                if !survey::base_bake().is_empty() {
                    return;
                }
            }
            if self.boot_stage == 2 {
                if !survey::advance_atlas() {
                    return;
                }
                self.boot_stage = 3;
                if !survey::base_bake().is_empty() {
                    return;
                }
            }
        }
        let mut fresh = false;
        if first {
            self.traffic.discover();
            self.world = match storage::get(KEY) {
                Some(data) => World::restore(&data),
                None => {
                    fresh = true;
                    Some(World::new(now))
                }
            };
        }
        let Some(w) = self.world.as_mut() else {
            self.blocked = true;
            self.boot_stage = 6;
            log::write(
                log::Level::Error,
                "A-Life invalid or unsupported snapshot. Preserving original data.",
            );
            return;
        };
        if first {
            self.survey.configure(w);
            w.configure_commodities(&roadside::freight::catalog());
            self.regional_pending = survey::atlas().is_some_and(|a| a.region.is_some())
                && !cfg!(feature = "debug-proxies");
        }
        // Restore, regional plan construction and initial snapshot/projection
        // each receive their own gameplay budget. The immutable plan is
        // reused when loading another save in this Wasm instance.
        let initializing = first && self.regional_pending;
        let configured = self.boot_stage == 5;
        if !first && self.regional_pending {
            w.configure_region_shared(survey::plan(), settings::get().regional);
            self.regional_pending = false;
            self.boot_stage = 5;
            return;
        }
        if !initializing {
            w.regional_enabled(settings::get().regional);
        }
        let changed = now > w.cursor;
        if first || changed {
            w.apply_quarry_clearance(quarry_clearance());
        }
        if fresh {
            w.seed_convoy_corridor();
        }
        if initializing {
            // Do not expose or serialize a partially configured world.
            self.boot_stage = 4;
            return;
        }
        self.boot_stage = 6;
        // Skip intermediate catch-up hops after sleep or fast travel.
        let jumped = now.saturating_sub(w.cursor) > 1;
        if jumped {
            self.survey.sample(true);
            self.road.travel(w);
        }
        if (first || changed || self.elapsed + dt >= 0.5) && !self.road.busy() {
            let stage = w.gates.then(outpost_stage).flatten();
            w.apply_outpost_stage(w.gates, stage);
        }
        let remaining = w.advance_with_held(now, self.road.held_mask());
        if changed && w.regional_plan.is_some() && settings::get().regional {
            // Never combine an hourly economy batch with native promotion,
            // snapshot comparison/serialization and route projection. Keep
            // dirty state in memory; BeforeSave always checkpoints it.
            self.checkpoint_pending = true;
            return;
        }
        if remaining != 0 {
            return;
        }
        let changed = changed || std::mem::take(&mut self.checkpoint_pending);
        let dispatched = self.shops.dispatch(w);
        self.elapsed += dt.max(0.0);
        self.traffic.advance(dt);
        if !first && !configured && !changed && !dispatched && self.elapsed < 0.5 {
            return;
        }
        self.elapsed = 0.0;
        let fraction = (time - w.cursor as f64).clamp(0.0, 1.0) as f32;
        let scale = game_time::time_scale();
        // The standard build has no WorldSim population and no distant
        // worker RPC. Coordinates are derived directly from the baked trails.
        // Only a bounded nearby window (or one explicit test request) is
        // eligible to become real native actors.
        if !cfg!(feature = "debug-proxies") {
            let before = w.clone();
            self.survey.sample(false);
            let player = nvforever_codemod::refs::player();
            let here = if matches!(
                script::call("GetParentWorldspace", Some(player), &[]),
                Ok(Value::Form(WASTELAND_NV))
            ) {
                nvforever_codemod::refs::position(player).ok()
            } else {
                None
            };
            let debug = settings::get().debug;
            let mut nearby = Vec::new();
            let mut markers = Vec::new();
            for (id, p) in w.parties.iter().enumerate() {
                if self.road.held(id) || w.locked(id) || w.inactive(id) {
                    continue;
                }
                let baked = self.survey.projection(*p, fraction);
                let [x, y] = baked
                    .map(|(pos, _, _)| [pos[0], pos[1]])
                    .unwrap_or_else(|| p.position(fraction));
                let requested = self.road.requested(id);
                let near = here.is_some_and(|v| (v.x - x).hypot(v.y - y) <= fleet::STREAM_OUT);
                let eligible = map::live_slot(id) && (requested || (near && w.can_stop(id)));
                if !eligible && !debug {
                    continue;
                }
                if self.road.suppress(id, [x, y], w.can_stop(id)) && !requested {
                    continue;
                }
                let (pos, dest, length) = if let Some(data) = baked {
                    data
                } else {
                    if id >= 12 {
                        continue;
                    }
                    let (from, to) = p.endpoints();
                    let z = spatial_query::sample_terrain_height(x, y)
                        .filter(|z| z.is_finite())
                        .unwrap_or(8370.);
                    let [tx, ty] = center(to);
                    let [sx, sy] = center(from);
                    ([x, y, z], [tx, ty, z], (tx - sx).hypot(ty - sy))
                };
                let (from, to) = p.endpoints();
                let row = || fleet::Projection {
                    id,
                    pos,
                    dest,
                    speed: (length * scale / (600. * f32::from(p.duration()))).clamp(0., 2000.),
                    label: format!("{:?} {from}->{to} cargo={}", p.role, p.cargo),
                };
                if eligible {
                    nearby.push(row());
                }
                if debug {
                    markers.push(row());
                }
            }
            self.traffic.window(nearby, self.road.staged_mask());
            let agents = self.traffic.visible(&[]);
            self.road.tick(w, &agents, &self.survey, fraction);
            self.markers.sync(&markers);
            self.traffic.strategic(w);
            self.active = (0..w.parties.len())
                .filter(|&id| !w.locked(id) && !w.inactive(id) && !self.road.held(id))
                .count();
            if first || configured || changed || dispatched || before != *w {
                self.save();
            }
            if first || configured {
                log::write(log::Level::Info, &self.status());
            }
            return;
        }
        let local = fleet::snapshots();
        let agents = self.traffic.visible(&local);
        for a in agents.iter().filter(|a| w.locked(a.id) || w.inactive(a.id)) {
            if let Err(e) = a.retire() {
                log::write(log::Level::Warn, &e);
            }
        }
        let before = w.clone();
        self.survey.sample(false);
        self.road.tick(w, &agents, &self.survey, fraction);
        let mut rows = Vec::with_capacity(w.parties.len());
        for (id, p) in w.parties.iter().enumerate() {
            if self.road.held(id) || w.locked(id) || w.inactive(id) {
                continue;
            }
            let (from, to) = p.endpoints();
            let (pos, dest, length) = if let Some(([x, y, z], [tx, ty, tz], length)) =
                self.survey.projection(*p, fraction)
            {
                (
                    Vec3 { x, y, z },
                    Vec3 {
                        x: tx,
                        y: ty,
                        z: tz,
                    },
                    length,
                )
            } else {
                if id >= 12 {
                    continue;
                }
                let [x, y] = p.position(fraction);
                let z = spatial_query::sample_terrain_height(x, y)
                    .filter(|z| z.is_finite())
                    .unwrap_or(8370.);
                let [tx, ty] = center(to);
                let [sx, sy] = center(from);
                (
                    Vec3 { x, y, z },
                    Vec3 { x: tx, y: ty, z },
                    (tx - sx).hypot(ty - sy),
                )
            };
            if self.road.suppress(id, [pos.x, pos.y], w.can_stop(id)) {
                continue;
            }
            // Engine routes wrap. Give it only the next short target and
            // correct by distance along the road on the next projection.
            let speed = (length * scale / (600. * f32::from(p.duration()))).clamp(0., 2000.);
            rows.push(fleet::Projection {
                id,
                pos: fleet::coords(pos),
                dest: fleet::coords(dest),
                speed,
                label: format!("{:?} {from}->{to} cargo={}", p.role, p.cargo),
            });
        }
        self.markers.sync(&rows);
        self.active = self.traffic.sync(&local, rows);
        // Checkpoint stock and the once-per-leg marker when they change.
        if first || configured || changed || dispatched || before != *w {
            self.save();
        }
        if first {
            log::write(log::Level::Info, &self.status());
        }
    }
}

export_codemod_v03!(Mojave);
