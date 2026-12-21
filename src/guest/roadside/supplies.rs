//! The shipment stays sealed until a purchase or the trader's death.
//! Native barter draws only from the merchant's separate pocket inventory.
use super::*;

const CAPS: u32 = 0xF;

pub(super) struct Supplies {
    pub water: u8,
    pub stims: u8,
    items: [u32; 2],
    receipts: i32,
}

impl Supplies {
    pub fn new(t: &Templates, water: u8) -> Self {
        Self {
            water,
            stims: 1 + water / 3,
            items: [t.water, t.stimpak],
            receipts: 0,
        }
    }

    // The registered root is cached across openings. Only responses to a
    // choice have a current count, so the root shows prices alone.
    pub fn choices(&self, counts: bool) -> Vec<DialogueChoice> {
        let price = |name: &str, left: u8, cost: u8| {
            if counts {
                format!("{name} ({left} left) - {cost} caps")
            } else {
                format!("{name} - {cost} caps")
            }
        };
        [
            ("water", price("Purified water", self.water, 10)),
            ("stim", price("Stimpak", self.stims, 35)),
            ("trade", "Let's barter for your other goods.".into()),
            ("road", "How's the road ahead?".into()),
            ("bye", "Safe travels.".into()),
        ]
        .into_iter()
        .map(|(id, text)| DialogueChoice {
            id: id.into(),
            text,
            check: None,
            goodbye: id == "bye",
        })
        .collect()
    }

    pub fn buy(&mut self, product: i32) -> Result<String> {
        let (item, left, cost, name) = match product {
            0 => (self.items[0], &mut self.water, 10, "purified water"),
            1 => (self.items[1], &mut self.stims, 35, "stimpak"),
            _ => return Err("Use ALife_Buy 0 for water or 1 for a stimpak".into()),
        };
        if *left == 0 {
            return Err(format!("Out of {name}."));
        }
        let player = refs::player();
        let purse = inventory::count(player, CAPS);
        if purse < cost {
            return Err(format!("You need {cost} caps."));
        }
        let before = inventory::count(player, item);
        let debit = inventory::remove(player, CAPS, cost, true);
        let paid = purse.saturating_sub(inventory::count(player, CAPS));
        if debit.is_err() || paid != cost {
            refund(player, paid.clamp(0, cost))?;
            return Err("Couldn't collect payment.".into());
        }
        let grant = inventory::add(player, item, 1, true);
        if inventory::count(player, item) <= before {
            refund(player, paid)?;
            return Err(grant
                .err()
                .map(message)
                .unwrap_or_else(|| "No item received. Payment returned.".into()));
        }
        *left -= 1;
        self.receipts += cost;
        Ok(format!("Bought {name} for {cost} caps. {} left.", *left))
    }

    // Death can arrive twice, or before a live reference is known.
    pub fn unpack(&mut self, body: u32) {
        for (item, count) in [
            (self.items[0], i32::from(std::mem::take(&mut self.water))),
            (self.items[1], i32::from(std::mem::take(&mut self.stims))),
            (CAPS, std::mem::take(&mut self.receipts)),
        ] {
            if count > 0 {
                if let Err(e) = inventory::add(body, item, count, true) {
                    log::write(log::Level::Warn, &e.message);
                }
            }
        }
    }
}

fn refund(player: u32, amount: i32) -> Result<()> {
    if amount > 0 {
        let before = inventory::count(player, CAPS);
        let _ = inventory::add(player, CAPS, amount, true);
        if inventory::count(player, CAPS) != before.saturating_add(amount) {
            return Err("Refund failed. Reload the test save.".into());
        }
    }
    Ok(())
}
