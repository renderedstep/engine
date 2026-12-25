//! The map creator: A Town of Three Streets (Thornwick, which has no
//! designed plan) laid out as the world's loader lays it out, through models
//! that answer the map creator's one call, and the rows read back: the town
//! drawn from the picks, and every reader after it reading the names given.

use renderedstep_engine::engine::Engine;
use renderedstep_engine::map_creator::{PURPOSE, SCHEMA};
use renderedstep_engine::model::{
    Agent, Answer, Book, Call, Failure, Filed, Models, Unavailable, Verify,
};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::records::{int, string, text, Records};
use serde_json::{json, Value};
use std::path::Path;

const THORNWICK: i64 = 1_000_000_003;

/// Models that answer every call with `answer`, and keep what they were
/// asked.
struct Mapper {
    names: bool,
    answer: Result<Value, Failure>,
    asked: Vec<(String, Call)>,
}

impl Mapper {
    fn answering(answer: Value) -> Mapper {
        Mapper {
            names: true,
            answer: Ok(answer),
            asked: Vec::new(),
        }
    }
}

impl Models for Mapper {
    fn ask(
        &mut self,
        _book: &mut Book,
        agent: &mut Agent,
        call: &Call,
        _verify: Option<Verify>,
        _on_chunk: Option<&mut (dyn FnMut(&str) + '_)>,
    ) -> Result<Answer, Failure> {
        self.asked.push((agent.purpose().to_string(), call.clone()));
        self.answer.clone().map(|content| Answer {
            content,
            model: None,
        })
    }

    fn system_one(&self) -> bool {
        false
    }

    fn ask_questions(
        &mut self,
        _book: &mut Book,
        _filed: &Filed,
        _state: &Value,
        _questions: &Value,
    ) -> Result<Value, Unavailable> {
        Err(Unavailable("none".into()))
    }

    fn names_towns(&self) -> bool {
        self.names
    }
}

fn world() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-town-of-three-streets.sql"),
    )
    .expect("a world fixture")
}

fn opened(extra: &str) -> (Engine, i64) {
    let engine = open_world(&format!("{}\n{extra}", world())).unwrap();
    let story = engine
        .story_titled(&format!("A Town of Three Streets{TITLE_SUFFIX}"))
        .unwrap();
    (engine, story)
}

/// Thornwick laid out through `models`, and its rows.
fn laid(models: &mut Mapper) -> Records {
    let (mut engine, story) = opened("");
    let towns = engine
        .lay_out_towns_naming(story, false, Some(models))
        .unwrap();
    assert_eq!(towns.len(), 1);
    engine.store().load().unwrap()
}

/// The town's strips, rooms and lots as they were written.
fn rows(records: &Records) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut strips: Vec<_> = records.table("town_strips").iter().collect();
    strips.sort_by_key(|row| int(row, "position"));
    for row in strips {
        out.push(format!(
            "strip {} {:?} {:?}",
            string(row, "kind"),
            text(row, "name"),
            text(row, "street")
        ));
    }
    for row in records.select("locations", |row| {
        int(row, "parent_location_id") == Some(THORNWICK)
    }) {
        out.push(format!(
            "room {} {:?}",
            string(row, "name"),
            text(row, "kind")
        ));
    }
    out.join("\n")
}

/// The names of the town's streets, square and yards, in id order.
fn rooms(records: &Records) -> Vec<String> {
    records
        .select("locations", |row| {
            int(row, "parent_location_id") == Some(THORNWICK) && int(row, "x").is_some()
        })
        .into_iter()
        .map(|row| string(row, "name").to_string())
        .collect()
}

/// Thornwick laid out with no map creator.
fn plain() -> Records {
    let (mut engine, story) = opened("");
    engine.lay_out_towns(story, false).unwrap();
    engine.store().load().unwrap()
}

fn answer() -> Value {
    json!({
        "size": "village",
        "pattern": "around a square",
        "quarters": [
            {"trade": "market", "where": "the heart", "name": "the Candle Quarter", "streets": ["Wick Street", "Chandlers' Row", "Wax Lane"]},
            {"trade": "crafts", "where": "east", "name": "the Forge End", "streets": ["Bellows Row", "Tallow Lane", "Anvil Walk"]}
        ],
        "landmarks": [
            {"kind": "well", "where": "the heart", "name": "the Old Well Yard"},
            {"kind": "temple", "where": "the heart", "name": "the Candle Temple"},
            {"kind": "guildhall", "where": "the heart", "name": "the Chandlers' Hall"}
        ],
        "square": "the Candle Square",
        "main_street": "the High Street"
    })
}

