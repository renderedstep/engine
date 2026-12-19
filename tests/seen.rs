//! What everybody else in the room does on a line is settled before the
//! line is told, and the telling says, after the player's own act, what of
//! it the player could see: an act in the room the player ends the line in,
//! including somebody walking in behind them or walking out. What was done
//! out of the player's sight is never told. Every test stands in the
//! clerk's office at a clock where the speech die lets Bell say nothing,
//! and has System One pick her act.

use renderedstep_engine::engine::{Engine, Error};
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
/// The world's own quarter receipt, lying in the office.
const RECEIPT_TEMPLATE: i64 = 1_000_000_001;

/// How many five-minute steps of the clock a search tries.
const TRIES: i64 = 400;

/// What the arrival writer is told when Bell climbs to the landing behind
/// the player.
const AFTER_YOU: &str = "## After You Come In\n\
     Recorded by the game. Narrate each after your arrival, in the order given, \
     and name each in the summary too: whoever walked in comes in after you.\n\
     Bell walked out of The Records Office to The Landing and is no longer in The Records Office.\n";

/// The rule on who is here, with its one exception: said only where the
/// arrival writer is sent "After You Come In".
const ONE_EXCEPTION: &str =
    "- Anyone listed above is here; write them as already present, not as\n  \
     arriving. Do not add a person who is not on that list. The one exception\n  \
     is \"After You Come In\" below: tell each line of it as it says\n";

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

/// The label System One is offered `token` under, for Bell in the office:
/// with the party there, or, on a move, already in `leaving_for`.
fn label(engine: &Engine, playthrough: i64, token: &str, leaving_for: Option<i64>) -> String {
    let records = engine.store().load().unwrap();
    let game = Game::new(&records, playthrough);
    let (bell, office) = (game.character(BELL), game.location(OFFICE));
    let offered = match leaving_for {
        Some(party) => volition::leaving_choices(&game, bell, office, party),
        None => volition::choices(&game, bell, office),
    };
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

fn receipt(engine: &Engine, playthrough: i64) -> i64 {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT id FROM items WHERE template_id = ?1 AND playthrough_id = ?2",
            [RECEIPT_TEMPLATE, playthrough],
            |row| row.get(0),
        )
        .unwrap()
}

/// The owner's climb to the loft with his mother following: Bell climbs to
/// the landing behind the player on the same line. She is asked before the
/// arrival is written, with the player already gone (nothing to hand over,
/// nobody to go along with), and the arrival writer is told she is there
/// and that she came in after the player.
#[test]
fn somebody_walking_in_behind_the_player_is_told_after_the_arrival() {
    let (mut engine, playthrough) = quiet_office();
    let walk = format!("move:{LANDING}");
    let act = label(&engine, playthrough, &walk, Some(LANDING));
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
                    "description": "You come up onto the landing, and Bell climbs up after you.",
                    "summary": "Wick climbs to the landing; Bell follows.",
                },
                "prompt_includes": [
                    "## Who Is Here\nWick (Wick), Townsfolk -- the player, the one arriving\nBell (Bell), Townsfolk\n",
                    "Also here: Bell. Nobody else is alive here.",
                    ONE_EXCEPTION,
                    AFTER_YOU,
                ],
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
        offered
            .iter()
            .all(|act| !act.starts_with("Accompany") && !act.starts_with("Give")),
        "the player is counted as gone: {offered:?}"
    );
    assert_eq!(
        acts(&engine),
        [(walk, "applied".into(), scene)],
        "the arrival tells it"
    );
}

