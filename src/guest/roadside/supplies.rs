//! Until a live reference is identified the manifest owns the supplies.
//! Once loaded on an actor, falling counts consume the same manifest.
use super::*;

const CAPS: u32 = 0xF;

pub(super) struct Supplies {
    pub water: u8,
    pub stims: u8,
    items: [u32; 2],
    receipts: i32,
    carrier: Option<u32>,
    // Last observed total (including personal goods) for each loaded stack.
    observed: [Option<i32>; 2],
}

impl Supplies {
    pub fn new(t: &Templates, water: u8) -> Self {
        Self {
            water,
            stims: 1 + water / 3,
            items: [t.water, t.stimpak],
            receipts: 0,
            carrier: None,
            observed: [None; 2],
        }
    }

    // The registered root is cached across openings. Only responses to a
    // choice have a current count, so the root shows prices alone.
    pub fn choices(&self, counts: bool, restricted: bool) -> Vec<DialogueChoice> {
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
            (
                "trade",
                if settings::get().custom_trade {
                    "Let's open the trade ledger.".into()
                } else if restricted {
                    "What supplies are available?".into()
                } else {
                    "Let's barter for your other goods.".into()
                },
            ),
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

    pub fn mode(&self) -> &'static str {
        match (self.carrier, self.observed) {
            (None, _) => "manifest",
            (_, [Some(_), Some(_)]) => "carried",
            _ => "partial",
        }
    }

    // Only write once per stack, even when a purchase or theft empties it.
    pub fn load(&mut self, id: u32) {
        if self.carrier.is_some() {
            return;
        }
        self.carrier = Some(id);
        for (i, qty) in [self.water, self.stims].into_iter().enumerate() {
            let item = self.items[i];
            let before = inventory::count(id, item);
            if qty > 0 {
                let _ = inventory::add(id, item, qty.into(), true);
                let after = inventory::count(id, item);
                if after <= before {
                    log::write(
                        log::Level::Warn,
                        "A-Life inventory unavailable, retaining sealed stock",
                    );
                    continue;
                }
                // A partial write must not create a second saleable stack.
                let added = after.saturating_sub(before).clamp(0, qty.into()) as u8;
                if i == 0 {
                    self.water = added;
                } else {
                    self.stims = added;
                }
                self.observed[i] = Some(after);
            } else {
                self.observed[i] = Some(before);
            }
        }
        self.pay_carrier();
    }

    pub fn adopt(&mut self, id: u32) {
        self.carrier = Some(id);
        let water = inventory::count(id, self.items[0]).max(0);
        let stims = inventory::count(id, self.items[1]).max(0);
        self.water = self.water.min(water.min(255) as u8);
        self.stims = stims.min(255) as u8;
        self.observed = [Some(water), Some(stims)];
        self.pay_carrier();
    }

    pub fn bound(&self) -> bool {
        self.carrier.is_some()
    }

    fn pay_carrier(&mut self) {
        if let Some(id) = self.carrier {
            if self.receipts > 0 {
                let before = inventory::count(id, CAPS);
                let _ = inventory::add(id, CAPS, self.receipts, true);
                let paid = inventory::count(id, CAPS).saturating_sub(before);
                self.receipts -= paid.clamp(0, self.receipts);
            }
        }
    }

    pub fn sync(&mut self) {
        let Some(id) = self.carrier else { return };
        for (i, left) in [&mut self.water, &mut self.stims].into_iter().enumerate() {
            if let Some(last) = self.observed[i].as_mut() {
                let now = inventory::count(id, self.items[i]);
                let taken = last.saturating_sub(now).clamp(0, (*left).into());
                *left -= taken as u8;
                *last = now;
            }
        }
    }

    pub fn buy(&mut self, product: i32) -> Result<String> {
        self.sync();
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
        let slot = product as usize;
        let source = self.carrier.zip(self.observed[slot]);
        if let Some((id, stock)) = source {
            let _ = inventory::remove(id, item, 1, true);
            if inventory::count(id, item) != stock - 1 {
                refund(player, paid)?;
                return Err("Couldn't take the item from the trader.".into());
            }
        }
        let grant = inventory::add(player, item, 1, true);
        if inventory::count(player, item) <= before {
            if let Some((id, _)) = source {
                if let Err(e) = inventory::add(id, item, 1, true) {
                    log::write(log::Level::Warn, &e.message);
                }
            }
            refund(player, paid)?;
            return Err(grant
                .err()
                .map(message)
                .unwrap_or_else(|| "No item received. Payment returned.".into()));
        }
        *left -= 1;
        let remaining = *left;
        if let Some((_, stock)) = source {
            self.observed[slot] = Some(stock - 1);
        }
        self.receipts += cost;
        self.pay_carrier();
        Ok(format!("Bought {name} for {cost} caps. {remaining} left."))
    }

    /// Remove a delivered stack before crediting the destination. A partial
    /// or rejected inventory mutation transfers only the verified amount.
    pub fn offload(&mut self, want: u8) -> u8 {
        self.sync();
        let want = want.min(self.water);
        let removed = if let Some((id, before)) = self.carrier.zip(self.observed[0]) {
            let _ = inventory::remove(id, self.items[0], want.into(), true);
            let after = inventory::count(id, self.items[0]);
            self.observed[0] = Some(after);
            before.saturating_sub(after).clamp(0, want.into()) as u8
        } else {
            want
        };
        self.water -= removed;
        removed
    }

    /// A new leg withdraws cargo from a town just once. Return any failed
    /// addition to the strategic town stock instead of minting phantom goods.
    pub fn restock(&mut self, amount: u8) -> u8 {
        if amount == 0 {
            return 0;
        }
        let added = if let Some((id, before)) = self.carrier.zip(self.observed[0]) {
            let _ = inventory::add(id, self.items[0], amount.into(), true);
            let after = inventory::count(id, self.items[0]);
            self.observed[0] = Some(after);
            after.saturating_sub(before).clamp(0, amount.into()) as u8
        } else {
            amount
        };
        self.water += added;
        added
    }

    // Death can arrive twice, or before a live reference is known.
    pub fn unpack(&mut self, body: u32) {
        // Carried stacks are already on the body. Only unpack the fallback.
        if self.observed[0].is_some() {
            self.water = 0;
        }
        if self.observed[1].is_some() {
            self.stims = 0;
        }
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
