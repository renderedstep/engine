//! Footprints: placement by footprint lands a thing of one pace by one
//! where the single-cell roll always put it, keeps every footprint clear of
//! the others and inside the walls, and is the same every time; the
//! backfill gives a spot to every world thing and person a laid-out room
//! holds with none, and a game's copy its world row's spot, and finds
//! nothing the second time; the doctor reports a footprint past the floor
//! and two on the same floor; and across every world the sweep plays, the
//! backfill leaves the doctor nothing to report it did not report before.

use renderedstep_engine::boxes::Box;
use renderedstep_engine::engine::Engine;
use renderedstep_engine::footprint::{self, Footprint, Rect, OUT_OF_BOUNDS, OVERLAP};
use renderedstep_engine::parity::open_world;
use renderedstep_engine::records::{id, Records};
use renderedstep_engine::region::Region;
use renderedstep_engine::spot::{self, Record};
use serde_json::{json, Value};
use std::path::Path;

fn kitchen() -> Box {
    Box {
        x: 0,
        y: 0,
        z: 0,
        width: 6,
        depth: 5,
    }
}

#[test]
fn a_thing_of_one_pace_in_an_empty_room_lands_where_the_single_cell_roll_puts_it() {
    let room = kitchen();
    let region = Region::new(room, None).unwrap();
    for story in 1..4 {
        for row in 1..60 {
            for record in [Record::Item(row), Record::Character(row)] {
                let fitted = spot::fit(story, &region, record, None, footprint::ONE, &[], &[]);
                assert_eq!(Some(fitted), spot::place(story, Some(&room), record, None));
            }
        }
    }
}

#[test]
fn footprints_fit_inside_the_walls_clear_of_each_other_and_the_same_every_time() {
    let region = Region::new(kitchen(), None).unwrap();
    let sizes = [
        (2, 1),
        (2, 1),
        (1, 1),
        (3, 1),
        (1, 1),
        (2, 1),
        (1, 1),
        (1, 1),
        (1, 1),
        (1, 1),
    ];
    let lay = || {
        let mut taken: Vec<Rect> = Vec::new();
        for (row, (width, depth)) in sizes.iter().enumerate() {
            let footprint = Footprint {
                width: *width,
                depth: *depth,
            };
            let at = spot::fit(
                1,
                &region,
                Record::Item(row as i64 + 1),
                None,
                footprint,
                &taken,
                &[],
            );
            taken.push(Rect::at(at, footprint));
        }
        taken
    };
    let taken = lay();
    for (index, rect) in taken.iter().enumerate() {
        assert!(rect.inside(&region), "{rect:?} is past the walls");
        for other in &taken[..index] {
            assert!(!rect.overlaps(other), "{rect:?} overlaps {other:?}");
        }
    }
    assert_eq!(taken, lay());
}

/// What a kit stands in a room of a kind -- its pieces as they come up, for
/// a hundred room names -- packs clear of each other into the smallest room
/// of that kind's size band whenever the pieces' floor leaves a third of the
/// room to stand in, so the table never asks a room written to its sort to
/// stand one piece on another while there is floor to spare.
#[test]
fn what_a_kit_stands_packs_into_the_smallest_room_of_its_kind() {
    let sizes = renderedstep_engine::data::location_size();
    for (kind, _) in &renderedstep_engine::data::kits().kinds {
        let sides = sizes
            .kinds
            .iter()
            .find(|(sort, _)| sort == kind)
            .map_or(sizes.default, |(_, sides)| *sides);
        let room = Box {
            x: 0,
            y: 0,
            z: 0,
            width: sides.width.0,
            depth: sides.depth.0,
        };
        let region = Region::new(room, None).unwrap();
        for name in 0..100 {
            let pieces: Vec<Footprint> =
                renderedstep_engine::kit::roll(&format!("room {name}"), Some(kind), None)
                    .into_iter()
                    .filter(|thing| thing.within.is_none() && thing.tier == "fixture")
                    .map(|thing| footprint::of_name(&thing.name))
                    .collect();
            let floor: i64 = pieces.iter().map(|f| f.width * f.depth).sum();
            if floor * 3 > room.width * room.depth * 2 {
                continue;
            }
            let mut taken: Vec<Rect> = Vec::new();
            for (row, footprint) in pieces.into_iter().enumerate() {
                let at = spot::fit(
                    1,
                    &region,
                    Record::Item(row as i64 + 1),
                    None,
                    footprint,
                    &taken,
                    &[],
                );
                let rect = Rect::at(at, footprint);
                assert!(
                    rect.inside(&region) && taken.iter().all(|other| !rect.overlaps(other)),
                    "{kind}, room {name}: a {} by {} piece does not fit in {} by {}",
                    footprint.width,
                    footprint.depth,
                    room.width,
                    room.depth
                );
                taken.push(rect);
            }
        }
    }
}

