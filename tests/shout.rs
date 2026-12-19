//! Somebody the player has walked away from may shout to them to come back,
//! as their act on the line, and the player hears it from the next room
//! through an open way: the arrival, or the narrator after the player's own
//! act, is told who shouted from where and what. A shout from farther, or
//! through a shut way, is told nowhere. Every test stands in the clerk's
//! office at a clock where the speech die lets Bell say nothing, and has
//! System One pick her act.

use renderedstep_engine::engine::Engine;
use renderedstep_engine::model::{Replay, Reply};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::playthrough::Game;
use renderedstep_engine::roll::{self, Seed};
use renderedstep_engine::{data, volition};
use serde_json::{json, Value};
use std::path::Path;

const BELL: i64 = 1_000_000_002;
const OFFICE: i64 = 1_000_000_001;
const LANDING: i64 = 1_000_000_002;
/// The way from the office up to the landing.
const UP: i64 = 1_000_000_001;

/// How many five-minute steps of the clock a search tries.
const TRIES: i64 = 400;

/// What Bell's shout up to the landing records.
const SHOUTED: &str = "Bell shouted from The Records Office to Wick in The Landing \
     to come back. Nobody moved.";

/// The clerk's office, a game started in it, at the first clock where the
/// speech die lets Bell say nothing.
fn quiet_office() -> (Engine, i64) {
    let world = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("parity/worlds/a-clerk-with-somewhere-to-be.sql"),
    )
    .expect("the clerk's world");
    let office = |steps: i64| {
        let mut engine = open_world(&world).unwrap();
        let story = engine
            .story_titled(&format!("A Clerk With Somewhere To Be{TITLE_SUFFIX}"))
            .unwrap();
        let playthrough = engine.start(story).unwrap();
        engine
            .store()
            .connection()
            .execute(
                "UPDATE scenes SET story_timestamp = datetime(story_timestamp, ?1)
                 WHERE id = (SELECT current_scene_id FROM playthroughs WHERE id = ?2)",
                rusqlite::params![format!("+{} seconds", steps * 300), playthrough],
            )
            .unwrap();
        (engine, playthrough)
    };
    let steps = (0..TRIES)
        .find(|&steps| {
            let (engine, playthrough) = office(steps);
            let records = engine.store().load().unwrap();
            let game = Game::new(&records, playthrough);
            let mut rng = Seed {
                story: game.story_id().into(),
                playthrough: playthrough.into(),
                at: game.story_now().into(),
                sequence: BELL.into(),
                kind: roll::SPEECH,
            }
            .generator();
            volition::throw_speech(
                &game,
                game.character(BELL),
                game.current_location().unwrap(),
                data::speech().silent.turn,
                &mut rng,
            )
            .is_none()
        })
        .expect("a quiet clock within the tries");
    office(steps)
}

/// The label System One is offered `token` under, for Bell in the office
/// with the party already on the landing.
fn label(engine: &Engine, playthrough: i64, token: &str) -> String {
    let records = engine.store().load().unwrap();
    let game = Game::new(&records, playthrough);
    let offered =
        volition::leaving_choices(&game, game.character(BELL), game.location(OFFICE), LANDING);
    let at = offered
        .iter()
        .position(|(offered, _)| offered == token)
        .unwrap_or_else(|| panic!("{token} is on offer: {offered:?}"));
    format!("act_{}", at + 1)
}

/// Bell's act as System One picks it, pressured enough to replace the die.
fn picks(act: &str) -> Reply {
    reply(json!({
        "purpose": "system_one",
        "content": { "person_1:act": act, "person_1:pressure": 0.9 },
    }))
}

fn reply(value: Value) -> Reply {
    Reply::from_value(&value).unwrap()
}

/// Submits `line` answered by `replies`, every one of them asked for, and
/// what was sent and the scene the line wrote.
fn submit(
    engine: &mut Engine,
    playthrough: i64,
    line: &str,
    token: &str,
    replies: Vec<Reply>,
) -> (Vec<Value>, Option<i64>) {
    let mut replay = Replay::new(replies);
    let submitted = engine
        .submit(playthrough, line, token, &mut replay, &mut |_| {})
        .unwrap();
    replay.finish().unwrap();
    (replay.sent().to_vec(), submitted.turned.scene)
}

