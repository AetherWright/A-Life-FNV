//! On-person stack counts are authoritative while embodied. At retirement,
//! checkpoint them into a bounded manifest with stable FalloutNV.esm IDs.
use super::*;
use crate::warehouse::{MerchantStock, MAX_COUNT, MAX_STACKS};
use std::collections::{BTreeMap, BTreeSet};
const CAPS: u32 = 0xf;

pub(super) fn local(item: u32) -> Option<u32> {
    let local = item & 0xffffff;
    if local == 0 || forms::resolve("FalloutNV.esm", local).ok() != Some(item) {
        return None;
    }
    Some(local)
}

fn supported(item: u32, equipped: &BTreeSet<u32>) -> Option<u32> {
    if equipped.contains(&item) || item == CAPS {
        return None;
    }
    let id = local(item)?;
    // A baked identity avoids re-discovering the item category during
    // checkpointing. Live flags still protect quest or non-playable items.
    if survey::atlas().and_then(|a| a.item(id)).is_none()
        && !matches!(
            forms::form_type(item).ok()?.as_str(),
            "ALCH" | "AMMO" | "MISC"
        )
    {
        return None;
    }
    if forms::keywords_or_flags(item)
        .iter()
        .any(|f| matches!(f.as_str(), "Quest Item" | "Non-Playable"))
    {
        return None;
    }
    Some(id)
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
        if let Some(local) = supported(row.item, &equipment) {
            if stock.goods.len() >= MAX_STACKS
                || stock.goods.insert(local, row.count as u32).is_some()
            {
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
            || supported(item, &equipment) != Some(local)
            || !matches!(
                forms::form_type(item).as_deref(),
                Ok("ALCH" | "AMMO" | "MISC")
            )
        {
            return Err("stored item no longer eligible for restoration".into());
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
