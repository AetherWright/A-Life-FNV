//! On-person stack counts are authoritative while embodied. At retirement,
//! checkpoint them into a bounded manifest with stable plugin/local IDs.
use super::*;
use crate::warehouse::{FormKey, MerchantStock, MAX_COUNT, MAX_STACKS};
use std::collections::{BTreeMap, BTreeSet};
const CAPS: u32 = 0xf;

pub(super) fn local(item: u32) -> Option<u32> {
    let local = item & 0xffffff;
    if local == 0 || forms::resolve("FalloutNV.esm", local).ok() != Some(item) {
        return None;
    }
    Some(local)
}

/// Verify origin by resolving the local ID back to the exact runtime form.
pub(super) fn identity(item: u32) -> Option<FormKey> {
    if let Some(local) = local(item) {
        return FormKey::new("FalloutNV.esm", local);
    }
    let atlas = survey::atlas()?;
    let local = item & 0xffffff;
    // Cache the verified slot -> plugin mapping. Always re-check the item,
    // including if a later load changes the runtime assignment.
    thread_local! {
        static CACHE: std::cell::RefCell<BTreeMap<u8, usize>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    }
    if let Some(i) = CACHE.with(|c| c.borrow().get(&((item >> 24) as u8)).copied()) {
        if let Some(plugin) = atlas.plugins.get(i) {
            if forms::resolve(plugin, local).ok() == Some(item) {
                return FormKey::new(plugin, local);
            }
        }
    }
    for (i, plugin) in atlas.plugins.iter().enumerate().skip(1) {
        if forms::resolve(plugin, local).ok() == Some(item) {
            CACHE.with(|c| c.borrow_mut().insert((item >> 24) as u8, i));
            return FormKey::new(plugin, local);
        }
    }
    None
}

fn supported(item: u32, equipped: &BTreeSet<u32>) -> Option<FormKey> {
    if equipped.contains(&item)
        || item == CAPS
        || !matches!(
            forms::form_type(item).ok()?.as_str(),
            "ALCH" | "AMMO" | "MISC"
        )
        || forms::keywords_or_flags(item)
            .iter()
            .any(|f| matches!(f.as_str(), "Quest Item" | "Non-Playable"))
    {
        return None;
    }
    identity(item)
}

pub(super) fn capture(
    id: u32,
    water: u32,
    cargo: u8,
    reserve: Option<&[u32]>,
) -> Option<MerchantStock> {
    let equipment = actors::equipped(id).into_iter().collect();
    let rows = inventory::items(id);
    if rows.len() >= 1024 {
        return None;
    } // host may have truncated the snapshot
    let mut stock = MerchantStock {
        caps: inventory::count(id, CAPS).try_into().ok()?,
        water_extra: inventory::count(id, water)
            .saturating_sub(cargo.into())
            .max(0) as u32,
        goods: BTreeMap::new(),
        foreign_goods: BTreeMap::new(),
        reserve: reserve.map(|_| BTreeMap::new()),
    };
    if let (Some(ids), Some(issued)) = (reserve, stock.reserve.as_mut()) {
        for &local in ids {
            let form = quartermaster::reserve_item(local)?;
            let count = inventory::count(id, form);
            issued.insert(local, u32::try_from(count).ok()?);
        }
    }
    for row in rows {
        if row.count <= 0 || row.item == water || row.item == CAPS {
            continue;
        }
        if let Some(key) = supported(row.item, &equipment) {
            let (plugin, local) = key.parts()?;
            let n = row.count as u32;
            if stock.goods.len() + stock.foreign_goods.len() >= MAX_STACKS {
                return None;
            }
            let duplicate = if plugin == "falloutnv.esm" {
                stock.goods.insert(local, n).is_some()
            } else {
                stock.foreign_goods.insert(key, n).is_some()
            };
            if duplicate {
                return None;
            }
        }
    }
    stock.valid().then_some(stock)
}

fn change(id: u32, item: u32, target: i32) -> bool {
    let before = inventory::count(id, item);
    if before == target {
        return true;
    }
    let result = if before < target {
        inventory::add(id, item, target - before, true)
    } else {
        inventory::remove(id, item, before - target, true)
    };
    result.is_ok() && inventory::count(id, item) == target
}

/// Restore *total* stack counts, not additions, to avoid re-seeding goods
/// whenever the same caravan crosses the streaming boundary.
pub(super) fn restore(id: u32, water: u32, cargo: u8, stock: &MerchantStock) -> Result<()> {
    if !stock.valid() {
        return Err("invalid saved merchant manifest".into());
    }
    let equipment = actors::equipped(id).into_iter().collect();
    let mut targets = BTreeMap::new();
    let rows = inventory::items(id);
    if rows.len() >= 1024 {
        return Err("merchant inventory scan truncated".into());
    }
    // Remove newly generated tradable items absent from the saved manifest.
    for row in rows {
        if row.item != water && supported(row.item, &equipment).is_some() {
            targets.insert(row.item, 0);
        }
    }
    for (&local, &qty) in &stock.goods {
        let item = forms::resolve("FalloutNV.esm", local).map_err(message)?;
        if item == water
            || supported(item, &equipment) != FormKey::new("FalloutNV.esm", local)
            || !matches!(
                forms::form_type(item).as_deref(),
                Ok("ALCH" | "AMMO" | "MISC")
            )
        {
            return Err("stored item no longer eligible for restoration".into());
        }
        targets.insert(item, qty as i32);
    }
    for (key, &qty) in &stock.foreign_goods {
        let (plugin, local) = key.parts().ok_or("invalid saved item identity")?;
        let original = survey::atlas()
            .and_then(|a| {
                a.plugins
                    .iter()
                    .find(|name| name.eq_ignore_ascii_case(plugin))
            })
            .ok_or("saved item plugin not in active bake; retained manifest")?;
        let item = forms::resolve(original, local).map_err(message)?;
        if supported(item, &equipment).as_ref() != Some(key)
            || targets.get(&item).is_some_and(|&n| n != 0)
        {
            return Err("stored foreign item no longer eligible".into());
        }
        targets.insert(item, qty as i32);
    }
    if let Some(reserve) = stock.reserve.as_ref() {
        for (&local, &qty) in reserve {
            let form = quartermaster::reserve_item(local)
                .ok_or("stored military issue no longer resolves")?;
            if form == water || targets.contains_key(&form) {
                return Err("military issue overlaps saleable stock".into());
            }
            targets.insert(form, qty as i32);
        }
    }
    targets.insert(CAPS, stock.caps as i32);
    targets.insert(water, (stock.water_extra + u32::from(cargo)) as i32);
    let before: Vec<_> = targets
        .iter()
        .map(|(&item, &target)| (item, inventory::count(id, item), target))
        .collect();
    if before
        .iter()
        .any(|&(_, n, _)| n < 0 || n as u32 > MAX_COUNT + 255)
    {
        return Err("inventory count out of bounds".into());
    }
    for (i, &(item, _, target)) in before.iter().enumerate() {
        if !change(id, item, target) {
            let mut ok = true;
            for &(item, old, _) in before[..=i].iter().rev() {
                ok &= change(id, item, old);
            }
            return Err(if ok {
                "inventory restoration refused; retained previous manifest"
            } else {
                "inventory restoration rollback failed; reload the test save"
            }
            .into());
        }
    }
    Ok(())
}
