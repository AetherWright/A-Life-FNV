//! Integer, two-sided trade quotes and verified inventory exchanges.
//! No actor/engine handles or UI state are persisted here.
use std::collections::BTreeMap;

pub const CAPS: u32 = 0xF;
pub const MAX_LINES: usize = 16;
pub const MAX_QUANTITY: i32 = 999;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Player,
    Merchant,
}
impl Side {
    fn other(self) -> Self {
        match self {
            Self::Player => Self::Merchant,
            Self::Merchant => Self::Player,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub side: Side, // who supplies the goods
    pub item: u32,
    pub quantity: i32,
    pub price: i32, // caps per unit
}

#[derive(Default, Debug)]
pub struct Offer {
    lines: BTreeMap<u32, Line>,
}
impl Offer {
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.lines.values()
    }
    pub fn line(&self, item: u32) -> Option<&Line> {
        self.lines.get(&item)
    }
    pub fn clear(&mut self) {
        self.lines.clear();
    }
    pub fn add(
        &mut self,
        side: Side,
        item: u32,
        amount: i32,
        stock: i32,
        price: i32,
    ) -> Result<(), &'static str> {
        if item == 0 || item == CAPS || amount <= 0 || price <= 0 || price > 100_000 {
            return Err("Invalid offer");
        }
        if let Some(line) = self.lines.get_mut(&item) {
            if line.side != side || line.price != price {
                return Err("Remove the existing offer for this item first");
            }
            let qty = (line.quantity + amount.min(MAX_QUANTITY))
                .min(stock)
                .min(MAX_QUANTITY);
            if qty <= line.quantity {
                return Err("No more available");
            }
            line.quantity = qty;
        } else {
            if self.lines.len() >= MAX_LINES {
                return Err("Trade up to 16 different goods at a time");
            }
            let quantity = amount.min(stock).min(MAX_QUANTITY);
            if quantity <= 0 {
                return Err("No more available");
            }
            self.lines.insert(
                item,
                Line {
                    side,
                    item,
                    quantity,
                    price,
                },
            );
        }
        Ok(())
    }
    pub fn remove(&mut self, side: Side, item: u32) {
        if let Some(l) = self.lines.get_mut(&item).filter(|l| l.side == side) {
            l.quantity -= 1;
            if l.quantity == 0 {
                self.lines.remove(&item);
            }
        }
    }
    pub fn totals(&self) -> (i64, i64) {
        let mut sold = 0;
        let mut bought = 0;
        for line in self.lines() {
            let value = i64::from(line.price) * i64::from(line.quantity);
            match line.side {
                Side::Player => sold += value,
                Side::Merchant => bought += value,
            }
        }
        (sold, bought)
    }
}

pub fn price(base: i32, side: Side) -> i32 {
    // Static starting policy, not a market simulation. The player receives
    // 60% of the merchant asking price; no one can buy and resell for profit.
    let ask = base.clamp(1, 80_000) * 5 / 4;
    match side {
        Side::Merchant => ask.max(1),
        Side::Player => (ask * 3 / 5).max(1),
    }
}

pub trait Inventory {
    fn count(&self, side: Side, item: u32) -> i32;
    fn change(&mut self, side: Side, item: u32, delta: i32) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Rejected(&'static str),
    RolledBack(&'static str),
    Inconsistent,
}

#[derive(Clone, Copy)]
struct Change {
    side: Side,
    item: u32,
    before: i32,
    after: i32,
}

/// Preflight *all* goods and the net cash payment. Debit before credit,
/// verify each change and compensate on any partial/rejected mutation.
/// The host has no atomic transfer primitive: an unsuccessful compensation
/// is explicitly reported, never silently retried.
pub fn exchange(inv: &mut impl Inventory, offer: &Offer) -> Result<i64, Failure> {
    use Failure::*;
    if offer.lines.is_empty() {
        return Err(Rejected("Select goods first"));
    }
    let mut changes = Vec::new();
    for l in offer.lines() {
        let source = inv.count(l.side, l.item);
        let dest = inv.count(l.side.other(), l.item);
        if source < l.quantity || dest < 0 {
            return Err(Rejected("Stock changed; review your offer"));
        }
        let after = dest
            .checked_add(l.quantity)
            .ok_or(Rejected("Inventory limit"))?;
        changes.push(Change {
            side: l.side,
            item: l.item,
            before: source,
            after: source - l.quantity,
        });
        changes.push(Change {
            side: l.side.other(),
            item: l.item,
            before: dest,
            after,
        });
    }
    let (sold, bought) = offer.totals();
    let net = bought - sold;
    if net != 0 {
        let from = if net > 0 {
            Side::Player
        } else {
            Side::Merchant
        };
        let amount = i32::try_from(net.abs()).map_err(|_| Rejected("Offer too large"))?;
        let source = inv.count(from, CAPS);
        let dest = inv.count(from.other(), CAPS);
        if source < amount {
            return Err(Rejected(if from == Side::Player {
                "Not enough player caps"
            } else {
                "Trader cannot afford that offer"
            }));
        }
        if dest < 0 {
            return Err(Rejected("Invalid cap balance"));
        }
        let after = dest.checked_add(amount).ok_or(Rejected("Cap limit"))?;
        changes.push(Change {
            side: from,
            item: CAPS,
            before: source,
            after: source - amount,
        });
        changes.push(Change {
            side: from.other(),
            item: CAPS,
            before: dest,
            after,
        });
    }
    changes.sort_by_key(|c| c.after > c.before);
    // A failed operation may still have changed its stack. Do not
    // compensate an untouched entry that changed independently.
    for i in 0..changes.len() {
        let c = changes[i];
        if inv.count(c.side, c.item) != c.before {
            return Err(rollback(inv, &changes[..i]));
        }
        if !inv.change(c.side, c.item, c.after - c.before) || inv.count(c.side, c.item) != c.after {
            return Err(rollback(inv, &changes[..=i]));
        }
    }
    if changes.iter().any(|c| inv.count(c.side, c.item) != c.after) {
        return Err(rollback(inv, &changes));
    }
    Ok(net)
}

fn rollback(inv: &mut impl Inventory, changes: &[Change]) -> Failure {
    for old in changes.iter().rev() {
        let now = inv.count(old.side, old.item);
        if now != old.before {
            if let Some(delta) = old.before.checked_sub(now) {
                let _ = inv.change(old.side, old.item, delta);
            }
        }
    }
    if changes
        .iter()
        .all(|c| inv.count(c.side, c.item) == c.before)
    {
        Failure::RolledBack("Transfer refused; all changed stacks restored")
    } else {
        Failure::Inconsistent
    }
}
