//! One live roadside stop. Never infer ownership from a vanilla NPC's name,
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

mod navigation;
mod supplies;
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
    let form = forms::resolve("FalloutNV.esm", local)
        .map_err(|e| format!("FalloutNV.esm {local:08X} {}", e.message))?;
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

fn named(name: &str, kind: &str) -> Result<u32> {
    forms::by_editor_id(name)
        .filter(|&id| forms::form_type(id).is_ok_and(|s| s == kind))
        .ok_or_else(|| format!("Missing {kind} {name}"))
}

fn define(owned: &mut Resources, formation: Formation) -> Result<Templates> {
    let water = resolve(WATER, "ALCH")?;
    let stimpak = resolve(STIMPAK, "ALCH")?;
    let (faction, leader, escort, key, title, second) = match formation {
        Formation::Civilian => {
            let f = content::define_faction(&FactionDef {
                key: "alife_caravan".into(),
                name: "Mojave Road Traders".into(),
                hidden: true,
                relations: vec![],
            })
            .map_err(message)?;
            owned.0.push(f.handle);
            (
                f.form_id,
                resolve(MERCHANT, "NPC_")?,
                resolve(GUARD, "NPC_")?,
                "civil",
                "Road Trader",
                "Caravan Escort",
            )
        }
        Formation::NcrSupply | Formation::NcrPatrol => {
            let f = named("NCRFactionNV", "FACT").or_else(|_| resolve(0x000A_46E7, "FACT"))?;
            let soldier = named("LvlNCRTrooper", "NPC_")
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
                    resolve(MERCHANT, "NPC_")?,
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
        Formation::LegionPatrol => {
            let soldier = named("LvlLegionRaiderMelee", "NPC_")?;
            (
                named("VCaesarsLegionFaction", "FACT")?,
                soldier,
                soldier,
                "legion",
                "Legion Patrol Leader",
                "Legion Scout",
            )
        }
        Formation::Raider => return Err("Raiders remain virtual".into()),
    };
    let mut clone = |base, key: &str, name: &str| -> Result<u32> {
        let form = content::define_npc(&NpcDef {
            key: key.into(),
            name: name.into(),
            clone_from: Some(base),
            race: None,
            female: false,
            level: 10,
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
            clone(leader, "alife_trader", title)?,
            clone(escort, "alife_escort", second)?,
        ]
    } else {
        vec![
            clone(leader, &format!("alife_{key}_lead"), title)?,
            clone(escort, &format!("alife_{key}_wing"), second)?,
        ]
    };
    if !cfg!(feature = "debug-proxies") {
        for slot in 2..4 {
            bases.push(clone(escort, &format!("alife_{key}_wing_{slot}"), second)?);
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
            if let Ok(cell) = resolve(local, "CELL") {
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
    activated: bool,
}

impl Stop {
    fn bound(&self) -> bool {
        self.trader.live.is_some()
            && self.guard.live.is_some()
            && self.extras.iter().all(|m| m.live.is_some())
    }

    fn fighting(&self) -> bool {
        self.trader.fighting() || self.guard.fighting() || self.extras.iter().any(Member::fighting)
    }

    fn release(&mut self) {
        self.orders.release();
        if let Err(e) = mod_scope::clear_layer(MORALE) {
            log::write(log::Level::Warn, &e.message);
        }
        self.shop.release();
        self.owned.release();
    }

    fn station(&mut self) -> Result<()> {
        if !self.trader.dead() {
            let order = if self.pause > 0 || self.walk.bends.is_empty() {
                ai_patrols::order_guard(self.trader.alias, self.pos, 128.)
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
            name: MORALE.into(),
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
        for (edid, amount) in [("Ammo9mm", 24), ("Ammo556mm", 18)] {
            if let Ok(item) = named(edid, "AMMO") {
                stock.push(VendorItem {
                    item,
                    count: amount,
                });
            }
        }
        self.shop.0.push(
            rpg_economy::register_vendor(&VendorSpec {
                npc: trader,
                stock,
                caps: 150 + u32::from(self.supplies.water) * 25,
                restock_hours: 0.,
            })
            .map_err(message)?,
        );
        let (from, to) = w.parties[self.id].endpoints();
        let greeting = format!(
            "Came out of {}. We're bound for {}. Need something before we move on?",
            TOWNS[from].0, TOWNS[to].0
        );
        self.shop.0.push(
            dialogue_audio::register_dialogue_root(
                DialogueTarget::ActorRef(trader),
                ROOT,
                &greeting,
                &self.supplies.choices(false),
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

    fn interact(&mut self, talk: bool, dist: f32) -> Result<()> {
        // A real E activation already passed the engine's reach check. A
        // moving alias can be well past its spawn point by the time we meet.
        let reached = std::mem::take(&mut self.activated);
        self.available(if reached { 0. } else { dist })?;
        if !self.walk.bends.is_empty() {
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
            return dialogue_audio::open_dialogue(self.trader.alias, ROOT).map_err(message);
        }
        rpg_economy::open_barter(self.trader.alias).map_err(message)?;
        Ok(())
    }

    fn close_shop(&mut self) {
        self.shop.release();
        self.request = None;
        self.activated = false;
        if Formation::of(self.id).merchant() {
            if let Some(id) = self.trader.live {
                self.supplies.unpack(id);
            }
        }
    }

    fn reconcile(&mut self, w: &mut World) {
        // Each patrol member carries personal supplies, not export cargo.
        // Attempt a kit once per actor; never refill after combat or looting.
        if !cfg!(feature = "debug-proxies") && !Formation::of(self.id).merchant() {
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
                    }
                }
            }
        }
        if self.trader.dead() {
            self.close_shop();
            w.remaining_shipment(self.id, 0);
        } else if Formation::of(self.id).merchant() {
            if let Some(id) = self.trader.live.filter(|&id| !refs::is_disabled(id)) {
                self.supplies.load(id);
                self.supplies.sync();
            }
            w.remaining_shipment(self.id, self.supplies.water);
        }
    }

    fn buy(&mut self, w: &mut World, product: i32) -> String {
        self.reconcile(w);
        let result = self
            .available(self.range())
            .and_then(|_| self.supplies.buy(product));
        self.feedback = result.unwrap_or_else(|why| why);
        self.reconcile(w);
        self.feedback.clone()
    }

    fn check(&mut self, w: &mut World) -> Result<bool> {
        self.scan();
        self.reconcile(w);
        let dist = self.range();
        if let Some(talk) = self.request.take() {
            self.feedback = match self.interact(talk, dist) {
                Ok(()) if talk => "dialogue requested".into(),
                Ok(()) => "barter requested".into(),
                Err(e) => e,
            };
            log::write(log::Level::Info, &self.feedback);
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
}

#[derive(Default)]
pub(super) struct Roadside {
    templates: std::collections::BTreeMap<Formation, Templates>,
    passing: bool,
    distant: bool,
    hidden: [bool; 9],
    forms: Resources,
    stop: Option<Stop>,
    request: Option<(usize, u8)>,
    cooldown: u8,
    failed_candidate: Option<usize>,
    note: String,
    end: bool,
}

impl Roadside {
    pub fn id(&self) -> Option<usize> {
        self.stop.as_ref().map(|s| s.id)
    }

    pub fn status(&self) -> String {
        if let Some(s) = &self.stop {
            let kind = Formation::of(s.id);
            let mode = if s.walk.bends.is_empty() {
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
        if id < 9 && (passing || id < 6) && !w.can_stop(id) {
            return format!("Party {id} already stopped or arrived. Wait for the next leg.");
        }
        if !w.can_stop(id) || (!passing && id >= 6) {
            return "Choose an unused caravan (0-5) or use ALife_Pass for patrols (6-8).".into();
        }
        self.passing = passing;
        self.distant = distant;
        self.cooldown = 0;
        self.request = Some((id, 0));
        self.status()
    }

    pub fn end(&mut self) {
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
        s.activated = target.is_some() && talk;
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
                reply.choices = s.supplies.choices(true);
                reply.next_node_id = ROOT.into();
            }
            "trade" => {
                self.request_trade(Some(e.npc), false);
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
                reply.choices = s.supplies.choices(true);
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
            let result = s.check(w);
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
                let pos = if self.distant {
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
        let (points, actor_cell, mut walk) = if self.request.is_none() || self.passing {
            navigation::passage(here, cell, anchor, p, survey.get(p), !long_pass)?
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
                other => other,
            };
        }
        let formation = Formation::of(id);
        if let std::collections::btree_map::Entry::Vacant(slot) = self.templates.entry(formation) {
            let mut resources = Resources::default();
            let t = define(&mut resources, formation).inspect_err(|_| resources.release())?;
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
            activated: false,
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
