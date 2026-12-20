//! Exact, free snapshots for both audiences. No model supplies geometry.
use renderedstep_engine::{
    boxes::Box,
    interior::Room,
    plan::Plan,
    records::Records,
    region::{FloorShape, Region},
};
use serde_json::json;

fn l() -> FloorShape {
    FloorShape::polygon(vec![[0, 0], [8, 0], [8, 3], [4, 3], [4, 8], [0, 8]])
}
fn records() -> Records {
    Records::from_json(&json!({"locations":[
        {"id":1,"name":"The Old House","width":12,"depth":8},
        {"id":2,"parent_location_id":1,"name":"The Crooked Hall","x":0,"y":0,"z":0,"width":8,"depth":8,"floor_shape":l()},
        {"id":3,"parent_location_id":1,"name":"The Back Room","x":4,"y":3,"z":0,"width":8,"depth":5}
    ],"location_connections":[
        {"id":1,"location_id":2,"connected_location_id":3},
        {"id":2,"location_id":3,"connected_location_id":2}
    ]}))
}
fn room(shape: Option<FloorShape>, width: i64, depth: i64) -> Room {
    Room {
        name: "The Crooked Hall".into(),
        bounds: Box {
            x: 0,
            y: 0,
            z: 0,
            width,
            depth,
        },
        floor_shape: shape,
        danger: "safe",
        hazard: None,
        kind: None,
        density: None,
    }
}

#[test]
fn worked_l_snapshots_every_writer_and_narrator_sentence_and_the_stub_teaser() {
    let records = records();
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(
        format!(
            "{}\n{}\n",
            room(Some(l()), 8, 8).teaser("The Old House"),
            plan.sentences().join("\n")
        ),
        include_str!("fixtures/shape-writer.txt")
    );
    assert_eq!(
        format!("{}\n", plan.narrator_sentences().join("\n")),
        include_str!("fixtures/shape-narrator.txt")
    );
    assert_eq!(
        plan.to_json(),
        json!({
            "room":"The Crooked Hall","place":"The Old House","storey":0,"place_width":12,"place_depth":8,"width":8,"depth":8,
            "doors":[{"wall":"east","to":"The Back Room","segment":{"from":[4,3],"to":[4,8]}}],"stairs":[],"other_ways_out":[],
            "floor_shape":l(),"area":44,"label_anchor":[4,1],
            "coordinate_frame":{"origin":"north-west corner of enclosing rectangle","x":"east","y":"south","unit":"paces"}
        })
    );
    let back = Plan::of(&records, records.find("locations", 3).unwrap()).unwrap();
    assert_eq!(
        back.to_json()["doors"][0],
        json!({"wall":"west","to":"The Crooked Hall","segment":{"from":[0,0],"to":[0,5]}})
    );
    assert!(back
        .to_prompt()
        .contains("a door in the west wall, to The Crooked Hall"));
}

#[test]
fn t_and_stepped_words_are_geometry_derived_and_snapshot_the_size_and_teaser() {
    for (vertices, label, area) in [
        (
            vec![
                [0, 0],
                [9, 0],
                [9, 3],
                [6, 3],
                [6, 9],
                [3, 9],
                [3, 3],
                [0, 3],
            ],
            "T-shaped",
            45,
        ),
        (
            vec![
                [0, 0],
                [3, 0],
                [3, 6],
                [6, 6],
                [6, 0],
                [9, 0],
                [9, 9],
                [0, 9],
            ],
            "stepped",
            63,
        ),
    ] {
        let shape = FloorShape::polygon(vertices.clone());
        let mut records = records();
        records.set("locations", 2, "floor_shape", json!(shape));
        records.set("locations", 2, "width", json!(9));
        records.set("locations", 2, "depth", json!(9));
        records.set("locations", 1, "depth", json!(9));
        records.set_table("location_connections", vec![]);
        // Misleading names/prose cannot select geometry vocabulary.
        records.set("locations", 2, "name", json!("The Rectangular Chamber"));
        records.set(
            "locations",
            2,
            "description",
            json!("A perfectly rectangular room."),
        );
        let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
        assert_eq!(plan.sentences()[0],format!("This room has a {label} floor, occupying {area} square paces within an enclosing rectangle 9 paces east to west and 9 paces north to south."));
        assert_eq!(
            plan.narrator_sentences(),
            vec![
                format!("This is a {label} room."),
                "It is on storey 0 of The Old House; storey 0 is the ground floor.".into(),
                "Nothing leads out of this room yet.".into()
            ]
        );
        assert_eq!(room(Some(shape),9,9).teaser("The Old House"),format!("A room inside The Old House, with a {label} floor occupying {area} square paces on storey 0."));
        // All reflections/quarter turns keep the same closed label.
        for swap in [false, true] {
            for flip_x in [false, true] {
                for flip_y in [false, true] {
                    let ring = vertices
                        .iter()
                        .map(|&[x, y]| {
                            let (x, y) = (
                                if flip_x { 9 - x } else { x },
                                if flip_y { 9 - y } else { y },
                            );
                            if swap {
                                [y, x]
                            } else {
                                [x, y]
                            }
                        })
                        .collect();
                    let region = Region::new(
                        Box {
                            x: 0,
                            y: 0,
                            z: 0,
                            width: 9,
                            depth: 9,
                        },
                        Some(FloorShape::polygon(ring)),
                    )
                    .unwrap();
                    assert_eq!(region.shape_words(), Some(("a", label)));
                }
            }
        }
    }
}

