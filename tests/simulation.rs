use alife_fnv::{
    cargo_capacity,
    map::{center, ROADS, TOWNS},
    party_size, Role, World, MAX_STEPS, STEPS_PER_DAY,
};

#[test]
fn loading_during_catch_up_matches_uninterrupted_play() {
    let mut direct = World::new(0);
    let mut skipped = direct.clone();
    let end = 7 * STEPS_PER_DAY;
    for t in 1..=end {
        assert_eq!(direct.advance(t), 0);
    }
    assert_eq!(skipped.advance(end), end - MAX_STEPS);
    let mut restored = World::restore(&skipped.snapshot()).unwrap();
    while restored.advance(end) > 0 {}
    assert_eq!(direct, restored);
    assert_eq!(
        restored.stats().delivered,
        if cfg!(feature = "debug-proxies") {
            862
        } else {
            1326
        }
    );
    assert_eq!(
        restored.stats().stolen,
        if cfg!(feature = "debug-proxies") {
            264
        } else {
            232
        }
    );
    assert_eq!(
        restored.stats().repelled,
        if cfg!(feature = "debug-proxies") {
            121
        } else {
            157
        }
    );
}

#[test]
fn paused_and_earlier_clocks_do_not_replay() {
    let mut w = World::new(10000);
    let before = w.clone();
    w.advance(10000);
    w.advance(12);
    assert_eq!(w, before);
}

#[test]
fn patrol_turns_raiders_back_and_an_unguarded_caravan_loses_cargo() {
    let mut w = World::new(0);
    w.advance(5);
    let before = w.parties()[10].endpoints();
    assert_eq!(w.stats().repelled, 2);
    assert_eq!(before, (2, 3));
    assert_eq!(w.parties()[2].cargo(), cargo_capacity(2));
    w.advance(6);
    assert_eq!(w.parties()[0].cargo(), 3);
    assert_eq!(w.stats().stolen, 3);
    assert!(w.risk()[0] > w.risk()[2]);
    w.advance(7);
    assert_eq!(w.stats().stolen, 3);
}

#[test]
fn positions_follow_both_directions_and_wait_at_arrival() {
    let mut w = World::new(0);
    assert_eq!(w.parties()[0].position(0.), center(0));
    assert_eq!(w.parties()[9].position(0.), center(1));
    w.advance(6);
    assert_eq!(w.parties()[0].position(0.), w.parties()[9].position(0.));
    w.advance(12);
    assert_eq!(w.parties()[0].position(0.9), center(1));
    let remaining = w.stock()[1];
    w.advance(13);
    assert_eq!(w.stock()[1], remaining);
    assert_eq!(w.parties()[0].cargo(), 0);
    assert_eq!(w.parties()[0].position(0.), center(1));
}

#[test]
fn broken_snapshots_fail_closed() {
    let data = World::new(0).snapshot();
    let mut parsed: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert!(World::restore(&data[..data.len() - 1]).is_none());
    assert!(World::restore(&[0; 8193]).is_none());
    for (path, v) in [
        ("/parties/0/road", 10),
        ("/parties/0/progress", 99),
        ("/parties/6/cargo", 1),
        ("/stock/2", 41),
        ("/risk/1", 11),
        ("/version", 2),
    ] {
        let slot = parsed.pointer_mut(path).unwrap();
        let old = slot.take();
        *slot = v.into();
        assert!(
            World::restore(&serde_json::to_vec(&parsed).unwrap()).is_none(),
            "{path}"
        );
        *parsed.pointer_mut(path).unwrap() = old;
    }
}

#[test]
fn year_long_soak_has_bounded_state_and_serves_every_town() {
    let mut w = World::new(0);
    let mut served = [false; TOWNS.len()];
    let mut visited = [false; ROADS.len()];
    for t in 1..=365 * STEPS_PER_DAY {
        let delivered = w.stats().delivered;
        let before = w.clone();
        w.advance(t);
        for (p, prev) in w.parties().iter().zip(before.parties()) {
            let (a, b) = p.endpoints();
            let index = ROADS
                .iter()
                .position(|&(x, y, _)| (a, b) == (x, y) || (a, b) == (y, x))
                .unwrap();
            visited[index] = true;
            assert!(p.position(0.5).iter().all(|v| v.is_finite()));
            if p.role() == Role::Caravan
                && prev.cargo() > p.cargo()
                && w.stats().delivered > delivered
                && p.position(0.) == center(b)
            {
                served[b] = true;
            }
        }
        if t % STEPS_PER_DAY == 0 {
            let bytes = w.snapshot();
            assert!(bytes.len() < 2048);
            assert_eq!(World::restore(&bytes).as_ref(), Some(&w));
        }
    }
    assert!(served.into_iter().all(|x| x), "{served:?}");
    assert!(visited.into_iter().all(|x| x));
}

