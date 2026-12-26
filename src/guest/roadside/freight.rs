//! Live bridge for supplementary strategic cargo. Physical actor counts are
//! observed exactly once per binding; increases never create strategic cargo.
use super::*;
use crate::logistics::{self, Catalog, Commodity, Goods, SUPPLEMENTAL};
use std::collections::BTreeMap;

fn resolve_good(g: Commodity, local: u32) -> Option<u32> {
    resolve(local, g.tag()).ok().filter(|&id| {
        warehouse::local(id) == Some(local)
            && !forms::keywords_or_flags(id)
                .iter()
                .any(|f| matches!(f.as_str(), "Quest Item" | "Non-Playable"))
    })
}

/// ESM parser identifies the base IDs. No supplemental role is invented
/// if the local master does not provide a verified form.
pub(in crate::guest) fn catalog() -> Catalog {
    SUPPLEMENTAL
        .into_iter()
        .filter_map(|g| {
            let local = crate::routes::baked_form(survey::base_bake(), g.slot())?;
            resolve_good(g, local)?;
            Some((g, local))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Freight {
    bound: bool,
    // local commodity identity -> (runtime item, last observed total count)
    observed: BTreeMap<Commodity, (u32, i32)>,
}
impl Freight {
    pub fn bind(&mut self, w: &mut World, id: usize, actor: u32) {
        if self.bound {
            return;
        }
        self.bound = true;
        for g in SUPPLEMENTAL {
            let Some(&local) = w.commodity_catalog().get(&g) else {
                continue;
            };
            let qty = w.shipment(id).map_or(0, |m| logistics::count(m, g));
            let Some(form) = resolve_good(g, local) else {
                // Never award goods the carrier could not physically carry.
                if qty > 0 {
                    w.limit_freight(id, g, 0);
                    log::write(
                        log::Level::Warn,
                        "A-Life freight form missing; manifest loss recorded",
                    );
                }
                continue;
            };
            let before = inventory::count(actor, form).max(0);
            if qty > 0 {
                let _ = inventory::add(actor, form, qty.into(), true);
            }
            let after = inventory::count(actor, form).max(0);
            let added = after.saturating_sub(before).clamp(0, qty.into()) as u16;
            if added < qty {
                w.limit_freight(id, g, added);
                log::write(
                    log::Level::Warn,
                    "A-Life freight load incomplete; manifest loss recorded",
                );
            }
            self.observed.insert(g, (form, after));
        }
    }
    pub fn observe(&mut self, w: &mut World, id: usize, actor: u32) {
        for (&g, (form, last)) in &mut self.observed {
            let now = inventory::count(actor, *form);
            if now < 0 {
                continue;
            }
            let old = w.shipment(id).map_or(0, |m| logistics::count(m, g));
            let removed = last.saturating_sub(now).clamp(0, old.into()) as u16;
            w.limit_freight(id, g, old - removed);
            *last = now;
        }
    }
    pub fn unload(&mut self, actor: u32, want: &Goods) -> Goods {
        let mut transferred = Goods::new();
        for (&g, &qty) in want {
            let Some((form, last)) = self.observed.get_mut(&g) else {
                continue;
            };
            let before = inventory::count(actor, *form).max(0);
            let requested = i32::from(qty).min(before);
            if requested > 0 {
                let _ = inventory::remove(actor, *form, requested, true);
            }
            let after = inventory::count(actor, *form).max(0);
            let removed = before.saturating_sub(after).clamp(0, requested) as u16;
            logistics::set(&mut transferred, g, removed);
            *last = after;
        }
        transferred
    }
    pub fn restock(&mut self, w: &mut World, id: usize, actor: Option<u32>, old: &Goods) {
        for g in SUPPLEMENTAL {
            let now = w.shipment(id).map_or(0, |m| logistics::count(m, g));
            let qty = now.saturating_sub(logistics::count(old, g));
            if qty == 0 {
                continue;
            }
            let loaded =
                if let (Some(actor), Some((form, last))) = (actor, self.observed.get_mut(&g)) {
                    let before = inventory::count(actor, *form).max(0);
                    let _ = inventory::add(actor, *form, qty.into(), true);
                    let after = inventory::count(actor, *form).max(0);
                    *last = after;
                    after.saturating_sub(before).clamp(0, qty.into()) as u16
                } else {
                    0
                };
            w.refund_extra_load(id, g, qty - loaded);
        }
    }
}

/// Merchant manifests persist personal items only; the same freight is
/// separately persisted in the strategic ledger and added once on binding.
pub(super) fn subtract_from_personal(
    w: &World,
    id: usize,
    stock: &mut crate::warehouse::MerchantStock,
) {
    let Some(cargo) = w.shipment(id) else {
        return;
    };
    for &g in &SUPPLEMENTAL {
        let Some(local) = w.commodity_catalog().get(&g) else {
            continue;
        };
        if let Some(q) = stock.goods.get_mut(local) {
            *q = q.saturating_sub(u32::from(logistics::count(cargo, g)));
            if *q == 0 {
                stock.goods.remove(local);
            }
        }
    }
}