#[test]
fn a_room_with_no_floor_left_still_answers_a_spot_inside_it() {
    let region = Region::new(kitchen(), None).unwrap();
    let everything = [Rect {
        x: 0,
        y: 0,
        width: 6,
        depth: 5,
    }];
    let at = spot::fit(
        1,
        &region,
        Record::Item(1),
        None,
        footprint::ONE,
        &everything,
        &[],
    );
    assert!(region.contains(at));
}

/// The Marsh Kitchen as the game holds it before footprints: ten things on
/// the floor and four lying on them, none with a spot, a woman in it, the
/// protagonist with her, and one game's copies of two of the things.
fn marsh_kitchen() -> Records {
    let item = |id: i64, name: &str, within: Option<i64>| {
        json!({"id": id, "name": name, "location_id": 1, "playthrough_id": null,
               "character_id": null, "within_id": within, "template_id": null,
               "kit_key": null, "x": null, "y": null})
    };
    let mut items: Vec<Value> = [
        (8, "stove"),
        (9, "table"),
        (10, "two chairs"),
        (11, "shelf"),
        (12, "peg"),
        (56, "box bed"),
        (57, "crock of oats"),
        (58, "father's chair"),
        (59, "sack of potatoes"),
        (60, "water bucket"),
    ]
    .into_iter()
    .map(|(id, name)| item(id, name, None))
    .collect();
    items.push(item(2, "Ida's coat", Some(12)));
    items.push(item(13, "kettle", Some(8)));
    items.push(item(14, "two tin cups", Some(11)));
    items.push(item(15, "tea tin", Some(11)));
    let mut bed = item(56, "box bed", None);
    bed["footprint_width"] = json!(2);
    bed["footprint_depth"] = json!(1);
    items.retain(|row| row["id"] != json!(56));
    items.push(bed);
    for (copy, template) in [(16, 8), (17, 9)] {
        let mut row = item(copy, "copy", None);
        row["playthrough_id"] = json!(1);
        row["template_id"] = json!(template);
        items.push(row);
    }
    items.sort_by_key(|row| row["id"].as_i64());
    Records::from_json(&json!({
        "stories": [{"id": 1}],
        "locations": [{"id": 1, "story_id": 1, "name": "The Marsh Kitchen",
                       "x": 0, "y": 0, "z": 0, "width": 6, "depth": 5}],
        "items": items,
        "characters": [
            {"id": 1, "fullname": "Ida Marsh", "location_id": 1, "is_protagonist": true, "x": null, "y": null},
            {"id": 2, "fullname": "Annis Marsh", "location_id": 1, "is_protagonist": false, "x": null, "y": null}
        ]
    }))
}

