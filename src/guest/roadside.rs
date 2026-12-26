//! A bounded pool of independently owned live roadside groups. Never infer ownership from a vanilla NPC's name,
//! position or template. A spawned alias and a live engine ref can differ.
use super::*;
use nvforever_codemod::{
    actors, forms, inventory, refs,
    v02::{
        ai_patrols, content, dialogue_audio, mod_scope, rpg_economy, BlendMode, DialogueChoice,
        DialogueChoiceEvent, DialogueResponse, DialogueTarget, FactionDef, LayerSpec, MoveSpeed,
        NpcDef, NpcFactionRank, OwnedHandle, SpawnRefSpec, VendorItem, VendorSpec,
    },
};

pub(super) mod freight;
mod market;
mod navigation;
mod quartermaster;
mod regional;
mod supplies;
mod warehouse;
use supplies::Supplies;

// Natural encounters need a visible approach. Explicit tests retain close placement.
const MIN_START: f32 = 2000.;
const ROOT: &str = "alife_stop";
const MERCHANT: u32 = 0x0015_C4DA;
const GUARD: u32 = 0x000E_D4D1;
const WATER: u32 = 0x0001_51A3;
const STIMPAK: u32 = 0x0001_5169;

type Result<T> = std::result::Result<T, String>;
fn message(e: nvforever_codemod::types::Error) -> String {
    e.message
}

fn resolve(local: u32, expected: &str) -> Result<u32> {
    resolve_plugin("FalloutNV.esm", local, expected)
}

fn resolve_plugin(plugin: &str, local: u32, expected: &str) -> Result<u32> {
    let form =
        forms::resolve(plugin, local).map_err(|e| format!("{plugin} {local:08X} {}", e.message))?;
    if forms::form_type(form).map_err(message)? != expected {
        return Err(format!("Unexpected form type for {local:08X}"));
    }
    Ok(form)
}

#[derive(Default)]
struct Resources(Vec<OwnedHandle>);
impl Resources {
    fn release(&mut self) {
        for handle in self.0.drain(..).rev() {
            if let Err(e) = mod_scope::release_handle(handle) {
                log::write(log::Level::Warn, &e.message);
            }
        }
    }
}

struct Templates {
    bases: Vec<u32>,
    water: u32,
    stimpak: u32,
}

fn baked_id(slot: u8, kind: &str) -> Result<u32> {
    let id = crate::routes::baked_form(survey::base_bake(), slot).ok_or("No catalog entry")?;
    resolve(id, kind)
}

fn named(name: &str, kind: &str) -> Result<u32> {
    forms::by_editor_id(name)
        .filter(|&id| forms::form_type(id).is_ok_and(|s| s == kind))
        .ok_or_else(|| format!("Missing {kind} {name}"))
}

/// Pick a screened template from its exact faction, using stable bake
/// identities. Only ordinary line formations are mixed automatically;
/// special Ranger ranks and the quartermaster retain their roster roles.
fn faction_candidates(faction: u32) -> Vec<&'static crate::atlas::ActorCandidate> {
    if !settings::get().variants {
        return vec![];
    }
    let Some(atlas) = survey::atlas() else {
        return vec![];
    };
    let Some(key) = warehouse::identity(faction) else {
        return vec![];
    };
    let Some((plugin, local)) = key.parts() else {
        return vec![];
    };
    atlas
        .actors
        .iter()
        .filter(|candidate| {
            atlas
                .identity(candidate.faction)
                .is_some_and(|(p, l)| p.eq_ignore_ascii_case(plugin) && l == local)
        })
        .collect()
}
fn candidate_base(c: &crate::atlas::ActorCandidate) -> Option<u32> {
    let (plugin, local) = survey::atlas()?.identity(c.id)?;
    resolve_plugin(plugin, local, "NPC_").ok().filter(|&id| {
        !forms::keywords_or_flags(id)
            .iter()
            .any(|f| matches!(f.as_str(), "Essential" | "Quest Item" | "Unique"))
    })
}
fn variant(faction: u32, seed: usize) -> Option<(u32, &'static crate::atlas::ActorCandidate)> {
    let pool = faction_candidates(faction);
    // Every other slot retains the verified fallback in classic squads.
    (0..pool.len()).find_map(|i| {
        let c = pool[(seed + i) % pool.len()];
        candidate_base(c).map(|base| (base, c))
    })
}

fn define(owned: &mut Resources, formation: Formation, id: usize) -> Result<Templates> {
    let water = baked_id(2, "ALCH").or_else(|_| resolve(WATER, "ALCH"))?;
    let stimpak = baked_id(3, "ALCH").or_else(|_| resolve(STIMPAK, "ALCH"))?;
    let (faction, leader, escort, key, title, second) = match formation {
        Formation::Civilian => {
            let f = content::define_faction(&FactionDef {
                key: if cfg!(feature = "debug-proxies") {
                    "alife_caravan".into()
                } else {
                    format!("alife_caravan_{id}")
                },
                name: "Mojave Road Traders".into(),
                hidden: true,
                relations: vec![],
            })
            .map_err(message)?;
            owned.0.push(f.handle);
            (
                f.form_id,
                baked_id(0, "NPC_").or_else(|_| resolve(MERCHANT, "NPC_"))?,
                baked_id(1, "NPC_").or_else(|_| resolve(GUARD, "NPC_"))?,
                "civil",
                "Road Trader",
                "Caravan Escort",
            )
        }
        Formation::NcrSupply | Formation::NcrPatrol => {
            let f = baked_id(4, "FACT")
                .or_else(|_| named("NCRFactionNV", "FACT"))
                .or_else(|_| resolve(0x000A_46E7, "FACT"))?;
            let soldier = baked_id(5, "NPC_")
                .or_else(|_| named("LvlNCRTrooper", "NPC_"))
                .or_else(|_| resolve(0x0015_43E0, "NPC_"))
                .or_else(|_| named("LvlNCRTrooperGun", "NPC_"))
                .or_else(|e| {
                    log::write(
                        log::Level::Warn,
                        &format!("A-Life NCR: {e}, using caravan guard"),
                    );
                    resolve(GUARD, "NPC_")
                })?;
            log::write(
                log::Level::Info,
                &format!("A-Life NCR faction {f:08X} soldier {soldier:08X}"),
            );
            if formation.merchant() {
                (
                    f,
                    baked_id(0, "NPC_").or_else(|_| resolve(MERCHANT, "NPC_"))?,
                    soldier,
                    "supply",
                    "NCR Quartermaster",
                    "NCR Convoy Guard",
                )
            } else {
                (
                    f,
                    soldier,
                    soldier,
                    "ncr",
                    "NCR Patrol Leader",
                    "NCR Trooper",
                )
            }
        }
        Formation::PatrolRanger | Formation::VeteranRanger => {
            let f = baked_id(4, "FACT").or_else(|_| named("NCRFactionNV", "FACT"))?;
            let ranger = baked_id(17, "NPC_")?;
            let veteran = formation == Formation::VeteranRanger;
            (
                f,
                if veteran {
                    baked_id(18, "NPC_")?
                } else {
                    ranger
                },
                ranger,
                if veteran { "veteran" } else { "ranger" },
                if veteran {
                    "NCR Veteran Ranger"
                } else {
                    "NCR Patrol Ranger"
                },
                "NCR Patrol Ranger",
            )
        }
        Formation::LegionPatrol => {
            let soldier = baked_id(7, "NPC_").or_else(|_| named("LvlLegionRaiderMelee", "NPC_"))?;
            (
                baked_id(6, "FACT").or_else(|_| named("VCaesarsLegionFaction", "FACT"))?,
                soldier,
                soldier,
                "legion",
                "Legion Patrol Leader",
                "Legion Scout",
            )
        }
        Formation::Raider => return Err("Raiders remain virtual".into()),
    };
    let mut clone = |base, key: &str, name: &str, slot: usize| -> Result<u32> {
        let choose = matches!(formation, Formation::NcrPatrol | Formation::LegionPatrol)
            || (formation == Formation::NcrSupply && slot > 0);
        let candidate =
            if choose && (slot + id).is_multiple_of(2) && !cfg!(feature = "debug-proxies") {
                variant(faction, id * 17 + slot * 7)
                    .filter(|(_, c)| !c.name.to_ascii_lowercase().contains("ranger"))
            } else {
                None
            };
        let (base, name, female, level) = candidate.map_or(
            (
                base,
                name,
                false,
                if name == "NCR Veteran Ranger" {
                    20
                } else if name == "NCR Patrol Ranger" {
                    15
                } else {
                    10
                },
            ),
            |(base, c)| (base, c.name.as_str(), c.female, u16::from(c.level)),
        );
        if candidate.is_some() {
            log::write(
                log::Level::Info,
                &format!("A-Life party {id} member {slot} procedural {name} {base:08X}"),
            );
        }
        let form = content::define_npc(&NpcDef {
            key: if cfg!(feature = "debug-proxies") {
                key.into()
            } else {
                format!("{key}_{id}")
            },
            name: name.into(),
            clone_from: Some(base),
            race: None,
            female,
            level,
            health: None,
            inventory: vec![],
            factions: vec![NpcFactionRank { faction, rank: 0 }],
        })
        .map_err(|e| format!("{name} clone {base:08X}: {}", e.message))?;
        owned.0.push(form.handle);
        Ok(form.form_id)
    };
    // Retain 0.2.x content keys for saves containing the old bindings.
    let mut bases = if formation == Formation::Civilian {
        vec![
            clone(leader, "alife_trader", title, 0)?,
            clone(escort, "alife_escort", second, 1)?,
        ]
    } else {
        vec![
            clone(leader, &format!("alife_{key}_lead"), title, 0)?,
            clone(escort, &format!("alife_{key}_wing"), second, 1)?,
        ]
    };
    if !cfg!(feature = "debug-proxies") {
        for slot in 2..if formation == Formation::NcrSupply {
            6
        } else {
            4
        } {
            bases.push(clone(
                escort,
                &format!("alife_{key}_wing_{slot}"),
                second,
                slot,
            )?);
        }
    }
    Ok(Templates {
        bases,
        water,
        stimpak,
    })
}