/// One call, filed under the map creator, before anything is drawn,
/// telling the world's count and asking for picks by the schema; the town
/// drawn from them: the square, the main street and the landmark named as
/// picked, a street a quarter's, every street the world asks for.
#[test]
fn one_call_decides_and_names_the_town() {
    let mut models = Mapper::answering(answer());
    let records = laid(&mut models);
    assert_eq!(models.asked.len(), 1, "one call per town");
    let (purpose, call) = &models.asked[0];
    assert_eq!(purpose, PURPOSE);
    assert_eq!(call.schema.as_ref().unwrap()["name"], json!(SCHEMA));
    assert!(
        call.user
            .contains("The world says it has 3 streets and a square.\n"),
        "{}",
        call.user
    );
    assert!(call.user.contains("Its way in: from The North Road.\n"));
    let rooms = rooms(&records);
    assert_eq!(rooms[0], "the Candle Square", "{}", self::rows(&records));
    assert!(
        rooms.iter().any(|room| room.contains("the High Street")),
        "{rooms:?}"
    );
    assert!(
        rooms.contains(&"the Old Well Yard".to_string()),
        "{rooms:?}"
    );
    let streets: Vec<String> = records
        .table("town_strips")
        .iter()
        .filter_map(|row| text(row, "street").map(str::to_string))
        .fold(Vec::new(), |mut seen, street| {
            if !seen.contains(&street) {
                seen.push(street);
            }
            seen
        });
    assert_eq!(streets.len(), 3, "{streets:?}");
    assert_ne!(rooms, self::rooms(&plain()));
}

/// A landmark building stands under its own name, unless the world already
/// stands one of its sort in the town: Thornwick's Shrine is a temple, so
/// the temple picked is dropped and the guildhall stands.
#[test]
fn a_landmark_building_keeps_its_name() {
    let mut models = Mapper::answering(answer());
    let records = laid(&mut models);
    let lots: Vec<&str> = records
        .select("locations", |row| {
            int(row, "parent_location_id") == Some(THORNWICK) && int(row, "x").is_none()
        })
        .into_iter()
        .map(|row| string(row, "name"))
        .collect();
    assert!(lots.contains(&"the Chandlers' Hall"), "{lots:?}");
    assert!(!lots.contains(&"the Candle Temple"), "{lots:?}");
    assert!(
        lots.len() < 60,
        "a village of three streets: {} lots",
        lots.len()
    );
}

/// Names that fail the engine's check -- the town's own name in it, a
/// comma, a place the story holds -- are not used, and the closed list's
/// stand in.
#[test]
fn a_name_that_fails_is_not_used() {
    let mut answer = answer();
    answer["square"] = json!("Thornwick Square");
    answer["main_street"] = json!("The Inn");
    answer["quarters"][0]["streets"] = json!(["the row, by the mill"]);
    let mut models = Mapper::answering(answer);
    let records = laid(&mut models);
    let rooms = rooms(&records);
    assert_eq!(rooms[0], "the square");
    for room in &rooms {
        assert!(!room.contains("Thornwick"), "{rooms:?}");
        assert!(!room.starts_with("The Inn"), "{rooms:?}");
        assert!(!room.contains("by the mill"), "{rooms:?}");
    }
}

/// A failed call, an answer that is not an object, or models that do not
/// name towns (the engine sweep's) lay the town out exactly as with no map
/// creator; the last asks nothing.
#[test]
fn no_answer_draws_the_one_shape() {
    let plain = rows(&plain());
    for mut models in [
        Mapper {
            names: true,
            answer: Err(Failure::Provider("down".into())),
            asked: Vec::new(),
        },
        Mapper::answering(json!("a village")),
        Mapper {
            names: false,
            ..Mapper::answering(answer())
        },
    ] {
        let records = laid(&mut models);
        assert_eq!(rows(&records), plain);
        assert_eq!(models.asked.len(), usize::from(models.names));
    }
}

/// A town laid out already is never drawn again, a dry run asks nothing,
/// and a designed plan is never sent.
#[test]
fn only_a_town_drawn_now_is_asked_for() {
    let (mut engine, story) = opened("");
    let mut models = Mapper::answering(answer());
    engine
        .lay_out_towns_naming(story, true, Some(&mut models))
        .unwrap();
    assert!(models.asked.is_empty(), "a dry run asks nothing");
    engine
        .lay_out_towns_naming(story, false, Some(&mut models))
        .unwrap();
    assert_eq!(models.asked.len(), 1);
    let again = engine
        .lay_out_towns_naming(story, false, Some(&mut models))
        .unwrap();
    assert!(again.is_empty());
    assert_eq!(models.asked.len(), 1, "a laid-out town is never redrawn");

    let designed = "
INSERT INTO town_strips (town_id, position, kind, x, y, width, depth, created_at, updated_at) VALUES(1000000001, 0, 'square', 0, 0, 20, 20, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO town_strips (town_id, position, kind, x, y, width, depth, created_at, updated_at) VALUES(1000000001, 1, 'street', 20, 6, 30, 8, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
";
    let (mut engine, story) = opened(designed);
    let mut models = Mapper::answering(answer());
    let laid = engine
        .lay_out_towns_naming(story, false, Some(&mut models))
        .unwrap();
    assert_eq!(laid.len(), 1);
    assert!(models.asked.is_empty(), "a designed plan is never sent");
}
