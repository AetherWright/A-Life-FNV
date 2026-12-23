//! Optional deliveries to specific FalloutNV.esm shops. Never replace a
//! container, reroll a leveled list or reset a vendor's inventory.
use super::*;
use nvforever_codemod::{actors, forms, inventory, refs};

struct Vendor {
    name: &'static str,
    reference: u32,
    base: u32,
    labels: &'static [&'static str],
}

// Same slot order as RETAIL_TOWNS. Require both identifiers at runtime.
const SHOPS: [Vendor; 4] = [
    Vendor {
        name: "Chet",
        labels: &["chet"],
        reference: 0x104C79,
        base: 0x104C78,
    },
    Vendor {
        name: "Nash",
        labels: &["johnsonnash", "nash", "primmnash"],
        reference: 0x0E2882,
        base: 0x0DA729,
    },
    Vendor {
        name: "Lacey",
        labels: &["lacey", "mojaveoutpostlacey"],
        reference: 0x140DA9,
        base: 0x13D6A7,
    },
    Vendor {
        name: "Cliff",
        labels: &["cliffbriscoe", "cliff", "briscoe", "novaccliffbriscoe"],
        reference: 0x08CD28,
        base: 0x08CD27,
    },
];
const SHELF_LIMIT: i32 = 8;
const WATER: u32 = 0x151A3;

// NVForever v0.10.1 does not dispatch GetMerchantContainer to code mods.
// The placed Chet stock ref is documented in NVForever's barter captures.
const CHET_STOCK: u32 = 0x104C7A;
const CONT_TYPE: i32 = 27;
const MAX_CHESTS: usize = 256;

#[derive(Clone, Copy)]
struct Target {
    id: u32,
    via: &'static str,
}

#[derive(Default)]
struct Index {
    cell: u32,
    found: [Option<Target>; 4],
    ambiguous: [bool; 4],
    scanned: usize,
    issue: Option<&'static str>,
}

impl Index {
    fn build() -> Self {
        let mut index = Self::default();
        let Ok(chet) = forms::resolve("FalloutNV.esm", SHOPS[0].base) else {
            index.issue = Some("missing master");
            return index;
        };
        let slot = chet & 0xff00_0000;
        let known = slot | CHET_STOCK;
        let Some(cell) = forms::by_editor_id("NVVendorChestsCell")
            .or_else(|| refs::cell(known).ok())
            .filter(|&id| {
                id != 0 && id >> 24 == chet >> 24 && forms::form_type(id).is_ok_and(|s| s == "CELL")
            })
        else {
            index.issue = Some("vendor cell unavailable");
            return index;
        };
        index.cell = cell;
        // The supported GetFirstRefInCell enumerator includes persistent
        // references in an unloaded cell. Consume its cursor in one callback.
        match cell_refs(cell, CONT_TYPE, MAX_CHESTS) {
            Ok(ids) => {
                index.scanned = ids.len();
                for id in ids {
                    if id >> 24 == chet >> 24 {
                        index.consider(slot, id);
                    }
                }
            }
            Err(issue) => index.issue = Some(issue),
        }
        // These checks also work if the cell walk was unavailable.
        index.consider(slot, known);
        for (i, vendor) in SHOPS.iter().enumerate() {
            if index.found[i].is_some() || index.ambiguous[i] {
                continue;
            }
            for label in vendor.labels {
                if let Some(id) = forms::by_editor_id(&format!("VendorContainer{label}REF")) {
                    if id >> 24 == chet >> 24 {
                        index.consider(slot, id);
                    }
                }
            }
        }
        index
    }

    fn consider(&mut self, slot: u32, id: u32) {
        if id == 0 || refs::cell(id).ok() != Some(self.cell) {
            return;
        }
        let Ok(base) = refs::base(id) else { return };
        if base >> 24 != slot >> 24 || !forms::form_type(base).is_ok_and(|s| s == "CONT") {
            return;
        }
        let owner = match script::call("GetOwner", Some(id), &[]) {
            Ok(Value::Form(o)) if o != 0 => Some(o),
            Ok(Value::None | Value::Form(_)) => None,
            Err(e) => {
                if self.issue.is_none() {
                    log::write(
                        log::Level::Warn,
                        &format!("A-Life chest owner: {}", e.message),
                    );
                    self.issue = Some("owner lookup failed");
                }
                return;
            }
            _ => {
                self.issue = Some("unexpected owner result");
                return;
            }
        };
        let reference = forms::editor_id(id).unwrap_or_default();
        let template = forms::editor_id(base).unwrap_or_default();
        let by_owner = SHOPS.iter().position(|v| owner == Some(slot | v.base));
        let by_name = |edid: &str| {
            let lower = edid.to_ascii_lowercase();
            let label = lower.strip_prefix("vendorcontainer")?;
            let label = label.strip_suffix("ref").unwrap_or(label);
            SHOPS.iter().position(|v| v.labels.contains(&label))
        };
        let mut matched = None;
        for (candidate, via) in [
            ((id == (slot | CHET_STOCK)).then_some(0), "placed"),
            (by_owner, "owner"),
            (by_name(&reference), "ref"),
            (by_name(&template), "base"),
        ] {
            if let Some(i) = candidate {
                if matched.is_some_and(|(j, _)| j != i) {
                    return;
                }
                matched.get_or_insert((i, via));
            }
        }
        let Some((i, via)) = matched else { return };
        if owner.is_some() && by_owner != Some(i) {
            return;
        }
        if self.found[i].is_some_and(|t| t.id != id) {
            self.ambiguous[i] = true;
        } else {
            self.found[i] = Some(Target { id, via });
        }
    }