fn same_grid(a: Vec3, b: Vec3) -> bool {
    (a.x / 4096.).floor() == (b.x / 4096.).floor() && (a.y / 4096.).floor() == (b.y / 4096.).floor()
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z)
}

fn ground(player: Vec3, x: f32, y: f32) -> Option<Vec3> {
    let z = spatial_query::sample_terrain_height(x, y)? + 6.;
    let p = Vec3 { x, y, z };
    (z.is_finite() && (player.z - z).abs() < 160. && same_grid(player, p)).then_some(p)
}

// A route can enter the streaming radius one cell before it reaches the
// player. Resolve a buffered exterior cell and keep both members inside it.
fn spawn_cell(here: Vec3, current: u32, anchor: Vec3) -> Option<u32> {
    if same_grid(here, anchor) {
        return Some(current);
    }
    // A terrain sample proves the host prepared this grid. Verify world,
    // master and record type before using the local exterior index.
    if let Some(local) = crate::routes::grid_cell(
        survey::bake(),
        (anchor.x / 4096.).floor() as i16,
        (anchor.y / 4096.).floor() as i16,
    ) {
        if matches!(
            script::call("GetParentWorldspace", Some(refs::player()), &[]),
            Ok(Value::Form(WASTELAND_NV))
        ) && spatial_query::sample_terrain_height(anchor.x, anchor.y).is_some_and(f32::is_finite)
        {
            if let Some(cell) = crate::routes::form_identity(survey::bake(), local)
                .and_then(|(plugin, id)| resolve_plugin(plugin, id, "CELL").ok())
            {
                if cell != current {
                    return Some(cell);
                }
            }
        }
    }
    // GetExteriorCell is unavailable to code mods. A nearby static in the
    // same grid square can identify the loaded exterior cell.
    let ids = spatial_query::refs_in_radius(anchor, 1800., &["STAT".into()], 16).ok()?;
    ids.into_iter().find_map(|id| {
        let p = refs::position(id).ok()?;
        if !same_grid(p, anchor) {
            return None;
        }
        let cell = refs::cell(id).ok()?;
        if cell == 0
            || cell == current
            || !matches!(
                script::call("GetParentWorldspace", Some(id), &[]),
                Ok(Value::Form(WASTELAND_NV))
            )
        {
            return None;
        }
        Some(cell)
    })
}

fn positions(player: Vec3, anchor: Vec3) -> Option<[Vec3; 2]> {
    // A distant approach may be uphill. Bound the elevation change
    // against the approach length and still check the local escort slope.
    let run = (anchor.x - player.x).hypot(anchor.y - player.y);
    let reference = Vec3 {
        z: if run >= MIN_START && (anchor.z - player.z).abs() < run * 0.35 {
            anchor.z
        } else {
            player.z
        },
        ..anchor
    };
    let mut trader = ground(reference, anchor.x, anchor.y)?;
    if distance(trader, player) < 180. {
        trader = rendezvous(player)?;
    }
    for (x, y) in [(104., 0.), (-104., 0.), (0., 104.), (0., -104.)] {
        if let Some(guard) = ground(trader, trader.x + x, trader.y + y) {
            if (cfg!(feature = "debug-proxies") || same_grid(guard, trader))
                && (guard.z - trader.z).abs() < 48.
                && distance(guard, player) > 100.
            {
                return Some([trader, guard]);
            }
        }
    }
    None
}

// Keep extra escorts in the validated exterior cell, with room to walk.
fn formation_positions(pair: [Vec3; 2], count: usize) -> Option<Vec<Vec3>> {
    let mut points = pair.to_vec();
    for radius in [112., 180., 248.] {
        for step in 0..8 {
            if points.len() >= count {
                return Some(points);
            }
            let angle = step as f32 * std::f32::consts::FRAC_PI_4;
            let Some(p) = ground(
                pair[0],
                pair[0].x + radius * angle.cos(),
                pair[0].y + radius * angle.sin(),
            ) else {
                continue;
            };
            if same_grid(p, pair[0])
                && (p.z - pair[0].z).abs() < 48.
                && points.iter().all(|&q| distance(p, q) >= 82.)
            {
                points.push(p);
            }
        }
    }
    (points.len() == count).then_some(points)
}

fn rendezvous(player: Vec3) -> Option<Vec3> {
    [(0., 320.), (320., 0.), (0., -320.), (-320., 0.)]
        .into_iter()
        .find_map(|(dx, dy)| ground(player, player.x + dx, player.y + dy))
}

// Short local segments preserve the direction of the strategic road. The
// engine drives the actual walker, including pathfinding and obstacle avoidance.
fn approach(here: Vec3, cell: u32, p: Party) -> Option<Vec3> {
    let [x, y] = p.heading();
    [800., 560., 320.]
        .into_iter()
        .find_map(|d| ground(here, here.x - x * d, here.y - y * d))
        .or_else(|| {
            // At a cell boundary even the shortest approach may start across
            // the seam. Accept it only with a verified buffered exterior cell.
            let probe = Vec3 {
                x: here.x - x * 800.,
                y: here.y - y * 800.,
                z: here.z,
            };
            if same_grid(here, probe) {
                return None;
            }
            let pos = ground(probe, probe.x, probe.y)?;
            spawn_cell(here, cell, pos)?;
            Some(pos)
        })
}

fn destination(here: Vec3, start: Vec3, p: Party, staged: bool) -> Option<Vec3> {
    let [x, y] = p.heading();
    let ahead = ((here.x - start.x) * x + (here.y - start.y) * y).max(0.);
    for extra in if staged {
        [1500., 1024., 640.]
    } else {
        [2800., 2300., 1800.]
    } {
        let d = ahead + extra;
        let (tx, ty) = (start.x + d * x, start.y + d * y);
        if let Some(z) = spatial_query::sample_terrain_height(tx, ty) {
            if z.is_finite() && (z - start.z).abs() < d * 0.35 {
                return Some(Vec3 {
                    x: tx,
                    y: ty,
                    z: z + 6.,
                });
            }
        }
    }
    None
}

const MORALE: &str = "roadside-confidence";

struct Member {
    base: u32,
    alias: u32,
    live: Option<u32>,
    dead: bool,
    kit_loaded: bool,
}

impl Member {
    fn spawn(owned: &mut Resources, base: u32, cell: u32, position: Vec3) -> Result<Self> {
        let actor = content::spawn_world_ref(SpawnRefSpec {
            base,
            cell: Some(cell),
            position,
            rotation: Vec3 {
                x: 0.,
                y: 0.,
                z: 0.,
            },
            scale: 1.,
        })
        .map_err(message)?;
        owned.0.push(actor.handle);
        Ok(Self {
            base,
            alias: actor.ref_id,
            live: None,
            dead: false,
            kit_loaded: false,
        })
    }

    fn matches(&self, id: u32) -> bool {
        id == self.alias || self.live == Some(id)
    }

    fn dead(&self) -> bool {
        self.dead || self.live.is_some_and(actors::is_dead)
    }

    fn fighting(&self) -> bool {
        self.live.is_some_and(actors::in_combat)
    }

    fn state(&self) -> &'static str {
        if self.dead() {
            "dead"
        } else if self.live.is_none() {
            "alias"
        } else if self.fighting() {
            "combat"
        } else {
            "live"
        }
    }
}

struct Stop {
    id: usize,
    cell: u32,
    pos: Vec3,
    owned: Resources,
    shop: Resources,
    walk: navigation::Walk,
    age: u16,
    corpse_age: u16,
    natural: bool,
    long_pass: bool,
    continuous: bool,
    hub_until: Option<u64>,
    last_step: Option<Vec3>,
    retry_at: u16,
    stalls: u8,
    spawn_range: f32,
    pause: u8,
    trader: Member,
    guard: Member,
    extras: Vec<Member>,
    kit: [u32; 2],
    request: Option<bool>,
    last_enemy: Option<u32>,
    defense_age: u8,
    feedback: String,
    orders: Resources,
    scan_delay: u8,
    actor_cell: u32,
    probes: u8,
    supplies: Supplies,
    freight: freight::Freight,
    market: Option<market::Market>,
    trade_faulted: bool,
    restore_stock: Option<crate::warehouse::MerchantStock>,
    reserve_ids: Option<Vec<u32>>,
    activated: bool,
}

