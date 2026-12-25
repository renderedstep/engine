//! The map creator: one model call per town the engine draws a plan for,
//! made before the plan is drawn and before any room of it is written. It
//! decides what kind of town it is -- its size, the pattern its streets
//! take, its quarters and the trade each lives by, the landmarks it is known
//! for -- each a word of the engine's closed lists (`data/location/town.yml`),
//! and names the square, the main street, each quarter, a list of streets
//! for each quarter, and each landmark. It sets no number: the engine draws
//! the town from the picks on the town's own generator (`town_map`).
//!
//! It is told the world's facts about the town: the universe's land, trade,
//! technology and people, the story, the town's own words, how many streets
//! and whether a square the world gives it, the buildings already standing
//! in it and its ways in.
//!
//! WHAT A MODEL PROPOSES IS ADMITTED, NEVER OBEYED. A pick off its list is
//! rolled by the engine instead, and a landmark off the list is dropped
//! (`Picks::read`). Each name is checked as it is given (`admissible`):
//! written, shorter than `NAME_LIMIT` and at most `MOST_WORDS` words, no
//! comma, not a placeholder, never the town's own name nor one the story
//! already gives a place, a person or a thing (`realization::name_refused`),
//! and no other strip's. A strip with no name that passes takes the closed
//! list's. The names are the plan's, written on its `town_strips` rows with
//! it, so every reader after -- the lots' names on their street, the route
//! sentence, the map, the room writer, the narrator -- reads them.
//!
//! A designed plan is never sent here, and a town laid out already is never
//! drawn again: the call is made only as a town with no plan is first drawn
//! (`turn::town`), and only where the host's models say they name towns
//! (`model::Models::names_towns`). The engine sweep's replayed models do
//! not, so a swept town is drawn in the one shape with the closed list's
//! names, as before.

use crate::arrival::prompt_details;
use crate::realization::name_refused;
use crate::records::{int, string, text, Records, Row};
use crate::schemas::{array, field, object, string as text_field, to_json_schema};
use crate::text::is_blank;
use crate::town::Town;
use serde_json::{json, Value};

/// What a map creator's conversation is filed under.
pub const PURPOSE: &str = "town_map";

/// The name of the schema its answer takes.
pub const SCHEMA: &str = "Town::MapSchema";

/// A name is shorter than this many characters.
pub const NAME_LIMIT: usize = 40;

/// A name is at most this many words.
pub const MOST_WORDS: usize = 6;

/// The most quarters a town is read with.
pub const MOST_QUARTERS: usize = 4;

/// The most landmarks a town is read with.
pub const MOST_LANDMARKS: usize = 4;

/// The fewest and most street names a quarter is asked for, and read with.
pub const FEWEST_STREET_NAMES: usize = 3;
pub const MOST_STREET_NAMES: usize = 6;

/// The universe's fields the map creator is told.
const UNIVERSE_FIELDS: [&str; 5] = [
    "geographies",
    "economics",
    "technology",
    "race_names",
    "civilizations",
];

/// Who the map creator is.
pub const SYSTEM: &str =
    "You draw the maps of a text adventure. Before anyone walks into a town, you
decide what kind of town it is: how big it is, the shape its streets take,
the quarters it is divided into and the trade each lives by, and the places
it is known for. The game draws the streets and buildings from what you
decide, and every name you give is the name the people who live there use.
Make the town belong to its world: its trade, its people and its land.

DO NOT INCLUDE EMOJIS IN YOUR RESPONSE.
";

/// What a name's schema says of it.
const A_NAME: &str = "A short noun phrase, never a comma in it.";

/// A closed list's words, joined.
fn words(list: &[String]) -> String {
    list.join(", ")
}

