//! One live roadside stop. Never infer ownership from a vanilla NPC's name,
//! position or template. A spawned alias and a live engine ref can differ.
use super::*;
use nvforever_codemod::{
    actors, forms, inventory, refs,
    v02::{
        ai_patrols, content, dialogue_audio, mod_scope, rpg_economy, DialogueChoice,
        DialogueChoiceEvent, DialogueResponse, DialogueTarget, FactionDef, NpcDef, NpcFactionRank,
        OwnedHandle, SpawnRefSpec, VendorItem, VendorSpec,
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

struct Stop {
    id: usize,
    cell: u32,
    pos: Vec3,
    owned: Resources,
    // activate.rs maps a live ref back to the guest alias when opening dialogue.
    trader_alias: Option<u32>,
    guard_alias: Option<u32>,
    request: Option<bool>,
    last_enemy: Option<u32>,
    defense_age: u8,
    feedback: String,
    orders: Resources,
    live: Option<[u32; 2]>,
    attempts: u8,
    water: u32,
    // Water above the shipment could be the template's own inventory.
    baseline: Option<i32>,
    original: u8,
    traded: bool,
}

impl Stop {
    fn spawn(&mut self, templates: &Templates, points: [Vec3; 2]) -> Result<()> {
        for (base, position) in templates.bases.into_iter().zip(points) {
            let actor = content::spawn_world_ref(SpawnRefSpec {
                base,
                cell: Some(self.cell),
                position,
                rotation: Vec3 {
                    x: 0.,
                    y: 0.,
                    z: 0.,
                },
                scale: 1.,
            })
            .map_err(message)?;
            if base == templates.bases[0] {
                self.trader_alias = Some(actor.ref_id);
            } else {
                self.guard_alias = Some(actor.ref_id);
            }
            self.owned.0.push(actor.handle);
        }
        Ok(())
    }

    fn bind(&mut self, t: &Templates, w: &World) -> Result<bool> {
        let mut found = [None; 2];
        for id in spatial_query::actors_in_radius(self.pos, 768., 32).map_err(message)? {
            let Ok(base) = refs::base(id) else { continue };
            if let Some(i) = t.bases.iter().position(|&b| b == base) {
                if refs::cell(id).ok() != Some(self.cell) || refs::is_disabled(id) {
                    continue;
                }
                if found[i].replace(id).is_some() {
                    return Err("Ambiguous caravan actors".into());
                }
            }
        }
        let [Some(trader), Some(guard)] = found else {
            return Ok(false);
        };
        if actors::is_dead(trader) || actors::is_dead(guard) {
            return Err("Actor died before setup".into());
        }
        self.orders
            .0
            .push(ai_patrols::order_guard(trader, self.pos, 128.).map_err(message)?);
        self.orders
            .0
            .push(ai_patrols::order_follow(guard, trader, 112.).map_err(message)?);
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
        self.live = Some([trader, guard]);
        Ok(true)
    }

    fn interact(&mut self, talk: bool) -> Result<()> {
        let [trader, guard] = self.live.ok_or("Waiting for actors")?;
        let player = refs::player();
        if actors::is_dead(trader) || refs::is_disabled(trader) {
            return Err("Trader unavailable".into());
        }
        if actors::in_combat(trader)
            || actors::in_combat(guard)
            || actors::in_combat(player)
            || self.last_enemy.is_some()
        {
            return Err("Trade blocked during combat".into());
        }
        let distance = refs::distance(player, trader).map_err(message)?;
        if !distance.is_finite() || distance > 450. {
            return Err("Move closer to the trader".into());
        }
        if talk {
            return dialogue_audio::open_dialogue(trader, ROOT).map_err(message);
        }
        if self.baseline.is_none() {
            let n = inventory::count(trader, self.water);
            if n >= self.original.into() {
                self.baseline = Some(n);
            }
        }
        rpg_economy::open_barter(trader).map_err(message)?;
        self.traded = true;
        Ok(())
    }

    fn reconcile(&mut self, w: &mut World) {
        let Some([trader, _]) = self.live else { return };
        if actors::is_dead(trader) {
            w.remaining_shipment(self.id, 0);
        } else if self.traded {
            if let Some(base) = self.baseline {
                let removed = base
                    .saturating_sub(inventory::count(trader, self.water))
                    .clamp(0, 6);
                w.remaining_shipment(self.id, self.original.saturating_sub(removed as u8));
            }
        }
    }

    fn check(&mut self, t: &Templates, w: &mut World) -> Result<bool> {
        if let Some([trader, guard]) = self.live {
            if let Some(talk) = self.request.take() {
                self.feedback = match self.interact(talk) {
                    Ok(()) if talk => "dialogue requested".into(),
                    Ok(()) => "barter requested".into(),
                    Err(e) => e,
                };
                log::write(log::Level::Info, &self.feedback);
            }
            self.reconcile(w);
            let dist = refs::distance(refs::player(), trader).unwrap_or(f32::MAX);
            if !dist.is_finite() || dist > 8192. {
                return Ok(false);
            }
            if let Some(enemy) = self.last_enemy {
                self.defense_age = self.defense_age.saturating_add(1);
                let gone = actors::is_dead(enemy)
                    || refs::distance(trader, enemy).unwrap_or(f32::MAX) > 8192.;
                // An accepted StartCombat can still leave an actor idle. Try a
                // short directive, then let normal combat own target selection.
                if !gone && self.defense_age == 2 {
                    self.orders.release();
                    for actor in [trader, guard] {
                        if !actors::is_dead(actor) && !actors::in_combat(actor) {
                            match ai_patrols::order_attack(actor, enemy) {
                                Ok(h) => self.orders.0.push(h),
                                Err(e) => log::write(log::Level::Warn, &e.message),
                            }
                        }
                    }
                    if !self.orders.0.is_empty() {
                        self.feedback = format!("attack orders {}", self.orders.0.len());
                    }
                }
                if gone || self.defense_age == 10 {
                    self.orders.release();
                }
                if (gone || self.defense_age >= 10)
                    && !actors::in_combat(trader)
                    && !actors::in_combat(guard)
                {
                    self.last_enemy = None;
                    if !actors::is_dead(trader) {
                        self.orders.0.push(
                            ai_patrols::order_guard(trader, self.pos, 128.).map_err(message)?,
                        );
                        if !actors::is_dead(guard) {
                            self.orders.0.push(
                                ai_patrols::order_follow(guard, trader, 112.).map_err(message)?,
                            );
                        }
                    }
                }
            }
            if actors::in_combat(trader) || actors::in_combat(guard) {
                return Ok(true);
            }
            if dist > 3000. || refs::is_disabled(trader) {
                return Ok(false);
            }
            if !self.traded && self.baseline.is_none() {
                let n = inventory::count(trader, self.water);
                if n >= self.original.into() {
                    self.baseline = Some(n);
                }
            }
        } else {
            self.attempts += 1;
            if self.bind(t, w)? {
                w.begin_stop(self.id);
            } else if self.attempts >= 12 {
                return Err("Timed out waiting for both owned actors".into());
            }
        }
        Ok(true)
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
            return if let Some([a, b]) = s.live {
                format!(
                    "stop {} | trader {a:08X} escort {b:08X} | {} | fighting {}/{}",
                    s.id,
                    s.feedback,
                    actors::in_combat(a),
                    actors::in_combat(b)
                )
            } else {
                format!("locating party {}", s.id)
            };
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
            s.orders.release();
            s.owned.release();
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
        let Some([trader, _]) = s.live else {
            return "Waiting for actors".into();
        };
        if target.is_some() && target != Some(trader) && target != s.trader_alias {
            return "Wrong actor".into();
        }
        s.request = Some(talk);
        s.feedback = "interaction queued".into();
        s.feedback.clone()
    }

    // Passive follow/guard directives can occupy the NPC's AI while it is being hit.
    // Retire them before handing a specific aggressor to native combat.
    pub fn defend(&mut self, target: u32, attacker: Option<u32>) {
        let Some(s) = &mut self.stop else { return };
        let Some(pair) = s.live else { return };
        let member =
            |id| pair.contains(&id) || Some(id) == s.trader_alias || Some(id) == s.guard_alias;
        let Some(enemy) = attacker else { return };
        if !member(target)
            || member(enemy)
            || enemy == 0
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
        for actor in pair {
            if actors::is_dead(actor) || refs::is_disabled(actor) {
                continue;
            }
            if let Err(e) = actors::start_combat(actor, enemy) {
                log::write(log::Level::Warn, &e.message);
                match ai_patrols::order_attack(actor, enemy) {
                    Ok(order) => s.orders.0.push(order),
                    Err(e) => {
                        log::write(log::Level::Warn, &e.message);
                        continue;
                    }
                }
            }
            accepted += 1;
        }
        if accepted > 0 {
            s.last_enemy = Some(enemy);
            s.defense_age = 0;
        }
        s.feedback = format!("hit by {enemy:08X}, combat requests {accepted}");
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
        let Some([trader, _]) = s.live else {
            return reply;
        };
        if (e.npc != trader && Some(e.npc) != s.trader_alias)
            || e.node_id != ROOT
            || actors::is_dead(trader)
        {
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
            s.orders.release();
            s.owned.release();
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
            let result = s.check(self.templates.as_ref().unwrap(), w);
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

    fn try_stop(&mut self, w: &World, agents: &[SimAgentSnapshot]) -> Result<()> {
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
        let mut stop = Stop {
            id,
            cell,
            pos: points[0],
            owned: Resources::default(),
            trader_alias: None,
            guard_alias: None,
            request: None,
            last_enemy: None,
            defense_age: 0,
            feedback: "ready".into(),
            orders: Resources::default(),
            live: None,
            attempts: 0,
            water: t.water,
            baseline: None,
            original: w.parties[id].cargo,
            traded: false,
        };
        if let Err(e) = stop
            .spawn(t, points)
            .and_then(|()| world_sim::unregister_sim_agent(a.handle).map_err(message))
        {
            stop.owned.release();
            return Err(e);
        }
        self.request = None;
        self.stop = Some(stop);
        Ok(())
    }
}
