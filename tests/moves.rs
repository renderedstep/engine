//! Walking out of a house into a town nobody has walked yet, as the
//! playtest of The Pit at Pitmouth did: A Town of Three Streets with a
//! taproom and a loft above it laid out inside The Inn, and the taproom's
//! door the inn's way into Thornwick, as the Marsh kitchen's is into
//! Pitmouth.
//!
//! - The first walk into the town stands where the taproom's door then
//!   leads, the room every later walk through it reaches.
//! - Somebody who walked into the town before it had streets stands in
//!   that room once it has them, never in the town itself.
//! - A line that names its way out by what it is -- the ladder, down, the
//!   street, outside -- walks that way with no reader asked, and a way down
//!   where there is none is refused in the engine's words.

use renderedstep_engine::engine::Engine;
use renderedstep_engine::parity::{self, open_world, DEFAULT_PLAYER, TITLE_SUFFIX};
use serde_json::Value;
use std::path::Path;

const THORNWICK: i64 = 1_000_000_003;
const THE_INN: i64 = 1_000_000_004;
const THE_TAPROOM: i64 = 2_000_000_001;
const THE_LOFT: i64 = 2_000_000_002;
const MARA: i64 = 2_000_000_001;

const NOW: &str = "'2026-12-04 14:13:02'";

/// The world, with the taproom and the loft laid out inside The Inn, the
/// inn's doorways into Thornwick moved onto the taproom, and the North
/// Road left unwritten, so a new game opens in the taproom.
fn opened() -> (Engine, i64) {
    let sql = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-town-of-three-streets.sql"),
    )
    .expect("a world fixture");
    let engine = open_world(&sql).unwrap();
    let room = |id: i64, name: &str, z: i64| {
        format!(
            "INSERT INTO locations (id, story_id, name, description, parent_location_id, \
             created_at, updated_at, detail_level, teaser, mobile, danger, x, y, z, width, depth, \
             population, sanctuary) VALUES ({id}, 1000000001, '{name}', 'A low room under \
             smoke-dark beams.', {THE_INN}, {NOW}, {NOW}, 'realized', 'A room of the inn.', 0, \
             'safe', 0, 0, {z}, 6, 5, 'nobody', 0);"
        )
    };
    let ladder = |id: i64, from: i64, to: i64| {
        format!(
            "INSERT INTO location_connections (id, location_id, connected_location_id, distance, \
             time_to_travel, travel_method, created_at, updated_at, barrier) VALUES ({id}, {from}, \
             {to}, 'adjacent', 'about 3 minutes', 'climbing', {NOW}, {NOW}, 'open');"
        )
    };
    let setup = [
        "UPDATE locations SET detail_level = 'stub' WHERE id = 1000000001;".to_string(),
        room(THE_TAPROOM, "The Taproom", 0),
        room(THE_LOFT, "The Inn Loft", 1),
        format!("UPDATE location_connections SET location_id = {THE_TAPROOM} WHERE location_id = {THE_INN};"),
        format!(
            "UPDATE location_connections SET connected_location_id = {THE_TAPROOM} \
             WHERE connected_location_id = {THE_INN};"
        ),
        ladder(2_000_000_001, THE_TAPROOM, THE_LOFT),
        ladder(2_000_000_002, THE_LOFT, THE_TAPROOM),
    ]
    .join("\n");
    engine.store().connection().execute_batch(&setup).unwrap();
    let story = engine
        .story_titled(&format!("A Town of Three Streets{TITLE_SUFFIX}"))
        .unwrap();
    (engine, story)
}

/// A script of `steps` (YAML list items) on the world.
fn script(steps: &str) -> parity::Script {
    parity::Script::parse(
        "moves",
        &format!("story: A Town of Three Streets\nsteps:\n{steps}"),
    )
    .unwrap()
}

/// A step typing `typed`, whose only call is the arrival, which fails.
fn walk(id: &str, typed: &str) -> String {
    format!(
        "- id: {id}\n  type: \"{typed}\"\n  browser:\n    token: {id}\n    replies:\n    \
         - purpose: arrival\n      unavailable: true\n"
    )
}

/// A step typing `typed` that walks into a street nobody has written, which
/// is written once, offered the name `name`, and then arrived in.
fn into_street(id: &str, typed: &str, name: &str) -> String {
    format!(
        "- id: {id}\n  type: \"{typed}\"\n  browser:\n    token: {id}\n    replies:\n    \
         - purpose: location\n      content:\n        description: A street.\n        \
         lore: It is old.\n        name: {name}\n        items: []\n        people: []\n    \
         - purpose: arrival\n      unavailable: true\n"
    )
}

/// A step typing `typed` that is refused with no call made.
fn refused(id: &str, typed: &str) -> String {
    format!("- id: {id}\n  type: \"{typed}\"\n  browser:\n    token: {id}\n    replies: []\n")
}

fn play(engine: &mut Engine, script: &parity::Script, index: usize) -> Value {
    parity::play_one(engine, script, index, DEFAULT_PLAYER)
        .unwrap_or_else(|error| panic!("step {index}: {error:?}"))
}

fn one(engine: &Engine, sql: &str) -> Option<i64> {
    engine
        .store()
        .connection()
        .query_row(sql, [], |row| row.get(0))
        .ok()
}

