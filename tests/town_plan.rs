//! A town laid out from a designed plan read from the database: A Town of
//! Three Streets (Thornwick) given `town_strips` and `plots` rows as the
//! game's migration declares them, laid out as the world's loader would,
//! and the rows read back.

use renderedstep_engine::boxes::{Box, Spot};
use renderedstep_engine::engine::Engine;
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::records::{id, int, text, Records};
use renderedstep_engine::spot::{place, Record};
use renderedstep_engine::turn::town::LaidTown;
use std::path::Path;

const THE_SHRINE: i64 = 1_000_000_002;
const THORNWICK: i64 = 1_000_000_003;
const THE_INN: i64 = 1_000_000_004;
const THE_SMITHY: i64 = 1_000_000_005;
const TOWN_ROW: i64 = 1_000_000_001;

/// The two tables exactly as the game's migration leaves them in SQLite,
/// before a strip had a name or a street: the world's own copies, which
/// carry those columns, dropped first.
const TABLES: &str = r#"
DROP TABLE "plots";
DROP TABLE "town_strips";
CREATE TABLE "town_strips" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "town_id" integer NOT NULL, "position" integer NOT NULL, "kind" varchar NOT NULL, "x" integer NOT NULL, "y" integer NOT NULL, "width" integer NOT NULL, "depth" integer NOT NULL, "created_at" datetime(6) NOT NULL, "updated_at" datetime(6) NOT NULL, CONSTRAINT "fk_rails_2a0fa1971f"
FOREIGN KEY ("town_id")
  REFERENCES "towns" ("id")
 ON DELETE CASCADE);
CREATE UNIQUE INDEX "index_town_strips_on_town_id_and_position" ON "town_strips" ("town_id", "position");
CREATE TABLE "plots" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "town_id" integer NOT NULL, "position" integer NOT NULL, "strip" integer NOT NULL, "side" varchar NOT NULL, "x" integer NOT NULL, "y" integer NOT NULL, "width" integer NOT NULL, "depth" integer NOT NULL, "door_x" integer NOT NULL, "door_y" integer NOT NULL, "kind" varchar, "building_id" integer, "street_id" integer, "created_at" datetime(6) NOT NULL, "updated_at" datetime(6) NOT NULL, CONSTRAINT "fk_rails_9f212bc7d2"
FOREIGN KEY ("town_id")
  REFERENCES "towns" ("id")
 ON DELETE CASCADE, CONSTRAINT "fk_rails_cc75e0acb7"
FOREIGN KEY ("building_id")
  REFERENCES "locations" ("id")
 ON DELETE SET NULL, CONSTRAINT "fk_rails_f5ec623466"
FOREIGN KEY ("street_id")
  REFERENCES "locations" ("id")
 ON DELETE SET NULL);
CREATE UNIQUE INDEX "index_plots_on_building_id" ON "plots" ("building_id");
CREATE INDEX "index_plots_on_street_id" ON "plots" ("street_id");
CREATE UNIQUE INDEX "index_plots_on_town_id_and_position" ON "plots" ("town_id", "position");
"#;

