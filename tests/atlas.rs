use alife_fnv::atlas::{Atlas, AtlasDecoder, ItemKind};

fn sample() -> Vec<u8> {
    let mut b = vec![1, 2, 0, 1, 0, 2, 0, 1];
    for (id, hub) in [(3u32, 0u8), (9, 0)] {
        b.extend(id.to_le_bytes());
        b.extend(12u32.to_le_bytes());
        for x in [0f32, 50., 100.] {
            b.extend(x.to_le_bytes());
        }
        b.extend([3, hub]);
        b.extend((if id == 3 { 0u32 } else { 120 }).to_le_bytes());
        b.extend([1, b'A']);
    }
    b.extend(0u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(120u32.to_le_bytes());
    for (id, k) in [(15u32, 3), (301, 2)] {
        b.extend(id.to_le_bytes());
        b.push(k);
    }
    b.push(1);
    for n in [200u32, 40, 10] {
        b.extend(n.to_le_bytes());
    }
    b.extend(100u16.to_le_bytes());
    b.push(68);
    b
}

#[test]
fn sparse_atlas_decodes_and_validates() {
    let b = sample();
    let a = Atlas::decode(&b).unwrap();
    assert_eq!(a.item(301), Some(ItemKind::Ammo));
    assert_eq!(a.item(300), None);
    assert_eq!(a.neighbors(1).collect::<Vec<_>>(), vec![(0, 120)]);
    assert_eq!(a.nodes[1].hub_distance, 120);
    assert_eq!(a.profiles[1].unwrap().painted_percent, 68);
    for n in 0..b.len() {
        assert!(Atlas::decode(&b[..n]).is_none());
    }
    let mut invalid = b.clone();
    invalid[1] = 255;
    invalid[2] = 255;
    assert!(Atlas::decode(&invalid).is_none());
    let mut invalid = b;
    *invalid.last_mut().unwrap() = 101;
    assert!(Atlas::decode(&invalid).is_none());
}

#[test]
fn v2_routes_require_real_decreasing_edges() {
    let mut b = sample();
    b[0] = 2;
    for i in 0..2u16 {
        b.extend(0u16.to_le_bytes()); // component
        b.push(2); // a cut-edge endpoint
        for n in [2u16, 0, 1, 3] {
            b.extend(n.to_le_bytes());
        }
        for h in 0..8 {
            b.extend((if h == 0 { 0u16 } else { u16::MAX }).to_le_bytes());
            b.extend((if h == 0 && i == 1 { 120u32 } else { 0 }).to_le_bytes());
        }
    }
    let a = Atlas::decode(&b).unwrap();
    assert_eq!(a.route_to_hub(1, 0).unwrap().distance, 120);
    assert!(a.route_to_hub(1, 1).is_none());
    assert_eq!(a.logistics[0].evidence, [2, 0, 1, 3]);
    // Change the next hop into a nonzero-cost self loop.
    let row2 = b.len() - (11 + 8 * 6);
    b[row2 + 11] = 1;
    assert!(Atlas::decode(&b).is_none());
}

#[test]
fn atlas_keeps_plugin_scoped_items_and_nodes() {
    let mut data = sample();
    // Second node's marker and cell both originate in the DLC.
    data[8 + 28 + 3] = 1;
    data[8 + 28 + 7] = 1;
    // The second stack's ID uses the same plugin namespace.
    data[8 + 56 + 8 + 5 + 3] = 1;
    assert!(Atlas::decode(&data).is_none());
    let mut wrapper = b"ALP1\x02\x0dFalloutNV.esm\x07DLC.esmALR2".to_vec();
    wrapper.extend(0u32.to_le_bytes());
    wrapper.extend(b"ALR1");
    wrapper.extend([0; 20]);
    wrapper.extend(b"AIDX");
    wrapper.extend((data.len() as u32).to_le_bytes());
    wrapper.extend(&data);
    let atlas = Atlas::from_bake(&wrapper).unwrap();
    assert_eq!(atlas.identity(atlas.nodes[1].id), Some(("DLC.esm", 9)));
    assert_eq!(atlas.identity(atlas.nodes[1].cell), Some(("DLC.esm", 12)));
    assert_eq!(atlas.item(0x0100012d), Some(ItemKind::Ammo));
    assert_eq!(atlas.item(301), None);
    assert!(atlas.report(Some(1)).contains("DLC.esm:000009"));
    // The staged path never publishes partial data and has identical output.
    let incomplete = AtlasDecoder::from_bake(&wrapper).unwrap();
    assert!(incomplete.finish().is_none());
    let mut staged = AtlasDecoder::from_bake(&wrapper).unwrap();
    let mut steps = 1;
    while !staged.step().unwrap() {
        steps += 1;
    }
    assert!(steps >= 9);
    assert_eq!(staged.finish().unwrap().report(None), atlas.report(None));
    // Unknown origin slot must fail, not map to the base master.
    let pos = wrapper.len() - data.len() + 8 + 28 + 3;
    wrapper[pos] = 2;
    assert!(Atlas::from_bake(&wrapper).is_none());
}

#[test]
fn regional_atlas_requires_real_connected_paths_and_world_policy() {
    let mut b = sample();
    b[0] = 3;
    for i in 0..2u16 {
        b.extend(0u16.to_le_bytes());
        b.push(0);
        b.extend([0; 8]);
        for h in 0..8 {
            b.extend((if h == 0 { 0u16 } else { u16::MAX }).to_le_bytes());
            b.extend((if h == 0 && i == 1 { 120u32 } else { 0 }).to_le_bytes());
        }
    }
    b.extend(1u16.to_le_bytes()); // one named faction
    b.extend(123u32.to_le_bytes());
    b.extend([3, b'N', b'C', b'R']);
    b.extend(1u16.to_le_bytes());
    b.extend(0xda726u32.to_le_bytes());
    let mode = b.len();
    b.push(1);
    b.push(11);
    b.extend(b"WastelandNV");
    b.extend([1, 0, 0, 2, 0]); // faction 0, two sightings
    b.extend([3, 0, 0, 0, 0]); // legacy hub 0
    b.extend([2, 255, 2, 0, 1, 0, 0, 2, 0]); // post, two actors
    b.extend(1u16.to_le_bytes());
    b.extend([0, 0, 1, 0]);
    b.extend(120u32.to_le_bytes());
    b.extend([0, 2, 0, 0, 1, 0]);
    let a = Atlas::decode(&b).expect("v3 graph");
    assert_eq!(a.region.as_ref().unwrap().links.len(), 1);
    assert!(a.worlds_report(Some(0)).contains("Mojave"));
    assert!(a.report(Some(1)).contains("factions NCR 2"));
    let mut invalid = b.clone();
    invalid[mode] = 0;
    assert!(Atlas::decode(&invalid).is_none());
    let mut invalid = b.clone();
    let last = invalid.len() - 2;
    invalid[last] = 2;
    assert!(Atlas::decode(&invalid).is_none());
    for n in 0..b.len() {
        assert!(Atlas::decode(&b[..n]).is_none());
    }
    // Repeating a legitimate edge produces the advertised total length
    // but is not a legitimate simple regional path.
    let mut cyclic = b[..b.len() - 10].to_vec();
    cyclic.extend(360u32.to_le_bytes());
    cyclic.extend([0, 4, 0, 0, 1, 0, 0, 0, 1, 0]);
    assert!(Atlas::decode(&cyclic).is_none());
}
