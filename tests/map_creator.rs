//! The map creator: A Town of Three Streets (Thornwick, which has no
//! designed plan) laid out as the world's loader lays it out, through models
//! that answer the map creator's one call with names, and the rows read
//! back: every reader after it reads the names it gave.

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
struct Namer {
    names: bool,
    answer: Result<Value, Failure>,
    asked: Vec<(String, Call)>,
}

impl Namer {
    fn answering(answer: Value) -> Namer {
        Namer {
            names: true,
            answer: Ok(answer),
            asked: Vec::new(),
        }
    }
}

impl Models for Namer {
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
fn laid(models: &mut Namer) -> (Engine, Records) {
    let (mut engine, story) = opened("");
    let towns = engine
        .lay_out_towns_naming(story, false, Some(models))
        .unwrap();
    assert_eq!(towns.len(), 1);
    let records = engine.store().load().unwrap();
    (engine, records)
}

/// The town's strips' names and streets, in order.
fn strips(records: &Records) -> Vec<(String, Option<String>, Option<String>)> {
    let mut strips: Vec<_> = records.table("town_strips").iter().collect();
    strips.sort_by_key(|row| int(row, "position"));
    strips
        .iter()
        .map(|row| {
            (
                string(row, "kind").to_string(),
                text(row, "name").map(str::to_string),
                text(row, "street").map(str::to_string),
            )
        })
        .collect()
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

/// What the closed list names Thornwick, laid out with no map creator.
fn drawn() -> Vec<String> {
    let (mut engine, story) = opened("");
    engine.lay_out_towns(story, false).unwrap();
    rooms(&engine.store().load().unwrap())
}

const NAMES: [&str; 4] = [
    "the Well Square",
    "Tanners' Row",
    "the Cooper's Yard",
    "Candle Lane",
];

fn answer() -> Value {
    json!({
        "strip_1": NAMES[0],
        "strip_2": NAMES[1],
        "strip_3": NAMES[2],
        "strip_4": NAMES[3],
    })
}

/// One call, filed under the map creator, carrying the whole plan and
/// asking for one name per strip by its schema; and every strip, its room
/// and every lot on a street named from the answer.
#[test]
fn one_call_names_every_strip_and_the_lots_read_it() {
    let mut models = Namer::answering(answer());
    let (_engine, records) = laid(&mut models);
    assert_eq!(models.asked.len(), 1, "one call per town");
    let (purpose, call) = &models.asked[0];
    assert_eq!(purpose, PURPOSE);
    let schema = call.schema.as_ref().unwrap();
    assert_eq!(schema["name"], json!(SCHEMA));
    assert_eq!(
        schema["schema"]["required"],
        json!(["strip_1", "strip_2", "strip_3", "strip_4"])
    );
    assert!(
        call.user.contains("## The Town\nname: Thornwick\n"),
        "{}",
        call.user
    );
    assert!(call
        .user
        .contains("The way in from The North Road arrives on it."));
    assert_eq!(rooms(&records), NAMES.map(str::to_string).to_vec());
    let strips = strips(&records);
    for ((kind, name, street), given) in strips.iter().zip(NAMES) {
        assert_eq!(name.as_deref(), Some(given));
        assert_eq!(street.as_deref(), (kind == "street").then_some(given));
    }
    let lots: Vec<String> = records
        .select("locations", |row| {
            int(row, "parent_location_id") == Some(THORNWICK) && int(row, "x").is_none()
        })
        .into_iter()
        .map(|row| string(row, "name").to_string())
        .collect();
    assert!(
        lots.iter().any(|lot| lot.ends_with(" on Tanners' Row")),
        "{lots:?}"
    );
    assert!(
        lots.iter().any(|lot| lot.ends_with(" on Candle Lane")),
        "{lots:?}"
    );
    assert!(!lots.iter().any(|lot| lot.contains("the east")), "{lots:?}");
}

/// The names change nothing else: the same boxes, kinds, plots and
/// doorways as the town the closed list names.
#[test]
fn naming_moves_nothing_the_plan_drew() {
    let shape = |records: &Records| {
        let mut rows: Vec<String> = records
            .table("town_strips")
            .iter()
            .chain(records.table("plots"))
            .map(|row| {
                [
                    "position", "kind", "x", "y", "width", "depth", "strip", "side",
                ]
                .map(|column| format!("{:?}", row.get(column)))
                .join(" ")
            })
            .collect();
        rows.sort();
        rows
    };
    let mut models = Namer::answering(answer());
    let (_engine, named) = laid(&mut models);
    let (mut engine, story) = opened("");
    engine.lay_out_towns(story, false).unwrap();
    let plain = engine.store().load().unwrap();
    assert_eq!(shape(&named), shape(&plain));
    assert_eq!(
        named.table("location_connections").len(),
        plain.table("location_connections").len()
    );
}

/// A name that fails the engine's check -- the town's own name in it, a
/// comma, blank, too long, a place the story holds, or another strip's --
/// leaves that strip the closed list's name, and only that strip.
#[test]
fn a_name_that_fails_keeps_the_closed_lists() {
    let drawn = drawn();
    let mut models = Namer::answering(json!({
        "strip_1": "the Well Square",
        "strip_2": "Thornwick Row",
        "strip_3": "The Inn",
        "strip_4": "the well square",
    }));
    let (_engine, records) = laid(&mut models);
    let rooms = rooms(&records);
    assert_eq!(rooms[0], drawn[0], "a name another strip gave is nobody's");
    assert_eq!(rooms[1], drawn[1]);
    assert_eq!(rooms[2], drawn[2]);
    assert_eq!(rooms[3], drawn[3]);
}

/// A failed call, an answer that is not an object, or models that do not
/// name towns (the engine sweep's) leave every strip the closed list's name;
/// the last asks nothing.
#[test]
fn no_answer_keeps_every_drawn_name() {
    let drawn = drawn();
    for mut models in [
        Namer {
            names: true,
            answer: Err(Failure::Provider("down".into())),
            asked: Vec::new(),
        },
        Namer::answering(json!("the Well Square")),
        Namer {
            names: false,
            ..Namer::answering(answer())
        },
    ] {
        let (_engine, records) = laid(&mut models);
        assert_eq!(rooms(&records), drawn);
        assert_eq!(models.asked.len(), usize::from(models.names));
    }
}

/// A town laid out already is never named again, a dry run asks nothing,
/// and a designed plan is never named.
#[test]
fn only_a_town_drawn_now_is_named() {
    let (mut engine, story) = opened("");
    let mut models = Namer::answering(answer());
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
    assert_eq!(models.asked.len(), 1, "a laid-out town is never renamed");

    let designed = "
INSERT INTO town_strips (town_id, position, kind, x, y, width, depth, created_at, updated_at) VALUES(1000000001, 0, 'square', 0, 0, 20, 20, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
INSERT INTO town_strips (town_id, position, kind, x, y, width, depth, created_at, updated_at) VALUES(1000000001, 1, 'street', 20, 6, 30, 8, '2026-12-22 00:00:00', '2026-12-22 00:00:00');
";
    let (mut engine, story) = opened(designed);
    let mut models = Namer::answering(answer());
    let laid = engine
        .lay_out_towns_naming(story, false, Some(&mut models))
        .unwrap();
    assert_eq!(laid.len(), 1);
    assert!(models.asked.is_empty(), "a designed plan is never named");
}
