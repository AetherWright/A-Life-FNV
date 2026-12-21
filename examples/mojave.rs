//! Run seven days without a player or game data.
use alife_fnv::{map::TOWNS, World, STEPS_PER_DAY};

fn main() {
    let mut world = World::new(0);
    println!("Cumulative cargo units and encounters");
    println!("Day  Delivered  Stolen  Repelled  Stock by town");
    for day in 1..=7 {
        while world.advance(day * STEPS_PER_DAY) != 0 {}
        let s = world.stats();
        println!(
            "{day:>3}  {:>9}  {:>6}  {:>8}  {:?}",
            s.delivered,
            s.stolen,
            s.repelled,
            world.stock()
        );
    }
    println!("Snapshot size = {} bytes", world.snapshot().len());
    for (id, party) in world.parties().iter().enumerate() {
        let (a, b) = party.endpoints();
        println!(
            "{id:02} {:?} from {} to {} carrying {}",
            party.role(),
            TOWNS[a].0,
            TOWNS[b].0,
            party.cargo()
        );
    }
}