/// What the map creator is told and asked, as a builder writes a request:
/// `{system, user, schema, history}`. `town` is the town's location row,
/// `count` what its `towns` row gives, `anchors` the names of the
/// buildings the world already stands in it, and `ways_in` the names of the
/// places its ways in lead from.
pub fn request(
    records: &Records,
    town: &Row,
    count: &Town,
    anchors: &[String],
    ways_in: &[String],
) -> Value {
    json!({
        "system": SYSTEM,
        "user": prompt(records, town, count, anchors, ways_in),
        "schema": schema(),
        "history": [],
    })
}

/// The schema the answer takes: each pick from its closed list, and the
/// names.
pub fn schema() -> Value {
    let table = crate::data::location_town();
    let sizes: Vec<&str> = table.sizes.iter().map(|size| size.name.as_str()).collect();
    let trades: Vec<&str> = table
        .trades
        .iter()
        .map(|(trade, _)| trade.as_str())
        .collect();
    let kinds: Vec<&str> = table
        .landmarks
        .iter()
        .map(|(kind, _)| kind.as_str())
        .collect();
    let quarter = object(
        None,
        vec![
            field(
                "trade",
                text_field("What the quarter lives by.").choices(&trades),
            ),
            field(
                "where",
                text_field("Which part of the town it is.").choices(&table.wheres),
            ),
            field(
                "name",
                text_field(&format!("What the quarter is called. {A_NAME}")),
            ),
            field(
                "streets",
                array(
                    "Names for streets in this quarter, in the order they should be used.",
                    text_field(&format!("A street's name. {A_NAME}")).into(),
                )
                .min_items(FEWEST_STREET_NAMES as i64)
                .max_items(MOST_STREET_NAMES as i64),
            ),
        ],
    );
    let landmark = object(
        None,
        vec![
            field("kind", text_field("What the landmark is.").choices(&kinds)),
            field(
                "where",
                text_field("Which part of the town it is in.").choices(&table.wheres),
            ),
            field("name", text_field(&format!("What it is called. {A_NAME}"))),
        ],
    );
    to_json_schema(
        SCHEMA,
        vec![
            field("size", text_field("How big the town is.").choices(&sizes)),
            field(
                "pattern",
                text_field("The shape its streets take.").choices(&table.patterns),
            ),
            field(
                "quarters",
                array(
                    "The parts the town is divided into, and the trade each lives by.",
                    quarter,
                )
                .min_items(1)
                .max_items(MOST_QUARTERS as i64),
            ),
            field(
                "landmarks",
                array("The places the town is known for.", landmark)
                    .min_items(0)
                    .max_items(MOST_LANDMARKS as i64),
            ),
            field(
                "square",
                text_field(&format!(
                    "What the square is called, if the town has one. {A_NAME}"
                )),
            ),
            field(
                "main_street",
                text_field(&format!("What the main street is called. {A_NAME}")),
            ),
        ],
    )
}

