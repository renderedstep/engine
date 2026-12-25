//! The map creator: one model call per drawn town, made after its plan is
//! drawn (`town_generator`) and before any room of it is written, that names
//! every street, square and yard of the plan together, so the names fit one
//! another and the town ("Tanners' Row", "the Well Square").
//!
//! It is told the whole plan, each strip by its key (`strip_1` on): its sort,
//! its size, where in the town it lies, the strips it joins, the ways in that
//! arrive on it and what stands along it, side by side; and the world's facts
//! about the town: the universe's land, trade, technology and people, the
//! story, and the town's own words. It answers one name per strip, keyed as
//! it was told.
//!
//! WHAT A MODEL PROPOSES IS ADMITTED, NEVER OBEYED. Each name is checked
//! (`accept`): written, shorter than `NAME_LIMIT` and at most `MOST_WORDS`
//! words, no comma, not a placeholder, never the town's own name nor one the
//! story already gives a place, a person or a thing
//! (`realization::name_refused`), and no other strip's. A strip whose name
//! fails keeps the name the plan was drawn with, from the closed list. The
//! names kept are the plan's (`apply`), written on its `town_strips` rows
//! with it, so every reader after -- the lots' names on their street, the
//! route sentence, the map, the room writer, the narrator -- reads them.
//!
//! A designed plan is never named here, and a town laid out already is
//! never named again: the call is made only as a town with no plan is first
//! drawn (`turn::town`), and only where the host's models say they name
//! towns (`model::Models::names_towns`). The engine sweep's replayed models
//! do not, so a swept town keeps the closed list's names.

use crate::arrival::prompt_details;
use crate::boxes::{EAST, NORTH, SOUTH, WEST};
use crate::facts::indefinite_article;
use crate::realization::name_refused;
use crate::records::{int, string, text, Records, Row};
use crate::schemas::{field, string as text_field, to_json_schema};
use crate::text::{is_blank, natural_key};
use crate::town::{direction, TownPlan, SQUARE, STREET};
use crate::town_generator::YARD;
use serde_json::{json, Value};

/// What a map creator's conversation is filed under.
pub const PURPOSE: &str = "town_map";

/// The name of the schema its answer takes.
pub const SCHEMA: &str = "Town::MapSchema";

/// A strip's name is shorter than this many characters.
pub const NAME_LIMIT: usize = 40;

/// A strip's name is at most this many words.
pub const MOST_WORDS: usize = 6;

/// The universe's fields the map creator is told.
const UNIVERSE_FIELDS: [&str; 5] = [
    "geographies",
    "economics",
    "technology",
    "race_names",
    "civilizations",
];

/// `SYSTEM`: who the map creator is.
pub const SYSTEM: &str = "You draw the maps of a text adventure. The game has already laid out a
town: every street, square and yard, where each one lies and what stands
along it. You give each of them the name the people who live there call it
by. They are one town's names, so make them belong together and to the
town: its trade, its people and its land.

DO NOT INCLUDE EMOJIS IN YOUR RESPONSE.
";

/// The key a strip is told and answered under: `strip_1` for the first.
pub fn key(index: usize) -> String {
    format!("strip_{}", index + 1)
}

/// What a strip is, in a word: a square, a street or a yard.
fn sort(kind: &str) -> &'static str {
    match kind {
        SQUARE => "square",
        YARD => "yard",
        STREET => "street",
        _ => "open ground",
    }
}

/// The ways a street runs, along its longer side.
fn runs(bounds: &crate::boxes::Box) -> &'static str {
    if bounds.width >= bounds.depth {
        "east and west"
    } else {
        "north and south"
    }
}

/// What the map creator is told and asked, as a builder writes a request:
/// `{system, user, schema, history}`. `town` is the town's location row,
/// `anchors` the names of the buildings its plots' anchors index, and
/// `ways_in` the names of the places its ways in lead from, which arrive on
/// its first strip.
pub fn request(
    records: &Records,
    town: &Row,
    plan: &TownPlan,
    anchors: &[String],
    ways_in: &[String],
) -> Value {
    json!({
        "system": SYSTEM,
        "user": prompt(records, town, plan, anchors, ways_in),
        "schema": schema(plan),
        "history": [],
    })
}