impl Stop {
    fn restricted(&self) -> bool {
        !cfg!(feature = "debug-proxies") && Formation::of(self.id) == Formation::NcrSupply
    }

    fn bound(&self) -> bool {
        self.trader.live.is_some()
            && self.guard.live.is_some()
            && self.extras.iter().all(|m| m.live.is_some())
    }

    fn fighting(&self) -> bool {
        self.trader.fighting() || self.guard.fighting() || self.extras.iter().any(Member::fighting)
    }

    fn morale(&self) -> String {
        if cfg!(feature = "debug-proxies") {
            MORALE.into()
        } else {
            format!("{MORALE}-{}", self.id)
        }
    }

    fn release(&mut self) {
        self.close_market();
        self.orders.release();
        if let Err(e) = mod_scope::clear_layer(&self.morale()) {
            log::write(log::Level::Warn, &e.message);
        }
        self.shop.release();
        self.owned.release();
    }

    fn station(&mut self) -> Result<()> {
        if !self.trader.dead() {
            let order = if self.pause > 0 {
                ai_patrols::order_guard(self.trader.alias, self.pos, 128.)
            } else if self.walk.bends.is_empty() {
                if self.continuous {
                    ai_patrols::order_sandbox(self.trader.alias, self.pos, 256.)
                        .or_else(|_| ai_patrols::order_guard(self.trader.alias, self.pos, 128.))
                } else {
                    ai_patrols::order_guard(self.trader.alias, self.pos, 128.)
                }
            } else {
                if self.age > 0 {
                    let at = self
                        .trader
                        .live
                        .and_then(|id| refs::position(id).ok())
                        .unwrap_or(self.pos);
                    self.walk.resume(at);
                }
                if self.walk.bends.len() == 1 {
                    ai_patrols::order_move_to(
                        self.trader.alias,
                        self.walk.bends[0],
                        MoveSpeed::Walk,
                    )
                } else {
                    ai_patrols::order_patrol(
                        self.trader.alias,
                        &self.walk.bends,
                        false,
                        MoveSpeed::Walk,
                        0.,
                    )
                }
            };
            self.orders.0.push(order.map_err(message)?);
        }
        for (i, member) in std::iter::once(&self.guard).chain(&self.extras).enumerate() {
            if member.dead() {
                continue;
            }
            let order = if self.trader.dead() {
                ai_patrols::order_guard(member.alias, self.pos, 128.)
            } else {
                ai_patrols::order_follow(member.alias, self.trader.alias, 112. + i as f32 * 80.)
            };
            self.orders.0.push(order.map_err(message)?);
        }
        Ok(())
    }

    // Phase 2C maps the spawn aliases to world references when applying these
    // commands. A spatial snapshot may still be empty even after placement.
    fn register(&mut self, t: &Templates, w: &World) -> Result<()> {
        let trader = self.trader.alias;
        let layer = LayerSpec {
            name: self.morale(),
            priority: 10,
            weight: 1.,
            mode: BlendMode::Override,
        };
        for member in [&self.trader, &self.guard].into_iter().chain(&self.extras) {
            ai_patrols::set_confidence(&layer, member.alias, 4).map_err(message)?;
        }
        self.station()?;
        if !Formation::of(self.id).merchant() {
            return Ok(());
        }
        // Seed personal goods. The shipment is added once upon binding.
        let mut stock = vec![VendorItem {
            item: t.stimpak,
            count: 1,
        }];
        for (slot, edid, amount) in [(8, "Ammo9mm", 24), (9, "Ammo556mm", 18)] {
            if let Ok(item) = baked_id(slot, "AMMO").or_else(|_| named(edid, "AMMO")) {
                stock.push(VendorItem {
                    item,
                    count: amount,
                });
            }
        }
        self.shop.0.push(
            rpg_economy::register_vendor(&VendorSpec {
                npc: trader,
                stock: if self.restore_stock.is_some() {
                    vec![]
                } else {
                    stock
                },
                caps: if self.restore_stock.is_some() {
                    0
                } else {
                    150 + u32::from(self.supplies.water) * 25
                },
                restock_hours: 0.,
            })
            .map_err(message)?,
        );
        let (from, to) = w.parties[self.id].endpoints();
        let greeting = if self.restricted() {
            format!("NCR supply detail from {} to {}. I can trade surplus supplies, but uniforms and arms are reserved for issue.", TOWNS[from].0, TOWNS[to].0)
        } else {
            format!(
                "Came out of {}. We're bound for {}. Need something before we move on?",
                TOWNS[from].0, TOWNS[to].0
            )
        };
        self.shop.0.push(
            dialogue_audio::register_dialogue_root(
                DialogueTarget::ActorRef(trader),
                ROOT,
                &greeting,
                &self.supplies.choices(false, self.restricted()),
            )
            .map_err(message)?,
        );
        self.shop.0.push(
            dialogue_audio::register_activator_prompt(
                nvforever_codemod::v02::ActivatorTarget::WorldRef(trader),
                if Formation::of(self.id) == Formation::NcrSupply {
                    "NCR Quartermaster"
                } else {
                    "Road Trader"
                },
                "Trade",
            )
            .map_err(message)?,
        );
        Ok(())
    }

    // Only the two private clone bases qualify. A vanilla travelling merchant
    // nearby must never be commandeered. Keep an established binding stable.
    fn observe(&mut self, id: u32) {
        if self.trader.matches(id)
            || self.guard.matches(id)
            || self.extras.iter().any(|m| m.matches(id))
            || self.bound()
        {
            return;
        }
        let Ok(base) = refs::base(id) else { return };
        for member in [&mut self.trader, &mut self.guard]
            .into_iter()
            .chain(&mut self.extras)
        {
            if member.base == base && member.live.is_none() && !refs::is_disabled(id) {
                member.live = Some(id);
                log::write(
                    log::Level::Info,
                    &format!("A-Life {:08X} observed as {id:08X}", member.alias),
                );
            }
        }
    }

    fn scan(&mut self) {
        if self.bound() {
            return;
        }
        if self.scan_delay > 0 {
            self.scan_delay -= 1;
            return;
        }
        self.scan_delay = 3;
        // Type 200 enumerates actors. This also works when no spatial
        // snapshot is attached. Reject all but the two private NPC bases.
        if self.probes > 0 {
            self.probes -= 1;
            if let Ok(ids) = cell_refs(self.actor_cell, 200, 96) {
                for id in ids {
                    self.observe(id);
                }
            }
            if self.bound() {
                return;
            }
        }
        if let Ok(ids) = spatial_query::actors_in_radius(self.pos, 2048., 48) {
            for id in ids {
                self.observe(id);
            }
        }
        // A created reference may be visible before it is classified as an actor.
        if !self.bound() {
            if let Ok(ids) = spatial_query::refs_in_radius(self.pos, 384., &[], 32) {
                for id in ids {
                    self.observe(id);
                }
            }
        }
    }

    fn range(&self) -> f32 {
        let player = refs::player();
        if let Some(id) = self.trader.live {
            if let Ok(d) = refs::distance(player, id) {
                // The host uses MAX for a missing pose cell and for different
                // worlds. Use the anchor only if the player stayed in its cell.
                if d.is_finite() && d < f32::MAX {
                    return d;
                }
            }
        }
        if refs::cell(player).ok() != Some(self.cell)
            && !matches!(
                script::call("GetParentWorldspace", Some(player), &[]),
                Ok(Value::Form(WASTELAND_NV))
            )
        {
            return f32::MAX;
        }
        refs::position(player)
            .map(|p| distance(p, self.pos))
            .unwrap_or(f32::MAX)
    }

    fn available(&self, dist: f32) -> Result<()> {
        if self.restore_stock.is_some() {
            return Err("Waiting for persistent inventory to bind".into());
        }
        if self.trade_faulted {
            return Err(
                "Trade disabled following an inventory error. Reload the test save.".into(),
            );
        }
        if self.shop.0.is_empty() {
            return Err("No living trader".into());
        }
        if self.trader.dead() || self.trader.live.is_some_and(refs::is_disabled) {
            return Err("Trader unavailable".into());
        }
        if self.trader.fighting()
            || self.guard.fighting()
            || self.extras.iter().any(Member::fighting)
            || actors::in_combat(refs::player())
            || self.last_enemy.is_some()
        {
            return Err("Trade blocked during combat".into());
        }
        if !dist.is_finite() || dist > 450. {
            return Err("Move closer to the trader".into());
        }
        Ok(())
    }