#[test]
fn unknown_connections_and_no_exits_keep_the_exact_existing_fallbacks() {
    let mut records = records();
    records.set("locations", 3, "parent_location_id", json!(null));
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    let expected="Its ways out: a way out to The Back Room, which is outside The Old House. Those are every way out of this room.";
    assert_eq!(plan.sentences().last().unwrap(), expected);
    assert_eq!(plan.narrator_sentences().last().unwrap(), expected);
    records.set_table("location_connections", vec![]);
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(
        plan.sentences().last().unwrap(),
        "Nothing leads out of this room yet."
    );
    assert_eq!(
        plan.narrator_sentences().last().unwrap(),
        "Nothing leads out of this room yet."
    );
}

#[test]
fn stairs_use_real_overlap_not_recesses_or_arbitrary_label_anchors() {
    let mut records = records();
    records.set("locations", 3, "z", json!(1));
    // The back room is above the recess, not above occupied floor.
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(
        plan.narrator_sentences()[2],
        "Its ways out: a way out to The Back Room. Those are every way out of this room."
    );
    assert_eq!(plan.to_json()["stairs"], json!([]));
    for (column, value) in [("x", 0), ("y", 0), ("width", 4), ("depth", 3)] {
        records.set("locations", 3, column, json!(value));
    }
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    let expected="Its ways out: a stair up to The Back Room, on storey 1, in the north-west of this room. Those are every way out of this room, and no other wall of it holds a door.";
    assert_eq!(plan.sentences()[4], expected);
    assert_eq!(plan.narrator_sentences()[2], expected);
    assert_eq!(
        plan.to_json()["stairs"][0]["overlap_anchors"],
        json!([[2, 1]])
    );
    records.set("locations", 3, "z", json!(-1));
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(plan.narrator_sentences()[2],"Its ways out: a stair down to The Back Room, on storey -1, in the north-west of this room. Those are every way out of this room, and no other wall of it holds a door.");
    // A complete overlapping storey does not prove a north-edge landing.
    records.set("locations", 3, "width", json!(8));
    records.set("locations", 3, "depth", json!(8));
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(plan.narrator_sentences()[2],"Its ways out: a stair down to The Back Room, on storey -1. Those are every way out of this room, and no other wall of it holds a door.");
}

#[test]
fn missing_null_and_explicit_rectangle_keep_the_old_sentences_and_draws() {
    let mut records = records();
    for (key, n) in [("x", 8), ("y", 0), ("width", 4), ("depth", 8)] {
        records.set("locations", 3, key, json!(n));
    }
    let rectangle = FloorShape::polygon(vec![[0, 0], [8, 0], [8, 8], [0, 8]]);
    let expected="This room is 8 by 8 paces -- about 12 by 12 metres. It is on storey 0 of The Old House, which is 12 by 8 paces across; storey 0 is the ground floor. Its ways out: a door in the east wall, to The Back Room. Those are every way out of this room, and no other wall of it holds a door.";
    for shape in [json!(null), json!(rectangle)] {
        records.set("locations", 2, "floor_shape", shape);
        let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
        assert_eq!(plan.to_prompt(), expected);
        assert_eq!(plan.to_narrator_prompt(), expected);
    }
    let mut rows = records.table("locations").to_vec();
    for row in &mut rows {
        row.remove("floor_shape");
    }
    records.set_table("locations", rows);
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(plan.to_prompt(), expected);
    assert_eq!(plan.to_narrator_prompt(), expected);
    assert_eq!(
        plan.to_json(),
        json!({
            "room":"The Crooked Hall","place":"The Old House","storey":0,"place_width":12,"place_depth":8,
            "width":8,"depth":8,"doors":[{"wall":"east","to":"The Back Room"}],"stairs":[],"other_ways_out":[]
        })
    );
    assert_eq!(
        room(None, 8, 8).teaser("The Old House"),
        "A room inside The Old House, 8 by 8 paces on storey 0."
    );
    assert_eq!(
        room(Some(rectangle.clone()), 8, 8).teaser("The Old House"),
        room(None, 8, 8).teaser("The Old House")
    );
    let region = Region::new(
        Box {
            x: 0,
            y: 0,
            z: 0,
            width: 8,
            depth: 8,
        },
        Some(rectangle),
    )
    .unwrap();
    for seed in 0..100 {
        let mut a = renderedstep_engine::random::Random::new(seed);
        let mut b = renderedstep_engine::random::Random::new(seed);
        assert_eq!(
            region.sample(&mut a),
            renderedstep_engine::spot::inside(&region.bounds(), &mut b)
        );
        assert_eq!(a.below(1000), b.below(1000));
    }
}