/// Words joined as English lists them: "a", "a and b", "a, b and c".
fn list(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The line the map creator is asked.
pub fn prompt(
    records: &Records,
    town: &Row,
    count: &Town,
    anchors: &[String],
    ways_in: &[String],
) -> String {
    let table = crate::data::location_town();
    let name = string(town, "name");
    let mut out = String::new();
    let story = int(town, "story_id").and_then(|story| records.find("stories", story));
    let universe = story
        .and_then(|story| int(story, "universe_id"))
        .and_then(|universe| records.find("universes", universe));
    if let Some(universe) = universe {
        out.push_str("## Universe Details\n");
        out.push_str(&prompt_details(records, universe, &UNIVERSE_FIELDS));
        out.push('\n');
    }
    if let Some(story) = story {
        out.push_str(&format!(
            "## Story Details\ntitle: {}\ngenre: {}\npreface: {}\nsummary: {}\n\n",
            string(story, "title"),
            string(story, "genre"),
            string(story, "preface"),
            string(story, "summary"),
        ));
    }
    out.push_str(&format!("## The Town\nname: {name}\n"));
    for column in ["teaser", "description"] {
        if let Some(words) = text(town, column).filter(|words| !is_blank(words)) {
            out.push_str(&format!("{column}: {words}\n"));
        }
    }
    let streets = count.streets.max(1);
    out.push_str(&format!(
        "The world says it has {streets} {}{}.\n",
        if streets == 1 { "street" } else { "streets" },
        if count.square { " and a square" } else { "" }
    ));
    let named: Vec<String> = anchors
        .iter()
        .filter(|anchor| !is_blank(anchor))
        .cloned()
        .collect();
    if !named.is_empty() {
        out.push_str(&format!(
            "Already standing in it, decided by the game: {}.\n",
            named.join(", ")
        ));
    }
    let ways: Vec<String> = ways_in
        .iter()
        .filter(|way| !is_blank(way))
        .cloned()
        .collect();
    if !ways.is_empty() {
        out.push_str(&format!(
            "{}: from {}.\n",
            if ways.len() == 1 {
                "Its way in"
            } else {
                "Its ways in"
            },
            list(&ways)
        ));
    }
    let sizes: Vec<String> = table.sizes.iter().map(|size| size.name.clone()).collect();
    let trades: Vec<String> = table
        .trades
        .iter()
        .map(|(trade, _)| trade.clone())
        .collect();
    let kinds: Vec<String> = table
        .landmarks
        .iter()
        .map(|(kind, _)| kind.clone())
        .collect();
    out.push_str(&format!(
        "\n## Instructions\n\
Decide what kind of town {name} is. Choose every pick from its list below
and nothing else; the game draws the streets and buildings from your picks,
and decides every number itself.
- size: {}
- pattern: {}
- quarters: one to four, each with
  - trade: {}
  - where: {}
  - name: what the quarter is called
  - streets: three to six names for streets in it
- landmarks: none to four, each with
  - kind: {}
  - where: {}
  - name: what it is called
- square: what the square is called, if the town has one
- main_street: what its main street is called
Pick what fits the world above and what already stands in the town; do not
pick a landmark the town already has.
Every name: a short noun phrase carrying the article English wants on it,
2 to 4 words: \"the tanners' row\", \"the well square\", \"the long yard\" -- these
show the form only; never use one. A street's name says it is a street (a
row, a lane, a way, a walk...), a square's a square, a yard's a yard or a
court. Never put the town's own name into a name, never a comma, and never
give two things the same name or the name of anything already named above.
",
        words(&sizes),
        words(&table.patterns),
        words(&trades),
        words(&table.wheres),
        words(&kinds),
        words(&table.wheres),
    ));
    out
}

/// Whether `name`, a name a model gave, is one a strip, quarter or
/// building of the town `town` may take: written, short, no comma, and none
/// the story already holds (`realization::name_refused`, which also refuses
/// the town's own name in it).
pub fn admissible(records: &Records, town: &Row, name: &str) -> bool {
    !is_blank(name)
        && name.chars().count() < NAME_LIMIT
        && name.split_whitespace().count() <= MOST_WORDS
        && !name_refused(records, town, None, name)
}

/// Asks `models` the map creator's `request` in a conversation filed under
/// `filed`, and answers what it answered; none where the models do not name
/// towns, or the call failed in any way, so the town is drawn in the one
/// shape.
pub fn ask(
    models: &mut dyn crate::model::Models,
    book: &mut crate::model::Book,
    filed: crate::model::Filed,
    request: &Value,
) -> Option<Value> {
    if !models.names_towns() {
        return None;
    }
    let mut agent = crate::model::Agent::new(filed);
    let call = crate::model::Call::from_request(request);
    models
        .ask(book, &mut agent, &call, None, None)
        .ok()
        .map(|answer| answer.content)
}

/// A conversation of the map creator's: in a game, for a town first walked
/// into, or under none, for a town laid out as its world is loaded.
pub fn filed(playthrough: Option<i64>, player: Option<i64>) -> crate::model::Filed {
    crate::model::Filed {
        purpose: PURPOSE.to_string(),
        playthrough,
        character: None,
        player,
    }
}