/// A square, then a street running east from it 60 paces long, which the
/// reader cuts into two stretches. The Shrine stands north of the street's
/// west end, the Smithy south of it, and a plot with no building and no
/// kind south of its east end. The Inn has no plot.
const PLAN: &str = "
INSERT INTO town_strips VALUES(1, 1000000001, 0, 'square', 0, 0, 20, 20, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO town_strips VALUES(2, 1000000001, 1, 'street', 20, 6, 60, 8, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO plots VALUES(1, 1000000001, 0, 1, 'north', 24, 0, 12, 6, 27, 5, NULL, 1000000002, NULL, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO plots VALUES(2, 1000000001, 1, 1, 'south', 24, 14, 8, 8, 29, 14, NULL, 1000000005, NULL, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO plots VALUES(3, 1000000001, 2, 1, 'south', 64, 14, 8, 8, 66, 14, NULL, NULL, NULL, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
";

fn laid() -> (Engine, Records) {
    let (engine, moved) = laid_with("");
    assert!(moved.is_empty(), "nothing was laid out before");
    let records = engine.store().load().unwrap();
    (engine, records)
}

/// The world with the plan and `extra` SQL, its town laid out; and the
/// rooms the layout moved.
fn laid_with(extra: &str) -> (Engine, Vec<i64>) {
    let (engine, town) = laid_town(extra);
    (engine, town.moved)
}

/// The world with the plan and `extra` SQL, and its one town as laid out.
fn laid_town(extra: &str) -> (Engine, LaidTown) {
    let world = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-town-of-three-streets.sql"),
    )
    .expect("a world fixture");
    let mut engine = open_world(&format!("{world}\n{TABLES}\n{PLAN}\n{extra}")).unwrap();
    let story = engine
        .story_titled(&format!("A Town of Three Streets{TITLE_SUFFIX}"))
        .unwrap();
    let mut towns = engine.lay_out_towns(story, false).unwrap();
    assert_eq!(towns.len(), 1);
    (engine, towns.remove(0))
}

/// The Smithy laid out before its town had a plan with its entry against
/// its north wall's opposite, the south: its plot fronts the street north of
/// it, so the entry is mirrored onto the north wall, and the rooms that
/// moved are said.
#[test]
fn an_entry_against_the_far_wall_is_mirrored_onto_the_frontage() {
    let rooms = "
INSERT INTO locations (id, story_id, name, parent_location_id, created_at, updated_at, x, y, z, width, depth)
  VALUES (1000000090, 1000000001, 'The Forge', 1000000005, '2026-12-22 00:00:00', '2026-12-22 00:00:00', 0, 5, 0, 8, 3);
INSERT INTO locations (id, story_id, name, parent_location_id, created_at, updated_at, x, y, z, width, depth)
  VALUES (1000000091, 1000000001, 'The Smithy Store', 1000000005, '2026-12-22 00:00:00', '2026-12-22 00:00:00', 0, 0, 0, 8, 5);
";
    let (engine, moved) = laid_with(rooms);
    assert_eq!(moved, [1_000_000_090, 1_000_000_091]);
    let records = engine.store().load().unwrap();
    let y = |room: i64| int(records.find("locations", room).unwrap(), "y").unwrap();
    assert_eq!((y(1_000_000_090), y(1_000_000_091)), (0, 3));
}

/// The Shrine laid out before its town had a plan, its entry along its
/// north wall: laid out with the plan, it is turned to the street its plot
/// fronts, south of it, so its entry stands on its south wall; both rooms
/// moved, and said so, and their sizes kept.
#[test]
fn a_building_laid_out_before_its_plan_is_turned_to_its_frontage() {
    let rooms = "
INSERT INTO locations (id, story_id, name, parent_location_id, created_at, updated_at, x, y, z, width, depth)
  VALUES (1000000090, 1000000001, 'The Shrine Porch', 1000000002, '2026-12-22 00:00:00', '2026-12-22 00:00:00', 0, 0, 0, 12, 4);
INSERT INTO locations (id, story_id, name, parent_location_id, created_at, updated_at, x, y, z, width, depth)
  VALUES (1000000091, 1000000001, 'The Shrine Sanctum', 1000000002, '2026-12-22 00:00:00', '2026-12-22 00:00:00', 0, 4, 0, 12, 6);
";
    let (engine, moved) = laid_with(rooms);
    assert_eq!(moved, [1_000_000_090, 1_000_000_091]);
    let records = engine.store().load().unwrap();
    let at = |room: i64| {
        let row = records.find("locations", room).unwrap();
        (int(row, "y").unwrap(), int(row, "depth").unwrap())
    };
    assert_eq!(
        at(1_000_000_090),
        (6, 4),
        "the entry against the south wall"
    );
    assert_eq!(at(1_000_000_091), (0, 6));
}

fn streets(records: &Records) -> Vec<i64> {
    let mut streets: Vec<i64> = records
        .select("locations", |row| {
            int(row, "parent_location_id") == Some(THORNWICK) && int(row, "x").is_some()
        })
        .into_iter()
        .map(id)
        .collect();
    streets.sort_unstable();
    streets
}

fn plot(records: &Records, row: i64) -> &renderedstep_engine::records::Row {
    records.find("plots", row).unwrap()
}

/// The square and the street cut into two stretches of 30 paces, with the
/// plan's own kinds; the town's footprint the plan's extent.
#[test]
fn the_strips_are_the_rooms_and_a_long_one_is_cut_into_stretches() {
    let (_engine, records) = laid();
    let streets = streets(&records);
    assert_eq!(streets.len(), 3);
    let boxes: Vec<(Option<&str>, i64, i64, i64)> = streets
        .iter()
        .map(|room| {
            let row = records.find("locations", *room).unwrap();
            (
                text(row, "kind"),
                int(row, "x").unwrap(),
                int(row, "width").unwrap(),
                int(row, "depth").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        boxes,
        [
            (Some("square"), 0, 20, 20),
            (Some("street"), 20, 30, 8),
            (Some("street"), 50, 30, 8)
        ]
    );
    let town = records.find("locations", THORNWICK).unwrap();
    assert_eq!(
        (int(town, "width"), int(town, "depth")),
        (Some(80), Some(22))
    );
}

/// Each plot is written back with the stretch it fronts, nearest its door:
/// the Shrine's and the Smithy's the west stretch, the empty plot's the
/// east one, dealt a lot that the plot now names. Each building the plan
/// stands is joined to its stretch, and the Inn, with no plot, to some
/// street of the town.
#[test]
fn each_plot_records_its_stretch_and_the_lot_dealt_onto_it() {
    let (_engine, records) = laid();
    let streets = streets(&records);
    assert_eq!(int(plot(&records, 1), "street_id"), Some(streets[1]));
    assert_eq!(int(plot(&records, 2), "street_id"), Some(streets[1]));
    assert_eq!(int(plot(&records, 3), "street_id"), Some(streets[2]));
    assert_eq!(int(plot(&records, 1), "building_id"), Some(THE_SHRINE));
    assert_eq!(int(plot(&records, 2), "building_id"), Some(THE_SMITHY));
    let lot = int(plot(&records, 3), "building_id").expect("the empty plot is dealt a lot");
    let lot_row = records.find("locations", lot).unwrap();
    assert_eq!(int(lot_row, "parent_location_id"), Some(THORNWICK));
    assert_eq!(
        (int(lot_row, "width"), int(lot_row, "depth")),
        (Some(8), Some(8))
    );
    let joined = |from: i64, to: i64| {
        records
            .first("location_connections", |edge| {
                int(edge, "location_id") == Some(from)
                    && int(edge, "connected_location_id") == Some(to)
            })
            .is_some()
    };
    assert!(joined(streets[1], THE_SHRINE) && joined(THE_SHRINE, streets[1]));
    assert!(joined(streets[1], THE_SMITHY) && joined(THE_SMITHY, streets[1]));
    assert!(joined(streets[2], lot) && joined(lot, streets[2]));
    assert!(streets.iter().any(|street| joined(*street, THE_INN)));
    // A designed plan deals lots only onto its plots.
    let lots = records
        .select("locations", |row| {
            int(row, "parent_location_id") == Some(THORNWICK) && int(row, "x").is_none()
        })
        .into_iter()
        .filter(|row| ![THE_SMITHY].contains(&id(row)))
        .count();
    assert_eq!(lots, 1);
}

/// The names a designer gives the strips, in the column the game's later
/// migration adds: the square under its own, and the street under the name
/// of the North Road, a room the world holds standing on its own.
const NAMED: &str = "
ALTER TABLE town_strips ADD COLUMN name varchar;
UPDATE town_strips SET name = 'the square' WHERE id = 1;
UPDATE town_strips SET name = 'the north road' WHERE id = 2;
INSERT INTO items (id, name, location_id, x, y, created_at, updated_at)
  VALUES (1000000090, 'a milestone', 1000000001, 0, 0, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO items (id, name, location_id, x, y, created_at, updated_at)
  VALUES (1000000132, 'a waystone', 1000000001, 0, 0, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
UPDATE characters SET location_id = 1000000001, x = 1, y = 2 WHERE id = 1000000001;
";

const A_MILESTONE: i64 = 1_000_000_090;
/// A thing whose single-cell roll in the road's new box is a cell of the
/// doorway the town cuts into it (west end, first row), so it stands there
/// only if the road's things are placed before the doorways exist.
const A_WAYSTONE: i64 = 1_000_000_132;
const WREN: i64 = 1_000_000_001;

const THE_NORTH_ROAD: i64 = 1_000_000_001;

/// A named strip is one room under its name, never cut; and a strip named
/// for a room the world holds standing on its own is that room, moved into
/// the town's plane with its words, its doorway to the town place dropped,
/// joined to the square it touches, said apart from the rooms a turned
/// building moved, and what the world placed in it placed again inside it.
#[test]
fn a_named_strip_is_one_room_and_a_held_room_is_moved_into_the_town() {
    let before = {
        let world = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-town-of-three-streets.sql"),
        )
        .unwrap();
        let engine = open_world(&format!("{world}\n{TABLES}\n{PLAN}\n{NAMED}")).unwrap();
        let records = engine.store().load().unwrap();
        let road = records.find("locations", THE_NORTH_ROAD).unwrap();
        (
            text(road, "description").map(str::to_string),
            text(road, "danger").map(str::to_string),
        )
    };
    let (engine, town) = laid_town(NAMED);
    assert!(town.moved.is_empty(), "no building was turned");
    assert_eq!(town.adopted, [THE_NORTH_ROAD]);
    let records = engine.store().load().unwrap();
    let road_box = Box {
        x: 20,
        y: 6,
        z: 0,
        width: 60,
        depth: 8,
    };
    let story = int(records.find("locations", THORNWICK).unwrap(), "story_id").unwrap();
    for (row, record) in [
        (
            records.find("items", A_MILESTONE).unwrap(),
            Record::Item(A_MILESTONE),
        ),
        (
            records.find("characters", WREN).unwrap(),
            Record::Character(WREN),
        ),
    ] {
        let at = Spot {
            x: int(row, "x").unwrap(),
            y: int(row, "y").unwrap(),
        };
        assert!(road_box.contains(at), "{at:?} is inside the road's new box");
        assert_eq!(Some(at), place(story, Some(&road_box), record, None));
        // Placed once the doorways of the town are written, so a doorway that
        // opens onto the road is a cell nothing is set down on.
        let region = renderedstep_engine::region::Region::new(road_box, None).unwrap();
        let kept =
            renderedstep_engine::footprint::kept_clear(&records, story, THE_NORTH_ROAD, &region);
        assert!(!kept.is_empty(), "the road has a doorway to keep clear");
        assert!(
            kept.iter().all(|cell| cell.spot() != at),
            "{at:?} is on a door cell of the road"
        );
    }
    let region = renderedstep_engine::region::Region::new(road_box, None).unwrap();
    let kept = renderedstep_engine::footprint::kept_clear(&records, story, THE_NORTH_ROAD, &region);
    let rolled = place(story, Some(&road_box), Record::Item(A_WAYSTONE), None).unwrap();
    assert!(
        kept.iter().any(|cell| cell.spot() == rolled),
        "the waystone's roll {rolled:?} is a door cell of the road"
    );
    let waystone = records.find("items", A_WAYSTONE).unwrap();
    let at = Spot {
        x: int(waystone, "x").unwrap(),
        y: int(waystone, "y").unwrap(),
    };
    assert!(road_box.contains(at) && kept.iter().all(|cell| cell.spot() != at));
    let streets = streets(&records);
    assert_eq!(streets.len(), 2, "neither named strip is cut");
    assert!(streets.contains(&THE_NORTH_ROAD));
    let square_id = *streets
        .iter()
        .find(|street| **street != THE_NORTH_ROAD)
        .unwrap();
    let square = records.find("locations", square_id).unwrap();
    assert_eq!(text(square, "name"), Some("the square"));
    let road = records.find("locations", THE_NORTH_ROAD).unwrap();
    assert_eq!(int(road, "parent_location_id"), Some(THORNWICK));
    assert_eq!(
        (
            int(road, "x"),
            int(road, "y"),
            int(road, "width"),
            int(road, "depth")
        ),
        (Some(20), Some(6), Some(60), Some(8))
    );
    assert_eq!(text(road, "name"), Some("The North Road"));
    assert_eq!(text(road, "kind"), Some("street"));
    assert_eq!(
        (
            text(road, "description").map(str::to_string),
            text(road, "danger").map(str::to_string)
        ),
        before,
        "its words and its danger are kept"
    );
    let joined = |from: i64, to: i64| {
        records
            .first("location_connections", |edge| {
                int(edge, "location_id") == Some(from)
                    && int(edge, "connected_location_id") == Some(to)
            })
            .is_some()
    };
    assert!(!joined(THE_NORTH_ROAD, THORNWICK) && !joined(THORNWICK, THE_NORTH_ROAD));
    assert!(joined(THE_NORTH_ROAD, square_id) && joined(square_id, THE_NORTH_ROAD));
    assert_eq!(int(plot(&records, 1), "street_id"), Some(THE_NORTH_ROAD));
    assert!(joined(THE_NORTH_ROAD, THE_SHRINE));
}

/// A strip named for a place the story already holds that is not a room
/// standing on its own -- here a building -- is a street under its
/// placeholder, and the building is left where it was.
#[test]
fn a_strip_named_for_a_building_keeps_its_placeholder() {
    let (engine, moved) = laid_with(
        "ALTER TABLE town_strips ADD COLUMN name varchar;
         UPDATE town_strips SET name = 'The Inn' WHERE id = 1;",
    );
    assert!(moved.is_empty());
    let records = engine.store().load().unwrap();
    let streets = streets(&records);
    let square = records.find("locations", streets[0]).unwrap();
    assert_eq!(text(square, "name"), Some("Thornwick room 1"));
    let inn = records.find("locations", THE_INN).unwrap();
    assert_eq!(int(inn, "x"), None);
}

/// The long street cut by its designer into two named strips that are one
/// street, "the long row", running on east of where the plan stops it; a
/// house plot on each strip and a shop plot on the square's south side.
const ONE_STREET: &str = "
ALTER TABLE town_strips ADD COLUMN name varchar;
ALTER TABLE town_strips ADD COLUMN street varchar;
UPDATE town_strips SET name = 'the square' WHERE id = 1;
UPDATE town_strips SET name = 'the long row, by the square', street = 'the long row' WHERE id = 2;
INSERT INTO town_strips VALUES(3, 1000000001, 2, 'street', 80, 6, 30, 8, '2026-12-22 00:00:00', '2026-12-22 00:00:00', 'the long row, by the fields', 'the long row');
UPDATE plots SET kind = 'house' WHERE id = 3;
INSERT INTO plots VALUES(4, 1000000001, 3, 2, 'north', 90, 0, 8, 6, 93, 5, 'house', NULL, NULL, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO plots VALUES(5, 1000000001, 4, 0, 'south', 2, 20, 8, 8, 5, 20, 'shop', NULL, NULL, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
";

/// A lot on a named strip is named on its street, counted along the whole
/// street in the order the plan lists its plots, not strip by strip: the
/// two houses of the long row are its first and second though each stands
/// on a strip of its own, and the square's one shop is "the shop on the
/// square". Each is still a lot to the prompts, which call it by its kind.
#[test]
fn a_lot_on_a_named_strip_is_named_on_its_street() {
    let (engine, _) = laid_with(ONE_STREET);
    let records = engine.store().load().unwrap();
    let lot = |plot_row: i64| {
        let built = int(plot(&records, plot_row), "building_id").expect("a lot is dealt");
        records.find("locations", built).unwrap()
    };
    assert_eq!(
        text(lot(3), "name"),
        Some("the first house on the long row")
    );
    assert_eq!(
        text(lot(4), "name"),
        Some("the second house on the long row")
    );
    assert_eq!(text(lot(5), "name"), Some("the shop on the square"));
    for (row, kind) in [(3, "house"), (4, "house"), (5, "shop")] {
        assert_eq!(
            renderedstep_engine::town::lot_kind(&records, lot(row)),
            Some(kind)
        );
    }
}

/// A stretch of a designed street is told where on its street it lies and
/// how the street runs: from the square it meets at its west end, east to
/// an end nothing meets. The square, and a street nobody cut by name, are
/// told nothing more than their town.
#[test]
fn a_stretch_is_told_its_place_on_its_street() {
    let (engine, _) = laid_with(ONE_STREET);
    let records = engine.store().load().unwrap();
    let said = |name: &str| {
        let room = records
            .first("locations", |row| text(row, "name") == Some(name))
            .unwrap_or_else(|| panic!("{name} laid out"));
        renderedstep_engine::plan::Plan::of(&records, room)
            .unwrap()
            .to_narrator_prompt()
    };
    assert!(said("the long row, by the square").contains(
        "It is part of Thornwick, which is 110 by 28 paces across. \
         It is the west end of the long row, which runs east from the square. Its ways out:"
    ));
    assert!(said("the long row, by the fields")
        .contains("It is the east end of the long row, which runs east from the square."));
    assert!(!said("the square").contains("It is the"));

    let (_engine, records) = laid();
    for street in streets(&records) {
        let room = records.find("locations", street).unwrap();
        let prompt = renderedstep_engine::plan::Plan::of(&records, room)
            .unwrap()
            .to_narrator_prompt();
        assert!(!prompt.contains("which runs"), "{prompt}");
    }
}

/// A lot on a strip nobody named is named by the town's count of its kind,
/// as every lot was before a street could be named.
#[test]
fn a_lot_on_a_strip_nobody_named_keeps_the_towns_count() {
    let (_engine, records) = laid();
    let built = int(plot(&records, 3), "building_id").expect("a lot is dealt");
    let name = text(records.find("locations", built).unwrap(), "name").unwrap();
    assert!(name.starts_with("the ") && !name.contains(" on "), "{name}");
}

/// A plotted building's frontage is its plot's: the wall facing the side
/// it stands on, and its door cell in its own plane; a building with no
/// plot has none.
#[test]
fn a_plotted_building_fronts_on_its_plot() {
    let (_engine, records) = laid();
    use renderedstep_engine::boxes::Spot;
    assert_eq!(
        renderedstep_engine::town::frontage_of(&records, THE_SHRINE),
        Some(("south", Spot { x: 3, y: 5 }))
    );
    assert_eq!(
        renderedstep_engine::town::frontage_of(&records, THE_SMITHY),
        Some(("north", Spot { x: 5, y: 0 }))
    );
    assert_eq!(
        renderedstep_engine::town::frontage_of(&records, THE_INN),
        None
    );
    let _ = TOWN_ROW;
}