/// The schema the answer takes: one name for each strip, by its key.
pub fn schema(plan: &TownPlan) -> Value {
    let fields = plan
        .strips
        .iter()
        .enumerate()
        .map(|(index, strip)| {
            field(
                &key(index),
                text_field(&format!(
                    "What {}, the {} of the plan, is called. A short noun phrase, never a comma in it.",
                    key(index),
                    sort(strip.kind)
                )),
            )
        })
        .collect();
    to_json_schema(SCHEMA, fields)
}

/// The line the map creator is asked.
pub fn prompt(
    records: &Records,
    town: &Row,
    plan: &TownPlan,
    anchors: &[String],
    ways_in: &[String],
) -> String {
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
    let (width, depth) = plan.footprint;
    out.push_str(&format!(
        "\n## The Plan\nThe game's own plan of {name}, already decided and not yours to change. {name} is {width} by {depth} paces across, and is laid out in {} parts:\n",
        plan.strips.len()
    ));
    for index in 0..plan.strips.len() {
        out.push_str(&format!("- {}\n", describe(plan, index, anchors, ways_in)));
    }
    out.push_str(&format!(
        "\n## Instructions\nName every part of the plan above: {}.\n\
- Give each the name the people of {name} call it by, for what the plan says it is and what stands along it\n\
- Make the names belong together, as one town's streets do, and to the town above: its trade, its people and its land\n\
- A short noun phrase carrying the article English wants on it, 2 to 4 words: \"the tanners' row\", \"the well square\", \"the long yard\" -- these show the form only; never use one\n\
- A street's name says it is a street (a row, a lane, a way, a walk...), the square's a square, a yard's a yard or a court\n\
- Never put the town's own name into a name, never a comma, and never give two parts the same name\n\
- Never give a part the name of a building, a person or a place already named above\n",
        (0..plan.strips.len()).map(key).collect::<Vec<_>>().join(", ")
    ));
    out
}

/// One strip of the plan, said in a line: its key, sort and size, where it
/// lies, what it joins, the ways in that arrive on it, and what stands along
/// it, side by side.
fn describe(plan: &TownPlan, index: usize, anchors: &[String], ways_in: &[String]) -> String {
    let strip = &plan.strips[index];
    let bounds = &strip.bounds;
    let mut line = format!(
        "{}: {} {}, {} by {} paces",
        key(index),
        indefinite_article(sort(strip.kind)),
        sort(strip.kind),
        bounds.width,
        bounds.depth
    );
    if strip.kind == STREET {
        line.push_str(&format!(", running {}", runs(bounds)));
    }
    if index == 0 {
        line.push_str(", where the town's ways in arrive");
    } else {
        line.push_str(&format!(
            ", on the {} side of the town",
            direction(bounds, plan.footprint)
        ));
    }
    line.push('.');
    let joins: Vec<String> = plan
        .strips
        .iter()
        .enumerate()
        .filter(|(other, them)| *other != index && them.bounds.shares_a_wall(bounds))
        .map(|(other, them)| format!("{} (the {})", key(other), sort(them.kind)))
        .collect();
    if !joins.is_empty() {
        line.push_str(&format!(" It joins {}.", list(&joins)));
    }
    if index == 0 && !ways_in.is_empty() {
        line.push_str(&format!(
            " The way in from {} arrives on it.",
            list(ways_in)
        ));
    }
    let mut sides: Vec<String> = Vec::new();
    for side in [NORTH, EAST, SOUTH, WEST] {
        let standing: Vec<String> = plan
            .plots
            .iter()
            .filter(|plot| plot.strip == index && plot.side == side)
            .filter_map(|plot| match (plot.anchor, plot.kind) {
                (Some(anchor), _) => anchors.get(anchor).cloned(),
                (None, Some(kind)) => Some(format!("{} {kind}", indefinite_article(kind))),
                (None, None) => None,
            })
            .collect();
        if !standing.is_empty() {
            sides.push(format!("on its {side} side, {}", list(&standing)));
        }
    }
    if sides.is_empty() {
        line.push_str(" Nothing stands along it.");
    } else {
        line.push_str(&format!(" Along it: {}.", sides.join("; ")));
    }
    line
}

