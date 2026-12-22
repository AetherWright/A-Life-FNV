use alife_fnv::trade::{exchange, price, Failure, Inventory, Offer, Side, CAPS, MAX_LINES};
use std::collections::BTreeMap;

const WATER: u32 = 100;
const AMMO: u32 = 200;
#[derive(Default)]
struct Stock {
    counts: BTreeMap<(Side, u32), i32>,
    calls: usize,
    fail: Option<usize>,
    partial: bool,
    fail_rollback: bool,
}
impl Stock {
    fn new() -> Self {
        Self {
            counts: BTreeMap::from([
                ((Side::Player, CAPS), 50),
                ((Side::Merchant, CAPS), 150),
                ((Side::Merchant, WATER), 6),
                ((Side::Player, AMMO), 10),
            ]),
            ..Self::default()
        }
    }
}
impl Inventory for Stock {
    fn count(&self, side: Side, item: u32) -> i32 {
        self.counts.get(&(side, item)).copied().unwrap_or(0)
    }
    fn change(&mut self, side: Side, item: u32, delta: i32) -> bool {
        self.calls += 1;
        if self.fail_rollback && self.fail.is_some_and(|n| self.calls > n) {
            return false;
        }
        if self.fail == Some(self.calls) {
            if self.partial {
                *self.counts.entry((side, item)).or_default() += delta.signum();
            }
            return false;
        }
        *self.counts.entry((side, item)).or_default() += delta;
        true
    }
}
fn offer() -> Offer {
    let mut o = Offer::default();
    o.add(Side::Merchant, WATER, 3, 6, 10).unwrap();
    o.add(Side::Player, AMMO, 5, 10, 3).unwrap();
    o
}
fn normalize(s: &Stock) -> BTreeMap<(Side, u32), i32> {
    s.counts
        .iter()
        .filter(|(_, n)| **n != 0)
        .map(|(&k, &v)| (k, v))
        .collect()
}
#[test]
fn net_exchange_conserves_items_and_caps() {
    let mut s = Stock::new();
    let o = offer();
    assert_eq!(o.totals(), (15, 30));
    assert_eq!(exchange(&mut s, &o), Ok(15));
    assert_eq!(s.count(Side::Player, WATER), 3);
    assert_eq!(s.count(Side::Merchant, WATER), 3);
    assert_eq!(s.count(Side::Player, AMMO), 5);
    assert_eq!(s.count(Side::Merchant, AMMO), 5);
    assert_eq!(s.count(Side::Player, CAPS), 35);
    assert_eq!(s.count(Side::Merchant, CAPS), 165);
}
#[test]
fn seller_gets_net_caps() {
    let mut s = Stock::new();
    let mut o = Offer::default();
    o.add(Side::Player, AMMO, 5, 10, 3).unwrap();
    assert_eq!(exchange(&mut s, &o), Ok(-15));
    assert_eq!(s.count(Side::Player, CAPS), 65);
    assert_eq!(s.count(Side::Merchant, CAPS), 135);
}
#[test]
fn neither_party_can_overdraw_and_stale_stock_does_not_write() {
    let mut s = Stock::new();
    let o = offer();
    s.counts.insert((Side::Player, CAPS), 14);
    assert!(matches!(exchange(&mut s, &o), Err(Failure::Rejected(_))));
    s.counts.insert((Side::Player, CAPS), 50);
    s.counts.insert((Side::Merchant, WATER), 2);
    assert!(matches!(exchange(&mut s, &o), Err(Failure::Rejected(_))));
    s.counts.insert((Side::Merchant, CAPS), 1);
    let mut o = Offer::default();
    o.add(Side::Player, AMMO, 5, 10, 3).unwrap();
    assert!(matches!(exchange(&mut s, &o), Err(Failure::Rejected(_))));
    assert_eq!(s.calls, 0);
}
#[test]
fn failure_at_every_mutation_restores_both_sides_and_cash() {
    for n in 1..=6 {
        for partial in [false, true] {
            let mut s = Stock::new();
            let old = normalize(&s);
            s.fail = Some(n);
            s.partial = partial;
            assert!(
                matches!(exchange(&mut s, &offer()), Err(Failure::RolledBack(_))),
                "mutation {n}"
            );
            assert_eq!(normalize(&s), old);
        }
    }
}
#[test]
fn uncompensated_failure_is_explicit() {
    let mut s = Stock::new();
    s.fail = Some(2);
    s.fail_rollback = true;
    assert_eq!(exchange(&mut s, &offer()), Err(Failure::Inconsistent));
}
#[test]
fn offer_limits_cancellation_and_price_spread() {
    let mut o = Offer::default();
    assert!(o.add(Side::Player, CAPS, 1, 100, 1).is_err());
    o.add(Side::Player, AMMO, 20, 3, 2).unwrap();
    assert_eq!(o.line(AMMO).unwrap().quantity, 3);
    assert!(o.add(Side::Merchant, AMMO, 1, 3, 2).is_err());
    o.remove(Side::Player, AMMO);
    assert_eq!(o.totals(), (4, 0));
    o.clear();
    for i in 1..=MAX_LINES as u32 {
        o.add(Side::Player, 1000 + i, 1, 10, 1).unwrap();
    }
    assert!(o.add(Side::Player, 2000, 1, 10, 1).is_err());
    for base in 1..1000 {
        assert!(price(base, Side::Player) <= price(base, Side::Merchant));
    }
}
