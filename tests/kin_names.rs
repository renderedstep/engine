//! The narrator names a person as the player does (`characters.called`):
//! wherever its request names somebody the player calls something, it is
//! told so right after the people here, in the narrator's words
//! (`scene/narrator.yml`'s `called`), and the talk narrator is asked for
//! "your mother" where it was asked for "Maren". The arrival writer is told
//! the same lines right after who is here. A request that names nobody the
//! player calls anything is what it always was.

use renderedstep_engine::data;
use renderedstep_engine::engine::Engine;
use renderedstep_engine::model::{Replay, Reply};
use renderedstep_engine::moment::LOOKS;
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use serde_json::{json, Value};
use std::path::Path;

const MAREN: i64 = 1_000_000_002;

/// The column as the game's migration adds it.
const ADD_CALLED: &str = r#"ALTER TABLE "characters" ADD "called" text;"#;

/// The line the narrator is told about Maren, whom the player calls mother.
const MAREN_IS_MOTHER: &str = "The player calls Maren \"mother\": name her \"your mother\" in the telling, \"Mother\" when the player speaks to her.\n\
     Anyone else keeps their own name.";

/// The gate (Cal and Maren in the market; the premise names Maren) with
/// Maren at peace, `sql` run over it, and a game started.
fn gate(sql: &str) -> (Engine, i64) {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-conversation-at-the-gate.sql");
    let world = std::fs::read_to_string(path).expect("a world fixture");
    let mut engine = open_world(&format!(
        "{world}UPDATE characters SET hostile = 0 WHERE id = {MAREN};{sql}"
    ))
    .unwrap();
    let story = engine
        .story_titled(&format!("A Conversation at the Gate{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    (engine, playthrough)
}

/// The opening scene, which the request tells as the turn before, told
/// without Maren's name.
const UNNAMED_OPENING: &str =
    "UPDATE scenes SET description = 'You stand beside the gate to the courtyard.';";

/// `sql` that has the player call Maren each of `called`.
fn calls_maren(called: &str) -> String {
    format!("{ADD_CALLED} UPDATE characters SET called = '{called}' WHERE id = {MAREN};")
}

fn reply(value: Value) -> Reply {
    Reply::from_value(&value).unwrap()
}

/// Every request of `purpose` the game sent for `line`, answered by
/// `replies`.
fn sent(sql: &str, line: &str, replies: Vec<Value>, purpose: &str) -> Vec<String> {
    let (mut engine, playthrough) = gate(sql);
    let mut replay = Replay::new(replies.into_iter().map(reply).collect());
    engine
        .submit(playthrough, line, "kin", &mut replay, &mut |_| {})
        .unwrap();
    replay.finish().unwrap();
    replay
        .sent()
        .iter()
        .filter(|request| request["purpose"] == purpose)
        .map(|request| request["user"].as_str().unwrap().to_string())
        .collect()
}

/// What the narrator was asked on a turn that only hums.
fn narrated(sql: &str) -> String {
    let asked = sent(
        sql,
        "hum a tune",
        vec![
            json!({
                "purpose": "classifier",
                "content": { "intent": "other", "target": "nothing", "also_named": "nothing" },
            }),
            json!({ "purpose": "narration", "content": "You hum." }),
        ],
        "narration",
    );
    assert_eq!(asked.len(), 1, "one narrator for the line");
    asked[0].clone()
}

/// What the talk narrator was asked when the player said hello to `target`.
fn talked(sql: &str, target: &str) -> String {
    let asked = sent(
        sql,
        &format!("Say hello to {target}"),
        vec![
            json!({
                "purpose": "classifier",
                "content": { "intent": "talk", "target": target, "also_named": "nothing" },
            }),
            json!({
                "purpose": "character",
                "content": {
                    "pre_thought": "My girl is home.",
                    "pre_feeling": "glad",
                    "action": "I wave back.",
                    "post_feeling": "warm",
                    "post_thought": "She looks tired.",
                    "inner_resolution": "I will put the kettle on.",
                    "engine_action": "none",
                },
            }),
            json!({ "purpose": "interaction-narration", "content": "She waves back." }),
        ],
        "interaction-narration",
    );
    assert_eq!(asked.len(), 1, "one talk narrator for the line");
    asked[0].clone()
}

#[test]
fn the_narrator_is_told_what_the_player_calls_somebody_here_right_after_the_people_here() {
    let asked = narrated(&calls_maren(r#"["mother", "Ma"]"#));
    assert!(
        asked.contains(&format!(
            "Also here: Maren (Maren). Nobody else is present.\n\n{MAREN_IS_MOTHER}\n\n"
        )),
        "{asked}"
    );
}

#[test]
fn on_a_look_the_line_comes_before_how_each_of_them_looks() {
    let asked = sent(
        &calls_maren(r#"["mother"]"#),
        "Look around the room",
        vec![
            json!({
                "purpose": "classifier",
                "content": { "intent": "examine", "target": "nothing", "also_named": "nothing" },
            }),
            json!({ "purpose": "narration", "content": "You look." }),
        ],
        "narration",
    )
    .remove(0);
    assert!(
        asked.contains(&format!(
            "Also here: Maren (Maren). Nobody else is present.\n\n{MAREN_IS_MOTHER}\n\n{LOOKS}\n\
             Maren: A blue coat and a wooden staff.\n\n"
        )),
        "{asked}"
    );
}

#[test]
fn the_line_is_the_narrators_words_with_the_person_put_in() {
    let person = data::narrator_called("person");
    for slot in ["%{name}", "%{called}", "%{Called}", "%{them}"] {
        assert!(person.contains(slot), "{slot} in {person}");
    }
    assert_eq!(
        data::narrator_called("others"),
        "Anyone else keeps their own name."
    );
    assert!(!data::narrator_instructions().contains("calls"));
}

#[test]
fn the_name_takes_a_capital_and_the_persons_own_pronoun() {
    let asked = narrated(&format!(
        "{} UPDATE characters SET sex = 'male' WHERE id = {MAREN};",
        calls_maren(r#"["da"]"#)
    ));
    assert!(
        asked.contains(
            "The player calls Maren \"da\": name him \"your da\" in the telling, \"Da\" when the player speaks to him.\n"
        ),
        "{asked}"
    );
    let asked = narrated(&format!(
        "{} UPDATE characters SET sex = 'unknown' WHERE id = {MAREN};",
        calls_maren(r#"["  aunt  "]"#)
    ));
    assert!(
        asked.contains(
            "The player calls Maren \"aunt\": name them \"your aunt\" in the telling, \"Aunt\" when the player speaks to them.\n"
        ),
        "{asked}"
    );
}

#[test]
fn somebody_named_in_the_request_but_not_here_is_told_too() {
    // Maren is in the courtyard, and the premise still names her.
    let away = format!(
        "{} UPDATE characters SET location_id = 1000000002 WHERE id = {MAREN};",
        calls_maren(r#"["mother"]"#)
    );
    let asked = narrated(&away);
    assert!(
        asked.contains(&format!("Nobody else is here.\n\n{MAREN_IS_MOTHER}\n\n")),
        "{asked}"
    );
    // Named nowhere in the request: not told.
    let asked = narrated(&format!(
        "{away} UPDATE stories SET summary = 'Cal must settle a disagreement and travel on.';
         {UNNAMED_OPENING}"
    ));
    assert!(!asked.contains("Maren"), "{asked}");
    assert!(!asked.contains("The player calls"), "{asked}");
}

#[test]
fn a_name_inside_a_longer_word_is_not_the_person() {
    let asked = narrated(&format!(
        "{} UPDATE characters SET location_id = 1000000002 WHERE id = {MAREN};
         UPDATE stories SET summary = 'Cal and Marena can settle their disagreement.';
         {UNNAMED_OPENING}",
        calls_maren(r#"["mother"]"#)
    ));
    assert!(asked.contains("Marena"), "{asked}");
    assert!(!asked.contains("The player calls"), "{asked}");
}

#[test]
fn nobody_the_player_calls_anything_leaves_the_request_as_it_was() {
    let before = narrated("");
    for sql in [
        ADD_CALLED.to_string(),
        calls_maren("[]"),
        calls_maren("not json"),
    ] {
        assert_eq!(narrated(&sql), before, "{sql}");
    }
    assert!(!before.contains("The player calls"), "{before}");
    assert!(
        !before.contains(data::narrator_called("others")),
        "{before}"
    );
}

#[test]
fn the_talk_narrator_is_asked_for_your_mother_and_told_the_line() {
    let asked = talked(&calls_maren(r#"["mother"]"#), "your mother");
    for said in [
        MAREN_IS_MOTHER,
        "Refer to the character as your mother. Refer to Maren as she/her/hers.",
        "Everything you know about your mother is the reaction above",
        "put\nthe speech in your mother's mouth as written. When spoken_line is not empty, its words appear in the prose exactly as written,\ninside quotation marks. Do not add facts about your mother,",
        "action: Your mother says, \"Huh?\"",
        "Your mother turns to you, her eyes wide.",
        "Immediately your mother shuts her eyes",
    ] {
        assert!(asked.contains(said), "{said:?} in {asked}");
    }
}

#[test]
fn the_talk_narrator_names_somebody_the_player_calls_nothing_as_before() {
    let asked = talked("", "Maren");
    assert!(
        asked.contains("Refer to the character as Maren. Refer to Maren as she/her/hers."),
        "{asked}"
    );
    assert!(asked.contains("action: Maren says, \"Huh?\""), "{asked}");
    assert!(!asked.contains("your mother"), "{asked}");
    assert!(!asked.contains("The player calls"), "{asked}");
}

/// What the arrival writer was asked when the player walked into the
/// courtyard, with Maren standing there.
fn arrived(sql: &str) -> String {
    let asked = sent(
        &format!("UPDATE characters SET location_id = 1000000002 WHERE id = {MAREN};{sql}"),
        "/go Courtyard",
        vec![json!({
            "purpose": "arrival",
            "content": { "description": "You come in.", "summary": "You come in." },
        })],
        "arrival",
    );
    assert_eq!(asked.len(), 1, "one arrival for the move");
    asked[0].clone()
}

#[test]
fn the_arrival_writer_is_told_what_the_player_calls_somebody_here_right_after_who_is_here() {
    let asked = arrived(&calls_maren(r#"["mother"]"#));
    let who = asked.find("## Who Is Here\n").expect("who is here");
    let line = asked.find(MAREN_IS_MOTHER).expect("the line");
    assert!(who < line, "{asked}");
    assert!(
        asked.contains(&format!("\n\n{MAREN_IS_MOTHER}\n\n## Just Before This\n")),
        "{asked}"
    );
}

#[test]
fn an_arrival_among_nobody_the_player_calls_anything_is_as_it_was() {
    let before = arrived("");
    assert!(before.contains("## Who Is Here\n"), "{before}");
    assert!(!before.contains("The player calls"), "{before}");
    assert_eq!(arrived(&calls_maren("[]")), before);
}