/// `(chosen, status, scene_id)` of Bell's every act, in id order.
fn acts(engine: &Engine) -> Vec<(String, String, Option<i64>)> {
    let conn = engine.store().connection();
    let mut statement = conn
        .prepare(
            "SELECT chosen, status, scene_id FROM playthrough_volitions
             WHERE character_id = ?1 ORDER BY id",
        )
        .unwrap();
    statement
        .query_map([BELL], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Stands the player on the landing, with Bell left in the office, and has
/// her shout from `from` to the landing on a line no scene has told yet.
fn shouted_from(engine: &Engine, playthrough: i64, from: i64) {
    let conn = engine.store().connection();
    conn.execute(
        "UPDATE playthroughs SET current_location_id = ?1 WHERE id = ?2",
        [LANDING, playthrough],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO playthrough_volitions
           (playthrough_id, character_id, location_id, chosen, status, fact, serves,
            round, decided_by, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'applied', ?5, 'conscious', 1, 'system_one',
                 datetime('now'), datetime('now'))",
        rusqlite::params![playthrough, BELL, from, format!("shout:{LANDING}"), SHOUTED],
    )
    .unwrap();
}

/// A climb to a loft with a mother calling up after it: Bell, left in the
/// office, shouts up to the landing on the same line. She is offered it
/// only once the player is counted gone, she stays where she is, and the
/// arrival writer is told the shout after the arrival, with her not among
/// the people there. The next line does not tell it again. The row is the
/// one [`volition::shout_choice`] names for a caller staging it.
#[test]
fn a_shout_from_the_room_left_behind_is_heard_after_the_arrival() {
    let (mut engine, playthrough) = quiet_office();
    let shout = format!("shout:{LANDING}");
    let act = label(&engine, playthrough, &shout);
    {
        let records = engine.store().load().unwrap();
        let game = Game::new(&records, playthrough);
        assert_eq!(
            volition::shout_choice(&game, game.character(BELL), game.location(OFFICE), LANDING),
            Some((shout.clone(), SHOUTED.to_string()))
        );
    }
    let (sent, scene) = submit(
        &mut engine,
        playthrough,
        "/move The Landing",
        "climb",
        vec![
            picks(&act),
            reply(json!({
                "purpose": "arrival",
                "content": {
                    "description": "You come up onto the landing; Bell calls up after you.",
                    "summary": "Wick climbs to the landing; Bell calls him back.",
                },
                "prompt_includes": [
                    "Nobody else is alive here.",
                    "Do not add a person who is not on that list. The one exception\n  \
                     is \"After You Come In\" below: tell each line of it as it says\n",
                    format!(
                        "## After You Come In\n\
                         Recorded by the game. Narrate each after your arrival, in the order \
                         given, and name each in the summary too: whoever walked in comes in \
                         after you.\n{SHOUTED}\n"
                    ),
                ],
                "prompt_excludes": ["Bell (Bell)"],
            })),
        ],
    );
    let offered: Vec<&str> = sent[0]["questions"]["person_1:act"]["criteria"]
        .as_object()
        .unwrap()
        .values()
        .map(|sentence| sentence.as_str().unwrap())
        .collect();
    assert!(
        offered.contains(&"Shout to Wick in The Landing to come back."),
        "{offered:?}"
    );
    assert_eq!(acts(&engine), [(shout, "applied".into(), scene)]);
    let still_in_the_office: i64 = engine
        .store()
        .connection()
        .query_row(
            "SELECT COALESCE(
               (SELECT location_id FROM playthrough_npc_states
                WHERE character_id = ?1 AND playthrough_id = ?2),
               (SELECT location_id FROM characters WHERE id = ?1))",
            [BELL, playthrough],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(still_in_the_office, OFFICE, "nobody moved");
    submit(
        &mut engine,
        playthrough,
        "/wait",
        "wait",
        vec![reply(json!({
            "purpose": "narration",
            "content": "You wait on the landing.",
            "prompt_excludes": ["shouted", "Then, recorded by the game"],
        }))],
    );
}

/// A shout from the next room through an open way, on a line the narrator
/// tells, comes after the player's own act, in the line that tells what
/// they saw.
#[test]
fn a_heard_shout_is_told_after_the_players_act() {
    let (mut engine, playthrough) = quiet_office();
    shouted_from(&engine, playthrough, OFFICE);
    let (_, scene) = submit(
        &mut engine,
        playthrough,
        "/wait",
        "wait",
        vec![reply(json!({
            "purpose": "narration",
            "content": "You wait; Bell's voice comes up from the office.",
            "prompt_includes": [format!(
                "The player types: wait\n\n\
                 Then, recorded by the game, and to be told after the player's act: \
                 {SHOUTED}\n\nNarrate what happens.\n"
            )],
        }))],
    );
    assert_eq!(
        acts(&engine),
        [(format!("shout:{LANDING}"), "applied".into(), scene)]
    );
}

/// A shout the player cannot hear is told nowhere: through a way that is
/// shut, or from a room that is not next to theirs. The scene still answers
/// for it, so no later line tells it.
#[test]
fn a_shout_the_player_cannot_hear_is_not_told() {
    for shut in [true, false] {
        let (mut engine, playthrough) = quiet_office();
        let from = if shut {
            engine
                .store()
                .connection()
                .execute(
                    "UPDATE location_connections SET barrier = 'keyed' WHERE id = ?1",
                    [UP],
                )
                .unwrap();
            OFFICE
        } else {
            // Bell shouts from a room with no way to the landing.
            engine
                .store()
                .connection()
                .execute(
                    "INSERT INTO locations (id, story_id, name, description, detail_level,
                       created_at, updated_at)
                     SELECT 1000000099, story_id, 'The Cellar', 'A cellar.', 'stub',
                       created_at, updated_at FROM locations WHERE id = ?1",
                    [OFFICE],
                )
                .unwrap();
            1_000_000_099
        };
        shouted_from(&engine, playthrough, from);
        let (_, scene) = submit(
            &mut engine,
            playthrough,
            "/wait",
            "wait",
            vec![reply(json!({
                "purpose": "narration",
                "content": "You wait on the landing.",
                "prompt_excludes": ["shouted", "Then, recorded by the game"],
            }))],
        );
        assert_eq!(
            acts(&engine),
            [(format!("shout:{LANDING}"), "applied".into(), scene)],
            "claimed untold (shut: {shut})"
        );
    }
}
