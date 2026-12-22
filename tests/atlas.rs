use alife_fnv::atlas::{Atlas, ItemKind};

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
