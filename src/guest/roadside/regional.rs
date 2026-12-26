//! One regional formation shares the classic native party budget. A duty is
//! frozen while materialized, and observed progress and cargo losses are
//! committed to its existing strategic record, not a second economy.
use super::*;
use crate::{
    logistics::{count, Commodity},
    region::{Duty, DutyKey},
    routes::Trail,
};
use std::collections::BTreeMap;

fn vec3([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3 { x, y, z }
}
fn xyz(p: Vec3) -> [f32; 3] {
    [p.x, p.y, p.z]
}

fn faction(key: &str) -> Option<u32> {
    let (plugin, local) = key.rsplit_once(':')?;
    let name = survey::atlas()?
        .plugins
        .iter()
        .find(|n| n.eq_ignore_ascii_case(plugin))?;
    resolve_plugin(name, u32::from_str_radix(local, 16).ok()?, "FACT").ok()
}

struct Live {
    duty: Duty,
    line: Trail,
    members: Vec<Member>,
    owned: Resources,
    orders: Resources,
    cell: u32,
    pos: Vec3,
    target: Vec3,
    phase: f32,
    cargo: BTreeMap<Commodity, (u32, i32)>,
    loaded: bool,
    age: u16,
    repath: u16,
    enemy: Option<u32>,
    done: bool,
    settled: bool,
    label: String,
}
impl Live {
    fn observe(&mut self, id: u32) {
        if self.members.iter().any(|m| m.matches(id)) {
            return;
        }
        let Ok(base) = refs::base(id) else {
            return;
        };
        if let Some(m) = self
            .members
            .iter_mut()
            .find(|m| m.base == base && m.live.is_none() && !refs::is_disabled(id))
        {
            m.live = Some(id);
        }
    }
    fn leader_dead(&self) -> bool {
        self.members[0].dead()
    }
    fn at(&self) -> Vec3 {
        self.members[0]
            .live
            .and_then(|id| refs::position(id).ok())
            .unwrap_or(self.pos)
    }
    fn reconcile(&mut self, w: &mut World) {
        if self.settled {
            return;
        }
        let dead = self.leader_dead();
        if let Some(id) = self.members[0].live.filter(|&id| !refs::is_disabled(id)) {
            if self.duty.key.freight && !dead {
                if !self.loaded {
                    if self
                        .cargo
                        .values()
                        .any(|(item, _)| inventory::count(id, *item) < 0)
                    {
                        return;
                    }
                    self.loaded = true;
                    let goods = w
                        .regional
                        .cargo(&self.duty.key)
                        .cloned()
                        .unwrap_or_default();
                    for (g, (item, last)) in &mut self.cargo {
                        let qty = count(&goods, *g);
                        let before = inventory::count(id, *item);
                        if before < 0 {
                            continue;
                        }
                        if qty > 0 {
                            let _ = inventory::add(id, *item, qty.into(), true);
                        }
                        let after = inventory::count(id, *item);
                        if after >= 0 {
                            let added = (after - before).clamp(0, qty.into()) as u16;
                            Arc::make_mut(&mut w.regional).reduce(&self.duty.key, *g, qty - added);
                            *last = after;
                        } else {
                            Arc::make_mut(&mut w.regional).reduce(&self.duty.key, *g, qty);
                        }
                    }
                } else {
                    for (g, (item, last)) in &mut self.cargo {
                        let now = inventory::count(id, *item);
                        if now < 0 {
                            continue;
                        }
                        let removed = last.saturating_sub(now).clamp(0, i32::from(u16::MAX)) as u16;
                        Arc::make_mut(&mut w.regional).reduce(&self.duty.key, *g, removed);
                        *last = now;
                    }
                }
            }
            if !dead && !self.done {
                let at = self.at();
                let along = self.line.closest(xyz(at));
                if distance(at, vec3(self.line.at(along))) < 900. {
                    let fraction = along / self.line.length();
                    let phase = if self.duty.key.freight {
                        fraction
                    } else if self.phase < 0.5 {
                        fraction * 0.5
                    } else {
                        1. - fraction * 0.5
                    };
                    // No teleport on loops or combat deviations: observed
                    // progress cannot leap more than the local walking window.
                    if phase - self.phase < 0.2 {
                        self.phase = self.phase.max(phase);
                    }
                    // Do not reverse from a projection alone; the native
                    // actor must reach the actual turnaround waypoint.
                    if !self.duty.key.freight
                        && self.phase < 0.5
                        && along > self.line.length() - 100.
                        && distance(at, vec3(self.line.at(self.line.length()))) < 160.
                    {
                        self.phase = 0.5;
                    }
                }
                self.pos = at;
            }
        }
        if let Some(plan) = w.regional_plan.as_ref() {
            Arc::make_mut(&mut w.regional).checkpoint(
                plan,
                &self.duty.key,
                self.phase,
                dead,
                false,
            );
        }
        if !w.regional.has_duty(&self.duty.key) {
            self.settled = true;
            Arc::make_mut(&mut w.regional).release();
        }
    }
    fn unload(&mut self, w: &mut World) {
        if !self.done || self.settled || !self.loaded || self.leader_dead() {
            return;
        }
        let (Some(actor), Some(plan)) = (self.members[0].live, w.regional_plan.as_ref()) else {
            return;
        };
        let want = w.regional.delivery_capacity(
            plan,
            &self.duty.key,
            &w.ledger,
            w.network.quarry == Some(true),
            w.outpost_locked,
        );
        let mut removed = crate::logistics::Goods::new();
        for (g, n) in want {
            let Some((item, last)) = self.cargo.get_mut(&g) else {
                continue;
            };
            let before = inventory::count(actor, *item);
            if before < 0 {
                continue;
            }
            let request = i32::from(n).min(before);
            if request > 0 {
                let _ = inventory::remove(actor, *item, request, true);
            }
            let after = inventory::count(actor, *item);
            if after < 0 {
                continue;
            }
            let actual = (before - after).clamp(0, request) as u16;
            crate::logistics::set(&mut removed, g, actual);
            *last = after;
        }
        Arc::make_mut(&mut w.regional).deliver_live(
            plan,
            &self.duty.key,
            &mut w.ledger,
            &mut w.stock,
            &removed,
        );
        if !w.regional.has_duty(&self.duty.key) {
            Arc::make_mut(&mut w.regional).release();
            self.settled = true;
        }
    }
    fn station(&mut self, here: Vec3) -> Result<()> {
        self.orders.release();
        if self.leader_dead() || self.done {
            for m in &self.members {
                if !m.dead() {
                    self.orders.0.push(
                        ai_patrols::order_sandbox(m.alias, self.pos, 160.)
                            .or_else(|_| ai_patrols::order_guard(m.alias, self.pos, 128.))
                            .map_err(message)?,
                    );
                }
            }
            return Ok(());
        }
        let start = self.line.closest(xyz(self.pos));
        let reverse = !self.duty.key.freight && self.phase >= 0.5;
        let dir = if reverse { -1. } else { 1. };
        let endpoint = if reverse { 0. } else { self.line.length() };
        // Ask the native pathfinder to navigate toward a loaded point along
        // the baked trail. Never send it to a distant unloaded target.
        let next = [4500., 3000., 1800., 900., 400.].into_iter().find_map(|d| {
            let off = (start + dir * d).clamp(0., self.line.length());
            let p = vec3(self.line.at(off));
            ((off - start).abs() > 100.
                && distance(p, here) < STREAM_IN + 512.
                && spatial_query::sample_terrain_height(p.x, p.y)
                    .is_some_and(|z| z.is_finite() && (z - p.z).abs() < 224.))
            .then_some(p)
        });
        if let Some(target) = next {
            self.target = target;
            self.orders.0.push(
                ai_patrols::order_move_to(self.members[0].alias, target, MoveSpeed::Walk)
                    .map_err(message)?,
            );
        } else {
            // If the next section is not loaded, stay put until it loads.
            // Only a real endpoint can complete the abstract duty.
            if (start - endpoint).abs() < 120.
                && distance(self.pos, vec3(self.line.at(endpoint))) < 180.
            {
                if !self.duty.key.freight && !reverse {
                    self.phase = 0.5;
                    return self.station(here);
                }
                self.phase = 1.;
                self.done = true;
            }
            self.target = self.pos;
            self.orders.0.push(
                ai_patrols::order_sandbox(self.members[0].alias, self.pos, 160.)
                    .or_else(|_| ai_patrols::order_guard(self.members[0].alias, self.pos, 128.))
                    .map_err(message)?,
            );
        }
        for (i, m) in self.members.iter().enumerate().skip(1) {
            if !m.dead() {
                self.orders.0.push(
                    ai_patrols::order_follow(m.alias, self.members[0].alias, 112. + i as f32 * 70.)
                        .map_err(message)?,
                );
            }
        }
        Ok(())
    }
    fn defend(&mut self, target: u32, attacker: Option<u32>, fatal: bool) {
        self.observe(target);
        let Some(m) = self.members.iter_mut().find(|m| m.matches(target)) else {
            return;
        };
        m.dead |= fatal;
        let Some(enemy) = attacker else {
            return;
        };
        if enemy == 0
            || self.enemy == Some(enemy)
            || self.members.iter().any(|m| m.matches(enemy))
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
        self.orders.release();
        self.enemy = Some(enemy);
        for m in &self.members {
            if m.dead() {
                continue;
            }
            if let Some(id) = m.live {
                let _ = actors::start_combat(id, enemy);
            }
            if let Ok(order) = ai_patrols::order_attack(m.alias, enemy) {
                self.orders.0.push(order);
            }
        }
    }
    fn release(&mut self) {
        self.orders.release();
        let _ = mod_scope::clear_layer("alife-regional");
        self.owned.release();
    }
    fn tick(&mut self, w: &mut World, here: Vec3) -> bool {
        self.age = self.age.saturating_add(1);
        if self.age.is_multiple_of(6) && self.members.iter().any(|m| m.live.is_none()) {
            if let Ok(ids) = cell_refs(self.cell, 200, 96) {
                for id in ids {
                    self.observe(id);
                }
            }
        }
        self.reconcile(w);
        for (i, m) in self.members.iter_mut().enumerate() {
            if m.kit_loaded || m.dead() || (i == 0 && self.duty.key.freight) {
                continue;
            }
            if let Some(id) = m.live.filter(|&id| !refs::is_disabled(id)) {
                m.kit_loaded = true;
                for (slot, fallback) in [(2, WATER), (3, STIMPAK)] {
                    if let Ok(item) = baked_id(slot, "ALCH").or_else(|_| resolve(fallback, "ALCH"))
                    {
                        let _ = inventory::add(id, item, 1, true);
                    }
                }
                if self.duty.faction.as_deref().and_then(faction) == baked_id(4, "FACT").ok()
                    && self.duty.faction.is_some()
                {
                    quartermaster::ensure_escort_kit(id);
                }
            }
        }
        if distance(here, self.at()) > fleet::STREAM_OUT
            || (self.members[0].live.is_none() && self.age > 120)
        {
            return false;
        }
        if self.members.iter().any(Member::fighting) {
            return true;
        }
        if self.enemy.is_some() {
            self.enemy = None;
            let _ = self.station(here);
        }
        if self.leader_dead() {
            // Retain bodies and living escorts while the player is near.
            if self.age.is_multiple_of(20) {
                let _ = self.station(here);
            }
            return true;
        }
        if !self.done
            && (distance(self.at(), self.target) < 150.
                || self.age.saturating_sub(self.repath) >= 24)
        {
            self.repath = self.age;
            let _ = self.station(here);
        }
        if self.done && !self.settled {
            if self.duty.key.freight {
                self.unload(w);
            } else if let Some(plan) = w.regional_plan.as_ref() {
                Arc::make_mut(&mut w.regional).checkpoint(plan, &self.duty.key, 1., false, true);
                Arc::make_mut(&mut w.regional).release();
                self.settled = true;
            }
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Regional {
    live: Option<Live>,
    cooldown: u8,
    suppressed: Option<DutyKey>,
    serial: u32,
    pub note: String,
}
impl Regional {
    pub fn position(&self) -> Option<Vec3> {
        self.live.as_ref().map(Live::at)
    }
    pub fn busy(&self) -> bool {
        self.live.is_some()
    }
    pub fn status(&self) -> String {
        self.live.as_ref().map_or_else(
            || self.note.clone(),
            |g| {
                format!(
                    "{} | {} members ({} alive) | {:.0}% | {}",
                    g.duty.title,
                    g.members.len(),
                    g.members.iter().filter(|m| !m.dead()).count(),
                    g.phase * 100.,
                    g.label
                )
            },
        )
    }
    pub fn loaded(&mut self, id: u32) {
        if let Some(g) = &mut self.live {
            g.observe(id);
        }
    }
    pub fn defend(&mut self, target: u32, attacker: Option<u32>, fatal: bool) {
        if let Some(g) = &mut self.live {
            g.defend(target, attacker, fatal);
        }
    }
    pub fn reconcile(&mut self, w: &mut World) {
        if let Some(g) = &mut self.live {
            g.reconcile(w);
        }
    }
    pub fn finish(&mut self, w: &mut World) {
        if let Some(mut g) = self.live.take() {
            g.reconcile(w);
            if let Some(plan) = w.regional_plan.as_ref().filter(|_| !g.settled) {
                Arc::make_mut(&mut w.regional).checkpoint(
                    plan,
                    &g.duty.key,
                    if g.duty.key.freight && !g.loaded {
                        g.duty.phase
                    } else {
                        g.phase
                    },
                    g.leader_dead(),
                    true,
                );
            }
            Arc::make_mut(&mut w.regional).release();
            self.suppressed = Some(g.duty.key.clone());
            g.release();
            self.note = "regional party returned to simulation".into();
            self.cooldown = 10;
        }
    }
    pub fn reset(&mut self) {
        if let Some(mut g) = self.live.take() {
            g.release();
        }
        *self = Self::default();
    }
    pub fn tick(&mut self, w: &mut World, allow_new: bool, occupied: &[Vec3]) {
        let player = refs::player();
        let here = matches!(
            script::call("GetParentWorldspace", Some(player), &[]),
            Ok(Value::Form(WASTELAND_NV))
        )
        .then(|| refs::position(player).ok())
        .flatten();
        if let Some(g) = &mut self.live {
            if !settings::get().regional || here.is_none_or(|p| !g.tick(w, p)) {
                self.finish(w);
            }
            return;
        }
        if !allow_new
            || !settings::get().regional_live
            || !settings::get().regional
            || actors::in_combat(player)
        {
            return;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return;
        }
        let (Some(here), Ok(cell), Some(atlas)) = (here, refs::cell(player), survey::atlas())
        else {
            return;
        };
        if atlas.paths.is_empty() {
            return;
        }
        let mut duties = w.regional_duties();
        // A retired group cannot reappear at the old spot. Allow again only
        // when its virtual projection has left the player's stream window.
        if self.suppressed.as_ref().is_some_and(|k| {
            duties
                .iter()
                .find(|d| &d.key == k)
                .and_then(|d| d.position(atlas))
                .is_none_or(|p| distance(here, vec3(p)) > fleet::STREAM_OUT)
        }) {
            self.suppressed = None;
        }
        duties.retain(|d| self.suppressed.as_ref() != Some(&d.key));
        let mut candidates = duties
            .into_iter()
            .filter_map(|mut d| {
                let p = vec3(d.position(atlas)?);
                let range = distance(here, p);
                if !(MIN_START..=STREAM_IN + 256.).contains(&range)
                    || occupied.iter().any(|&at| distance(p, at) < 650.)
                {
                    return None;
                }
                d.phase = d.phase.clamp(0., 1.);
                Some((d, p, range))
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
        if candidates.is_empty() {
            return;
        }
        // Rotate failed candidates rather than retry an inaccessible cell
        // on every poll.
        let idx = self.serial as usize % candidates.len();
        let (d, p, _) = candidates.swap_remove(idx);
        self.serial = self.serial.wrapping_add(1);
        self.cooldown = 4;
        if let Err(e) = self.promote(w, here, cell, d, p) {
            self.note = format!("regional waiting: {e}");
        }
    }
    fn promote(
        &mut self,
        w: &mut World,
        here: Vec3,
        cell: u32,
        duty: Duty,
        anchor: Vec3,
    ) -> Result<()> {
        let atlas = survey::atlas().ok_or("no atlas")?;
        let line = duty
            .line(atlas)
            .ok_or("no continuous verified regional geometry")?;
        let roles = if let Some(key) = &duty.faction {
            Some(faction(key).ok_or("regional faction unavailable")?)
        } else {
            None
        };
        if !duty.key.freight && roles.is_none() {
            return Err("no patrol faction".into());
        }
        let mut owned = Resources::default();
        let result = (|| {
            let faction = if let Some(f) = roles {
                f
            } else {
                let f = content::define_faction(&FactionDef {
                    key: "alife_regional_civil".into(),
                    name: "Regional travellers".into(),
                    hidden: true,
                    relations: vec![],
                })
                .map_err(message)?;
                owned.0.push(f.handle);
                f.form_id
            };
            let ncr = baked_id(4, "FACT").ok() == Some(faction);
            let legion = baked_id(6, "FACT").ok() == Some(faction);
            let mut templates = Vec::new();
            for i in 0..duty.size {
                let (base, name, female, level) = if duty.key.freight && i == 0 {
                    (
                        baked_id(0, "NPC_").or_else(|_| resolve(MERCHANT, "NPC_"))?,
                        "Regional Carrier".to_owned(),
                        false,
                        10,
                    )
                } else if let Some((base, c)) = variant(faction, self.serial as usize * 13 + i * 7)
                {
                    (base, c.name.clone(), c.female, u16::from(c.level))
                } else if ncr {
                    (baked_id(5, "NPC_")?, "NCR Trooper".into(), false, 10)
                } else if legion {
                    (baked_id(7, "NPC_")?, "Legion Scout".into(), false, 10)
                } else if roles.is_none() && duty.key.freight {
                    (
                        baked_id(1, "NPC_").or_else(|_| resolve(GUARD, "NPC_"))?,
                        "Caravan Escort".into(),
                        false,
                        10,
                    )
                } else {
                    return Err("no safe regional faction template".into());
                };
                templates.push((base, name, female, level));
            }
            let pair = positions(here, anchor).ok_or("no safe loaded regional approach")?;
            let actor_cell = spawn_cell(here, cell, pair[0]).ok_or("regional cell not ready")?;
            let points =
                formation_positions(pair, duty.size).ok_or("no room for regional group")?;
            if points.iter().any(|&p| distance(p, here) < MIN_START - 112.) {
                return Err("regional approach too close".into());
            }
            let mut cargo = BTreeMap::new();
            if let Some(goods) = w.regional.cargo(&duty.key) {
                for &g in goods.keys() {
                    let local = *w.commodity_catalog().get(&g).ok_or("unverified cargo")?;
                    let item = resolve(local, g.tag())?;
                    cargo.insert(g, (item, 0));
                }
            }
            let mut members = Vec::new();
            for (i, (base, name, female, level)) in templates.iter().enumerate() {
                let form = content::define_npc(&NpcDef {
                    key: format!("alife_reg_{}_{}", self.serial, i),
                    clone_from: Some(*base),
                    name: name.clone(),
                    race: None,
                    female: *female,
                    level: *level,
                    health: None,
                    factions: vec![NpcFactionRank { faction, rank: 0 }],
                    inventory: vec![],
                })
                .map_err(message)?;
                owned.0.push(form.handle);
                members.push(Member::spawn(
                    &mut owned,
                    form.form_id,
                    actor_cell,
                    points[i],
                )?);
            }
            let layer = LayerSpec {
                name: "alife-regional".into(),
                priority: 10,
                weight: 1.,
                mode: BlendMode::Override,
            };
            for m in &members {
                ai_patrols::set_confidence(&layer, m.alias, 4).map_err(message)?;
            }
            let label = templates
                .iter()
                .map(|(_, name, _, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Ok((members, actor_cell, points[0], cargo, label))
        })();
        let (members, cell, pos, cargo, label) = match result {
            Ok(v) => v,
            Err(e) => {
                owned.release();
                let _ = mod_scope::clear_layer("alife-regional");
                return Err(e);
            }
        };
        let phase = duty.phase;
        let mut live = Live {
            duty,
            line,
            members,
            owned,
            orders: Resources::default(),
            cell,
            pos,
            target: pos,
            phase,
            cargo,
            loaded: false,
            age: 0,
            repath: 0,
            enemy: None,
            done: false,
            settled: false,
            label,
        };
        if let Err(e) = live.station(here) {
            live.release();
            return Err(e);
        }
        Arc::make_mut(&mut w.regional).hold(live.duty.key.clone());
        log::write(
            log::Level::Info,
            &format!("A-Life {} | {}", live.duty.title, live.label),
        );
        self.live = Some(live);
        Ok(())
    }
}
