//! Optional deliveries to specific FalloutNV.esm shops. Never replace a
//! container, reroll a leveled list or reset a vendor's inventory.
use super::*;
use nvforever_codemod::{actors, forms, inventory, refs};

struct Vendor {
    name: &'static str,
    reference: u32,
    base: u32,
}

// Same slot order as RETAIL_TOWNS. Require both identifiers at runtime.
const SHOPS: [Vendor; 4] = [
    Vendor {
        name: "Chet",
        reference: 0x104C79,
        base: 0x104C78,
    },
    Vendor {
        name: "Nash",
        reference: 0x0E2882,
        base: 0x0DA729,
    },
    Vendor {
        name: "Lacey",
        reference: 0x140DA9,
        base: 0x13D6A7,
    },
    Vendor {
        name: "Cliff",
        reference: 0x08CD28,
        base: 0x08CD27,
    },
];
const SHELF_LIMIT: i32 = 8;
const WATER: u32 = 0x151A3;

#[derive(Default)]
pub(super) struct Shops {
    last: String,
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
            let stock = &mut w.stock[RETAIL_TOWNS[i]];
            let vendor = &SHOPS[i];
            let qty = claim.min(*stock);
            let outcome = if qty == 0 {
                Err("depot empty")
            } else {
                vendor.deliver(qty)
            };
            self.last = match outcome {
                Ok(n) => {
                    *stock -= n;
                    w.retail.sent[i] = w.retail.sent[i].saturating_add(n.into());
                    format!("{} received {n}", vendor.name)
                }
                Err(why) => format!("{} skipped ({why})", vendor.name),
            };
            log::write(log::Level::Info, &format!("A-Life {}", self.last));
        }
        true
    }
}

impl Vendor {
    fn deliver(&self, qty: u8) -> Result<u8, &'static str> {
        let base = forms::resolve("FalloutNV.esm", self.base).map_err(|_| "missing vendor")?;
        let merchant = (base & 0xff00_0000) | self.reference;
        if refs::base(merchant).ok() != Some(base)
            || !forms::form_type(base).is_ok_and(|s| s == "NPC_")
            || actors::is_dead(merchant)
            || refs::is_disabled(merchant)
        {
            return Err("vendor unavailable");
        }
        let Ok(Value::Form(chest)) = script::call("GetMerchantContainer", Some(merchant), &[])
        else {
            return Err("no merchant container");
        };
        if chest == 0
            || chest >> 24 != base >> 24
            || !refs::base(chest)
                .and_then(forms::form_type)
                .is_ok_and(|s| s == "CONT")
        {
            return Err("unverified container");
        }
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
}