/// Words joined as English lists them: "a", "a and b", "a, b and c".
fn list(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// Whether `name` is one a strip of the town `town` may take: written,
/// short, no comma, and none the story already holds
/// (`realization::name_refused`, which also refuses the town's own name in
/// it).
fn admissible(records: &Records, town: &Row, name: &str) -> bool {
    !is_blank(name)
        && name.chars().count() < NAME_LIMIT
        && name.split_whitespace().count() <= MOST_WORDS
        && !name_refused(records, town, None, name)
}

/// Asks `models` the map creator's `request` in a conversation filed under
/// `filed`, and answers what it answered; none where the models do not name
/// towns, or the call failed in any way, so the plan keeps its drawn names.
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

/// A conversation of the map creator's, filed under no game: a town laid
/// out as its world is loaded.
pub fn filed(playthrough: Option<i64>, player: Option<i64>) -> crate::model::Filed {
    crate::model::Filed {
        purpose: PURPOSE.to_string(),
        playthrough,
        character: None,
        player,
    }
}

/// The names the plan's strips are laid out under, read from the map
/// creator's `answer`: each strip's answered name where it is admissible
/// and no other strip's, else the name the plan was drawn with. A strip
/// answered a name another strip keeps is given its drawn name, and the
/// names checked again until none is shared.
pub fn accept(
    records: &Records,
    town: &Row,
    plan: &TownPlan,
    answer: &Value,
) -> Vec<Option<String>> {
    let drawn: Vec<Option<String>> = plan.strips.iter().map(|strip| strip.name.clone()).collect();
    let mut chosen: Vec<Option<String>> = (0..plan.strips.len())
        .map(|index| {
            answer
                .get(key(index))
                .and_then(Value::as_str)
                .map(|name| name.trim().to_string())
                .filter(|name| admissible(records, town, name))
        })
        .collect();
    loop {
        let names: Vec<Option<&String>> = chosen
            .iter()
            .zip(&drawn)
            .map(|(chosen, drawn)| chosen.as_ref().or(drawn.as_ref()))
            .collect();
        let clashes: Vec<usize> = chosen
            .iter()
            .enumerate()
            .filter(|(index, name)| {
                name.as_ref().is_some_and(|name| {
                    names.iter().enumerate().any(|(other, them)| {
                        other != *index
                            && them.is_some_and(|them| natural_key(them) == natural_key(name))
                    })
                })
            })
            .map(|(index, _)| index)
            .collect();
        if clashes.is_empty() {
            break;
        }
        for index in clashes {
            chosen[index] = None;
        }
    }
    chosen
        .into_iter()
        .zip(drawn)
        .map(|(chosen, drawn)| chosen.or(drawn))
        .collect()
}

/// The most quarters a town is read with.
pub const MOST_QUARTERS: usize = 4;

/// The most landmarks a town is read with.
pub const MOST_LANDMARKS: usize = 4;

/// The most street names a quarter is read with.
pub const MOST_STREET_NAMES: usize = 6;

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
/// closed lists and nothing more: no name here is checked yet (`accept`
/// checks each as it is given to a strip), and no number is read, since the
/// answer carries none.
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

/// The plan with the names `names` gives its strips: a street is its own
/// street, named on it, as the plan was drawn.
pub fn apply(plan: &mut TownPlan, names: Vec<Option<String>>) {
    for (strip, name) in plan.strips.iter_mut().zip(names) {
        strip.street = name.clone().filter(|_| strip.kind == STREET);
        strip.name = name;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::{Box, Spot};
    use crate::records::Records;
    use crate::town::{Plot, Strip};
    use serde_json::json;

    fn strip(kind: &'static str, x: i64, width: i64, depth: i64, name: &str) -> Strip {
        Strip {
            bounds: Box {
                x,
                y: 0,
                z: 0,
                width,
                depth,
            },
            kind,
            name: Some(name.to_string()),
            street: (kind == STREET).then(|| name.to_string()),
        }
    }

    fn plan() -> TownPlan {
        TownPlan {
            footprint: (60, 20),
            strips: vec![
                strip(SQUARE, 20, 20, 20, "the square"),
                strip(STREET, 40, 20, 4, "the east way"),
                strip(STREET, 0, 20, 4, "the west way"),
            ],
            plots: vec![Plot {
                strip: 1,
                side: NORTH,
                bounds: Box {
                    x: 40,
                    y: -6,
                    z: 0,
                    width: 6,
                    depth: 6,
                },
                door: Spot { x: 42, y: -1 },
                anchor: None,
                kind: Some("house"),
            }],
            door_cap: 12,
            longest_stretch: Some(40),
        }
    }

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
    fn every_strip_is_asked_for_by_its_key() {
        let (records, town) = records();
        let request = request(&records, &town, &plan(), &[], &["The North Road".into()]);
        let schema = &request["schema"]["schema"];
        assert_eq!(schema["required"], json!(["strip_1", "strip_2", "strip_3"]));
        let user = request["user"].as_str().unwrap();
        assert!(user.contains("- strip_1: a square, 20 by 20 paces, where the town's ways in arrive. It joins strip_2 (the street) and strip_3 (the street). The way in from The North Road arrives on it. Nothing stands along it."), "{user}");
        assert!(user.contains("- strip_2: a street, 20 by 4 paces, running east and west, on the east side of the town. It joins strip_1 (the square). Along it: on its north side, a house."), "{user}");
    }

    #[test]
    fn a_good_answer_names_every_strip() {
        let (records, town) = records();
        let answer = json!({"strip_1": "the Well Square", "strip_2": "Tanners' Row", "strip_3": " the Mill Lane "});
        assert_eq!(
            accept(&records, &town, &plan(), &answer),
            vec![
                Some("the Well Square".into()),
                Some("Tanners' Row".into()),
                Some("the Mill Lane".into())
            ]
        );
    }

    #[test]
    fn a_name_that_fails_keeps_the_drawn_one() {
        let (records, town) = records();
        for bad in [
            json!(""),
            json!("Thornwick"),
            json!("the Thornwick row"),
            json!("the row, by the mill"),
            json!("The Inn"),
            json!("a very long name that runs on and on past the end"),
            json!(7),
        ] {
            let answer =
                json!({"strip_1": "the Well Square", "strip_2": bad, "strip_3": "the Mill Lane"});
            assert_eq!(
                accept(&records, &town, &plan(), &answer)[1].as_deref(),
                Some("the east way"),
                "{answer}"
            );
        }
    }

    #[test]
    fn no_two_strips_share_a_name() {
        let (records, town) = records();
        // Two answers the same: both keep their drawn names.
        let answer =
            json!({"strip_1": "the Well Square", "strip_2": "Mill Row", "strip_3": "mill row"});
        let names = accept(&records, &town, &plan(), &answer);
        assert_eq!(names[1].as_deref(), Some("the east way"));
        assert_eq!(names[2].as_deref(), Some("the west way"));
        // An answer that is another strip's drawn name, where that strip
        // keeps it, gives way.
        let answer =
            json!({"strip_1": "the Well Square", "strip_2": "", "strip_3": "the east way"});
        let names = accept(&records, &town, &plan(), &answer);
        assert_eq!(names[1].as_deref(), Some("the east way"));
        assert_eq!(names[2].as_deref(), Some("the west way"));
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

    #[test]
    fn applied_names_name_a_street_on_itself() {
        let mut plan = plan();
        apply(
            &mut plan,
            vec![
                Some("the Well Square".into()),
                Some("Tanners' Row".into()),
                None,
            ],
        );
        assert_eq!(plan.strips[0].street, None);
        assert_eq!(plan.strips[1].lot_street(), Some("Tanners' Row"));
        assert_eq!(plan.strips[2].name, None);
    }
}
