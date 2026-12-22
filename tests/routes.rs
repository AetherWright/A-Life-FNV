use alife_fnv::{
    map::{center, ROADS},
    routes::{Trail, LIMIT},
};

#[test]
fn distances_and_corners_are_symmetric() {
    let line = Trail::new(vec![
        [0., 0., 0.],
        [300., 0., 0.],
        [300., 400., 0.],
        [1500., 400., 0.],
    ])
    .unwrap();
    assert_eq!(line.length(), 1900.);
    assert_eq!(line.at(500.), [300., 200., 0.]);
    assert_eq!(line.closest([340., 200., 0.]), 500.);
    let mut outbound = line.section(100., 1200.);
    assert_eq!(
        outbound,
        vec![
            [100., 0., 0.],
            [300., 0., 0.],
            [300., 400., 0.],
            [800., 400., 0.]
        ]
    );
    outbound.reverse();
    assert_eq!(line.section(1200., 100.), outbound);
}

#[test]
fn all_ten_links_support_either_recording_direction() {
    for (i, &(a, b, _)) in ROADS.iter().enumerate() {
        let [x, y] = center(a);
        let [u, v] = center(b);
        let points: Vec<_> = (0..=500)
            .map(|j| {
                let t = j as f32 / 500.;
                [x + (u - x) * t, y + (v - y) * t, 5600. + t * 3500.]
            })
            .collect();
        let line = Trail::surveyed(i, points.iter().copied().rev().collect()).unwrap();
        let bytes = line.encode();
        let loaded = Trail::decode(i, &bytes).unwrap();
        assert_eq!(loaded.at(0.), points[0]);
        assert_eq!(loaded.at(loaded.length()), points[500]);
        assert_eq!(loaded.encode(), bytes);
        assert!(Trail::decode(i, &bytes[1..]).is_none());
        let mut corrupt = bytes;
        corrupt[240..244].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Trail::decode(i, &corrupt).is_none());
    }
}

#[test]
fn reject_teleports_and_unbounded_input() {
    assert!(Trail::surveyed(1, vec![[-55296., -55296., 0.], [-83968., -100352., 0.]]).is_none());
    assert!(Trail::new(vec![[0.; 3]; LIMIT + 1]).is_none());
    assert!(Trail::new(vec![[0.; 3]; 2]).is_none());
    assert!(Trail::decode(2, &[]).is_none());
}

#[test]
fn binary_lanes_reject_partial_or_corrupt_geometry() {
    use alife_fnv::routes::baked;
    let mut bytes = b"ALR1".to_vec();
    bytes.extend([0, 0]);
    bytes.extend(101u16.to_le_bytes());
    let [x, y] = center(1);
    let [u, v] = center(2);
    for i in 0..=100 {
        let t = i as f32 / 100.;
        for n in [x + t * (u - x), y + t * (v - y), 8100.] {
            bytes.extend(n.to_le_bytes());
        }
    }
    bytes.extend([0; 16]);
    assert_eq!(baked(1, &bytes).unwrap().at(0.), [x, y, 8100.]);
    assert!(baked(0, &bytes).is_none());
    assert!(baked(1, &bytes[..bytes.len() - 1]).is_none());
    bytes[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(baked(1, &bytes).is_none());
}
