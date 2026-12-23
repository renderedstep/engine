//! A building its world seeds with its own kind, laid out as that building
//! whatever the place call answers: The Shrine on the Square walked into on
//! the live path with a scripted model, and the rows read back.
//!
//! The Shrine is a stub with a footprint and `kind: temple`. The place call
//! answers `warehouse` every time here, so a room dealt a temple's word was
//! dealt it from the stub's own kind, and a room dealt a warehouse's from the
//! answer.

use renderedstep_engine::engine::Engine;
use renderedstep_engine::model::{Live, Route, Secret};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use serde_json::{json, Value};
use std::path::Path;

fn world() -> String {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/the-shrine-on-the-square.sql");
    std::fs::read_to_string(path).expect("a world fixture")
}

struct Scripted {
    answers: Vec<(u16, Value)>,
    sent: Vec<Value>,
}

impl renderedstep_engine::model::http::Transport for Scripted {
    fn post(
        &mut self,
        _endpoint: &renderedstep_engine::model::route::Endpoint,
        body: &Value,
        _options: &renderedstep_engine::model::http::Options,
        _on_line: Option<&mut (dyn FnMut(&str) + '_)>,
    ) -> Result<renderedstep_engine::model::http::Posted, renderedstep_engine::model::http::Unreached>
    {
        self.sent.push(body.clone());
        let (status, answer) = self.answers.remove(0);
        Ok(renderedstep_engine::model::http::Posted {
            status,
            body: answer.to_string(),
        })
    }
}

fn answered(content: Value) -> (u16, Value) {
    (
        200,
        json!({"choices": [{"message": {"content": content.to_string()}, "finish_reason": "stop"}]}),
    )
}

/// The place call's answer: a warehouse, which the file's temple is not.
fn place() -> Value {
    json!({
        "description": "A stone hall under a low dome.",
        "lore": "Older than the square.",
        "place_kind": "warehouse",
        "parameters": {
            "inside": "a few rooms",
            "storeys_above": "ground floor only",
            "storeys_below": "a cellar",
            "danger": "safe",
            "gradient": "the same throughout",
            "hazard": "none",
        },
    })
}

fn room() -> Value {
    json!({
        "description": "A plain stone room.",
        "lore": "Everyone stops here first.",
        "items": [],
        "people": [],
    })
}

fn arrival() -> Value {
    json!({"description": "You arrive.", "summary": "Arrived."})
}

/// The shrine's world opened and a game started, with the shrine's own kind
/// set to `kind` first (`None` clears it).
fn started(kind: Option<&str>) -> (Engine, i64) {
    let mut engine = open_world(&world()).unwrap();
    let story = engine
        .story_titled(&format!("The Shrine on the Square{TITLE_SUFFIX}"))
        .unwrap();
    engine
        .store()
        .connection()
        .execute(
            "UPDATE locations SET kind = ?1 WHERE name = 'The Shrine'",
            [kind],
        )
        .unwrap();
    // Nobody more may be born, so the room's answer names nobody whatever
    // the population roll says: this file is about the building's kind.
    engine
        .store()
        .connection()
        .execute(
            "UPDATE stories SET people_limit = \
             (SELECT COUNT(*) FROM characters WHERE story_id = stories.id)",
            [],
        )
        .unwrap();
    let game = engine.start(story).unwrap();
    (engine, game)
}

/// Walks into the shrine with the model answering in turn; every request
/// it was sent.
fn walked_in(engine: &mut Engine, game: i64) -> Vec<Value> {
    let transport = Scripted {
        answers: [place(), room(), arrival()]
            .into_iter()
            .map(answered)
            .collect(),
        sent: Vec::new(),
    };
    let route = Route::Direct {
        key: Secret::new("own"),
    };
    let mut live = Live::with_transport(route, transport);
    let line = "/move The Shrine";
    engine
        .submit(game, line, line, &mut live, &mut |_| {})
        .unwrap();
    live.transport().sent.clone()
}

/// Each room of the shrine, in the order it was written: its storey and
/// the word it was dealt.
fn rooms(engine: &Engine) -> Vec<(i64, String)> {
    let connection = engine.store().connection();
    let mut statement = connection
        .prepare(
            "SELECT z, kind FROM locations WHERE parent_location_id = \
             (SELECT id FROM locations WHERE name = 'The Shrine') ORDER BY id",
        )
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn a_seeded_temple_is_laid_out_as_a_temple_whatever_the_place_call_answers() {
    let (mut engine, game) = started(Some("temple"));
    let sent = walked_in(&mut engine, game);
    assert_eq!(sent.len(), 3, "the place, its entry room and the arrival");

    let rooms = rooms(&engine);
    assert!(rooms.len() > 1, "{rooms:?}");
    assert_eq!(
        rooms[0].1, "shrine",
        "a temple's entry, not a warehouse's office"
    );
    for (storey, kind) in &rooms[1..] {
        let band: &[&str] = match storey {
            0 => &["shrine", "study"],
            _ => &["storeroom"],
        };
        assert!(band.contains(&kind.as_str()), "{storey}: {kind}");
    }
    assert!(
        rooms.iter().any(|(_, kind)| kind == "study"),
        "a word only a temple deals: {rooms:?}"
    );
}

#[test]
fn a_stub_with_no_kind_of_its_own_follows_the_place_call() {
    let (mut engine, game) = started(None);
    walked_in(&mut engine, game);

    let rooms = rooms(&engine);
    assert!(rooms.len() > 1, "{rooms:?}");
    assert_eq!(rooms[0].1, "office", "a warehouse's entry");
    for (_, kind) in &rooms[1..] {
        assert_eq!(kind, "storeroom", "a warehouse's every other room");
    }
}

#[test]
fn a_stub_whose_own_kind_is_not_a_buildings_follows_the_place_call() {
    let (mut engine, game) = started(Some("square"));
    walked_in(&mut engine, game);

    assert_eq!(rooms(&engine)[0].1, "office", "a warehouse's entry");
}

/// The stub's own kind decides only the rooms: nothing the model is sent
/// for the place moves with it.
#[test]
fn the_place_call_is_sent_the_same_request_whatever_the_stubs_own_kind() {
    let (mut seeded, seeded_game) = started(Some("temple"));
    let (mut plain, plain_game) = started(None);
    let seeded_sent = walked_in(&mut seeded, seeded_game);
    let plain_sent = walked_in(&mut plain, plain_game);

    assert_eq!(seeded_sent[0], plain_sent[0], "the place call");
}
