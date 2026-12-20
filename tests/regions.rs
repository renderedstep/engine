use renderedstep_engine::{
    boxes::{Box, Spot},
    interior::{self, Place},
    random::Random,
    records::Records,
    region::{FloorShape, Region},
    shape_layout, spot,
};
use serde_json::json;

fn l() -> Region {
    Region::new(
        Box {
            x: -10,
            y: 20,
            z: 0,
            width: 8,
            depth: 8,
        },
        Some(FloorShape::polygon(vec![
            [0, 0],
            [8, 0],
            [8, 3],
            [4, 3],
            [4, 8],
            [0, 8],
        ])),
    )
    .unwrap()
}
fn rect(x: i64, y: i64, z: i64, width: i64, depth: i64) -> Region {
    Region::new(
        Box {
            x,
            y,
            z,
            width,
            depth,
        },
        None,
    )
    .unwrap()
}

#[test]
fn floor_is_half_open_not_its_box_and_every_sample_and_label_is_inside() {
    let room = l();
    assert_eq!(room.area(), 44);
    for y in 19..30 {
        for x in -11..0 {
            assert_eq!(
                room.contains(Spot { x, y }),
                (-10..-2).contains(&x) && (20..28).contains(&y) && (y < 23 || x < -6)
            );
        }
    }
    assert!(room.contains(room.anchor()));
    for seed in 0..1000 {
        assert!(room.contains(room.sample(&mut Random::new(seed))));
    }
    assert!(room.has_clearance(3));
    assert!(!room.has_clearance(4));
    assert!(room.contains(room.clamp(Spot { x: -3, y: 27 })));
}

#[test]
fn interlocking_bounds_do_not_overlap_and_both_directions_choose_the_same_wall() {
    let room = l();
    let recess = rect(-6, 23, 0, 8, 5);
    assert!(room.bounds().overlaps(&recess.bounds()));
    assert!(!room.overlaps(&recess));
    let walls = room.shared_walls(&recess);
    assert_eq!(walls.len(), 2);
    assert_eq!(walls[0].outward, "east");
    assert_eq!(walls[0].local_endpoints(room.bounds()), [[4, 3], [4, 8]]);
    assert_eq!(
        room.door(&recess).unwrap().segment,
        recess.door(&room).unwrap().segment
    );
    for y in 0..35 {
        let beside = room.beside_door(&recess, Spot { x: 0, y }).unwrap();
        assert!(room.contains(beside));
    }
    assert!(room.door(&rect(-2, 28, 0, 4, 4)).is_none());
    assert!(room.door(&rect(-6, 23, 1, 8, 5)).is_none());
}

#[test]
fn equally_long_walls_use_canonical_endpoints_in_both_directions() {
    let room = Region::new(
        Box {
            x: 0,
            y: 0,
            z: 0,
            width: 8,
            depth: 8,
        },
        Some(FloorShape::polygon(vec![
            [0, 0],
            [8, 0],
            [8, 4],
            [4, 4],
            [4, 8],
            [0, 8],
        ])),
    )
    .unwrap();
    let recess = rect(4, 4, 0, 4, 4);
    assert_eq!(room.door(&recess).unwrap().endpoints(), [[4, 4], [4, 8]]);
    assert_eq!(
        room.door(&recess).unwrap().segment,
        recess.door(&room).unwrap().segment
    );
}

#[test]
fn stairs_require_occupied_overlap_and_label_each_connected_landing() {
    let room = l();
    assert!(!room.shares_ground(&rect(-6, 23, 1, 8, 5)));
    let above = rect(-10, 20, 1, 8, 8);
    assert!(room.shares_ground(&above));
    assert!(!room.overlaps(&above));
    let anchors = room.landing_anchors(&above);
    assert_eq!(anchors.len(), 1);
    assert!(anchors
        .iter()
        .all(|p| room.contains(*p) && above.contains(*p)));
    let u = Region::new(
        Box {
            x: 0,
            y: 0,
            z: 0,
            width: 9,
            depth: 9,
        },
        Some(FloorShape::polygon(vec![
            [0, 0],
            [3, 0],
            [3, 6],
            [6, 6],
            [6, 0],
            [9, 0],
            [9, 9],
            [0, 9],
        ])),
    )
    .unwrap();
    let cross = rect(0, 0, 1, 9, 3);
    let anchors = u.landing_anchors(&cross);
    assert_eq!(anchors.len(), 2);
    assert!(anchors.iter().all(|p| u.contains(*p) && cross.contains(*p)));
}

#[test]
fn malformed_unsupported_noncanonical_and_mismatched_shapes_fail_closed() {
    let good = l().to_json();
    let mut base = json!({"x":0,"y":0,"z":0,"width":8,"depth":8,"floor_shape":good});
    assert!(Region::of(base.as_object().unwrap()).is_ok());
    for bad in [
        json!("not JSON"),
        json!({"version":2,"type":"orthogonal_polygon","vertices":good["vertices"]}),
        json!({"version":1,"type":"circle","vertices":good["vertices"]}),
        json!({"version":1,"type":"orthogonal_polygon","vertices":[],"holes":[]}),
    ] {
        base["floor_shape"] = bad;
        assert!(Region::of(base.as_object().unwrap()).is_err());
    }
    for vertices in [
        vec![[0, 0], [8, 0], [7, 3], [4, 3], [4, 8], [0, 8]], // diagonal
        vec![[0, 0], [8, 0], [8, 3], [4, 3], [4, 8], [0, 8], [0, 0]], // explicit close
        vec![[0, 0], [0, 8], [4, 8], [4, 3], [8, 3], [8, 0]], // wrong winding
        vec![[8, 0], [8, 3], [4, 3], [4, 8], [0, 8], [0, 0]], // wrong start
        vec![
            [0, 0],
            [8, 0],
            [8, 8],
            [4, 8],
            [4, 0],
            [2, 0],
            [2, 8],
            [0, 8],
        ], // self-touch
        vec![[0, 0], [7, 0], [7, 3], [4, 3], [4, 8], [0, 8]], // loose bounds
    ] {
        base["floor_shape"] = json!({"version":1,"type":"orthogonal_polygon","vertices":vertices});
        assert!(Region::of(base.as_object().unwrap()).is_err(), "{base}");
    }
    base["floor_shape"] = good;
    base["x"] = json!(i64::MAX);
    assert!(Region::of(base.as_object().unwrap()).is_err());
    base["x"] = json!(0);
    base["z"] = json!(null);
    assert!(Region::of(base.as_object().unwrap()).is_err());
}