    fn target(&self, i: usize) -> Result<Target, &'static str> {
        if self.ambiguous[i] {
            return Err("ambiguous vendor chests");
        }
        let t = self.found[i].ok_or(self.issue.unwrap_or("no verified chest"))?;
        let v = &SHOPS[i];
        let base = forms::resolve("FalloutNV.esm", v.base).map_err(|_| "missing vendor")?;
        let merchant = (base & 0xff00_0000) | v.reference;
        if refs::base(merchant).ok() != Some(base)
            || !forms::form_type(base).is_ok_and(|s| s == "NPC_")
            || actors::is_dead(merchant)
            || refs::is_disabled(merchant)
        {
            return Err("vendor unavailable");
        }
        // Check again immediately before writing. Ownership may have changed.
        let mut check = Self {
            cell: self.cell,
            ..Self::default()
        };
        check.consider(base & 0xff00_0000, t.id);
        if check.found[i].is_none() || refs::is_disabled(t.id) {
            return Err("chest changed");
        }
        Ok(t)
    }
}

#[derive(Default)]
pub(super) struct Shops {
    last: String,
    attempts: [String; 4],
    index: Option<Index>,
}

impl Shops {
    pub fn report(&self, w: &World) -> String {
        let [a, b, c, d] = w.retail.sent;
        format!(
            "Shops {} | water delivered Chet {a} Nash {b} Lacey {c} Cliff {d} | {}",
            if w.retail.enabled { "on" } else { "off" },
            self.last
        )
    }

    pub fn inspect(&mut self, w: &World, i: usize) -> String {
        let Some(v) = SHOPS.get(i) else {
            return "Use 0 Chet, 1 Nash, 2 Lacey or 3 Cliff".into();
        };
        // A failed console probe must not block discovery at arrival.
        let index = self.index.get_or_insert_with(Index::build);
        let status = match index.target(i) {
            Ok(t) => format!("chest {:08X} ({})", t.id, t.via),
            Err(why) => format!("{why} ({} scanned)", index.scanned),
        };
        if index.issue.is_some() {
            self.index = None;
        }
        let last = if self.attempts[i].is_empty() {
            "no attempt this session"
        } else {
            &self.attempts[i]
        };
        format!(
            "{} | {} | sent {} | {}",
            v.name, status, w.retail.sent[i], last
        )
    }

    pub fn dispatch(&mut self, w: &mut World) -> bool {
        if !w.retail.enabled || w.retail.due == [0; 4] {
            return false;
        }
        // Batch the last leg of catch-up. A skipped or full shop leaves its
        // share at the depot, never a recurring attempt to refill on purchase.
        for (i, claim) in std::mem::take(&mut w.retail.due).into_iter().enumerate() {
            if claim == 0 {
                continue;
            }
            let stock = w.stock[RETAIL_TOWNS[i]];
            let vendor = &SHOPS[i];
            let qty = claim.min(stock);
            let outcome = if qty == 0 {
                Err("depot empty")
            } else {
                self.index
                    .get_or_insert_with(Index::build)
                    .target(i)
                    .and_then(|t| deliver(t.id, qty))
            };
            self.last = match outcome {
                Ok(n) => {
                    w.withdraw_water(RETAIL_TOWNS[i], n);
                    w.retail.sent[i] = w.retail.sent[i].saturating_add(n.into());
                    format!("{} received {n}", vendor.name)
                }
                Err(why) => format!("{} skipped ({why})", vendor.name),
            };
            self.attempts[i].clone_from(&self.last);
            log::write(log::Level::Info, &format!("A-Life {}", self.last));
        }
        if self
            .index
            .as_ref()
            .is_some_and(|index| index.issue.is_some())
        {
            self.index = None;
        }
        true
    }
}

fn deliver(chest: u32, qty: u8) -> Result<u8, &'static str> {
    let water = forms::resolve("FalloutNV.esm", WATER).map_err(|_| "missing water")?;
    if !forms::form_type(water).is_ok_and(|s| s == "ALCH") {
        return Err("invalid water");
    }
    // The read-only inventory import reports zero for uninitialized
    // containers. The gameplay function initializes the real inventory.
    let before = script::call("GetItemCount", Some(chest), &[Value::Form(water)])
        .ok()
        .and_then(|x| x.as_number())
        .filter(|n| n.is_finite() && *n >= 0. && n.fract() == 0.)
        .ok_or("count unavailable")? as i32;
    if before >= SHELF_LIMIT {
        return Err("shelf full");
    }
    if inventory::count(chest, water) != before {
        return Err("count mismatch");
    }
    let amount = (SHELF_LIMIT - before).min(qty.into());
    let result = inventory::add(chest, water, amount, true);
    let added = inventory::count(chest, water)
        .saturating_sub(before)
        .clamp(0, amount);
    if added == 0 {
        return Err(if result.is_err() {
            "addition refused"
        } else {
            "addition unconfirmed"
        });
    }
    Ok(added as u8)
}
