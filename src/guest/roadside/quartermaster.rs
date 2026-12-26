//! NCR issue stock is distinct from the civilian ledger. Physical reserve
//! equipment carries only base identity/count, never a condition guarantee.
use super::*;
use crate::warehouse::{MerchantStock, MAX_COUNT, MAX_STACKS};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Issue {
    slot: u8,
    edid: &'static str,
    local: u32,
    kind: &'static str,
}
const AP: Issue = Issue {
    slot: 11,
    edid: "Ammo556mmArmorPiercing",
    local: 0x140A9F,
    kind: "AMMO",
};
const LUNCH: Issue = Issue {
    slot: 12,
    edid: "CaravanLunch",
    local: 0x13D531,
    kind: "ALCH",
};
const REPAIR: Issue = Issue {
    slot: 13,
    edid: "NVRepairKit",
    local: 0x140A68,
    kind: "ALCH",
};
const ARMOR: Issue = Issue {
    slot: 14,
    edid: "ArmorNVNCRTrooper",
    local: 0xEE692,
    kind: "ARMO",
};
const HELMET: Issue = Issue {
    slot: 15,
    edid: "HelmetNVNCRTrooper",
    local: 0xEE68F,
    kind: "ARMO",
};
const RIFLE: Issue = Issue {
    slot: 16,
    edid: "WeapNVServiceRifle",
    local: 0xE9C3B,
    kind: "WEAP",
};
const AMMO: Issue = Issue {
    slot: 9,
    edid: "Ammo556mm",
    local: 0x4240,
    kind: "AMMO",
};

fn item(i: Issue) -> Option<u32> {
    let result = baked_id(i.slot, i.kind)
        .or_else(|_| resolve(i.local, i.kind))
        .or_else(|_| named(i.edid, i.kind))
        .ok()
        .filter(|&id| {
            warehouse::local(id).is_some()
                && !forms::keywords_or_flags(id)
                    .iter()
                    .any(|f| matches!(f.as_str(), "Quest Item" | "Non-Playable"))
        });
    if result.is_none() {
        log::write(
            log::Level::Warn,
            &format!("NCR supply role unavailable: {}", i.edid),
        );
    }
    result
}

fn goods(stock: &mut MerchantStock, item: u32, count: u32) {
    if let Some(local) = warehouse::local(item) {
        if stock.goods.contains_key(&local) || stock.goods.len() < MAX_STACKS {
            let n = stock.goods.entry(local).or_default();
            *n = n.saturating_add(count).min(MAX_COUNT);
        }
    }
}

// A saved reserve map (even empty) marks this issue as completed. Old saves
// get one supplemental consignment without erasing purchased goods or caps.
pub(super) fn manifest(
    id: usize,
    t: &Templates,
    water: u8,
    old: Option<MerchantStock>,
) -> MerchantStock {
    let large = u32::from(id == 3);
    if old.as_ref().is_some_and(|s| s.reserve.is_some()) {
        return old.unwrap();
    }
    let mut stock = old.unwrap_or_else(|| {
        let mut s = MerchantStock {
            caps: 300 + u32::from(water) * 20,
            ..MerchantStock::default()
        };
        goods(&mut s, t.stimpak, 6 + 2 * large);
        s
    });
    for (role, count) in [
        (AMMO, 72 + 24 * large),
        (AP, 36 + 36 * large),
        (LUNCH, 8 + 2 * large),
        (REPAIR, 3 + large),
    ] {
        if let Some(form) = item(role) {
            goods(&mut stock, form, count);
        }
    }
    let mut reserve = BTreeMap::new();
    for (role, count) in [(ARMOR, 2 + large), (HELMET, 2 + large), (RIFLE, 1 + large)] {
        if let Some(local) = item(role)
            .and_then(warehouse::local)
            .filter(|&id| reserve_item(id).is_some())
        {
            reserve.insert(local, count);
        }
    }
    stock.reserve = Some(reserve);
    stock
}

pub(super) fn reserve_item(local: u32) -> Option<u32> {
    // A manifest may outlive a re-bake. Verify the original base ID/type,
    // not a different current named lookup.
    let role = [ARMOR, HELMET, RIFLE].into_iter().find(|r| {
        r.local == local || crate::routes::baked_form(survey::base_bake(), r.slot) == Some(local)
    })?;
    resolve(local, role.kind).ok().filter(|&id| {
        warehouse::local(id) == Some(local)
            && !forms::keywords_or_flags(id)
                .iter()
                .any(|f| matches!(f.as_str(), "Quest Item" | "Non-Playable"))
    })
}

// Preserve the clone's real leveled equipment; only fill gaps. The actor
// gets personal ammo if it was missing a weapon, not another trade stock.
pub(super) fn ensure_escort_kit(actor: u32) {
    let rows = inventory::items(actor);
    let has = |kind: &str| {
        rows.iter()
            .any(|r| r.count > 0 && forms::form_type(r.item).is_ok_and(|t| t == kind))
            || actors::equipped(actor)
                .iter()
                .any(|&id| forms::form_type(id).is_ok_and(|t| t == kind))
    };
    let add = |role: Issue, count: i32| {
        if let Some(id) = item(role) {
            if inventory::add(actor, id, count, true).is_ok()
                && role.kind != "AMMO"
                && inventory::count(actor, id) > 0
            {
                let _ = actors::equip(actor, id, true);
            }
        }
    };
    if !has("ARMO") {
        add(ARMOR, 1);
        add(HELMET, 1);
    }
    if !has("WEAP") {
        add(AMMO, 48);
        add(RIFLE, 1);
    }
}

/// Keep inherited weapons when present. Give the clone its appropriate
/// vanilla Ranger armor; fill equipment gaps without a second issue.
pub(super) fn ensure_ranger_kit(actor: u32, veteran: bool) {
    for role in if veteran { &[20, 21][..] } else { &[19][..] } {
        if let Ok(form) = super::baked_id(*role, "ARMO") {
            if inventory::count(actor, form) == 0 {
                let _ = inventory::add(actor, form, 1, true);
            }
            if inventory::count(actor, form) > 0 {
                let _ = actors::equip(actor, form, true);
            }
        }
    }
    let has_weapon = inventory::items(actor)
        .iter()
        .any(|r| r.count > 0 && forms::form_type(r.item).is_ok_and(|t| t == "WEAP"))
        || actors::equipped(actor)
            .iter()
            .any(|&id| forms::form_type(id).is_ok_and(|t| t == "WEAP"));
    if !has_weapon {
        if let Some(ammo) = item(AMMO) {
            let _ = inventory::add(actor, ammo, 48, true);
        }
        if let Some(rifle) = item(RIFLE) {
            if inventory::add(actor, rifle, 1, true).is_ok() {
                let _ = actors::equip(actor, rifle, true);
            }
        }
    }
}
