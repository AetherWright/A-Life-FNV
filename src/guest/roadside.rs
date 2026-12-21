//! One live roadside stop. Never infer ownership from a vanilla NPC's name,
//! position or template. A spawned alias and a live engine ref can differ.
use super::*;
use nvforever_codemod::{
    actors, forms, inventory, refs,
    v02::{
        ai_patrols, content, dialogue_audio, mod_scope, rpg_economy, BlendMode, DialogueChoice,
        DialogueChoiceEvent, DialogueResponse, DialogueTarget, FactionDef, LayerSpec, NpcDef,
        NpcFactionRank, OwnedHandle, SpawnRefSpec, VendorItem, VendorSpec,
    },
    v03::{SimAgentSnapshot, SimAgentState},
};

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
    bases: [u32; 2],
    water: u32,
    stimpak: u32,
}

fn define(owned: &mut Resources) -> Result<Templates> {
    let merchant = resolve(MERCHANT, "NPC_")?;
    let guard = resolve(GUARD, "NPC_")?;
    let water = resolve(WATER, "ALCH")?;
    let stimpak = resolve(STIMPAK, "ALCH")?;
    let faction = content::define_faction(&FactionDef {
        key: "alife_caravan".into(),
        name: "Mojave Road Traders".into(),
        hidden: true,
        relations: vec![],
    })
    .map_err(message)?;
    owned.0.push(faction.handle);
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
            factions: vec![NpcFactionRank {
                faction: faction.form_id,
                rank: 0,
            }],
        })
        .map_err(message)?;
        owned.0.push(form.handle);
        Ok(form.form_id)
    };
    let bases = [
        clone(merchant, "alife_trader", "Road Trader")?,
        clone(guard, "alife_escort", "Caravan Escort")?,
    ];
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

// Always place the pair in the player's exterior cell. A route crossing a
// neighboring cell or a cliff is not evidence of a usable actor spawn.
fn positions(player: Vec3, anchor: Vec3) -> Option<[Vec3; 2]> {
    let mut trader = ground(player, anchor.x, anchor.y)?;
    if distance(trader, player) < 180. {
        trader = rendezvous(player)?;
    }
    for (x, y) in [(104., 0.), (-104., 0.), (0., 104.), (0., -104.)] {
        if let Some(guard) = ground(player, trader.x + x, trader.y + y) {
            if (guard.z - trader.z).abs() < 48. && distance(guard, player) > 100. {
                return Some([trader, guard]);
            }
        }
    }
    None
}

fn rendezvous(player: Vec3) -> Option<Vec3> {
    [(0., 320.), (320., 0.), (0., -320.), (-320., 0.)]
        .into_iter()
        .find_map(|(dx, dy)| ground(player, player.x + dx, player.y + dy))
}

const MORALE: &str = "roadside-confidence";

struct Member {
    base: u32,
    alias: u32,
    live: Option<u32>,
    dead: bool,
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
    trader: Member,
    guard: Member,
    request: Option<bool>,
    last_enemy: Option<u32>,
    defense_age: u8,
    feedback: String,
    orders: Resources,
    scan_delay: u8,
    water: u32,
    baseline: Option<i32>,
    original: u8,
    traded: bool,
}

impl Stop {
    fn release(&mut self) {
        self.orders.release();
        if let Err(e) = mod_scope::clear_layer(MORALE) {
            log::write(log::Level::Warn, &e.message);
        }
        self.owned.release();
    }

