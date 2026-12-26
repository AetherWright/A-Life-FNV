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
    for (i, &(a, b, _)) in ROADS[..10].iter().enumerate() {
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

#[test]
fn indexed_cells_use_signed_coordinates_and_master_ids() {
    use alife_fnv::routes::grid_cell;
    let mut bytes = b"ALR2".to_vec();
    bytes.extend(3u32.to_le_bytes());
    for (x, y, id) in [(-18i16, -20i16, 42u32), (-18, 2, 64), (0, 0, 0xff001234)] {
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    assert_eq!(grid_cell(&bytes, -18, -20), Some(42));
    assert_eq!(grid_cell(&bytes, -18, 2), Some(64));
    assert_eq!(grid_cell(&bytes, -17, -20), None);
    assert_eq!(grid_cell(&bytes, 0, 0), None);
    bytes.pop();
    assert_eq!(grid_cell(&bytes, -18, -20), None);
}

#[test]
fn only_baked_jacobstown_accepts_the_measured_detour() {
    use alife_fnv::routes::baked;
    let [x, y] = center(7);
    let [u, v] = center(0);
    let length = (x - u).hypot(y - v);
    let detour = |total: f32| {
        let h = ((total * 0.5).powi(2) - (length * 0.5).powi(2)).sqrt();
        let mid = [
            (x + u) * 0.5 + h * (v - y) / length,
            (y + v) * 0.5 + h * (x - u) / length,
        ];
        let mut points = Vec::new();
        for (a, b) in [([x, y], mid), (mid, [u, v])] {
            for i in 0..465 {
                let t = i as f32 / 465.;
                points.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 8300.]);
            }
        }
        points.push([u, v, 8300.]);
        let mut bytes = b"ALR2".to_vec();
        bytes.extend(0u32.to_le_bytes());
        bytes.extend(b"ALR1");
        bytes.extend([0; 16]);
        bytes.extend(931u16.to_le_bytes());
        let line = Trail::new(points).unwrap();
        assert!(Trail::decode(8, &line.encode()).is_none());
        bytes.extend(line.encode());
        bytes.extend([0; 2]);
        baked(8, &bytes)
    };
    assert!(detour(325061.9).is_some());
    assert!(detour(359010.3).is_none());
}

#[test]
fn optional_catalog_preserves_old_lanes_and_rejects_bad_ids() {
    use alife_fnv::routes::baked_form;
    let mut bytes = b"ALR2".to_vec();
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(b"ALR1");
    bytes.extend([0u8; 20]);
    assert_eq!(baked_form(&bytes, 0), None);
    bytes.extend(b"AFID");
    bytes.push(2);
    bytes.push(0);
    bytes.extend(0x15c4dau32.to_le_bytes());
    bytes.push(5);
    bytes.extend(0x1543e0u32.to_le_bytes());
    assert_eq!(baked_form(&bytes, 0), Some(0x15c4da));
    assert_eq!(baked_form(&bytes, 5), Some(0x1543e0));
    assert_eq!(baked_form(&bytes, 4), None);
    bytes.pop();
    assert_eq!(baked_form(&bytes, 0), None);
}

#[test]
fn ranger_extension_requires_exact_connected_anchors_and_no_trailing_data() {
    use alife_fnv::routes::ranger_trails;
    let mut data = b"ALR1".to_vec();
    data.extend([0; 20]);
    // Empty but correctly framed atlas payload, then the optional new section.
    data.extend(b"AIDX");
    data.extend(1u32.to_le_bytes());
    data.push(1);
    data.extend(b"ARGR\x01");
    for i in 0..7u32 {
        data.extend((100 + i).to_le_bytes());
        for v in [i as f32 * 500., 0., 8000.] {
            data.extend(v.to_le_bytes());
        }
    }
    data.extend(2u16.to_le_bytes());
    for p in [[0f32, 0., 8000.], [500., 0., 8000.]] {
        for v in p {
            data.extend(v.to_le_bytes());
        }
    }
    data.extend([0; 20]);
    assert_eq!(
        ranger_trails(&data).unwrap()[10].as_ref().unwrap().length(),
        500.
    );
    assert!(ranger_trails(&data[..data.len() - 1]).is_none());
    data.push(0);
    assert!(ranger_trails(&data).is_none());
}

#[test]
fn merged_grid_uses_origin_plugin_not_runtime_slot() {
    use alife_fnv::routes::{form_identity, grid_cell, plugin_table};
    let mut bytes = b"ALP1\x03\x0dFalloutNV.esm\x09Other.esm\x07DLC.esmALR2".to_vec();
    bytes.extend(3u32.to_le_bytes());
    for (x, y, id) in [
        (0i16, 0i16, 0x123u32),
        (1, 1, 0x02000123),
        (2, 2, 0x03000123),
    ] {
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    assert_eq!(
        plugin_table(&bytes).unwrap().0,
        vec!["FalloutNV.esm", "Other.esm", "DLC.esm"]
    );
    let base = grid_cell(&bytes, 0, 0).unwrap();
    let dlc = grid_cell(&bytes, 1, 1).unwrap();
    assert_eq!(form_identity(&bytes, base), Some(("FalloutNV.esm", 0x123)));
    assert_eq!(form_identity(&bytes, dlc), Some(("DLC.esm", 0x123)));
    assert_eq!(grid_cell(&bytes, 2, 2), None);
    assert_eq!(form_identity(&bytes, 0x02000000), None);
    assert!(plugin_table(b"ALP1\x02\x0dFalloutNV.esm\x0dfalloutnv.ESMALR2").is_none());
    assert!(plugin_table(b"ALP1\x02\x0dFalloutNV.esm\x05DLC").is_none());
}
