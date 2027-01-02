//! The door of each way out of a room that stands on its own, from TA-101's
//! approved plan (part lone-doors): the engine records it on the way's row
//! when the database has the door columns, and a game's perception reads it
//! as the opening of the way.

use renderedstep_engine::boxes::{Box, Spot, EAST, NORTH, SOUTH, WEST};
use renderedstep_engine::engine::Engine;
use renderedstep_engine::layout;
use renderedstep_engine::perception::portals;
use renderedstep_engine::plan::box_of;
use renderedstep_engine::records::{id, int, text, Records};
use std::path::Path;

const DOOR_COLUMNS: &str = r#"ALTER TABLE "location_connections" ADD "door_wall" varchar;
ALTER TABLE "location_connections" ADD "door_x" integer;
ALTER TABLE "location_connections" ADD "door_y" integer;"#;

/// The salt assizes' world, its rooms standing on their own, at a migration
/// newer than the engine's, with `columns` run over it.
fn salt_assizes(columns: &str) -> Engine {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let world = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/the-salt-assizes.sql"),
    )
    .expect("a world fixture");
    conn.execute_batch(&world).unwrap();
    conn.execute_batch(columns).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (version) VALUES ('29990101000000')",
        [],
    )
    .unwrap();
    Engine::from_connection(conn).unwrap()
}

fn on_wall(room: &Box, wall: &str, cell: Spot) -> bool {
    let (right, bottom) = (room.x + room.width - 1, room.y + room.depth - 1);
    (room.x..=right).contains(&cell.x)
        && (room.y..=bottom).contains(&cell.y)
        && match wall {
            NORTH => cell.y == room.y,
            SOUTH => cell.y == bottom,
            WEST => cell.x == room.x,
            EAST => cell.x == right,
            other => panic!("no wall {other}"),
        }
}

fn lone_ways(records: &Records) -> Vec<(i64, i64)> {
    records
        .table("location_connections")
        .iter()
        .filter(|edge| {
            records
                .find("locations", int(edge, "location_id").unwrap())
                .is_some_and(layout::stands_alone)
        })
        .map(|edge| (int(edge, "location_id").unwrap(), id(edge)))
        .collect()
}

#[test]
fn laying_out_the_rooms_records_a_door_on_the_wall_for_each_way_out_and_none_shares_a_cell() {
    let mut engine = salt_assizes(DOOR_COLUMNS);
    let story = id(engine
        .store()
        .load()
        .unwrap()
        .table("stories")
        .first()
        .unwrap());
    engine.lay_out_rooms(story, false).unwrap();
    let records = engine.store().load().unwrap();
    let ways = lone_ways(&records);
    assert!(ways.len() > 3, "{} ways", ways.len());
    let mut cells = std::collections::BTreeSet::new();
    for (room, way) in ways {
        let edge = records.find("location_connections", way).unwrap();
        let room_row = records.find("locations", room).unwrap();
        let cell = Spot {
            x: int(edge, "door_x").expect("a recorded x"),
            y: int(edge, "door_y").expect("a recorded y"),
        };
        let wall = text(edge, "door_wall").expect("a recorded wall");
        assert!(on_wall(&box_of(room_row).unwrap(), wall, cell), "way {way}");
        assert!(
            cells.insert((room, cell.x, cell.y)),
            "way {way} shares a cell"
        );
    }
}

#[test]
fn a_recorded_door_stays_put_when_a_thing_is_later_given_its_cell_and_a_second_run_writes_nothing()
{
    let mut engine = salt_assizes(DOOR_COLUMNS);
    let story = id(engine
        .store()
        .load()
        .unwrap()
        .table("stories")
        .first()
        .unwrap());
    engine.lay_out_rooms(story, false).unwrap();
    let first = engine.store().load().unwrap();
    // A thing lying in a room with a way out is given that way's door cell.
    let (item, room, way) = first
        .table("items")
        .iter()
        .find_map(|item| {
            let room = int(item, "location_id")?;
            let way = first.first("location_connections", |edge| {
                int(edge, "location_id") == Some(room)
            })?;
            Some((id(item), room, way))
        })
        .expect("a thing in a room with a way out");
    let (x, y) = (int(way, "door_x").unwrap(), int(way, "door_y").unwrap());
    let door = text(way, "door_wall").unwrap().to_string();
    engine
        .store()
        .update(
            "items",
            item,
            &[("x", serde_json::json!(x)), ("y", serde_json::json!(y))],
        )
        .unwrap();
    engine.lay_out_rooms(story, false).unwrap();
    let after = engine.store().load().unwrap();
    let kept = after.find("location_connections", id(way)).unwrap();
    assert_eq!(
        (
            text(kept, "door_wall"),
            int(kept, "door_x"),
            int(kept, "door_y")
        ),
        (Some(door.as_str()), Some(x), Some(y))
    );
    let read = layout::doors_of(&after, story, after.find("locations", room).unwrap());
    let found = read.iter().find(|(found, _)| *found == id(way)).unwrap();
    assert_eq!(found.1.map(|door| door.cell), Some(Spot { x, y }));
}

#[test]
fn a_database_without_the_door_columns_has_its_ways_left_as_they_are() {
    let mut engine = salt_assizes("");
    let story = id(engine
        .store()
        .load()
        .unwrap()
        .table("stories")
        .first()
        .unwrap());
    let before = engine.store().load().unwrap();
    engine.lay_out_rooms(story, false).unwrap();
    assert_eq!(
        engine.store().load().unwrap().table("location_connections"),
        before.table("location_connections")
    );
}

#[test]
fn perception_reads_a_lone_rooms_door_as_a_one_pace_opening_with_an_entry_on_its_cell() {
    let mut engine = salt_assizes(DOOR_COLUMNS);
    let story = id(engine
        .store()
        .load()
        .unwrap()
        .table("stories")
        .first()
        .unwrap());
    engine.lay_out_rooms(story, false).unwrap();
    let records = engine.store().load().unwrap();
    let mut seen = 0;
    for room in records.table("locations") {
        if !layout::stands_alone(room) {
            continue;
        }
        for portal in portals(&records, room) {
            let edge = records
                .find("location_connections", portal.connection)
                .unwrap();
            let door = Spot {
                x: int(edge, "door_x").unwrap(),
                y: int(edge, "door_y").unwrap(),
            };
            assert_eq!(portal.entry.cell(), door);
            let [[x0, y0], [x1, y1]] = portal.opening_local_doubled;
            assert_eq!((x1 - x0).abs() + (y1 - y0).abs(), 2, "one pace wide");
            seen += 1;
        }
    }
    assert!(seen > 3, "{seen} openings");
}