    fn interact(&mut self, talk: bool, dist: f32, w: &World) -> Result<&'static str> {
        // A real E activation already passed the engine's reach check. A
        // moving alias can be well past its spawn point by the time we meet.
        let reached = std::mem::take(&mut self.activated);
        self.available(if reached { 0. } else { dist })?;
        if !self.walk.bends.is_empty() || self.continuous {
            if self.pause == 0 {
                if let Some(pos) = self.trader.live.and_then(|id| refs::position(id).ok()) {
                    self.pos = pos;
                } else {
                    self.pos = refs::position(refs::player()).map_err(message)?;
                }
                self.pause = 24;
                self.orders.release();
                self.station()?;
            }
            self.pause = 24;
        }
        if talk {
            return dialogue_audio::open_dialogue(self.trader.alias, ROOT)
                .map(|()| "dialogue requested")
                .map_err(message);
        }
        if settings::get().custom_trade {
            if self.market.is_some() {
                return Ok("road exchange open");
            }
            let info = self
                .trader
                .live
                .ok_or_else(|| "Waiting for the merchant's live reference".to_owned())
                .and_then(|id| market::Market::open(id, self.kit, w.parties[self.id], self.id));
            match info {
                Ok(panel) => {
                    self.market = Some(panel);
                    return Ok("road exchange open");
                }
                Err(why) => {
                    log::write(
                        log::Level::Warn,
                        &format!("A-Life {why}; using direct purchase dialogue"),
                    );
                    return dialogue_audio::open_dialogue(self.trader.alias, ROOT)
                        .map(|()| "trade panel unavailable; direct dialogue requested")
                        .map_err(message);
                }
            }
        }
        if self.restricted() {
            return dialogue_audio::open_dialogue(self.trader.alias, ROOT)
                .map(|()| "military supplies dialogue requested")
                .map_err(message);
        }
        rpg_economy::open_barter(self.trader.alias).map_err(message)?;
        Ok("barter requested")
    }

    fn close_market(&mut self) {
        if let Some(panel) = self.market.take() {
            panel.close();
            if self.pause > 0 {
                self.pause = 1;
            }
        }
    }

    fn market_valid(&self) -> bool {
        self.market.as_ref().is_some_and(|m| {
            settings::get().custom_trade
                && self.trader.live == Some(m.merchant())
                && self.available(self.range()).is_ok()
                && refs::base(m.merchant()).ok() == Some(self.trader.base)
        })
    }

    fn market_event(&mut self, w: &mut World, e: nvforever_codemod::v03::UiMenuEvent) {
        if !self.market_valid() {
            self.close_market();
            return;
        }
        let settle =
            e.kind == nvforever_codemod::v03::UiMenuEventKind::Clicked && e.widget_id == "exchange";
        self.reconcile(w);
        if let Some(m) = self.market.as_mut() {
            let stay = m.event(e);
            self.trade_faulted |= m.faulted;
            if !stay {
                self.close_market();
            }
        }
        self.reconcile(w);
        if settle {
            self.capture_stock(w);
        }
    }

    fn close_shop(&mut self) {
        self.close_market();
        self.shop.release();
        self.request = None;
        self.activated = false;
        if Formation::of(self.id).merchant() && self.restore_stock.is_none() {
            if let Some(id) = self.trader.live {
                self.supplies.unpack(id);
            }
        }
    }

    fn reconcile(&mut self, w: &mut World) {
        // Each patrol member carries personal supplies, not export cargo.
        // Attempt a kit once per actor; never refill after combat or looting.
        if !cfg!(feature = "debug-proxies") && !Formation::of(self.id).merchant() {
            let ncr = Formation::of(self.id) == Formation::NcrPatrol;
            let leader_alias = self.trader.alias;
            for member in [&mut self.trader, &mut self.guard]
                .into_iter()
                .chain(&mut self.extras)
            {
                if let Some(id) = member.live.filter(|&id| !refs::is_disabled(id)) {
                    if !member.kit_loaded && !member.dead() {
                        member.kit_loaded = true;
                        for item in self.kit {
                            let _ = inventory::add(id, item, 1, true);
                        }
                        if ncr {
                            quartermaster::ensure_escort_kit(id);
                        } else if self.id >= 12 {
                            let veteran = self.id == 15 && leader_alias == member.alias;
                            quartermaster::ensure_ranger_kit(id, veteran);
                        }
                    }
                }
            }
        }
        if self.restricted() {
            for member in std::iter::once(&mut self.guard).chain(&mut self.extras) {
                if let Some(id) = member.live.filter(|&id| !refs::is_disabled(id)) {
                    if !member.kit_loaded && !member.dead() {
                        member.kit_loaded = true;
                        for item in self.kit {
                            let _ = inventory::add(id, item, 1, true);
                        }
                        quartermaster::ensure_escort_kit(id);
                    }
                }
            }
        }
        if self.trader.dead() {
            self.close_shop();
            w.remaining_shipment(self.id, 0);
            if !cfg!(feature = "debug-proxies") {
                w.destroy_party(self.id, settings::get().replacement_steps);
            }
        } else if Formation::of(self.id).merchant() {
            if let Some(id) = self.trader.live.filter(|&id| !refs::is_disabled(id)) {
                let first = !self.supplies.bound();
                if let Some(stock) = self.restore_stock.as_ref() {
                    if !self.trade_faulted {
                        match warehouse::restore(id, self.kit[0], self.supplies.water, stock) {
                            Ok(()) => {
                                self.supplies.adopt(id);
                                self.restore_stock = None;
                            }
                            Err(e) => {
                                self.trade_faulted = true;
                                log::write(log::Level::Error, &e);
                            }
                        }
                    }
                } else {
                    self.supplies.load(id);
                }
                self.supplies.sync();
                if self.supplies.bound() && self.restore_stock.is_none() && !self.trade_faulted {
                    self.freight.bind(w, self.id, id);
                    self.freight.observe(w, self.id, id);
                }
                if first && self.supplies.bound() {
                    self.capture_stock(w);
                }
            }
            w.remaining_shipment(self.id, self.supplies.water);
        }
    }

    fn capture_stock(&mut self, w: &mut World) {
        if cfg!(feature = "debug-proxies")
            || !Formation::of(self.id).merchant()
            || self.trader.dead()
            || self.restore_stock.is_some()
            || !self.supplies.bound()
        {
            return;
        }
        if let Some(id) = self.trader.live.filter(|&id| !refs::is_disabled(id)) {
            if let Some(mut stock) = warehouse::capture(
                id,
                self.kit[0],
                self.supplies.water,
                self.reserve_ids.as_deref(),
            ) {
                freight::subtract_from_personal(w, self.id, &mut stock);
                w.set_merchant_stock(self.id, stock);
            } else {
                log::write(
                    log::Level::Warn,
                    "A-Life failed to checkpoint merchant inventory; retaining prior manifest",
                );
            }
        }
    }

    fn buy(&mut self, w: &mut World, product: i32) -> String {
        self.reconcile(w);
        let result = self
            .available(self.range())
            .and_then(|_| self.supplies.buy(product));
        self.feedback = result.unwrap_or_else(|why| why);
        self.reconcile(w);
        self.capture_stock(w);
        self.feedback.clone()
    }

    fn check(&mut self, w: &mut World, survey: &survey::Survey) -> Result<bool> {
        self.scan();
        self.reconcile(w);
        if self.restore_stock.is_some() && self.trade_faulted {
            return Err(
                "Merchant stock could not be restored; caravan retired with saved manifest".into(),
            );
        }
        let dist = self.range();
        if let Some(talk) = self.request.take() {
            self.feedback = match self.interact(talk, dist, w) {
                Ok(status) => status.into(),
                Err(e) => e,
            };
            log::write(log::Level::Info, &self.feedback);
        }
        if self.market.is_some() {
            if self.market_valid() {
                return Ok(true);
            }
            self.close_market();
        }
        if !dist.is_finite() || dist > fleet::STREAM_OUT {
            return Ok(false);
        }
        let fighting = self.fighting();
        if let Some(enemy) = self.last_enemy {
            self.defense_age = self.defense_age.saturating_add(1);
            let gone = actors::is_dead(enemy)
                || self
                    .trader
                    .live
                    .is_some_and(|a| refs::distance(a, enemy).is_ok_and(|d| d > 8192.));
            if gone || self.defense_age >= 10 {
                self.orders.release();
                if !fighting {
                    self.last_enemy = None;
                    self.station()?;
                }
            }
        }
        if !fighting && self.last_enemy.is_none() && self.trader.dead() {
            self.corpse_age += 1;
            if self.corpse_age >= 240 {
                return Ok(false);
            }
        }
        if self.continuous && !fighting && self.last_enemy.is_none() && !self.trader.dead() {
            return self.continue_walk(w, survey, dist);
        }
        if !fighting
            && self.last_enemy.is_none()
            && !self.walk.bends.is_empty()
            && !self.trader.dead()
        {
            if self.pause > 0 {
                self.pause -= 1;
                if self.pause == 0 {
                    self.orders.release();
                    self.station()?;
                }
            } else {
                self.age = self.age.saturating_add(1);
                let timeout = if self.long_pass {
                    if cfg!(feature = "debug-proxies") {
                        320
                    } else {
                        480
                    }
                } else {
                    150
                };
                if self.age.is_multiple_of(20) && self.age < timeout {
                    if let Some(at) = self.trader.live.and_then(|id| refs::position(id).ok()) {
                        if self.walk.stalled(at) {
                            self.orders.release();
                            self.station()?;
                            self.feedback = "replanned stalled path".into();
                        }
                    }
                }
                if self.age >= timeout
                    || (self.age > 6
                        && dist > if self.long_pass { 1800. } else { 900. }
                        && self
                            .trader
                            .live
                            .and_then(|id| refs::position(id).ok())
                            .is_some_and(|p| distance(p, *self.walk.bends.last().unwrap()) < 130.))
                {
                    return Ok(false);
                }
            }
        }
        Ok(fighting
            || self.last_enemy.is_some()
            || (dist
                <= if self.long_pass {
                    fleet::STREAM_OUT - 512.
                } else {
                    4000.
                }
                && !self.trader.live.is_some_and(refs::is_disabled)))
    }
    /// Native travel has no arbitrary visibility timeout. Reach the edge, or
    /// select another loaded target as the player follows. At a true hub,
    /// loiter and process exactly one strategic arrival/departure.
    fn continue_walk(&mut self, w: &mut World, survey: &survey::Survey, dist: f32) -> Result<bool> {
        if self.pause > 0 {
            self.pause -= 1;
            if self.pause == 0 {
                self.orders.release();
                self.station()?;
            }
            return Ok(true);
        }
        self.age = self.age.wrapping_add(1);
        let Some(at) = self.trader.live.and_then(|id| refs::position(id).ok()) else {
            // A delayed 3D bind must not hold a pool slot forever.
            return Ok(self.age < 480);
        };
        if self.trader.live.is_some_and(refs::is_disabled) {
            return Ok(false);
        }
        self.pos = at;
        let here = refs::position(refs::player()).map_err(message)?;
        let p = w.parties[self.id];
        if self.natural && self.hub_until.is_none() {
            if let Some(t) = navigation::observed_fraction(p, survey.get(p), at) {
                w.observe_progress(self.id, t);
            }
        }
        if let Some(until) = self.hub_until {
            if !self.natural || w.cursor < until {
                return Ok(true);
            }
            let old = w.parties[self.id].cargo;
            let old_goods = w.shipment(self.id).cloned().unwrap_or_default();
            if !w.live_departure(self.id) {
                return Ok(true);
            }
            if Formation::of(self.id).merchant() {
                let new = w.parties[self.id].cargo.saturating_sub(old);
                let loaded = self.supplies.restock(new);
                w.refund_live_load(self.id, new - loaded);
                self.freight
                    .restock(w, self.id, self.trader.live, &old_goods);
                self.capture_stock(w);
            }
            self.hub_until = None;
            self.walk = navigation::Walk::default();
            self.retry_at = self.age;
            self.feedback = "departing hub".into();
        }

        let reached = self
            .walk
            .bends
            .last()
            .is_some_and(|&p| distance(at, p) < 150.);
        if reached && self.walk.terminal {
            if self.natural {
                let (_, to) = w.parties[self.id].endpoints();
                let transferred = if Formation::of(self.id).merchant() {
                    let want = w.delivery_amount(self.id);
                    self.supplies.offload(want)
                } else {
                    0
                };
                let dwell = settings::get().hub_steps;
                let want = w.extra_delivery(self.id, transferred);
                let extra = self
                    .trader
                    .live
                    .map_or_else(Goods::new, |actor| self.freight.unload(actor, &want));
                w.live_arrival_goods(self.id, transferred, &extra, dwell);
                self.capture_stock(w);
                self.hub_until = Some(w.cursor.saturating_add(dwell));
                self.feedback = format!(
                    "loitering at {} for {} game minutes",
                    TOWNS[to].0,
                    dwell * 10
                );
            } else {
                self.hub_until = Some(u64::MAX);
                self.feedback = "test reached destination".into();
            }
            self.walk = navigation::Walk::default();
            self.orders.release();
            self.station()?;
            return Ok(true);
        }
        if reached && dist >= fleet::PRELOAD - 512. {
            return Ok(false);
        }
        let mut stalled = false;
        if self.age.is_multiple_of(20) {
            stalled = self
                .last_step
                .replace(at)
                .is_some_and(|p| distance(at, p) < 60.);
            self.stalls = if stalled {
                self.stalls.saturating_add(1)
            } else {
                0
            };
        }
        if stalled && self.stalls >= 4 && dist < fleet::PRELOAD - 512. {
            self.stalls = 0;
            self.walk = navigation::Walk::default();
            self.retry_at = self.age.wrapping_add(20);
            self.orders.release();
            self.station()?;
            self.feedback = "exploring nearby while waiting for a new route".into();
            return Ok(true);
        }
        if reached
            || (self.walk.bends.is_empty() && self.age.wrapping_sub(self.retry_at) < 32768)
            || stalled
        {
            let p = w.parties[self.id];
            let segment = if stalled {
                if self.stalls >= 3 {
                    1800.
                } else {
                    4000.
                }
            } else {
                22000.
            };
            match navigation::native_goal(here, at, p, survey.get(p), segment) {
                Ok(mut next) => {
                    if survey.is_baked(p.road) && next.mode == "road+native" {
                        next.mode = "baked+native";
                    }
                    self.walk = next;
                    self.orders.release();
                    self.station()?;
                    self.feedback = if stalled {
                        "retrying native walk".into()
                    } else {
                        "continuing road".into()
                    };
                }
                Err(_) => {
                    if dist >= fleet::PRELOAD - 512. {
                        return Ok(false);
                    }
                    self.walk = navigation::Walk::default();
                    self.retry_at = self.age.wrapping_add(20);
                    self.orders.release();
                    self.station()?;
                    self.feedback = "waiting for onward terrain".into();
                }
            }
        }
        Ok(true)
    }
}