#[test]
fn stop_holds_one_shipment_and_prevents_double_spending() {
    let mut w = World::new(0);
    assert!(!w.begin_stop(9));
    assert!(w.begin_stop(0));
    assert!(!w.begin_stop(0));
    w.advance_with_stop(6, Some(0));
    assert_eq!(w.parties()[0].cargo(), 6);
    assert_eq!(w.parties()[0].position(0.), center(0));
    assert_ne!(w.parties()[1].position(0.), center(2));
    w.remaining_shipment(0, 4);
    w.remaining_shipment(0, 6);
    let mut restored = World::restore(&w.snapshot()).unwrap();
    assert_eq!(restored.parties()[0].cargo(), 4);
    assert!(!restored.can_stop(0));
    restored.advance(18);
    assert!(!restored.can_stop(0));
    restored.advance(19);
    assert!(restored.can_stop(0));
}

#[test]
fn legacy_save_starts_with_unused_stops() {
    let w = World::new(23);
    let mut json = serde_json::to_value(&w).unwrap();
    json.as_object_mut().unwrap().remove("visited");
    json.as_object_mut().unwrap().remove("retail");
    assert_eq!(Some(w), World::restore(&serde_json::to_vec(&json).unwrap()));
}

#[test]
fn ncr_shipments_feed_patrols_at_departure() {
    // Primm starts empty, a supply convoy is one step away. The patrol
    // arrives too, then consumes one unit before leaving for the Outpost.
    let mut seed = serde_json::to_value(World::new(0)).unwrap();
    seed["stock"][1] = 0.into();
    for id in [1, 6] {
        let p = &mut seed["parties"][id];
        p["road"] = 1.into();
        p["reverse"] = true.into();
        p["progress"] = 9.into();
    }
    for cargo in [0, 6] {
        seed["parties"][1]["cargo"] = cargo.into();
        let mut w = World::restore(&serde_json::to_vec(&seed).unwrap()).unwrap();
        w.advance(2);
        assert_eq!(w.parties()[6].endpoints(), (1, 2));
        assert_eq!(w.stock()[1], if cargo > 0 { 5 } else { 0 });
        assert_eq!(serde_json::to_value(&w).unwrap()["short"][0], cargo == 0);
        assert_eq!(World::restore(&w.snapshot()), Some(w));
    }
}

#[test]
fn patrols_are_held_once_and_contracts_rejoin_without_teleporting() {
    use alife_fnv::map::contract;
    for (id, lane) in [(1, 1), (3, 5), (6, 1), (7, 5), (8, 4)] {
        for mut town in 0..TOWNS.len() {
            let mut joined = false;
            for _ in 0..TOWNS.len() {
                let road = contract(id, town).unwrap();
                let (a, b, _) = ROADS[road];
                assert!(town == a || town == b);
                if lane == road {
                    joined = true;
                    break;
                }
                town = if a == town { b } else { a };
            }
            assert!(joined);
        }
    }
    let mut w = World::new(0);
    let p = w.parties()[8];
    assert!(w.begin_stop(8));
    assert!(!w.begin_stop(8));
    assert!(!w.begin_stop(usize::MAX));
    w.advance_with_stop(6, Some(8));
    assert_eq!(w.parties()[8], p);
    assert_eq!(World::restore(&w.snapshot()), Some(w.clone()));
    w.advance(18);
    w.advance(23);
    assert!(w.can_stop(8));
    let opposite = w.parties()[8].heading();
    let heading = p.heading();
    assert!(heading[0] * opposite[0] + heading[1] * opposite[1] < -0.999);
}

#[test]
fn outpost_quest_freezes_both_parties_without_catchup() {
    let mut world = World::new(0);
    let start = world.clone();
    world.apply_outpost_stage(true, Some(25));
    for i in 1..=144 {
        world.advance(i);
    }
    for id in [1, 6] {
        assert!(!world.begin_stop(id));
        assert_eq!(world.parties()[id], start.parties()[id]);
    }
    assert_ne!(world.parties()[3], start.parties()[3]);
    let mut restored = World::restore(&world.snapshot()).unwrap();
    restored.apply_outpost_stage(true, Some(66));
    assert!(restored.locked(6));
    restored.apply_outpost_stage(true, Some(35));
    restored.advance(145);
    assert!(restored.begin_stop(1));
    assert!(restored.begin_stop(6));
    assert_eq!(restored.parties()[1].cargo(), 6);
}

