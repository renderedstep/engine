//! What the player calls a person (`characters.called`): "mother" names
//! whoever the player calls mother, with "your", "my", "Ida's" or "the" in
//! front of it, wherever a person's name is matched; the person is still
//! shown by their fullname; a word nobody is called still refuses; and a
//! database without the column opens and plays as it always did.

use renderedstep_engine::classifier;
use renderedstep_engine::engine::{Engine, Error, Submitted};
use renderedstep_engine::grammar::Grammar;
use renderedstep_engine::intent::build_intent;
use renderedstep_engine::model::{Replay, Reply};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::records::Records;
use renderedstep_engine::room::{without_determiners, Person, Place, Record, Room};
use serde_json::{json, Value};
use std::path::Path;

const MAREN: i64 = 1_000_000_002;

/// The column as the game's migration adds it: a JSON array of strings in
/// a nullable text column.
const ADD_CALLED: &str = r#"ALTER TABLE "characters" ADD "called" text;"#;

fn world(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("parity/worlds")
            .join(format!("{name}.sql")),
    )
    .expect("a world fixture")
}

/// The gate with Maren at peace, `sql` run over it, and a game started.
fn gate(sql: &str) -> (Engine, i64) {
    let mut engine = open_world(&format!(
        "{}UPDATE characters SET hostile = 0 WHERE id = {MAREN};{sql}",
        world("a-conversation-at-the-gate")
    ))
    .unwrap();
    let story = engine
        .story_titled(&format!("A Conversation at the Gate{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    (engine, playthrough)
}

/// The gate where the player calls Maren "mother".
fn gate_with_mother() -> (Engine, i64) {
    gate(&format!(
        r#"{ADD_CALLED} UPDATE characters SET called = '["mother"]' WHERE id = {MAREN};"#
    ))
}

fn reply(value: Value) -> Reply {
    Reply::from_value(&value).unwrap()
}

/// What the classifier answers: a talk to `target`.
fn read_as_talk(target: &str) -> Reply {
    reply(json!({
        "purpose": "classifier",
        "content": { "intent": "talk", "target": target, "also_named": "nothing" },
    }))
}

/// The person's whole answer, and the exchange's narration.
fn conversation() -> Vec<Reply> {
    vec![
        reply(json!({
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
        })),
        reply(json!({ "purpose": "interaction-narration", "content": "Maren waves back." })),
    ]
}

fn submit(
    engine: &mut Engine,
    playthrough: i64,
    line: &str,
    replies: Vec<Reply>,
) -> (Submitted, Replay) {
    let mut replay = Replay::new(replies);
    let submitted = engine
        .submit(playthrough, line, "kin", &mut replay, &mut |_| {})
        .unwrap();
    (submitted, replay)
}

fn talked_to(engine: &Engine) -> Vec<i64> {
    let conn = engine.store().connection();
    let mut statement = conn
        .prepare("SELECT character_id FROM interactions ORDER BY id")
        .unwrap();
    let ids = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    ids
}

#[test]
fn say_hello_to_your_mother_talks_to_the_person_called_mother() {
    let (mut engine, playthrough) = gate_with_mother();
    let mut replies = vec![read_as_talk("your mother")];
    replies.extend(conversation());
    let (submitted, replay) = submit(
        &mut engine,
        playthrough,
        "Say hello to your mother",
        replies,
    );
    replay.finish().unwrap();
    assert!(
        submitted.turned.refusal.is_none(),
        "{:?}",
        submitted.turned.refusal
    );
    assert_eq!(
        replay.calls(),
        ["classifier", "character", "interaction-narration"]
    );
    assert_eq!(talked_to(&engine), [MAREN]);

    let classified = &replay.sent()[0];
    let text = classified.to_string();
    assert!(
        text.contains(r#"- Maren (Maren, mother)"#),
        "the classifier is shown what Maren is called: {text}"
    );
}

#[test]
fn a_word_nobody_is_called_still_refuses_and_offers_the_fullname() {
    let (mut engine, playthrough) = gate_with_mother();
    let (submitted, replay) = submit(
        &mut engine,
        playthrough,
        "Say hello to your father",
        vec![read_as_talk("your father")],
    );
    replay.finish().unwrap();
    let refusal = submitted.turned.refusal.expect("a refusal");
    assert_eq!(refusal.kind, "unresolved");
    assert_eq!(
        refusal.offer.as_deref(),
        Some("Here with you: Maren."),
        "{refusal:?}"
    );
    assert!(talked_to(&engine).is_empty());
}

#[test]
fn without_the_column_mother_names_nobody_as_before() {
    let (mut engine, playthrough) = gate("");
    let (submitted, replay) = submit(
        &mut engine,
        playthrough,
        "Say hello to your mother",
        vec![read_as_talk("your mother")],
    );
    replay.finish().unwrap();
    let refusal = submitted.turned.refusal.expect("a refusal");
    assert_eq!(refusal.kind, "unresolved");
    assert!(talked_to(&engine).is_empty());

    let (mut engine, playthrough) = gate("");
    for (line, understood) in [
        ("talk to Maren", Some("talk -> Maren")),
        ("talk to your mother", None),
    ] {
        let outcome = engine.play(playthrough, line, &mut |_| {}).unwrap();
        assert_eq!(
            outcome.report.understood.as_deref(),
            understood,
            "{line}: {:?}",
            outcome.report
        );
    }
}

#[test]
fn the_grammar_reads_your_mother_with_no_model() {
    let (mut engine, playthrough) = gate_with_mother();
    let outcome = engine
        .play(playthrough, "talk to your mother", &mut |_| {})
        .unwrap();
    assert_eq!(
        outcome.report.understood.as_deref(),
        Some("talk -> Maren"),
        "{:?}",
        outcome.report
    );
}

#[test]
fn a_null_or_malformed_called_is_nobody_called_anything() {
    for value in ["NULL", "'[]'", "'not json'", "'{\"a\":1}'", "'[\"  \", 3]'"] {
        let (mut engine, playthrough) = gate(&format!(
            "{ADD_CALLED} UPDATE characters SET called = {value} WHERE id = {MAREN};"
        ));
        let outcome = engine
            .play(playthrough, "talk to your mother", &mut |_| {})
            .unwrap();
        assert_eq!(
            outcome.report.understood, None,
            "{value}: {:?}",
            outcome.report
        );
    }
}

/// The world at a migration newer than the engine's, with `sql` run over it.
fn migrated(sql: &str) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("the-quay-house")).unwrap();
    conn.execute_batch(sql).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (version) VALUES ('29990101000000')",
        [],
    )
    .unwrap();
    conn
}