    fn station(&mut self) -> Result<()> {
        if !self.trader.dead() {
            self.orders
                .0
                .push(ai_patrols::order_guard(self.trader.alias, self.pos, 128.).map_err(message)?);
            if !self.guard.dead() {
                self.orders.0.push(
                    ai_patrols::order_follow(self.guard.alias, self.trader.alias, 112.)
                        .map_err(message)?,
                );
            }
        } else if !self.guard.dead() {
            self.orders
                .0
                .push(ai_patrols::order_guard(self.guard.alias, self.pos, 128.).map_err(message)?);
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
        for actor in [trader, self.guard.alias] {
            ai_patrols::set_confidence(&layer, actor, 4).map_err(message)?;
        }
        self.station()?;
        let mut stock = vec![VendorItem {
            item: t.stimpak,
            count: 1 + u32::from(self.original) / 3,
        }];
        if self.original > 0 {
            stock.push(VendorItem {
                item: t.water,
                count: self.original.into(),
            });
        }
        self.owned.0.push(
            rpg_economy::register_vendor(&VendorSpec {
                npc: trader,
                stock,
                caps: 150 + u32::from(self.original) * 25,
                restock_hours: 0.,
            })
            .map_err(message)?,
        );
        let (from, to) = w.parties[self.id].endpoints();
        let greeting = format!(
            "Came out of {}. We're bound for {}. Need something before we move on?",
            TOWNS[from].0, TOWNS[to].0
        );
        self.owned.0.push(
            dialogue_audio::register_dialogue_root(
                DialogueTarget::ActorRef(trader),
                ROOT,
                &greeting,
                &choices(),
            )
            .map_err(message)?,
        );
        self.owned.0.push(
            dialogue_audio::register_activator_prompt(
                nvforever_codemod::v02::ActivatorTarget::WorldRef(trader),
                "Road Trader",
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
            || (self.trader.live.is_some() && self.guard.live.is_some())
        {
            return;
        }
        let Ok(base) = refs::base(id) else { return };
        for member in [&mut self.trader, &mut self.guard] {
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
        if self.trader.live.is_some() && self.guard.live.is_some() {
            return;
        }
        if self.scan_delay > 0 {
            self.scan_delay -= 1;
            return;
        }
        self.scan_delay = 3;
        if let Ok(ids) = spatial_query::actors_in_radius(self.pos, 2048., 48) {
            for id in ids {
                self.observe(id);
            }
        }
        // A created reference may be visible before it is classified as an actor.
        if self.trader.live.is_none() || self.guard.live.is_none() {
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
        if refs::cell(player).ok() != Some(self.cell) {
            return f32::MAX;
        }
        refs::position(player)
            .map(|p| distance(p, self.pos))
            .unwrap_or(f32::MAX)
    }

    fn interact(&mut self, talk: bool, dist: f32) -> Result<()> {
        if self.trader.dead() || self.trader.live.is_some_and(refs::is_disabled) {
            return Err("Trader unavailable".into());
        }
        if self.trader.fighting()
            || self.guard.fighting()
            || actors::in_combat(refs::player())
            || self.last_enemy.is_some()
        {
            return Err("Trade blocked during combat".into());
        }
        if !dist.is_finite() || dist > 450. {
            return Err("Move closer to the trader".into());
        }
        if talk {
            return dialogue_audio::open_dialogue(self.trader.alias, ROOT).map_err(message);
        }
        rpg_economy::open_barter(self.trader.alias).map_err(message)?;
        self.traded = true;
        Ok(())
    }

    fn reconcile(&mut self, w: &mut World) {
        if self.trader.dead() {
            w.remaining_shipment(self.id, 0);
        } else if let Some(trader) = self.trader.live {
            // Never infer the starting inventory from a post-barter count.
            match (self.traded, self.baseline) {
                (false, None) if self.original > 0 => {
                    let n = inventory::count(trader, self.water);
                    if n >= self.original.into() {
                        self.baseline = Some(n);
                    }
                }
                (true, Some(base)) => {
                    let n = inventory::count(trader, self.water);
                    let removed = base.saturating_sub(n).clamp(0, self.original.into());
                    w.remaining_shipment(self.id, self.original - removed as u8);
                }
                _ => (),
            }
        }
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
        if !dist.is_finite() || dist > 8192. {
            return Ok(false);
        }
        let fighting = self.trader.fighting() || self.guard.fighting();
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
        Ok(fighting
            || self.last_enemy.is_some()
            || (dist <= 3000. && !self.trader.live.is_some_and(refs::is_disabled)))
    }
}

fn choices() -> Vec<DialogueChoice> {
    [
        ("trade", "Let's trade."),
        ("road", "How's the road ahead?"),
        ("bye", "Safe travels."),
    ]
    .into_iter()
    .map(|(id, text)| DialogueChoice {
        id: id.into(),
        text: text.into(),
        check: None,
        goodbye: id == "bye",
    })
    .collect()
}

#[derive(Default)]
pub(super) struct Roadside {
    templates: Option<Templates>,
    forms: Resources,
    stop: Option<Stop>,
    request: Option<(usize, u8)>,
    cooldown: u8,
    note: String,
    end: bool,
}

impl Roadside {
    pub fn id(&self) -> Option<usize> {
        self.stop.as_ref().map(|s| s.id)
    }

    pub fn status(&self) -> String {
        if let Some(s) = &self.stop {
            return format!(
                "stop {} | {} | trader {} escort {} | cargo {}",
                s.id,
                s.feedback,
                s.trader.state(),
                s.guard.state(),
                if s.trader.dead() {
                    "lost"
                } else if s.original == 0 {
                    "empty"
                } else if s.baseline.is_some() {
                    "tracked"
                } else {
                    "unverified"
                }
            );
        }
        if let Some((id, _)) = self.request {
            return format!("meeting {id} queued");
        }
        if self.note.is_empty() {
            "looking for caravans".into()
        } else {
            self.note.clone()
        }
    }

    pub fn meet(&mut self, id: usize, w: &World) -> String {
        if self.stop.is_some() || self.request.is_some() {
            return self.status();
        }
        if !w.can_stop(id) {
            return "Choose a caravan (0-5) that has not stopped on this leg.".into();
        }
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

    pub fn request_trade(&mut self, target: Option<u32>, talk: bool) -> String {
        let Some(s) = self.stop.as_mut() else {
            return self.status();
        };
        if let Some(id) = target {
            s.observe(id);
            if !s.trader.matches(id) {
                return "Wrong actor".into();
            }
        }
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
        } else if s.guard.matches(target) {
            s.guard.dead |= fatal;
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
        for member in [&s.trader, &s.guard] {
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

    pub fn dialogue(&mut self, world: Option<&World>, e: DialogueChoiceEvent) -> DialogueResponse {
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
        if !s.trader.matches(e.npc) || e.node_id != ROOT || s.trader.dead() {
            return reply;
        }
        match e.choice_id.as_str() {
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
                reply.choices = choices();
                reply.next_node_id = ROOT.into();
            }
            _ => (),
        }
        reply
    }

    pub fn held(&self, id: usize) -> bool {
        self.id() == Some(id) || self.request.is_some_and(|(i, n)| i == id && n > 0)
    }

    fn finish(&mut self, reason: &str) {
        if let Some(mut s) = self.stop.take() {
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

    pub fn tick(&mut self, w: &mut World, agents: &[SimAgentSnapshot]) {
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
        if let Err(e) = self.try_stop(w, agents) {
            self.finish(&e);
        }
    }

    fn try_stop(&mut self, w: &mut World, agents: &[SimAgentSnapshot]) -> Result<()> {
        let online = |a: &SimAgentSnapshot| {
            a.world_id == WASTELAND_NV
                && a.state == SimAgentState::MaterializedOnline
                && a.kind == SimAgentKind::Caravan
        };
        if self.request.is_none() && !agents.iter().any(online) {
            return Ok(());
        }
        let player = refs::player();
        if actors::in_combat(player) {
            return Ok(());
        }
        let here = refs::position(player).map_err(message)?;
        let cell = refs::cell(player).map_err(message)?;
        let candidate = if let Some((id, n)) = self.request {
            if !w.can_stop(id) {
                return Err("This caravan has already stopped or arrived".into());
            }
            let key = format!("mojave-{id:02}");
            let a = agents
                .iter()
                .find(|a| a.agent_key == key)
                .ok_or("No engine slot for this party")?;
            if n == 0 {
                // Use the real wagon's worldspace filter for an explicit test meeting.
                let pos = rendezvous(here).ok_or("No nearby ground. Try open, level terrain.")?;
                world_sim::update_sim_agent(a.handle, Some(pos), Some(&[]), Some(0.), None)
                    .map_err(message)?;
                self.request = Some((id, 1));
                return Ok(());
            }
            if n > 9 {
                return Err("Meeting timed out. Try outdoors in the Mojave.".into());
            }
            self.request = Some((id, n + 1));
            if !online(a) || distance(a.pos, here) > 1500. {
                return Ok(());
            }
            Some((
                id,
                a,
                positions(here, a.pos).ok_or("No safe ground for escort")?,
            ))
        } else {
            agents
                .iter()
                .filter(|a| online(a))
                .filter_map(|a| {
                    let id = a.agent_key.strip_prefix("mojave-")?.parse().ok()?;
                    if !w.can_stop(id) || distance(a.pos, here) > 1400. {
                        return None;
                    }
                    let [x, y] = w.parties[id].position(0.);
                    // Reject stale snapshots after waiting or a projected route change.
                    if (a.pos.x - x).hypot(a.pos.y - y) > 7200. {
                        return None;
                    }
                    Some((id, a, positions(here, a.pos)?))
                })
                .min_by(|a, b| distance(here, a.1.pos).total_cmp(&distance(here, b.1.pos)))
        };
        let Some((id, a, points)) = candidate else {
            return Ok(());
        };
        if self.templates.is_none() {
            match define(&mut self.forms) {
                Ok(t) => self.templates = Some(t),
                Err(e) => {
                    self.forms.release();
                    return Err(e);
                }
            }
        }
        let t = self.templates.as_ref().unwrap();
        let mut owned = Resources::default();
        let trader = Member::spawn(&mut owned, t.bases[0], cell, points[0])?;
        let guard = Member::spawn(&mut owned, t.bases[1], cell, points[1])
            .inspect_err(|_| owned.release())?;
        let mut stop = Stop {
            id,
            cell,
            pos: points[0],
            owned,
            trader,
            guard,
            request: None,
            last_enemy: None,
            defense_age: 0,
            feedback: "ready".into(),
            orders: Resources::default(),
            scan_delay: 0,
            water: t.water,
            baseline: None,
            original: w.parties[id].cargo,
            traded: false,
        };
        if let Err(e) = stop
            .register(t, w)
            .and_then(|()| world_sim::unregister_sim_agent(a.handle).map_err(message))
        {
            stop.release();
            return Err(e);
        }
        self.request = None;
        w.begin_stop(id);
        log::write(
            log::Level::Info,
            &format!(
                "A-Life stop {id} registered trader {:08X} escort {:08X}",
                stop.trader.alias, stop.guard.alias
            ),
        );
        self.stop = Some(stop);
        Ok(())
    }
}