/// One quarter as the map creator picked it. A pick off its closed list
/// (`data/location/town.yml`) is none, for the engine to roll.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quarter {
    pub trade: Option<String>,
    pub r#where: Option<String>,
    pub name: Option<String>,
    pub streets: Vec<String>,
}

/// One landmark as the map creator picked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedLandmark {
    pub kind: String,
    pub r#where: Option<String>,
    pub name: Option<String>,
}

/// What the map creator decided for a town, read against the engine's
/// closed lists and nothing more: no name here is checked yet
/// (`admissible` checks each as it is given), and no number is read, since
/// the answer carries none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picks {
    /// None for the engine to roll.
    pub size: Option<String>,
    pub pattern: Option<String>,
    /// At most `MOST_QUARTERS`, in the order given.
    pub quarters: Vec<Quarter>,
    /// At most `MOST_LANDMARKS`; one whose kind is off the list is dropped.
    pub landmarks: Vec<PickedLandmark>,
    pub square: Option<String>,
    pub main_street: Option<String>,
}

/// A word of `answer` at `key` when it is one of `list`.
fn listed(answer: &Value, key: &str, list: &[String]) -> Option<String> {
    let word = answer.get(key)?.as_str()?.trim();
    list.iter().find(|item| item.as_str() == word).cloned()
}

/// A written name of `answer` at `key`, trimmed; none when blank or absent.
fn written(answer: &Value, key: &str) -> Option<String> {
    answer
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !is_blank(name))
        .map(str::to_string)
}