#[test]
fn a_newer_database_opens_with_or_without_the_column() {
    assert!(Engine::from_connection(migrated("")).is_ok());
    assert!(Engine::from_connection(migrated(ADD_CALLED)).is_ok());
}

#[test]
fn the_column_declared_another_way_is_refused() {
    for (sql, fact) in [
        (
            r#"ALTER TABLE "characters" ADD "called" json;"#,
            "found column characters.called json pk=0",
        ),
        (
            r#"ALTER TABLE "characters" ADD "called" text NOT NULL DEFAULT '[]';"#,
            "found column characters.called text not null default '[]' pk=0",
        ),
    ] {
        match Engine::from_connection(migrated(sql)) {
            Err(Error::SchemaChanged { differences, .. }) => assert_eq!(differences, [fact]),
            other => panic!("{sql}: expected a changed schema, got {:?}", other.err()),
        }
    }
}

fn kin() -> Room {
    Room {
        protagonist: Some(Person {
            id: 1,
            fullname: "Ida Marsh".into(),
            nickname: None,
            called: Vec::new(),
        }),
        here: Some(Place {
            id: 10,
            name: "The Marsh Kitchen".into(),
        }),
        exits: Vec::new(),
        fallen: Vec::new(),
        cast: vec![
            Person {
                id: 2,
                fullname: "Annis Marsh".into(),
                nickname: Some("Annis".into()),
                called: vec!["mother".into(), "Ma".into()],
            },
            Person {
                id: 3,
                fullname: "Tobin Reed".into(),
                nickname: None,
                called: Vec::new(),
            },
        ],
        lying: Vec::new(),
        carried: Vec::new(),
        parts: Vec::new(),
        abilities: Vec::new(),
        over: false,
    }
}

fn speaker(room: &Room, target: &str) -> Option<i64> {
    build_intent(room, Some("talk"), Some(target), None, None)
        .speaker
        .and_then(|who| who.id())
}

#[test]
fn every_name_a_person_answers_to_finds_them() {
    let room = kin();
    for target in [
        "Annis Marsh",
        "annis",
        "mother",
        "Mother",
        "ma",
        "your mother",
        "my mother",
        "his mother",
        "her mother",
        "their mother",
        "our mother",
        "Ida's mother",
        "Ida\u{2019}s mother",
        "the mother",
        "your Annis",
    ] {
        assert_eq!(speaker(&room, target), Some(2), "{target}");
    }
    for target in ["father", "your father", "your", "mothers", "Annis's"] {
        assert_eq!(speaker(&room, target), None, "{target}");
    }
}

#[test]
fn the_grammar_finds_a_person_by_what_they_are_called() {
    let room = kin();
    let grammar = Grammar::new(&room);
    for line in [
        "talk to mother",
        "talk to your mother",
        "/talk Ida's mother",
        "talk to my Ma",
    ] {
        let reading = grammar.parse(line);
        assert_eq!(
            reading.understood.as_deref(),
            Some("talk -> Annis Marsh"),
            "{line}: {reading:?}"
        );
    }
    assert!(grammar.parse("talk to your father").refusal.is_some());
}

#[test]
fn the_classifier_is_offered_every_name() {
    let room = kin();
    let call = classifier::call(&Records::default(), &room, "Say hello to your mother");
    assert!(
        call.user
            .contains("- Annis Marsh (Annis, mother, Ma)\n- Tobin Reed"),
        "{}",
        call.user
    );
    let schema = call.schema.unwrap().to_string();
    for name in ["\"Annis Marsh\"", "\"Annis\"", "\"mother\"", "\"Ma\""] {
        assert!(schema.contains(name), "{name} in {schema}");
    }
}

#[test]
fn names_and_aliases_keep_the_fullname_first_and_drop_blanks() {
    let person = Person {
        id: 2,
        fullname: "Annis Marsh".into(),
        nickname: Some("Annis".into()),
        called: vec!["mother".into(), "Annis".into()],
    };
    assert_eq!(person.names(), ["Annis Marsh", "Annis", "mother", "Annis"]);
    assert_eq!(person.aliases(), ["Annis", "mother"]);
    assert_eq!(Record::Person(person).label(), "Annis Marsh");
}

#[test]
fn determiners_come_off_the_front_only_while_a_name_is_left() {
    for (typed, bare) in [
        ("your mother", "mother"),
        ("  Your   mother ", "mother"),
        ("Ida's mother", "mother"),
        ("the Ringer", "Ringer"),
        ("your", "your"),
        ("Ida's", "Ida's"),
        ("mother", "mother"),
        ("my old mother", "old mother"),
        ("'s mother", "'s mother"),
    ] {
        assert_eq!(without_determiners(typed), bare, "{typed}");
    }
}