#[derive(Default)]
struct Lane {
    templates: std::collections::BTreeMap<Formation, Templates>,
    variant_setting: bool,
    passing: bool,
    distant: bool,
    hidden: [bool; map::PARTY_COUNT],
    forms: Resources,
    stop: Option<Stop>,
    request: Option<(usize, u8)>,
    cooldown: u8,
    failed_candidate: Option<usize>,
    note: String,
    end: bool,
}

impl Lane {
    pub fn id(&self) -> Option<usize> {
        self.stop.as_ref().map(|s| s.id)
    }

    pub fn status(&self) -> String {
        if let Some(s) = &self.stop {
            let kind = Formation::of(s.id);
            let mode = if s.hub_until.is_some() {
                "hub"
            } else if s.walk.bends.is_empty() {
                "stop"
            } else if s.pause > 0 {
                "paused"
            } else {
                "pass"
            };
            let leader = if kind.merchant() { "trader" } else { "leader" };
            let cargo = if !kind.merchant() {
                String::new()
            } else if s.trader.dead() {
                " | cargo lost".into()
            } else {
                format!(
                    " | cargo {} water {} stims ({})",
                    s.supplies.water,
                    s.supplies.stims,
                    s.supplies.mode()
                )
            };
            let path = if s.walk.bends.is_empty() {
                String::new()
            } else {
                format!(
                    " | {} ({} targets) | {} start {:.0}",
                    s.walk.mode,
                    s.walk.bends.len(),
                    if s.natural {
                        "natural"
                    } else if s.long_pass {
                        "approach"
                    } else {
                        "staged"
                    },
                    s.spawn_range
                )
            };
            return format!(
                "{} {mode} {} | {} | {leader} {} escort {}{cargo}{path}",
                kind.label(),
                s.id,
                s.feedback,
                s.trader.state(),
                s.guard.state()
            ) + &if cfg!(feature = "debug-proxies") {
                String::new()
            } else {
                format!(
                    " | group {} ({} alive)",
                    2 + s.extras.len(),
                    [&s.trader, &s.guard]
                        .into_iter()
                        .chain(&s.extras)
                        .filter(|m| !m.dead())
                        .count()
                )
            };
        }
        if let Some((id, _)) = self.request {
            return format!("meeting {id} queued");
        }
        if self.note.is_empty() {
            "watching the roads".into()
        } else {
            self.note.clone()
        }
    }

    pub fn busy(&self) -> bool {
        self.stop.is_some() || self.request.is_some()
    }

    pub fn meet(&mut self, id: usize, w: &World, passing: bool, distant: bool) -> String {
        if self.stop.is_some() || self.request.is_some() {
            return self.status();
        }
        if map::live_slot(id) && (passing || id < 6) && !w.can_stop(id) {
            return format!("Party {id} already stopped or arrived. Wait for the next leg.");
        }
        if !w.can_stop(id) || (!passing && id >= 6) {
            return "Choose an unused caravan (0-5) or use ALife_Approach for patrols (6-8, 12-15).".into();
        }
        self.passing = passing;
        self.distant = distant || id >= 12;
        self.cooldown = 0;
        self.request = Some((id, 0));
        self.status()
    }

    pub fn end(&mut self) {
        if let Some(stop) = &mut self.stop {
            stop.close_market();
        }
        self.request = None;
        self.end = true;
    }

    pub fn reset(&mut self) {
        if let Some(mut s) = self.stop.take() {
            s.release();
        }
        self.forms.release();
        *self = Self::default();
    }

    pub fn reconcile(&mut self, w: &mut World) {
        if let Some(s) = &mut self.stop {
            s.reconcile(w);
            s.capture_stock(w);
        }
    }

    pub fn buy(&mut self, world: Option<&mut World>, item: i32) -> String {
        match (&mut self.stop, world) {
            (Some(s), Some(w)) => s.buy(w, item),
            _ => "No active shop".into(),
        }
    }

