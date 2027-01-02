//! The story clock's world mechanic: The Lunar Cartographer's nightly
//! doorway shuffle, which no sweep script reaches.
//!
//! `tests/fixtures/shuffle_at_midnight.json` is what the Ruby engine (at the
//! commit `parity/README.md` names) wrote when a new playthrough of that
//! world's sweep copy opened a passage on doorway 1000000007, a scene two
//! hours after the story's start moved the clock past midnight, and the game
//! then played `look` with no model: every doorway, passage, world event and
//! event room afterwards, the mechanic's last run, and the step's dump.

use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::records::Row;
use serde_json::Value;
use std::path::Path;

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

fn picked(rows: &[Row], columns: &[&str]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            Value::Object(
                columns
                    .iter()
                    .map(|column| {
                        (
                            column.to_string(),
                            row.get(*column).cloned().unwrap_or(Value::Null),
                        )
                    })
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn the_nightly_shuffle_turns_the_mobile_doorways_as_the_ruby_engine_does() {
    let expected: Value =
        serde_json::from_str(&read("tests/fixtures/shuffle_at_midnight.json")).unwrap();
    let mut engine = open_world(&read("parity/worlds/the-lunar-cartographer.sql")).unwrap();
    let story = engine
        .story_titled(&format!("The Lunar Cartographer{TITLE_SUFFIX}"))
        .unwrap();
    let game = engine.start(story).unwrap();
    let conn = engine.store().connection();
    conn.execute(
        "INSERT INTO playthrough_passages (playthrough_id, location_connection_id, means, opened_at, created_at, updated_at)
         SELECT ?1, 1000000007, 'force', start_time, start_time, start_time FROM stories WHERE id = ?2",
        [game, story],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO scenes (story_id, location_id, previous_scene_id, description, story_timestamp, engine_fallback, is_opening, created_at, updated_at)
         SELECT ?1, p.current_location_id, p.current_scene_id, 'Two hours pass.', datetime(s.start_time, '+2 hours'), 0, 0, s.start_time, s.start_time
         FROM playthroughs p, stories s WHERE p.id = ?2 AND s.id = ?1",
        [story, game],
    )
    .unwrap();
    // The game stands at that scene, as the turn that wrote it would leave
    // it: the world clock is the time the story's games stand at, and a
    // scene none of them stands on is a dead branch that moves nothing.
    conn.execute(
        "UPDATE playthroughs SET current_scene_id = last_insert_rowid() WHERE id = ?1",
        [game],
    )
    .unwrap();

    let outcome = engine.play(game, "look", &mut |_| {}).unwrap();
    let records = engine.store().load().unwrap();
    for (table, columns) in [
        (
            "location_connections",
            &[
                "id",
                "location_id",
                "connected_location_id",
                "barrier",
                "distance",
                "travel_method",
                "time_to_travel",
                "hazard",
                "hazard_die",
                "key_template_id",
            ][..],
        ),
        (
            "playthrough_passages",
            &[
                "id",
                "location_connection_id",
                "playthrough_id",
                "means",
                "opened_at",
            ][..],
        ),
        (
            "world_events",
            &[
                "id",
                "world_mechanic_id",
                "source",
                "occurred_at",
                "summary",
            ][..],
        ),
        (
            "locations_world_events",
            &["location_id", "world_event_id"][..],
        ),
        ("world_mechanics", &["id", "last_run_at"][..]),
    ] {
        assert_eq!(
            Value::Array(picked(records.table(table), columns)),
            expected[table],
            "{table}"
        );
    }
    let exits: Vec<Value> = outcome
        .state
        .exits
        .iter()
        .map(|room| serde_json::json!({ "id": room.id, "name": room.name, "detail": room.detail }))
        .collect();
    assert_eq!(Value::Array(exits), expected["dump"]["exits"]);
}

/// The nightly shuffle over a world whose lone rooms' ways all keep a door
/// (the door columns are there): the doorway that stays in its mobile room
/// keeps the door it had, and the one into the room it joins is recorded
/// with its own, so every way out of a lone room keeps one afterwards
/// (TA-101 part lone-doors: a recorded door is what keeps a door where it
/// was drawn).
#[test]
fn a_shuffled_doorway_keeps_its_rooms_door_and_the_one_it_joins_is_given_its_own() {
    use renderedstep_engine::layout;
    use renderedstep_engine::plan::box_of;
    use renderedstep_engine::records::{id, int, text};
    let world = format!(
        "{}\n{}\nINSERT INTO schema_migrations (version) VALUES ('29990101000000');",
        read("parity/worlds/the-lunar-cartographer.sql"),
        r#"ALTER TABLE "location_connections" ADD "door_wall" varchar;
ALTER TABLE "location_connections" ADD "door_x" integer;
ALTER TABLE "location_connections" ADD "door_y" integer;"#
    );
    let mut engine = open_world(&world).unwrap();
    let story = engine
        .story_titled(&format!("The Lunar Cartographer{TITLE_SUFFIX}"))
        .unwrap();
    let game = engine.start(story).unwrap();
    let records = engine.store().load().unwrap();
    for room in records.table("locations") {
        if !layout::stands_alone(room) || box_of(room).is_none() {
            continue;
        }
        // Each way keeps a cell the roll would not give it: the room's
        // last wall cells, going backwards.
        let r#box = box_of(room).unwrap();
        let cells: Vec<(&str, _)> = renderedstep_engine::boxes::WALLS
            .iter()
            .rev()
            .flat_map(|wall| {
                layout::wall_cells(&r#box, wall)
                    .into_iter()
                    .rev()
                    .map(move |cell| (*wall, cell))
            })
            .collect();
        let ways = records.select("location_connections", |edge| {
            int(edge, "location_id") == Some(id(room))
        });
        for (edge, (wall, cell)) in ways.iter().zip(cells) {
            engine
                .store()
                .update(
                    "location_connections",
                    id(edge),
                    &[
                        ("door_wall", Value::from(wall)),
                        ("door_x", Value::from(cell.x)),
                        ("door_y", Value::from(cell.y)),
                    ],
                )
                .unwrap();
        }
    }
    let before = engine.store().load().unwrap();
    let conn = engine.store().connection();
    conn.execute(
        "INSERT INTO scenes (story_id, location_id, previous_scene_id, description, story_timestamp, engine_fallback, is_opening, created_at, updated_at)
         SELECT ?1, p.current_location_id, p.current_scene_id, 'Two hours pass.', datetime(s.start_time, '+2 hours'), 0, 0, s.start_time, s.start_time
         FROM playthroughs p, stories s WHERE p.id = ?2 AND s.id = ?1",
        [story, game],
    )
    .unwrap();
    conn.execute(
        "UPDATE playthroughs SET current_scene_id = last_insert_rowid() WHERE id = ?1",
        [game],
    )
    .unwrap();
    engine.play(game, "look", &mut |_| {}).unwrap();
    let after = engine.store().load().unwrap();

    let door = |row: &Row| {
        (
            text(row, "door_wall").map(str::to_string),
            int(row, "door_x"),
            int(row, "door_y"),
        )
    };
    let mut turned = 0;
    for edge in after.table("location_connections") {
        let Some(old) = before.find("location_connections", id(edge)) else {
            continue;
        };
        if old.get("connected_location_id") != edge.get("connected_location_id")
            && old.get("location_id") == edge.get("location_id")
        {
            assert_eq!(
                door(edge),
                door(old),
                "way {} was turned in its room",
                id(edge)
            );
            turned += 1;
        }
    }
    assert!(turned > 0, "a doorway turned in its own room");
    for edge in after.table("location_connections") {
        let room = after
            .find("locations", int(edge, "location_id").unwrap())
            .unwrap();
        if layout::stands_alone(room) && box_of(room).is_some() {
            assert!(door(edge).0.is_some(), "way {} keeps a door", id(edge));
        }
    }
}