#[test]
fn a_disconnected_stair_overlap_never_claims_a_single_bearing() {
    let mut records = records();
    records.set(
        "locations",
        2,
        "floor_shape",
        json!(FloorShape::polygon(vec![
            [0, 0],
            [3, 0],
            [3, 6],
            [6, 6],
            [6, 0],
            [9, 0],
            [9, 9],
            [0, 9]
        ])),
    );
    for (key, n) in [("width", 9), ("depth", 9)] {
        records.set("locations", 2, key, json!(n));
    }
    for (key, n) in [("x", 0), ("y", 0), ("z", 1), ("width", 9), ("depth", 3)] {
        records.set("locations", 3, key, json!(n));
    }
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(plan.narrator_sentences()[2], "Its ways out: a stair up to The Back Room, on storey 1. Those are every way out of this room, and no other wall of it holds a door.");
    assert_eq!(
        plan.to_json()["stairs"][0]["overlap_anchors"],
        json!([[1, 1], [7, 1]])
    );
}

#[test]
fn a_connection_and_furniture_inside_the_missing_corner_fail_geometry_checks() {
    let mut records = records();
    for (key, n) in [("x", 5), ("y", 4), ("width", 2), ("depth", 2)] {
        records.set("locations", 3, key, json!(n));
    }
    for who in [1, 2, 3] {
        records.set("locations", who, "story_id", json!(1));
    }
    records.push(
        "items",
        json!({"id":1,"location_id":2,"x":5,"y":4,"name":"invented chair"})
            .as_object()
            .unwrap()
            .clone(),
    );
    let plan = Plan::of(&records, records.find("locations", 2).unwrap()).unwrap();
    assert_eq!(plan.to_json()["doors"], json!([]));
    let findings = renderedstep_engine::region::findings(&records, 1);
    assert!(findings
        .iter()
        .any(|f| f.code == "door_without_shared_floor_wall"));
    assert!(findings.iter().any(|f| f.code == "outside_occupied_floor"));
}

#[test]
fn real_writer_and_turn_requests_use_different_geometry_blocks_without_extra_calls() {
    use renderedstep_engine::{
        identity, narration, parity::open_world, playthrough::Game, realization::Realization,
    };
    let mut engine=open_world(&format!("{}{} UPDATE locations SET width=12 WHERE id=1000000004; UPDATE locations SET width=8 WHERE id=1000000002; DELETE FROM location_connections WHERE id IN (1000000003,1000000004);",
        include_str!("../parity/worlds/a-turn-at-the-gate.sql"),include_str!("fixtures/rectilinear.sql"))).unwrap();
    let game = engine.start(1_000_000_001).unwrap();
    let records = engine.store().load().unwrap();
    let here = records.find("locations", 1_000_000_001).unwrap();
    let writer = Realization {
        records: &records,
        location: here,
        slots: vec![],
    }
    .request(None);
    let narration = narration::call(
        Game::new(&records, game),
        "look around",
        None,
        Some("look"),
        None,
    )
    .to_request();
    let writer_text = writer.to_string();
    let narrator_text = narration.to_string();
    for sentence in include_str!("fixtures/shape-writer.txt").lines() {
        assert!(writer_text.contains(sentence), "{sentence}");
    }
    for sentence in include_str!("fixtures/shape-narrator.txt").lines() {
        assert!(narrator_text.contains(sentence), "{sentence}");
    }
    for excluded in [
        "enclosing rectangle",
        "floor boundary",
        "wall segment",
        "(4, 3)",
        "ahead of you",
        "within view",
    ] {
        assert!(!narrator_text.contains(excluded), "{excluded}");
    }
    assert!(!writer_text.contains("This room is 8 by 8 paces"));
    let mut plain = records.clone();
    plain.set("locations", 1_000_000_001, "floor_shape", json!(null));
    let plain_writer = Realization {
        records: &plain,
        location: plain.find("locations", 1_000_000_001).unwrap(),
        slots: vec![],
    }
    .request(None);
    let plain_narration = narration::call(
        Game::new(&plain, game),
        "look around",
        None,
        Some("look"),
        None,
    )
    .to_request();
    assert_ne!(identity::digest(&writer), identity::digest(&plain_writer));
    assert_ne!(
        identity::digest(&narration),
        identity::digest(&plain_narration)
    );
    // The broad instruction/scaffold version is not a digest of scene facts.
    assert_eq!(narration["system"], plain_narration["system"]);
}