    pub fn request_trade(&mut self, target: Option<u32>, talk: bool) -> String {
        let Some(s) = self.stop.as_mut() else {
            return self.status();
        };
        if s.trader.dead() {
            s.close_shop();
        }
        if s.shop.0.is_empty() {
            return "No living trader".into();
        }
        if let Some(id) = target {
            s.observe(id);
            if !s.trader.matches(id) {
                return "Wrong actor".into();
            }
        }
        s.activated = target.is_some();
        s.request = Some(talk);
        s.feedback = "interaction queued".into();
        s.feedback.clone()
    }

    pub fn loaded(&mut self, id: u32) {
        if let Some(s) = &mut self.stop {
            s.observe(id);
        }
    }

    // Hit and death events can arrive before a radius query sees either NPC.
    pub fn defend(&mut self, target: u32, attacker: Option<u32>, fatal: bool) {
        let Some(s) = &mut self.stop else { return };
        s.observe(target);
        if s.trader.matches(target) {
            s.trader.dead |= fatal;
            if fatal {
                s.close_shop();
                s.feedback = "leader dead".into();
            }
        } else if let Some(member) = std::iter::once(&mut s.guard)
            .chain(&mut s.extras)
            .find(|m| m.matches(target))
        {
            member.dead |= fatal;
        } else {
            return;
        }
        let Some(enemy) = attacker else { return };
        if enemy == 0 {
            return;
        }
        s.observe(enemy);
        if s.trader.matches(enemy)
            || s.guard.matches(enemy)
            || s.extras.iter().any(|m| m.matches(enemy))
            || s.last_enemy == Some(enemy)
            || actors::is_dead(enemy)
        {
            return;
        }
        if enemy != refs::player()
            && !matches!(
                refs::base(enemy).and_then(forms::form_type).as_deref(),
                Ok("NPC_" | "CREA")
            )
        {
            return;
        }
        s.close_market();
        s.request = None;
        s.orders.release();
        let mut accepted = 0;
        for member in [&s.trader, &s.guard].into_iter().chain(&s.extras) {
            if member.dead() || member.live.is_some_and(refs::is_disabled) {
                continue;
            }
            let mut started = false;
            if let Some(actor) = member.live {
                match actors::start_combat(actor, enemy) {
                    Ok(()) => started = true,
                    Err(e) => log::write(log::Level::Warn, &e.message),
                }
            }
            // Fleeing is still "in combat". Give both survivors an explicit
            // target even when native combat has already started.
            match ai_patrols::order_attack(member.alias, enemy) {
                Ok(order) => {
                    s.orders.0.push(order);
                    started = true;
                }
                Err(e) => log::write(log::Level::Warn, &e.message),
            }
            if started {
                accepted += 1;
            }
        }
        s.last_enemy = Some(enemy);
        s.defense_age = 0;
        s.feedback = format!("attacker {enemy:08X}, defense requests {accepted}");
        log::write(log::Level::Info, &s.feedback);
    }

    pub fn dialogue(
        &mut self,
        world: Option<&mut World>,
        e: DialogueChoiceEvent,
    ) -> DialogueResponse {
        let mut reply = DialogueResponse {
            next_node_id: String::new(),
            text: String::new(),
            choices: vec![],
            close: true,
            audio_asset: None,
            duration_secs: 0.,
        };
        let Some(w) = world else { return reply };
        let Some(s) = &mut self.stop else {
            return reply;
        };
        s.observe(e.npc);
        if s.shop.0.is_empty() || !s.trader.matches(e.npc) || e.node_id != ROOT || s.trader.dead() {
            return reply;
        }
        match e.choice_id.as_str() {
            "water" | "stim" => {
                reply.text = s.buy(w, i32::from(e.choice_id == "stim"));
                reply.duration_secs = 1.5;
                reply.close = false;
                reply.choices = s.supplies.choices(true, s.restricted());
                reply.next_node_id = ROOT.into();
            }
            "trade" => {
                if s.restricted() && !settings::get().custom_trade {
                    reply.text = "Military equipment is reserved for issue. I can spare water and medical supplies.".into();
                    reply.close = false;
                    reply.choices = s.supplies.choices(true, true);
                    reply.next_node_id = ROOT.into();
                } else {
                    self.request_trade(Some(e.npc), false);
                }
            }
            "road" => {
                let p = w.parties[s.id];
                let road = match w.risk[p.road] {
                    0..=2 => "Pretty quiet. Even the guard's getting bored.",
                    3..=5 => "Keep an eye on the ridges. We've seen people watching the road.",
                    _ => "Bad stretch. If you see a wreck, check the rocks before you check the trunk.",
                };
                let (_, to) = p.endpoints();
                let news = if w.stock[to] < 8 {
                    "running short"
                } else {
                    "holding up"
                };
                reply.text = format!("{road} Word is {} is {news}.", TOWNS[to].0);
                reply.duration_secs = 5.;
                reply.close = false;
                reply.choices = s.supplies.choices(true, s.restricted());
                reply.next_node_id = ROOT.into();
            }
            _ => (),
        }
        reply
    }

    pub fn held(&self, id: usize) -> bool {
        self.id() == Some(id) || self.request.is_some_and(|(i, n)| i == id && n > 0)
    }

    // The simulation resumes from its paused location. Hide that old
    // projection until the party or player leaves the streaming bubble.
    pub fn suppress(&mut self, id: usize, pos: [f32; 2], can_stop: bool) -> bool {
        let Some(hidden) = self.hidden.get_mut(id) else {
            return false;
        };
        if *hidden
            && (can_stop
                || refs::position(refs::player())
                    .is_ok_and(|p| (p.x - pos[0]).hypot(p.y - pos[1]) > fleet::STREAM_OUT))
        {
            *hidden = false;
        }
        *hidden
    }

    fn finish(&mut self, reason: &str) {
        if let Some(mut s) = self.stop.take() {
            if s.natural && !self.end {
                self.hidden[s.id] = true;
            }
            s.release();
        }
        self.request = None;
        self.cooldown = 10;
        self.end = false;
        self.note = reason.into();
        log::write(log::Level::Info, &format!("A-Life {reason}"));
    }

    pub fn travel(&mut self, w: &mut World) {
        if self.stop.is_some() || self.request.is_some() {
            self.reconcile(w);
            self.finish("Stop ended by travel or waiting");
        }
    }

    pub fn tick(
        &mut self,
        w: &mut World,
        agents: &[traffic::Agent],
        survey: &survey::Survey,
        fraction: f32,
    ) {
        if self.end {
            self.reconcile(w);
            self.finish("Stop dismissed");
            return;
        }
        if let Some(s) = &mut self.stop {
            let result = s.check(w, survey);
            if !matches!(result, Ok(true)) {
                s.capture_stock(w);
            }
            match result {
                Ok(true) => (),
                Ok(false) => self.finish("Caravan returned to its route"),
                Err(e) => self.finish(&e),
            }
            return;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return;
        }
        if self.request.is_none() {
            self.distant = false;
        }
        if let Err(e) = self.try_stop(w, agents, survey, fraction) {
            if self.request.is_none() {
                // Missing terrain and streamed cells can become available next poll.
                // No live encounter to clean up and no leg consumed.
                if self.note != e {
                    log::write(log::Level::Info, &format!("A-Life {e}"));
                }
                self.note = e;
            } else {
                self.finish(&e);
            }
        }
    }