fn standing(engine: &Engine, game: i64) -> i64 {
    one(
        engine,
        &format!("SELECT current_location_id FROM playthroughs WHERE id = {game}"),
    )
    .unwrap()
}

/// Where the taproom's way into the town now leads.
fn taproom_door(engine: &Engine) -> i64 {
    one(
        engine,
        &format!(
            "SELECT connected_location_id FROM location_connections WHERE location_id = \
             {THE_TAPROOM} AND connected_location_id <> {THE_LOFT}"
        ),
    )
    .unwrap()
}

#[test]
fn the_first_walk_into_a_town_stands_where_the_door_leads() {
    let (mut engine, story) = opened();
    let game = engine.start(story).unwrap();
    assert_eq!(standing(&engine, game), THE_TAPROOM);
    let walked = script(&into_street(
        "into-thornwick",
        "/move Thornwick",
        "the bell lane",
    ));
    let dump = play(&mut engine, &walked, 1);
    assert_eq!(dump["changed"], true, "{dump}");
    let door = taproom_door(&engine);
    assert_ne!(
        door, THORNWICK,
        "the town's layout moved the door onto a street"
    );
    assert_eq!(
        standing(&engine, game),
        door,
        "the first walk stands where the taproom's door leads: {dump}"
    );
    // A drawn town's streets are named as its plan is drawn, so the name
    // the writer offers is not taken.
    assert_eq!(dump["location"]["name"], "the square");
}

#[test]
fn somebody_who_walked_into_the_town_before_it_had_streets_is_met_there() {
    let (mut engine, story) = opened();
    let game = engine.start(story).unwrap();
    // Mara walked out of the taproom into Thornwick on an earlier turn, as
    // Annis walked out of the kitchen into Pitmouth: her own act, while the
    // town was still one stub with no streets.
    let setup = format!(
        "INSERT INTO characters (id, story_id, fullname, nickname, created_at, updated_at, \
         race_id, is_protagonist, location_id, deliberately_absent, hostile) VALUES ({MARA}, \
         1000000001, 'Mara Vey', 'Mara', {NOW}, {NOW}, 1000000001, 0, {THE_TAPROOM}, 0, 0);
         INSERT INTO playthrough_npc_states (playthrough_id, character_id, location_id, \
         following, ceasefire, peace_after_blow_id, created_at, updated_at) VALUES ({game}, \
         {MARA}, {THORNWICK}, 0, 0, 0, {NOW}, {NOW});
         INSERT INTO playthrough_volitions (playthrough_id, character_id, location_id, chosen, \
         status, fact, serves, round, created_at, updated_at) VALUES ({game}, {MARA}, \
         {THE_TAPROOM}, 'move:{THORNWICK}', 'applied', 'Mara Vey walked out of The Taproom to \
         Thornwick and is no longer in The Taproom.', 'conscious', 1, {NOW}, {NOW});"
    );
    engine.store().connection().execute_batch(&setup).unwrap();
    let walked = script(&into_street(
        "into-thornwick",
        "/move Thornwick",
        "the bell lane",
    ));
    let dump = play(&mut engine, &walked, 1);
    let mara = one(
        &engine,
        &format!(
            "SELECT location_id FROM playthrough_npc_states WHERE playthrough_id = {game} AND \
             character_id = {MARA}"
        ),
    )
    .unwrap();
    assert_ne!(
        mara, THORNWICK,
        "nobody is left standing in the town itself"
    );
    assert_eq!(
        mara,
        taproom_door(&engine),
        "she is where the door she took leads"
    );
    assert_eq!(dump["present"][0]["name"], "Mara Vey", "{dump}");
}

#[test]
fn a_line_that_names_its_way_out_by_what_it_is_walks_it() {
    let (mut engine, story) = opened();
    let game = engine.start(story).unwrap();
    let steps = [
        walk("up-the-ladder", "climb up the ladder"),
        refused("no-way-up", "go upstairs"),
        walk("down-the-ladder", "go down the ladder"),
        refused("no-way-down", "go downstairs"),
        into_street(
            "out-the-door",
            "open the door and walk out into the street",
            "the bell lane",
        ),
    ]
    .concat();
    let walked = script(&steps);

    let up = play(&mut engine, &walked, 1);
    assert_eq!(up["resolved_by"], "engine_way", "{up}");
    assert_eq!(standing(&engine, game), THE_LOFT);

    let no_way = play(&mut engine, &walked, 2);
    assert_eq!(no_way["refused"], true, "{no_way}");
    assert_eq!(
        no_way["offers"],
        "There is no way up from here. The ways out are: The Taproom. Nothing has changed."
    );
    assert_eq!(standing(&engine, game), THE_LOFT);

    let down = play(&mut engine, &walked, 3);
    assert_eq!(down["resolved_by"], "engine_way", "{down}");
    assert_eq!(standing(&engine, game), THE_TAPROOM);

    let no_way = play(&mut engine, &walked, 4);
    assert_eq!(
        no_way["offers"],
        "There is no way down from here. The ways out are: Thornwick, The Inn Loft. Nothing \
         has changed."
    );
    assert_eq!(standing(&engine, game), THE_TAPROOM);

    // The door out is walked, not anything the reader would have made of
    // "open": nothing here is opened, and no reader is asked.
    let out = play(&mut engine, &walked, 5);
    assert_eq!(out["resolved_by"], "engine_way", "{out}");
    assert_eq!(standing(&engine, game), taproom_door(&engine));
}
