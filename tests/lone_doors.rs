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

/// Writes onto each lone way's row the door `layout::doors_of` works out, as
/// a world whose doors the engine recorded would hold them.
fn with_doors_kept(engine: &Engine) {
    let records = engine.store().load().unwrap();
    for room in records.table("locations") {
        if !layout::stands_alone(room) || box_of(room).is_none() {
            continue;
        }
        for (way, door) in layout::doors_of(&records, int(room, "story_id").unwrap(), room) {
            let Some(door) = door else { continue };
            engine
                .store()
                .update(
                    "location_connections",
                    way,
                    &[
                        ("door_wall", serde_json::json!(door.wall)),
                        ("door_x", serde_json::json!(door.cell.x)),
                        ("door_y", serde_json::json!(door.cell.y)),
                    ],
                )
                .unwrap();
        }
    }
}

#[test]
fn laying_out_the_rooms_of_a_stored_world_gives_its_ways_no_cell() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let world = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/the-quay-house.sql"),
    )
    .unwrap();
    conn.execute_batch(&world).unwrap();
    conn.execute_batch(DOOR_COLUMNS).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (version) VALUES ('29990101000000')",
        [],
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).unwrap();
    let story = id(engine
        .store()
        .load()
        .unwrap()
        .table("stories")
        .first()
        .unwrap());
    let laid = engine.lay_out_rooms(story, false).unwrap();
    assert!(!laid.is_empty(), "a room was laid out");
    let records = engine.store().load().unwrap();
    assert!(!lone_ways(&records).is_empty());
    for edge in records.table("location_connections") {
        assert_eq!(text(edge, "door_wall"), None, "way {}", id(edge));
        assert_eq!(int(edge, "door_x"), None);
        assert_eq!(int(edge, "door_y"), None);
    }
}

#[test]
fn perception_reads_a_lone_rooms_door_as_a_one_pace_opening_with_an_entry_on_its_cell() {
    let engine = salt_assizes(DOOR_COLUMNS);
    with_doors_kept(&engine);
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
            assert!(on_wall(
                &box_of(room).unwrap(),
                text(edge, "door_wall").unwrap(),
                door
            ));
            assert_eq!(portal.entry.cell(), door);
            let [[x0, y0], [x1, y1]] = portal.opening_local_doubled;
            assert_eq!((x1 - x0).abs() + (y1 - y0).abs(), 2, "one pace wide");
            seen += 1;
        }
    }
    assert!(seen > 3, "{seen} openings");
}

fn fixture() -> Records {
    Records::from_json(&serde_json::json!({
        "stories":[{"id":1,"perception_profile":"walls_v1",
                    "starting_stance":{"room":1,"x":4,"y":3,"heading":"north"}}],
        "playthroughs":[{"id":1,"story_id":1,"character_id":1,"current_location_id":1}],
        "locations":[
            {"id":1,"story_id":1,"name":"The Green","x":0,"y":0,"z":0,"width":8,"depth":8},
            {"id":2,"story_id":1,"name":"The Shop","parent_location_id":3,"x":0,"y":0,"z":0,"width":4,"depth":4},
            {"id":3,"story_id":1,"name":"The Row"},
            {"id":4,"story_id":1,"name":"The Lane","x":0,"y":0,"z":0,"width":6,"depth":6}],
        "location_connections":[
            {"id":1,"location_id":1,"connected_location_id":2,"door_wall":"north","door_x":4,"door_y":0},
            {"id":2,"location_id":2,"connected_location_id":1},
            {"id":3,"location_id":4,"connected_location_id":1,"door_wall":"south","door_x":2,"door_y":5},
            {"id":4,"location_id":1,"connected_location_id":4,"door_wall":"west","door_x":0,"door_y":3}],
        "characters":[{"id":1,"story_id":1,"fullname":"Player","is_protagonist":true,"location_id":1}],
        "items":[]
    }))
}

#[test]
fn stepping_out_of_a_building_or_a_lone_room_onto_a_lone_room_enters_at_its_way_back() {
    use renderedstep_engine::perception::{state, Heading};
    let records = fixture();
    // Out of the shop onto the green: the green's way into the shop.
    let from_a_building = state::entry(&records, Some(2), 1).expect("a stance");
    assert_eq!(
        (
            from_a_building.room,
            from_a_building.cell(),
            from_a_building.heading
        ),
        (1, Spot { x: 4, y: 0 }, Heading::South)
    );
    // Out of the lane onto the green, and back: each enters at its own door.
    let green = state::entry(&records, Some(4), 1).expect("a stance");
    assert_eq!(
        (green.cell(), green.heading),
        (Spot { x: 0, y: 3 }, Heading::East)
    );
    let lane = state::entry(&records, Some(1), 4).expect("a stance");
    assert_eq!(
        (lane.cell(), lane.heading),
        (Spot { x: 2, y: 5 }, Heading::North)
    );
    // Into a building from a lone room is not a shared wall: no stance.
    assert_eq!(state::entry(&records, Some(1), 2), None);
}

#[test]
fn a_lone_rooms_door_is_seen_when_faced_and_not_when_behind() {
    use renderedstep_engine::perception::state::{Kind, State};
    use renderedstep_engine::perception::view::View;
    use renderedstep_engine::playthrough::Game;
    let mut records = fixture();
    let at = |records: &Records| {
        let state = State::for_new_game(records, records.find("stories", 1).unwrap(), Some(1))
            .unwrap()
            .unwrap();
        View::compute(
            &Game::new(records, 1),
            &state,
            records.find("locations", 1).unwrap(),
        )
    };
    let facing = at(&records);
    assert!(facing.sees(Kind::Door, 1), "the north door is ahead");
    records.set(
        "stories",
        1,
        "starting_stance",
        serde_json::json!({"room":1,"x":4,"y":3,"heading":"south"}),
    );
    assert!(
        !at(&records).sees(Kind::Door, 1),
        "the north door is behind"
    );
}