#[test]
fn roster_capacity_is_stable_and_legacy_cargo_is_not_created() {
    let world = World::new(0);
    let mut old: serde_json::Value = serde_json::from_slice(&world.snapshot()).unwrap();
    for id in 0..6 {
        assert!((2..=6).contains(&party_size(id)));
        assert_eq!(world.parties()[id].cargo(), cargo_capacity(id));
        old["parties"][id]["cargo"] = 6.into();
    }
    let restored = World::restore(&serde_json::to_vec(&old).unwrap()).unwrap();
    assert!(restored.parties()[..6].iter().all(|p| p.cargo() == 6));
    assert_eq!(World::restore(&restored.snapshot()), Some(restored));
    if !cfg!(feature = "debug-proxies") {
        assert_eq!(
            (0..6).map(cargo_capacity).collect::<Vec<_>>(),
            vec![6, 6, 9, 9, 12, 12]
        );
    }
}

#[test]
fn simultaneous_live_slots_are_held_and_destruction_survives_save() {
    let mut w = World::new(0);
    let p0 = w.parties()[0];
    let p6 = w.parties()[6];
    w.advance_with_held(2, (1 << 0) | (1 << 6));
    assert_eq!(w.parties()[0], p0);
    assert_eq!(w.parties()[6], p6);
    assert_ne!(w.parties()[1], World::new(0).parties()[1]);
    w.destroy_party(0, 6);
    w.destroy_party(6, 6);
    assert_eq!(w.replacement_due(0), Some(8));
    assert!(!w.can_stop(0));
    assert_eq!(w.parties()[0].cargo(), 0);
    let mut w = World::restore(&w.snapshot()).unwrap();
    w.advance_with_held(8, 1 << 6);
    assert!(!w.inactive(0));
    assert!(w.inactive(6));
    assert_eq!(w.parties()[0].position(0.), p0.position(0.));
    w.advance(9);
    assert!(!w.inactive(6));
    assert_eq!(w.parties()[6], p6);
}

#[test]
fn live_arrival_once_and_dwell_persist_without_live_actors() {
    let mut w = World::new(0);
    assert!(w.begin_stop(0));
    w.observe_progress(0, 0.75);
    assert!(w.live_arrival(0, 2, 6));
    assert!(!w.live_arrival(0, 2, 6));
    assert_eq!(w.stats().delivered, 2);
    assert_eq!(w.parties()[0].cargo(), 4);
    assert!(!w.live_departure(0));
    let arrived = w.parties()[0];
    let mut w = World::restore(&w.snapshot()).unwrap();
    w.advance_with_held(5, 1);
    assert_eq!(w.parties()[0], arrived);
    assert!(!w.live_departure(0));
    w.advance_with_held(6, 1);
    assert!(w.live_departure(0));
    assert!(!w.live_departure(0));
    assert_ne!(w.parties()[0], arrived);
    assert!(!w.can_stop(0));
}

#[test]
fn merchant_manifest_survives_saves_but_not_destruction() {
    use alife_fnv::warehouse::{MerchantStock, MAX_COUNT};
    let mut world = World::new(0);
    let old = world.snapshot();
    assert!(World::restore(&old).unwrap().merchant_stock(0).is_none());
    let stock = MerchantStock {
        caps: 42,
        water_extra: 2,
        goods: [(123, 17)].into(),
        reserve: None,
    };
    assert!(world.set_merchant_stock(0, stock.clone()));
    assert!(!world.set_merchant_stock(6, stock.clone()));
    assert!(!world.set_merchant_stock(
        0,
        MerchantStock {
            caps: MAX_COUNT + 1,
            ..stock.clone()
        }
    ));
    let mut restored = World::restore(&world.snapshot()).unwrap();
    assert_eq!(restored.merchant_stock(0), Some(&stock));
    restored.destroy_party(0, 1);
    assert!(restored.merchant_stock(0).is_none());
    assert!(!restored.set_merchant_stock(0, stock));
    restored.advance(1);
    assert!(restored.merchant_stock(0).is_none());
}

#[test]
fn ncr_issue_is_restricted_to_supply_slots_and_persists_zero_counts() {
    use alife_fnv::warehouse::MerchantStock;
    let mut w = World::new(0);
    let stock = MerchantStock {
        reserve: Some([(0xEE692, 2), (0xEE68F, 0), (0xE9C3B, 1)].into()),
        ..Default::default()
    };
    assert!(!w.set_merchant_stock(0, stock.clone()));
    assert!(w.set_merchant_stock(1, stock.clone()));
    assert_eq!(
        World::restore(&w.snapshot()).unwrap().merchant_stock(1),
        Some(&stock)
    );
    w.destroy_party(1, 1);
    assert!(w.merchant_stock(1).is_none());
}
