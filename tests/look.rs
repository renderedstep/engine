//! A look around the room, or at somebody in it: the narrator is told how
//! each person here looks, in the world's own words, and asked to describe
//! them along with the room. A look at a thing, and any other turn, is told
//! no looks.

use renderedstep_engine::data;
use renderedstep_engine::moment::LOOKS;
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::{engine::Engine, model::Replay, model::Reply};
use serde_json::{json, Value};
use std::path::Path;

/// A Turn at the Gate, with `sql` run over it: Cal in the market with
/// Maren, who wears "A blue coat and a wooden staff.", and a red coin on the
/// flagstones.
fn gate(sql: &str) -> (Engine, i64) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-turn-at-the-gate.sql");
    let world = std::fs::read_to_string(path).expect("a world fixture");
    let mut engine = open_world(&format!("{world}{sql}")).unwrap();
    let story = engine
        .story_titled(&format!("A Turn at the Gate{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    (engine, playthrough)
}

/// A second person in the market, Halkett Rowe, who looks otherwise.
const ROWE: &str = "
    CREATE TEMP TABLE rowe AS SELECT * FROM characters WHERE fullname = 'Maren';
    UPDATE rowe SET id = 1000000003, fullname = 'Halkett Rowe', nickname = 'Rowe',
        appearance = 'A grey cloak, ink on both cuffs.';
    INSERT INTO characters SELECT * FROM rowe;";

/// What the narrator was asked for `line`, read by the classifier as
/// `intent` at `target`.
fn narrator_asked(sql: &str, line: &str, intent: &str, target: &str) -> String {
    let (mut engine, game) = gate(sql);
    let replies = [
        json!({
            "purpose": "classifier",
            "content": { "intent": intent, "target": target, "also_named": "nothing" },
        }),
        json!({ "purpose": "narration", "content": "You look." }),
    ];
    let mut replay = Replay::new(
        replies
            .iter()
            .map(|reply| Reply::from_value(reply).unwrap())
            .collect(),
    );
    engine
        .submit(game, line, "look", &mut replay, &mut |_| {})
        .unwrap();
    replay.finish().unwrap();
    let asked: Vec<&Value> = replay
        .sent()
        .iter()
        .filter(|sent| sent["purpose"] == "narration")
        .collect();
    assert_eq!(asked.len(), 1, "one narrator for the line");
    asked[0]["user"].as_str().unwrap().to_string()
}

fn look_line() -> &'static str {
    data::narrator_doing("look").expect("a look line")
}

#[test]
fn a_look_around_tells_how_the_one_person_here_looks() {
    let asked = narrator_asked("", "Look around the room", "examine", "nothing");
    assert!(
        asked.contains(&format!(
            "{LOOKS}\nMaren: A blue coat and a wooden staff.\n\n"
        )),
        "{asked}"
    );
    assert!(asked.contains(look_line()), "{asked}");
    assert!(!asked.contains("looking more closely"), "{asked}");
}

#[test]
fn a_look_around_tells_how_each_of_two_people_looks_in_the_order_they_are_named() {
    let asked = narrator_asked(ROWE, "look around", "examine", "nothing");
    assert!(
        asked.contains(&format!(
            "{LOOKS}\nMaren: A blue coat and a wooden staff.\n\
             Halkett Rowe: A grey cloak, ink on both cuffs.\n\n"
        )),
        "{asked}"
    );
    let named = asked.find("Also here: ").expect("the people here");
    assert!(named < asked.find(LOOKS).unwrap(), "{asked}");
}

#[test]
fn a_look_at_somebody_is_a_look_and_tells_how_they_look() {
    let asked = narrator_asked(ROWE, "look at Maren", "examine", "Maren");
    assert!(asked.contains(look_line()), "{asked}");
    assert!(
        asked.contains("Maren: A blue coat and a wooden staff."),
        "{asked}"
    );
}

#[test]
fn a_person_the_world_gave_no_look_is_left_off_and_nobodys_look_is_no_line() {
    let asked = narrator_asked(
        &format!("{ROWE}\nUPDATE characters SET appearance = NULL WHERE fullname = 'Maren';"),
        "look around",
        "examine",
        "nothing",
    );
    assert!(
        asked.contains(&format!(
            "{LOOKS}\nHalkett Rowe: A grey cloak, ink on both cuffs.\n\n"
        )),
        "{asked}"
    );
    let asked = narrator_asked(
        "UPDATE characters SET appearance = '' WHERE fullname = 'Maren';",
        "look around",
        "examine",
        "nothing",
    );
    assert!(!asked.contains(LOOKS), "{asked}");
    assert!(asked.contains(look_line()), "{asked}");
}

#[test]
fn a_look_at_a_thing_and_any_other_turn_are_told_no_looks() {
    let asked = narrator_asked("", "look at the coin", "examine", "red coin");
    assert!(asked.contains("looking more closely"), "{asked}");
    assert!(!asked.contains(LOOKS), "{asked}");
    assert!(!asked.contains(look_line()), "{asked}");
    let asked = narrator_asked("", "hum a tune", "other", "nothing");
    assert!(!asked.contains(LOOKS), "{asked}");
    assert!(!asked.contains(look_line()), "{asked}");
}