#[test]
fn the_backfill_places_the_kitchen_with_room_to_stand_and_its_copies_where_the_world_put_them() {
    let records = marsh_kitchen();
    let placed = footprint::backfill(&records, 1);
    assert_eq!(placed.len(), 1);
    let room = &placed[0];
    assert_eq!(room.location, 1);
    let things: Vec<i64> = room.items.iter().map(|(row, _)| *row).collect();
    assert_eq!(things, vec![8, 9, 10, 11, 12, 56, 57, 58, 59, 60]);
    assert_eq!(
        room.people.iter().map(|(row, _)| *row).collect::<Vec<_>>(),
        vec![2]
    );
    let region = Region::new(kitchen(), None).unwrap();
    let mut rects: Vec<Rect> = room
        .items
        .iter()
        .map(|(row, at)| {
            let footprint = match *row {
                9 | 56 => Footprint { width: 2, depth: 1 },
                _ => footprint::ONE,
            };
            Rect::at(*at, footprint)
        })
        .collect();
    rects.extend(
        room.people
            .iter()
            .map(|(_, at)| Rect::at(*at, footprint::PERSON)),
    );
    for (index, rect) in rects.iter().enumerate() {
        assert!(rect.inside(&region));
        for other in &rects[..index] {
            assert!(!rect.overlaps(other), "{rect:?} overlaps {other:?}");
        }
    }
    let covered: i64 = rects.iter().map(|r| r.width * r.depth).sum();
    assert_eq!(
        covered, 13,
        "twelve things' and a person's floor, of thirty cells"
    );
    let spot_of = |row: i64| {
        room.items
            .iter()
            .find(|(r, _)| *r == row)
            .map(|(_, at)| *at)
    };
    assert_eq!(
        room.copies,
        vec![(16, spot_of(8).unwrap()), (17, spot_of(9).unwrap())]
    );
}

#[test]
fn the_doctor_reports_a_footprint_past_the_floor_and_two_on_the_same_floor() {
    let mut dump = json!({
        "stories": [{"id": 1}],
        "locations": [{"id": 1, "story_id": 1, "name": "The Marsh Kitchen",
                       "x": 0, "y": 0, "z": 0, "width": 6, "depth": 5}],
        "items": [
            {"id": 9, "name": "table", "location_id": 1, "x": 5, "y": 0},
            {"id": 10, "name": "stove", "location_id": 1, "x": 2, "y": 2}
        ],
        "characters": [
            {"id": 2, "fullname": "Annis Marsh", "location_id": 1, "x": 2, "y": 2}
        ]
    });
    let found = footprint::findings(&Records::from_json(&dump), 1);
    let codes: Vec<(&str, (&str, i64))> = found.iter().map(|f| (f.code, f.subject)).collect();
    assert_eq!(
        codes,
        vec![(OUT_OF_BOUNDS, ("items", 9)), (OVERLAP, ("characters", 2))]
    );
    dump["items"][0]["x"] = json!(4);
    dump["characters"][0]["x"] = json!(0);
    assert!(footprint::findings(&Records::from_json(&dump), 1).is_empty());
}

fn worlds() -> Vec<String> {
    let mut worlds: Vec<String> =
        std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds"))
            .expect("the world fixtures")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .path()
                    .file_stem()
                    .expect("a name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
    worlds.sort();
    worlds
}

fn open(world: &str) -> Engine {
    let sql = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("parity/worlds/{world}.sql")),
    )
    .expect("the world fixture");
    open_world(&sql).unwrap()
}

#[test]
fn across_every_sweep_world_the_backfill_adds_no_finding_and_runs_once() {
    for world in worlds() {
        let mut engine = open(&world);
        let stories: Vec<i64> = engine
            .store()
            .load()
            .unwrap()
            .select("stories", |_| true)
            .into_iter()
            .map(id)
            .collect();
        for story in stories {
            let before = engine.footprint_findings(story).unwrap().len();
            engine.place_unplaced(story, false).unwrap();
            let after = engine.footprint_findings(story).unwrap();
            assert!(
                after.len() <= before,
                "{world}: the backfill left {after:?}"
            );
            assert!(
                engine.place_unplaced(story, false).unwrap().is_empty(),
                "{world}: a second backfill found more"
            );
        }
    }
}

#[test]
fn a_dry_run_says_what_it_would_place_and_writes_nothing() {
    for world in worlds() {
        let mut engine = open(&world);
        let stories: Vec<i64> = engine
            .store()
            .load()
            .unwrap()
            .select("stories", |_| true)
            .into_iter()
            .map(id)
            .collect();
        for story in stories {
            let dry = engine.place_unplaced(story, true).unwrap();
            assert_eq!(engine.place_unplaced(story, true).unwrap(), dry, "{world}");
            assert_eq!(engine.place_unplaced(story, false).unwrap(), dry, "{world}");
        }
    }
}