impl Picks {
    /// Reads the map creator's answer. Anything that is not an object, or a
    /// field of the wrong shape, reads as nothing picked.
    pub fn read(answer: &Value) -> Picks {
        let table = crate::data::location_town();
        let sizes: Vec<String> = table.sizes.iter().map(|size| size.name.clone()).collect();
        let trades: Vec<String> = table
            .trades
            .iter()
            .map(|(trade, _)| trade.clone())
            .collect();
        let kinds: Vec<String> = table
            .landmarks
            .iter()
            .map(|(kind, _)| kind.clone())
            .collect();
        let items = |key: &str| -> Vec<Value> {
            answer
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let quarters = items("quarters")
            .iter()
            .filter(|quarter| quarter.is_object())
            .take(MOST_QUARTERS)
            .map(|quarter| Quarter {
                trade: listed(quarter, "trade", &trades),
                r#where: listed(quarter, "where", &table.wheres),
                name: written(quarter, "name"),
                streets: quarter
                    .get("streets")
                    .and_then(Value::as_array)
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|name| !is_blank(name))
                            .take(MOST_STREET_NAMES)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .collect();
        let landmarks = items("landmarks")
            .iter()
            .filter_map(|landmark| {
                Some(PickedLandmark {
                    kind: listed(landmark, "kind", &kinds)?,
                    r#where: listed(landmark, "where", &table.wheres),
                    name: written(landmark, "name"),
                })
            })
            .take(MOST_LANDMARKS)
            .collect();
        Picks {
            size: listed(answer, "size", &sizes),
            pattern: listed(answer, "pattern", &table.patterns),
            quarters,
            landmarks,
            square: written(answer, "square"),
            main_street: written(answer, "main_street"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::Records;
    use serde_json::json;

    fn records() -> (Records, Row) {
        let mut records = Records::default();
        let town: Row = serde_json::from_value(json!({
            "id": 1, "story_id": 1, "name": "Thornwick", "teaser": "A market town."
        }))
        .unwrap();
        records.push("locations", town.clone());
        records.push(
            "locations",
            serde_json::from_value(json!({"id": 2, "story_id": 1, "name": "The Inn"})).unwrap(),
        );
        (records, town)
    }

    #[test]
    fn the_town_is_told_and_every_list_offered() {
        let (records, town) = records();
        let request = request(
            &records,
            &town,
            &Town {
                streets: 3,
                square: true,
            },
            &["The Inn".into()],
            &["The North Road".into()],
        );
        let user = request["user"].as_str().unwrap();
        assert!(user.contains("## The Town\nname: Thornwick\nteaser: A market town.\nThe world says it has 3 streets and a square.\nAlready standing in it, decided by the game: The Inn.\nIts way in: from The North Road.\n"), "{user}");
        assert!(user.contains("- size: hamlet, village, small town, town, large town\n"));
        let schema = &request["schema"]["schema"];
        assert_eq!(
            schema["required"],
            json!([
                "size",
                "pattern",
                "quarters",
                "landmarks",
                "square",
                "main_street"
            ])
        );
        assert_eq!(schema["properties"]["size"]["enum"][4], json!("large town"));
        assert_eq!(
            schema["properties"]["quarters"]["items"]["properties"]["streets"]["maxItems"],
            json!(6)
        );
    }

    #[test]
    fn a_name_is_admitted_only_when_it_passes() {
        let (records, town) = records();
        assert!(admissible(&records, &town, "Tanners' Row"));
        for bad in [
            "",
            "Thornwick",
            "the Thornwick row",
            "the row, by the mill",
            "The Inn",
            "a very long name that runs on and on past the end",
        ] {
            assert!(!admissible(&records, &town, bad), "{bad}");
        }
    }

    #[test]
    fn the_closed_lists_are_read() {
        let table = crate::data::location_town();
        let sizes: Vec<&str> = table.sizes.iter().map(|size| size.name.as_str()).collect();
        assert_eq!(
            sizes,
            ["hamlet", "village", "small town", "town", "large town"]
        );
        assert_eq!(table.patterns.len(), 5);
        assert_eq!(table.trades.len(), 10);
        assert_eq!(table.wheres.len(), 6);
        assert_eq!(table.landmarks.len(), 18);
    }

    #[test]
    fn picks_are_read_against_the_closed_lists() {
        let picks = Picks::read(&json!({
            "size": "village",
            "pattern": "around a square",
            "quarters": [
                {"trade": "market", "where": "the heart", "name": " the Candle Quarter ", "streets": ["Wick Street", "", 3, "Wax Lane"]},
                {"trade": "piracy", "where": "up", "name": "", "streets": "none"},
                {"trade": "crafts", "where": "east", "name": "a", "streets": []},
                {"trade": "crafts", "where": "west", "name": "b", "streets": []},
                {"trade": "crafts", "where": "north", "name": "c", "streets": []}
            ],
            "landmarks": [
                {"kind": "well", "where": "the heart", "name": "the Old Well Yard"},
                {"kind": "volcano", "where": "north", "name": "the Fire Hill"}
            ],
            "square": "the Candle Square",
            "main_street": "  "
        }));
        assert_eq!(picks.size.as_deref(), Some("village"));
        assert_eq!(picks.pattern.as_deref(), Some("around a square"));
        assert_eq!(picks.quarters.len(), MOST_QUARTERS);
        assert_eq!(
            picks.quarters[0],
            Quarter {
                trade: Some("market".into()),
                r#where: Some("the heart".into()),
                name: Some("the Candle Quarter".into()),
                streets: vec!["Wick Street".into(), "Wax Lane".into()],
            }
        );
        assert_eq!(
            picks.quarters[1],
            Quarter::default(),
            "off the lists: the engine rolls"
        );
        assert_eq!(
            picks.landmarks.len(),
            1,
            "a landmark off the list is dropped"
        );
        assert_eq!(picks.square.as_deref(), Some("the Candle Square"));
        assert_eq!(picks.main_street, None);
        assert_eq!(Picks::read(&json!("a town")), Picks::default());
        assert_eq!(Picks::read(&json!({"size": 4})).size, None);
    }
}