#[test]
fn null_shape_preserves_positions_and_the_next_random_draw() {
    let room = rect(-10, 20, 0, 8, 8);
    for seed in 0..1000 {
        let mut a = Random::new(seed);
        let mut b = Random::new(seed);
        assert_eq!(room.sample(&mut a), spot::inside(&room.bounds(), &mut b));
        assert_eq!(a.below(10000), b.below(10000));
    }
    let mut row = json!({"x":-10,"y":20,"z":0,"width":8,"depth":8})
        .as_object()
        .unwrap()
        .clone();
    for value in [None, Some(json!(null))] {
        if let Some(value) = value {
            row.insert("floor_shape".into(), value);
        }
        for id in 1..100 {
            let record = spot::Record::Character(id);
            let game = Some(spot::Game {
                playthrough_id: 7,
                story_now: 3600,
            });
            assert_eq!(
                spot::on_floor(3, &row, record, game),
                spot::place(3, Some(&room.bounds()), record, game)
            );
        }
    }
}

#[test]
fn tiling_sweep_keeps_union_edges_draws_conditions_and_every_placement() {
    let mut shaped = 0;
    let mut sizes = std::collections::BTreeSet::new();
    for id in 1..=300 {
        let place = Place {
            story_id: 1,
            id,
            name: "House",
            clock: 0,
            existing_locations: 1,
            footprint: Some((24, 24)),
            kind: Some("inn"),
            density: None,
        };
        let legacy = interior::lay_out(&place, None, None);
        let mut disabled = legacy.clone();
        shape_layout::apply(&mut disabled, &place, None).unwrap();
        assert_eq!(legacy, disabled);
        let mut layout = legacy.clone();
        shape_layout::apply(&mut layout, &place, Some(shape_layout::PROFILE)).unwrap();
        assert!(shape_layout::valid(&layout));
        assert_eq!(legacy.edges, layout.edges);
        assert_eq!(legacy.rooms.len(), layout.rooms.len());
        let mut again = legacy.clone();
        shape_layout::apply(&mut again, &place, Some(shape_layout::PROFILE)).unwrap();
        assert_eq!(layout, again);
        let mut areas = std::collections::BTreeMap::new();
        for (old, new) in legacy.rooms.iter().zip(&layout.rooms) {
            assert_eq!(
                (old.danger, &old.hazard, old.kind, &old.density),
                (new.danger, &new.hazard, new.kind, &new.density)
            );
            let region = Region::new(new.bounds, new.floor_shape.clone()).unwrap();
            *areas.entry(new.bounds.z).or_insert(0) += region.area();
            if let Some(shape) = region.shape() {
                shaped += 1;
                sizes.insert(shape.vertices.len());
            }
            assert!(region.contains(region.anchor()));
            for n in 0..20 {
                assert!(region.contains(region.sample(&mut Random::new(n))));
            }
        }
        assert!(areas.values().all(|a| *a == 24 * 24));
    }
    assert!(shaped > 100, "only {shaped} shapes");
    assert!(sizes.contains(&6), "L templates: {sizes:?}");
    assert!(sizes.contains(&8), "T/stepped templates: {sizes:?}");
}

#[test]
fn doctor_reports_manual_geometry_findings_without_changing_records() {
    let mut records = Records::from_json(&json!({
        "locations":[
            {"id":1,"story_id":1,"width":12,"depth":8},
            {"id":2,"story_id":1,"parent_location_id":1,"x":0,"y":0,"z":0,"width":8,"depth":8,"floor_shape":l().to_json()},
            {"id":3,"story_id":1,"parent_location_id":1,"x":4,"y":3,"z":1,"width":8,"depth":5}
        ],
        "items":[{"id":1,"location_id":2,"x":7,"y":7}],
        "characters":[{"id":1,"location_id":2,"x":2,"y":2}],
        "location_connections":[{"id":1,"location_id":2,"connected_location_id":3},{"id":2,"location_id":3,"connected_location_id":2}]
    }));
    let before = records.table("locations").to_vec();
    let findings = renderedstep_engine::region::findings(&records, 1);
    assert!(findings.iter().all(|f| f.remedy == "manual"));
    assert!(findings.iter().any(|f| f.code == "outside_occupied_floor"));
    assert!(findings
        .iter()
        .any(|f| f.code == "stairs_without_occupied_overlap"));
    assert_eq!(records.table("locations"), before);
    records.set("locations", 2, "floor_shape", json!({"version":9}));
    assert!(renderedstep_engine::region::findings(&records, 1)
        .iter()
        .any(|f| f.code == "invalid_floor_shape"));
}