    fn try_stop(
        &mut self,
        w: &mut World,
        agents: &[traffic::Agent],
        survey: &survey::Survey,
        fraction: f32,
    ) -> Result<()> {
        let online = |a: &traffic::Agent| a.online;
        if self.request.is_none() && !agents.iter().any(online) {
            return Ok(());
        }
        let player = refs::player();
        if !cfg!(feature = "debug-proxies")
            && !matches!(
                script::call("GetParentWorldspace", Some(player), &[]),
                Ok(Value::Form(WASTELAND_NV))
            )
        {
            return if self.request.is_some() {
                Err("A roadside encounter requires the Mojave exterior".into())
            } else {
                Ok(())
            };
        }
        if actors::in_combat(player) {
            return Ok(());
        }
        let here = refs::position(player).map_err(message)?;
        let cell = refs::cell(player).map_err(message)?;
        let candidates = if let Some((id, n)) = self.request {
            if !w.can_stop(id) {
                return Err(format!("Party {id} already stopped or arrived"));
            }
            let a = agents
                .iter()
                .find(|a| a.id == id)
                .ok_or_else(|| format!("Party {id} has no agent. Check ALife_Modules"))?;
            if n == 0 {
                // Stage only this party; the next poll verifies its position and world.
                let pos = if self.distant || id >= 12 {
                    navigation::distant(here, cell, w.parties[id], survey.get(w.parties[id]))
                        .ok_or("No loaded distant approach. Try mid-road.")?
                } else if self.passing {
                    approach(here, cell, w.parties[id])
                        .ok_or("No nearby ground. Try open, level terrain.")?
                } else {
                    rendezvous(here).ok_or("No nearby ground. Try open, level terrain.")?
                };
                a.stage(pos)?;
                self.request = Some((id, 1));
                return Ok(());
            }
            if n > 9 {
                return Err(format!(
                    "Party {id} timeout | online {} | distance {:.0}",
                    a.online,
                    distance(a.pos, here)
                ));
            }
            self.request = Some((id, n + 1));
            // A staged patrol can acknowledge its move in the worker store
            // before the renderer marks it online. Verify the player world
            // separately in that case. Natural passes always require online.
            let confirmed = id >= 6
                && n >= 3
                && !online(a)
                && matches!(
                    script::call("GetParentWorldspace", Some(player), &[]),
                    Ok(Value::Form(WASTELAND_NV))
                );
            if (!online(a) && !confirmed)
                || distance(a.pos, here) > if self.distant { STREAM_IN } else { 1500. }
            {
                return Ok(());
            }
            vec![(id, a, a.pos)]
        } else {
            let mut candidates: Vec<_> = agents
                .iter()
                .filter(|a| online(a))
                .filter_map(|a| {
                    let id = a.id;
                    if !w.can_stop(id)
                        || (a.pos.x - here.x).hypot(a.pos.y - here.y) > STREAM_IN + 256.
                    {
                        return None;
                    }
                    let p = w.parties[id];
                    let [x, y] = survey
                        .projection(p, fraction)
                        .map(|([x, y, _], _, _)| [x, y])
                        .unwrap_or_else(|| p.position(fraction));
                    // Reject stale snapshots after waiting or a projected route change.
                    if (a.pos.x - x).hypot(a.pos.y - y)
                        > if cfg!(feature = "debug-proxies") {
                            7200.
                        } else {
                            1500.
                        }
                    {
                        return None;
                    }
                    Some((id, a, a.pos))
                })
                .collect();
            // Prefer the closest party that's still outside the exclusion zone.
            candidates.sort_by(|a, b| {
                let da = distance(here, a.1.pos);
                let db = distance(here, b.1.pos);
                (da < MIN_START)
                    .cmp(&(db < MIN_START))
                    .then(da.total_cmp(&db))
            });
            candidates
        };
        // One expensive promotion per poll. If a road cell or path isn't
        // ready, rotate to the next eligible party before retrying.
        let next = if self.request.is_none() && !cfg!(feature = "debug-proxies") {
            self.failed_candidate
                .and_then(|id| candidates.iter().position(|a| a.0 == id))
                .map_or(0, |i| (i + 1) % candidates.len())
        } else {
            0
        };
        let Some(&(id, a, anchor)) = candidates.get(next) else {
            return Ok(());
        };
        let result = self.promote(w, survey, here, cell, id, a, anchor);
        self.failed_candidate = result.is_err().then_some(id);
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn promote(
        &mut self,
        w: &mut World,
        survey: &survey::Survey,
        here: Vec3,
        cell: u32,
        id: usize,
        a: &traffic::Agent,
        anchor: Vec3,
    ) -> Result<()> {
        let p = w.parties[id];
        let long_pass = self.request.is_none() || self.distant;
        let continuous = long_pass && settings::get().native && !cfg!(feature = "debug-proxies");
        let (points, actor_cell, mut walk) = if self.request.is_none() || self.passing {
            navigation::passage(here, cell, anchor, p, survey.get(p), !long_pass, continuous)?
        } else {
            (
                positions(here, anchor).ok_or("No safe ground for escort")?,
                cell,
                navigation::Walk::default(),
            )
        };
        if long_pass
            && points
                .iter()
                .any(|pos| distance(*pos, here) < MIN_START - 112.)
        {
            return Err("Waiting for space on approach".into());
        }
        if survey.is_baked(p.road) {
            walk.mode = match walk.mode {
                "recorded" => "baked",
                "recorded+mesh" => "baked+mesh",
                "road+native" => "baked+native",
                other => other,
            };
        }
        let formation = Formation::of(id);
        if self.variant_setting != settings::get().variants {
            self.forms.release();
            self.templates.clear();
            self.variant_setting = settings::get().variants;
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = self.templates.entry(formation) {
            let mut resources = Resources::default();
            let t = define(&mut resources, formation, id).inspect_err(|_| resources.release())?;
            self.forms.0.append(&mut resources.0);
            slot.insert(t);
        }
        let points = formation_positions(points, party_size(id))
            .ok_or("Waiting for space for full group")?;
        if long_pass
            && points
                .iter()
                .any(|pos| distance(*pos, here) < MIN_START - 112.)
        {
            return Err("Waiting for space for full approach".into());
        }
        let t = &self.templates[&formation];
        let mut owned = Resources::default();
        let trader = Member::spawn(&mut owned, t.bases[0], actor_cell, points[0])?;
        let guard = Member::spawn(&mut owned, t.bases[1], actor_cell, points[1])
            .inspect_err(|_| owned.release())?;
        let mut extras = Vec::new();
        for (i, &position) in points.iter().enumerate().skip(2) {
            extras.push(
                Member::spawn(&mut owned, t.bases[i], actor_cell, position)
                    .inspect_err(|_| owned.release())?,
            );
        }
        let old_stock = if cfg!(feature = "debug-proxies") {
            None
        } else {
            w.merchant_stock(id).cloned()
        };
        let restore_stock = if !cfg!(feature = "debug-proxies") && formation == Formation::NcrSupply
        {
            Some(quartermaster::manifest(
                id,
                t,
                w.parties[id].cargo,
                old_stock,
            ))
        } else {
            old_stock
        };
        let reserve_ids = restore_stock
            .as_ref()
            .and_then(|s| s.reserve.as_ref())
            .map(|r| r.keys().copied().collect());
        let mut stop = Stop {
            id,
            cell,
            pos: points[0],
            owned,
            walk,
            age: 0,
            corpse_age: 0,
            natural: self.request.is_none(),
            long_pass,
            continuous,
            hub_until: None,
            last_step: None,
            retry_at: 0,
            stalls: 0,
            spawn_range: distance(points[0], here),
            pause: 0,
            shop: Resources::default(),
            trader,
            guard,
            extras,
            kit: [t.water, t.stimpak],
            request: None,
            last_enemy: None,
            defense_age: 0,
            feedback: "ready".into(),
            orders: Resources::default(),
            scan_delay: 0,
            actor_cell,
            probes: 2,
            supplies: Supplies::new(t, w.parties[id].cargo),
            freight: freight::Freight::default(),
            activated: false,
            market: None,
            trade_faulted: false,
            restore_stock,
            reserve_ids,
        };
        if let Err(e) = stop.register(t, w).and_then(|()| a.retire()) {
            stop.release();
            return Err(e);
        }
        self.request = None;
        w.begin_stop(id);
        log::write(
            log::Level::Info,
            &format!(
                "A-Life stop {id} start {:.0} cell {actor_cell:08X} registered trader {:08X} escort {:08X}",stop.spawn_range,
                stop.trader.alias, stop.guard.alias
            ),
        );
        self.stop = Some(stop);
        Ok(())
    }
}

/// Every lane owns its own dynamic forms, aliases, dialogue nodes and AI layer.
/// The debug-proxies feature keeps the original one-lane behavior for regression tests.
pub(super) struct Roadside {
    lanes: [Lane; map::PARTY_COUNT],
    regional: regional::Regional,
    regional_turn: bool,
    regional_end: bool,
    last_attempt: Option<usize>,
    global_cooldown: u8,
    note: String,
}

impl Default for Roadside {
    fn default() -> Self {
        Self {
            lanes: std::array::from_fn(|_| Lane::default()),
            regional: regional::Regional::default(),
            regional_turn: false,
            regional_end: false,
            last_attempt: None,
            global_cooldown: 0,
            note: String::new(),
        }
    }
}

impl Roadside {
    fn index(id: usize) -> usize {
        if cfg!(feature = "debug-proxies") {
            0
        } else {
            id
        }
    }

    /// Diagnostic requests need a single pose even outside the natural
    /// window. A staged pose must not be overwritten before promotion.
    pub fn requested(&self, id: usize) -> bool {
        map::live_slot(id)
            && self.lanes[Self::index(id)]
                .request
                .is_some_and(|(i, _)| i == id)
    }
    pub fn staged_mask(&self) -> u16 {
        self.lanes
            .iter()
            .filter_map(|l| l.request)
            .filter(|&(_, n)| n > 0)
            .fold(0, |mask, (id, _)| mask | (1 << id))
    }
    pub fn held_mask(&self) -> u16 {
        self.lanes
            .iter()
            .filter_map(Lane::id)
            .fold(0, |mask, id| mask | (1 << id))
    }
    pub fn live_count(&self) -> usize {
        self.lanes.iter().filter(|l| l.stop.is_some()).count() + usize::from(self.regional.busy())
    }
    fn busy_count(&self) -> usize {
        self.lanes.iter().filter(|l| l.busy()).count() + usize::from(self.regional.busy())
    }
    pub fn busy(&self) -> bool {
        self.busy_count() != 0
    }
    pub fn held(&self, id: usize) -> bool {
        map::live_slot(id) && self.lanes[Self::index(id)].held(id)
    }
    pub fn suppress(&mut self, id: usize, pos: [f32; 2], can_stop: bool) -> bool {
        map::live_slot(id) && self.lanes[Self::index(id)].suppress(id, pos, can_stop)
    }
    pub fn status(&self) -> String {
        if self.busy() {
            self.lanes
                .iter()
                .filter(|l| l.busy())
                .map(Lane::status)
                .chain(self.regional.busy().then(|| self.regional.status()))
                .collect::<Vec<_>>()
                .join(" || ")
        } else if cfg!(feature = "debug-proxies") {
            self.lanes[0].status()
        } else if self.note.is_empty() {
            "watching the roads".into()
        } else {
            self.note.clone()
        }
    }
    pub fn meet(&mut self, id: usize, w: &World, passing: bool, distant: bool) -> String {
        if cfg!(feature = "debug-proxies") {
            return self.lanes[0].meet(id, w, passing, distant);
        }
        if !map::live_slot(id) {
            return "Use ALife_Pass 0-8 or 12-15".into();
        }
        let i = Self::index(id);
        if self.lanes[i].busy() || self.busy_count() >= settings::get().limit {
            return self.status();
        }
        // Only one explicit staging request at a time. Existing groups continue.
        if self.lanes.iter().any(|l| l.request.is_some()) {
            return self.status();
        }
        self.lanes[i].meet(id, w, passing, distant)
    }
    pub fn end(&mut self) {
        self.global_cooldown = 10;
        self.regional_end = true;
        for lane in &mut self.lanes {
            if lane.busy() || cfg!(feature = "debug-proxies") {
                lane.end();
            }
        }
    }
    pub fn reset(&mut self) {
        self.regional.reset();
        for lane in &mut self.lanes {
            lane.reset();
        }
        *self = Self::default();
    }
    pub fn reconcile(&mut self, w: &mut World) {
        self.regional.reconcile(w);
        for lane in &mut self.lanes {
            lane.reconcile(w);
        }
    }
    pub fn loaded(&mut self, id: u32) {
        self.regional.loaded(id);
        for lane in &mut self.lanes {
            lane.loaded(id);
        }
    }
    pub fn defend(&mut self, target: u32, attacker: Option<u32>, fatal: bool) {
        self.regional.defend(target, attacker, fatal);
        for lane in &mut self.lanes {
            lane.defend(target, attacker, fatal);
        }
    }
    fn trader_lane(&mut self, target: Option<u32>) -> Option<&mut Lane> {
        if let Some(id) = target {
            self.loaded(id);
            self.lanes
                .iter_mut()
                .find(|l| l.stop.as_ref().is_some_and(|s| s.trader.matches(id)))
        } else {
            // The console acts on the nearest live merchant, not an arbitrary
            // party in the pool. Activation/dialogue are always routed by ref.
            self.lanes
                .iter_mut()
                .filter(|l| {
                    l.stop
                        .as_ref()
                        .is_some_and(|s| Formation::of(s.id).merchant() && !s.trader.dead())
                })
                .min_by(|a, b| {
                    a.stop
                        .as_ref()
                        .unwrap()
                        .range()
                        .total_cmp(&b.stop.as_ref().unwrap().range())
                })
        }
    }
    pub fn buy(&mut self, world: Option<&mut World>, item: i32) -> String {
        if self.market_open() {
            return "Finish or cancel the open exchange first".into();
        }
        if cfg!(feature = "debug-proxies") {
            return self.lanes[0].buy(world, item);
        }
        self.trader_lane(None)
            .map_or_else(|| "No active shop".into(), |l| l.buy(world, item))
    }
    pub fn request_trade(&mut self, target: Option<u32>, talk: bool) -> String {
        if self.market_open() {
            return "Finish or cancel the open exchange first".into();
        }
        if cfg!(feature = "debug-proxies") {
            return self.lanes[0].request_trade(target, talk);
        }
        self.trader_lane(target).map_or_else(
            || "No living trader".into(),
            |l| l.request_trade(target, talk),
        )
    }
    pub fn dialogue(
        &mut self,
        world: Option<&mut World>,
        e: DialogueChoiceEvent,
    ) -> DialogueResponse {
        if self.market_open() {
            return DialogueResponse {
                next_node_id: String::new(),
                text: String::new(),
                choices: vec![],
                close: true,
                audio_asset: None,
                duration_secs: 0.,
            };
        }
        if cfg!(feature = "debug-proxies") {
            return self.lanes[0].dialogue(world, e);
        }
        match self.trader_lane(Some(e.npc)) {
            Some(l) => l.dialogue(world, e),
            None => DialogueResponse {
                next_node_id: String::new(),
                text: String::new(),
                choices: vec![],
                close: true,
                audio_asset: None,
                duration_secs: 0.,
            },
        }
    }
    pub fn market_open(&self) -> bool {
        self.lanes
            .iter()
            .filter_map(|l| l.stop.as_ref())
            .any(|s| s.market.is_some())
    }

    pub fn check_market(&mut self) {
        for stop in self.lanes.iter_mut().filter_map(|l| l.stop.as_mut()) {
            if stop.market.is_some() && !stop.market_valid() {
                stop.close_market();
            }
        }
    }

    pub fn market_event(&mut self, w: Option<&mut World>, e: nvforever_codemod::v03::UiMenuEvent) {
        let Some(w) = w else {
            return;
        };
        // Exact panel token/owner (the host routes events only to this mod).
        if let Some(s) = self
            .lanes
            .iter_mut()
            .filter_map(|l| l.stop.as_mut())
            .find(|s| s.market.as_ref().is_some_and(|m| m.matches(&e)))
        {
            s.market_event(w, e);
        }
    }

    pub fn travel(&mut self, w: &mut World) {
        self.regional.finish(w);
        for lane in &mut self.lanes {
            lane.travel(w);
        }
    }

    pub fn tick(
        &mut self,
        w: &mut World,
        agents: &[traffic::Agent],
        survey: &survey::Survey,
        fraction: f32,
    ) {
        // In the old diagnostic build retain exactly the single-group loop.
        if cfg!(feature = "debug-proxies") {
            self.lanes[0].tick(w, agents, survey, fraction);
            return;
        }
        let staged = self.lanes.iter().any(|lane| lane.request.is_some());
        let mut processed = false;
        let mut market_open = self.market_open();
        for lane in &mut self.lanes {
            if market_open {
                if let Some(s) = &mut lane.stop {
                    if s.market.is_none() {
                        s.request = None;
                    }
                }
            }
            if lane.busy() || lane.end {
                let was_live = lane.stop.is_some();
                let was_requested = lane.request.is_some();
                lane.tick(w, agents, survey, fraction);
                market_open |= lane.stop.as_ref().is_some_and(|s| s.market.is_some());
                if (was_live || !lane.note.is_empty()) && !lane.busy() {
                    self.note = lane.note.clone();
                    if was_requested {
                        self.global_cooldown = self.global_cooldown.max(10);
                    }
                }
                processed = true;
            } else {
                lane.cooldown = lane.cooldown.saturating_sub(1);
            }
        }
        if self.regional_end {
            self.regional.finish(w);
            self.regional_end = false;
        }
        let cap = settings::get().limit;
        self.regional_turn = !self.regional_turn;
        let was_regional = self.regional.busy();
        let occupied = self
            .lanes
            .iter()
            .filter_map(|l| l.stop.as_ref())
            .map(|s| {
                s.trader
                    .live
                    .and_then(|id| refs::position(id).ok())
                    .unwrap_or(s.pos)
            })
            .collect::<Vec<_>>();
        self.regional.tick(
            w,
            self.regional_turn
                && !staged
                && !market_open
                && self.global_cooldown == 0
                && self.busy_count() < cap,
            &occupied,
        );
        if !was_regional && self.regional.busy() {
            return;
        }
        if self.global_cooldown > 0 {
            self.global_cooldown -= 1;
            return;
        }
        if staged || self.busy_count() >= cap || (processed && cap == 1) {
            return;
        }
        // Bound promotion to one attempt per poll. Rotate failures and avoid
        // spawning an overlapping formation at the same road coordinate.
        let Ok(here) = refs::position(refs::player()) else {
            return;
        };
        let mut candidates: Vec<_> = agents
            .iter()
            .filter(|a| {
                map::live_slot(a.id)
                    && a.online
                    && !self.lanes[a.id].busy()
                    && self.lanes[a.id].cooldown == 0
                    && w.can_stop(a.id)
                    && self
                        .regional
                        .position()
                        .is_none_or(|p| distance(p, a.pos) > 650.)
                    && !self.lanes.iter().filter_map(|l| l.stop.as_ref()).any(|s| {
                        let at = s
                            .trader
                            .live
                            .and_then(|id| refs::position(id).ok())
                            .unwrap_or(s.pos);
                        distance(at, a.pos) < 420.
                    })
            })
            .collect();
        candidates.sort_by(|a, b| {
            let da = distance(a.pos, here);
            let db = distance(b.pos, here);
            (da < MIN_START)
                .cmp(&(db < MIN_START))
                .then(da.total_cmp(&db))
        });
        let idx = self
            .last_attempt
            .and_then(|id| candidates.iter().position(|a| a.id == id))
            .map_or(0, |i| (i + 1) % candidates.len());
        let Some(&a) = candidates.get(idx) else {
            return;
        };
        let lane = &mut self.lanes[a.id];
        lane.tick(w, std::slice::from_ref(a), survey, fraction);
        self.last_attempt = Some(a.id);
        if !lane.note.is_empty() {
            self.note = lane.note.clone();
        }
    }
}