/// What Bell does in the office once the player has left it is out of the
/// player's sight: the arrival is not told it, it is not left for a later
/// paragraph, and the next line on the landing says nothing of it.
#[test]
fn what_is_done_out_of_sight_of_a_move_is_never_told() {
    let (mut engine, playthrough) = quiet_office();
    let take = format!("take:{}", receipt(&engine, playthrough));
    let act = label(&engine, playthrough, &take, Some(LANDING));
    let (_, scene) = submit(
        &mut engine,
        playthrough,
        "/move The Landing",
        "climb",
        vec![
            picks(&act),
            reply(json!({
                "purpose": "arrival",
                "content": {
                    "description": "You come up onto the landing.",
                    "summary": "Wick climbs to the landing.",
                },
                "prompt_includes": [
                    "Nobody else is alive here.",
                    "arriving. Do not add a person who is not on that list\n",
                ],
                "prompt_excludes": ["After You Come In", "Bell picked up", "Bell (Bell)"],
            })),
        ],
    );
    assert_eq!(
        acts(&engine),
        [(take, "applied".into(), scene)],
        "the arrival answers for it, untold"
    );
    submit(
        &mut engine,
        playthrough,
        "/wait",
        "wait",
        vec![reply(json!({
            "purpose": "narration",
            "content": "You wait on the landing.",
            "prompt_excludes": ["Bell picked up", "Then, recorded by the game"],
        }))],
    );
}

/// Bell walks out while the player looks at the receipt: the narrator is
/// told the room as it is after the line (nobody else here) and, after the
/// player's line, that she walked out; the next paragraph does not tell it
/// again.
#[test]
fn somebody_walking_out_is_told_after_the_players_act() {
    let (mut engine, playthrough) = quiet_office();
    let walk = format!("move:{LANDING}");
    let act = label(&engine, playthrough, &walk, None);
    let (_, scene) = submit(
        &mut engine,
        playthrough,
        "/examine quarter receipt",
        "look",
        vec![
            picks(&act),
            reply(json!({
                "purpose": "narration",
                "content": "You read the receipt; Bell goes up the stairs.",
                "prompt_includes": [
                    "Nobody else is here.",
                    "The player types: examine quarter receipt\n\n\
                     Then, recorded by the game, and to be told after the player's act: \
                     Bell walked out of The Records Office to The Landing and is no longer in \
                     The Records Office.\n\nNarrate what happens.\n",
                ],
                "prompt_excludes": ["Also on this turn", "Also here: Bell"],
            })),
        ],
    );
    assert_eq!(acts(&engine), [(walk, "applied".into(), scene)]);
    submit(
        &mut engine,
        playthrough,
        "/wait",
        "wait",
        vec![reply(json!({
            "purpose": "narration",
            "content": "The office is quiet.",
            "prompt_excludes": ["Bell walked out", "Then, recorded by the game"],
        }))],
    );
}

/// A worker killed right after Bell's act was settled, before the arrival
/// was written, is finished by the next delivery: her act is not asked or
/// thrown again, and the arrival tells it as it would have.
#[test]
fn a_move_resumed_after_its_acts_tells_the_same_acts() {
    let (mut engine, playthrough) = quiet_office();
    let walk = format!("move:{LANDING}");
    let act = label(&engine, playthrough, &walk, Some(LANDING));
    let mut replay = Replay::new(vec![picks(&act)]);
    match engine.submit_stopping(
        playthrough,
        "/move The Landing",
        "climb",
        &mut replay,
        &mut |_| {},
        Some("volition"),
    ) {
        Err(Error::Stopped(step)) => assert_eq!(step, "volition"),
        other => panic!("expected the turn to stop after its acts, got {other:?}"),
    }
    replay.finish().unwrap();
    let (_, scene) = submit(
        &mut engine,
        playthrough,
        "/move The Landing",
        "climb",
        vec![reply(json!({
            "purpose": "arrival",
            "content": {
                "description": "You come up onto the landing, and Bell climbs up after you.",
                "summary": "Wick climbs to the landing; Bell follows.",
            },
            "prompt_includes": [AFTER_YOU],
        }))],
    );
    assert_eq!(acts(&engine), [(walk, "applied".into(), scene)]);
}
