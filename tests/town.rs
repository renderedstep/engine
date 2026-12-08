//! A town laid out before a word of it is written: A Town of Three Streets
//! (Thornwick: three streets and a square; the North Road its way in; the
//! Shrine and the Inn joined to it by a doorway, the Smithy a building of
//! it with none) laid out as the world's loader would and on the turn
//! somebody first walks in, and the rows read back.

use renderedstep_engine::engine::Engine;
use renderedstep_engine::parity::{self, open_world, DEFAULT_PLAYER, TITLE_SUFFIX};
use renderedstep_engine::plan::Plan;
use renderedstep_engine::records::{id, int, string, text, Records};
use rusqlite::Connection;
use serde_json::Value;
use std::path::Path;

const THE_NORTH_ROAD: i64 = 1_000_000_001;
const THE_SHRINE: i64 = 1_000_000_002;
const THORNWICK: i64 = 1_000_000_003;
const THE_INN: i64 = 1_000_000_004;
const THE_SMITHY: i64 = 1_000_000_005;

/// The walk that lays the town out on its first entry.
const SCRIPT: &str = "a-town-laid-out-before-it-is-written";

fn parity_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("parity")
}

fn world() -> String {
    std::fs::read_to_string(parity_dir().join("worlds/a-town-of-three-streets.sql"))
        .expect("a world fixture")
}

fn opened() -> (Engine, i64) {
    let engine = open_world(&world()).unwrap();
    let story = engine
        .story_titled(&format!("A Town of Three Streets{TITLE_SUFFIX}"))
        .unwrap();
    (engine, story)
}

/// The world opened and its town laid out as the loader lays it out.
fn laid() -> (Engine, Records) {
    let (mut engine, story) = opened();
    let towns = engine.lay_out_towns(story, false).unwrap();
    assert_eq!(towns.len(), 1);
    let records = engine.store().load().unwrap();
    (engine, records)
}

/// Every location row and every doorway row the town's layout decides,
/// less what writing a room changes (its name, words and checkpoint) and
/// the timestamps, as text, in id order.
fn layout_rows(conn: &Connection) -> Vec<String> {
    let mut found = Vec::new();
    for (table, columns) in [
        (
            "locations",
            "id, teaser, danger, parent_location_id, x, y, z, width, depth, kind, density",
        ),
        (
            "location_connections",
            "id, location_id, connected_location_id, distance, time_to_travel, travel_method, barrier, key_template_id, hazard",
        ),
    ] {
        let mut statement = conn
            .prepare(&format!("SELECT {columns} FROM {table} ORDER BY id"))
            .unwrap();
        let count = statement.column_count();
        let lines = statement
            .query_map([], |row| {
                let cells: Vec<String> = (0..count)
                    .map(|index| format!("{:?}", row.get::<_, rusqlite::types::Value>(index).unwrap()))
                    .collect();
                Ok(format!("{table} {}", cells.join(" | ")))
            })
            .unwrap()
            .map(Result::unwrap);
        found.extend(lines);
    }
    found
}

fn children(records: &Records, place: i64) -> Vec<i64> {
    records
        .select("locations", |row| {
            int(row, "parent_location_id") == Some(place)
        })
        .into_iter()
        .map(id)
        .collect()
}

fn streets(records: &Records) -> Vec<i64> {
    children(records, THORNWICK)
        .into_iter()
        .filter(|room| int(records.find("locations", *room).unwrap(), "x").is_some())
        .collect()
}

fn doorways_from(records: &Records, location: i64) -> Vec<i64> {
    records
        .select("location_connections", |edge| {
            int(edge, "location_id") == Some(location)
        })
        .into_iter()
        .filter_map(|edge| int(edge, "connected_location_id"))
        .collect()
}

fn doorways_into(records: &Records, location: i64) -> Vec<i64> {
    records
        .select("location_connections", |edge| {
            int(edge, "connected_location_id") == Some(location)
        })
        .into_iter()
        .filter_map(|edge| int(edge, "location_id"))
        .collect()
}

/// Three streets and a square, the square first, each a room of the town
/// with a box inside its footprint; every one reachable from the square
/// over the town's own doorways; every one at four doorways out and four
/// in, every doorway both ways; and nothing left leading to the town place
/// itself.
#[test]
fn every_street_is_reachable_and_none_passes_four_doorways() {
    let (_engine, records) = laid();
    let streets = streets(&records);
    assert_eq!(streets.len(), 4);
    let town = records.find("locations", THORNWICK).unwrap();
    let (width, depth) = (int(town, "width").unwrap(), int(town, "depth").unwrap());
    let kinds: Vec<&str> = streets
        .iter()
        .map(|room| text(records.find("locations", *room).unwrap(), "kind").unwrap())
        .collect();
    assert_eq!(kinds, ["square", "street", "street", "street"]);
    for room in &streets {
        let row = records.find("locations", *room).unwrap();
        assert_eq!(text(row, "detail_level"), Some("stub"));
        assert_eq!(int(row, "z"), Some(0));
        assert!(int(row, "x").unwrap() + int(row, "width").unwrap() <= width);
        assert!(int(row, "y").unwrap() + int(row, "depth").unwrap() <= depth);
        assert_eq!(doorways_from(&records, *room).len(), 4, "room {room}");
        let mut out = doorways_from(&records, *room);
        let mut back = doorways_into(&records, *room);
        out.sort_unstable();
        back.sort_unstable();
        assert_eq!(out, back, "room {room}: every doorway both ways");
    }
    let mut seen = vec![streets[0]];
    let mut next = 0;
    while next < seen.len() {
        let here = seen[next];
        next += 1;
        for far in doorways_from(&records, here) {
            if streets.contains(&far) && !seen.contains(&far) {
                seen.push(far);
            }
        }
    }
    seen.sort_unstable();
    let mut every = streets.clone();
    every.sort_unstable();
    assert_eq!(seen, every);
    assert!(doorways_from(&records, THORNWICK).is_empty());
    assert!(doorways_into(&records, THORNWICK).is_empty());
}

/// The way in arrives on the square; each building the file joined to the
/// town, and the one it made a building of the town, stands on one street
/// of it by one doorway each way, with its own kind and words; and every
/// other frontage is a lot: a building stub of the town, of a kind of the
/// table, with a footprint and one doorway to the street it fronts.
#[test]
fn the_anchors_stand_where_the_file_put_them_and_the_lots_fill_the_rest() {
    let (_engine, records) = laid();
    let streets = streets(&records);
    assert_eq!(doorways_from(&records, THE_NORTH_ROAD), [streets[0]]);
    for (anchor, kind) in [
        (THE_SHRINE, "temple"),
        (THE_INN, "inn"),
        (THE_SMITHY, "smithy"),
    ] {
        let out = doorways_from(&records, anchor);
        assert_eq!(out.len(), 1, "{anchor}");
        assert!(
            streets.contains(&out[0]),
            "{anchor} fronts a street of the town"
        );
        assert_eq!(doorways_into(&records, anchor), out, "{anchor}");
        let row = records.find("locations", anchor).unwrap();
        assert_eq!(text(row, "kind"), Some(kind));
        assert_eq!(text(row, "detail_level"), Some("stub"));
    }
    let table: Vec<&str> = renderedstep_engine::data::location_town()
        .lots
        .iter()
        .map(|(kind, _)| kind.as_str())
        .collect();
    let lots: Vec<i64> = children(&records, THORNWICK)
        .into_iter()
        .filter(|room| !streets.contains(room) && *room != THE_SMITHY)
        .collect();
    assert!(!lots.is_empty());
    let mut names = Vec::new();
    for lot in lots {
        let row = records.find("locations", lot).unwrap();
        let kind = text(row, "kind").unwrap();
        assert!(table.contains(&kind), "{kind}");
        let name = string(row, "name");
        assert!(
            name.starts_with("the ") && name.ends_with(&format!(" {kind}")),
            "{name}"
        );
        assert!(!name.contains("Thornwick") && !name.contains(|c: char| c.is_ascii_digit()));
        names.push(name.to_string());
        assert_eq!(
            string(row, "teaser"),
            format!(
                "{} {kind} in Thornwick.",
                if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
                    "An"
                } else {
                    "A"
                }
            )
        );
        assert!(int(row, "width").is_some() && int(row, "depth").is_some());
        assert!(int(row, "x").is_none());
        let out = doorways_from(&records, lot);
        assert_eq!(out.len(), 1);
        assert!(streets.contains(&out[0]));
    }
    // One shop and one house are each "the" one; two smithies are counted,
    // and neither is "the smithy", which The Smithy already is.
    names.sort();
    assert_eq!(
        names,
        [
            "the first smithy",
            "the house",
            "the second smithy",
            "the shop"
        ]
    );
}

/// A name the story already gives moves a lot to the next name of the
/// table: with a place called "the house" in the story, the town's only
/// house is the first house.
#[test]
fn a_lot_whose_name_is_taken_is_given_the_next_one() {
    let (mut engine, story) = opened();
    engine
        .store()
        .connection()
        .execute(
            "INSERT INTO locations (story_id, name, detail_level, created_at, updated_at) \
             VALUES (?1, 'The House', 'stub', '2026-01-01', '2026-01-01')",
            [story],
        )
        .unwrap();
    engine.lay_out_towns(story, false).unwrap();
    let records = engine.store().load().unwrap();
    let houses: Vec<&str> = children(&records, THORNWICK)
        .into_iter()
        .map(|room| records.find("locations", room).unwrap())
        .filter(|row| text(row, "kind") == Some("house"))
        .map(|row| string(row, "name"))
        .collect();
    assert_eq!(houses, ["the first house"]);
}

/// Laid out twice from the same world, the town is the same row for row;
/// laid out again, a laid-out town is left as it is; a dry run writes
/// nothing and says the same; and the town laid out on the turn somebody
/// first walks in is the one the loader lays out.
#[test]
fn the_same_seed_draws_the_same_town() {
    let (mut once, story) = opened();
    let (mut twice, _) = opened();
    let before = layout_rows(once.store().connection());
    let dry = once.lay_out_towns(story, true).unwrap();
    assert_eq!(
        layout_rows(once.store().connection()),
        before,
        "a dry run writes nothing"
    );
    let laid = once.lay_out_towns(story, false).unwrap();
    assert_eq!(dry, laid);
    assert_eq!(twice.lay_out_towns(story, false).unwrap(), laid);
    let rows = layout_rows(once.store().connection());
    assert_eq!(rows, layout_rows(twice.store().connection()));
    assert_ne!(rows, before);
    assert!(once.lay_out_towns(story, false).unwrap().is_empty());
    assert_eq!(layout_rows(once.store().connection()), rows);

    let script = parity::load_script(&parity_dir().join(format!("scripts/{SCRIPT}.yml"))).unwrap();
    let mut walked = open_world(&world()).unwrap();
    let dump = parity::play_one(&mut walked, &script, 1, DEFAULT_PLAYER).unwrap();
    assert_eq!(dump["location"]["name"], "the well square");
    // The first entry also writes the square it stands on, which changes
    // none of the columns the layout decides.
    assert_eq!(layout_rows(walked.store().connection()), rows);
}

/// No street of a laid-out town is asked for its ways out: walking into
/// each of the four writes it with one call, and the walk's recorded
/// requests hold no exits request at all.
#[test]
fn no_street_gets_an_exits_call() {
    let records: Value = serde_json::from_str(
        &std::fs::read_to_string(parity_dir().join(format!("records/{SCRIPT}.json"))).unwrap(),
    )
    .unwrap();
    let steps = records["steps"].as_array().unwrap();
    for step in &steps[..4] {
        let asked: Vec<&Value> = step["requests"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|request| request["purpose"] == "location")
            .collect();
        assert_eq!(asked.len(), 1, "{}", step["step"]);
        assert!(!asked[0]["user"]
            .as_str()
            .unwrap()
            .contains("Now list the ways out"));
    }
    for step in steps {
        for request in step["requests"].as_array().unwrap() {
            assert!(
                !request["user"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("Now list the ways out"),
                "{}",
                step["step"]
            );
        }
    }
}

/// The writer of a street or square is told where it is and asked for its
/// name out of doors, and the writer of a room of a building in the same
/// town is asked as every room is.
#[test]
fn a_street_is_written_and_named_out_of_doors() {
    let records: Value = serde_json::from_str(
        &std::fs::read_to_string(parity_dir().join(format!("records/{SCRIPT}.json"))).unwrap(),
    )
    .unwrap();
    let asked: Vec<&Value> = records["steps"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|step| step["requests"].as_array().unwrap())
        .filter(|request| request["purpose"] == "location")
        .filter(|request| request["user"].as_str().unwrap().contains("## Where This"))
        .collect();
    let outdoor_name = |kind: &str| {
        format!(
            "What this {kind} is called, as the instructions above ask. A short noun phrase a \
             player would type to walk into it, carrying the article English wants on it: \"the \
             long street\" -- this shows the form only; never use it. Never the name of the town \
             it is in, never a name this story has already given to a place, a person or a \
             thing, and never a comma."
        )
    };
    let mut kinds = Vec::new();
    for request in &asked {
        let user = request["user"].as_str().unwrap();
        let name = request["schema"]["schema"]["properties"]["name"]["description"]
            .as_str()
            .unwrap();
        let kind = ["square", "street", "room"]
            .into_iter()
            .find(|kind| user.contains(&format!("## Where This {} Is", upcase_first(kind))))
            .unwrap();
        kinds.push(kind);
        let header = format!(
            "## Where This {} Is\nThe game's own records of this {kind}, already decided and \
             not yours to\nchange. Write the {kind} around them: do not contradict a \
             measurement, and\ndo not give it a way out this list does not have.\nThis {kind} is ",
            upcase_first(kind)
        );
        assert!(user.contains(&header), "{user}");
        if kind == "room" {
            assert!(name.starts_with("What this room is called"), "{name}");
            assert!(name.contains("\"the counting room\""), "{name}");
        } else {
            // Every street of the walk is asked its name, so the name is
            // required.
            assert_eq!(name, outdoor_name(kind));
            let required = &request["schema"]["schema"]["required"];
            assert!(required.as_array().unwrap().contains(&Value::from("name")));
            assert!(user.contains(
                "\"the well square\" -- these show the form only; never use one. Name\n  it for \
                 what the plan above says this"
            ));
        }
    }
    assert_eq!(kinds, ["square", "street", "street", "street", "room"]);
}

fn upcase_first(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// A street is told its size, its town, which way the other streets lie
/// and which side each building fronts it on, and never a wall, a door, a
/// stair or a storey; a room of a building in the same town is told the
/// indoor sentences as before.
#[test]
fn a_street_is_told_its_shape_out_of_doors() {
    let (_engine, records) = laid();
    for room in streets(&records) {
        let row = records.find("locations", room).unwrap();
        let said = Plan::of(&records, row).unwrap().to_prompt();
        for word in ["wall", "door", "stair", "storey"] {
            assert!(!said.contains(word), "{said}");
        }
        let kind = text(row, "kind").unwrap();
        assert!(said.starts_with(&format!("This {kind} is ")), "{said}");
        assert!(said.contains("It is part of Thornwick, which is 40 by 40 paces across."));
        assert!(
            said.ends_with(&format!("Those are every way out of this {kind}.")),
            "{said}"
        );
    }
    let square = records.find("locations", streets(&records)[0]).unwrap();
    assert_eq!(
        Plan::of(&records, square).unwrap().to_prompt(),
        "This square is 22 by 22 paces -- about 33 by 33 metres. It is part of Thornwick, \
         which is 40 by 40 paces across. Its ways out: The Shrine, which fronts it on the north \
         side; a street to the east; a street to the south; a way out to The North Road, which \
         is outside Thornwick. Those are every way out of this square."
    );
}

/// One step of a walk through the town: the line typed, the room it
/// writes, and the location answers it is given, each a name or none (the
/// field left out), or `UNANSWERED` for a call that fails.
fn naming_step(id: &str, typed: &str, answers: &[Option<&str>]) -> String {
    let replies: String = answers
        .iter()
        .map(|answer| match answer {
            Some(UNANSWERED) => "    - purpose: location\n      unavailable: true\n".to_string(),
            name => format!(
                "    - purpose: location\n      content:\n        description: A street.\n        \
                 lore: It is old.\n{}        items: []\n        people: []\n",
                name.map(|name| format!("        name: {name}\n"))
                    .unwrap_or_default()
            ),
        })
        .collect();
    format!(
        "- id: {id}\n  type: \"/move {typed}\"\n  browser:\n    token: {id}\n    realizes: {typed}\n    \
         replies:\n{replies}    - purpose: arrival\n      unavailable: true\n"
    )
}

/// What [`naming_step`] reads as a call that fails.
const UNANSWERED: &str = "<unanswered>";

/// Whether `text` holds a placeholder: a street's ("Thornwick room 2") or
/// a lot's as lots were once named ("Thornwick house 1").
fn placeholder_in(text: &str) -> Option<String> {
    let mut words = text
        .split(|c: char| c.is_whitespace() || c == '"' || c == '\\')
        .filter(|word| !word.is_empty())
        .peekable();
    while let Some(word) = words.next() {
        if word != "Thornwick" {
            continue;
        }
        let mut ahead = words.clone();
        if let (Some(sort), Some(number)) = (ahead.next(), ahead.next()) {
            // A placeholder's middle word is "room" or a lot's kind, never
            // a verb as in "Thornwick has 3 streets".
            let placed = sort == "room"
                || renderedstep_engine::data::location_town()
                    .lots
                    .iter()
                    .any(|(kind, _)| kind == sort);
            if placed && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
                return Some(format!("Thornwick {sort} {number}"));
            }
        }
    }
    None
}

/// A street or square whose answer names it with nothing the engine keeps
/// (no name, a name with the town's in it, a name already taken) is asked
/// the very same request once more, and takes that answer's name when it
/// is kept; failing that, or when the second call fails, it takes the
/// first free name of its closed list by the side of the town it lies on.
/// No room of the walk is left under its placeholder, the facts paragraph
/// says the name it took, and no request names another room by a
/// placeholder.
#[test]
fn a_town_room_with_no_usable_name_is_asked_again_then_takes_a_closed_name() {
    let source = format!(
        "story: A Town of Three Streets\nsteps:\n{}{}{}{}",
        naming_step("square", "Thornwick", &[None, Some("the Thornwick square")]),
        naming_step(
            "street-a",
            "Thornwick room 2",
            &[Some("the square"), Some("The Square")]
        ),
        naming_step("street-b", "Thornwick room 3", &[None, Some(UNANSWERED)]),
        naming_step(
            "street-c",
            "Thornwick room 4",
            &[Some("the square"), Some("the inn street")]
        ),
    );
    let script = parity::Script::parse("names", &source).unwrap();
    let mut engine = open_world(&world()).unwrap();
    let recorded = parity::play_recording(&mut engine, &script)
        .map_err(|(_, step, error)| format!("{step}: {error:?}"))
        .unwrap();
    let named: Vec<&str> = recorded
        .iter()
        .map(|step| step.dump["location"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        named,
        [
            "the square",
            "the east street",
            "the south street",
            "the inn street"
        ]
    );
    for (step, name) in recorded.iter().zip(&named) {
        let asked: Vec<&Value> = step
            .requests
            .iter()
            .filter(|request| request["purpose"] == "location")
            .collect();
        assert_eq!(asked.len(), 2, "{name}: one call, and the same once more");
        assert_eq!(asked[0]["user"], asked[1]["user"], "{name}");
        assert_eq!(asked[0]["schema"], asked[1]["schema"], "{name}");
        let scenes = step.written["scenes"]["rows"].as_array().unwrap();
        let told = scenes.last().unwrap()["description"].as_str().unwrap();
        assert!(
            told.starts_with(&format!("You arrive at {name}.")),
            "{told}"
        );
        assert_eq!(placeholder_in(told), None, "{told}");
    }
    let records = engine.store().load().unwrap();
    for room in streets(&records) {
        let name = string(records.find("locations", room).unwrap(), "name");
        assert!(placeholder_in(name).is_none(), "{name}");
    }
    for (step, typed) in recorded.iter().zip(script.steps.iter()) {
        for request in &step.requests {
            let mut user = request["user"].as_str().unwrap_or_default().to_string();
            // The writer of a street is told the name it is asked to
            // replace; no other room's placeholder reaches any request.
            if request["purpose"] == "location" {
                let line = "## The Place\nname: ";
                let at = user.find(line).unwrap() + line.len();
                let end = at + user[at..].find('\n').unwrap();
                user.replace_range(at..end, "");
            }
            assert_eq!(placeholder_in(&user), None, "{}: {user}", typed.label());
            assert_eq!(
                placeholder_in(&request["schema"].to_string()),
                None,
                "{}",
                typed.label()
            );
        }
    }
}

/// A narrator is told a street nobody has named by its kind and the side it
/// opens off, a lot by its kind, and anything else by its name.
#[test]
fn a_narrator_is_told_unnamed_streets_and_lots_by_kind() {
    let (_engine, records) = laid();
    let told = |here: i64| -> Vec<String> {
        let here = records.find("locations", here).unwrap();
        let mut ways: Vec<i64> = doorways_from(&records, id(here));
        ways.sort_unstable();
        ways.into_iter()
            .map(|to| {
                renderedstep_engine::town::way_out_name(
                    &records,
                    here,
                    records.find("locations", to).unwrap(),
                )
            })
            .collect()
    };
    let streets = streets(&records);
    assert_eq!(
        told(streets[0]),
        [
            "The North Road",
            "The Shrine",
            "a street to the east",
            "a street to the south"
        ]
    );
    assert_eq!(
        told(streets[1]),
        [
            "The Smithy",
            "a square to the west",
            "a street to the south",
            "a shop"
        ]
    );
}

/// A street the world file named is not asked for a name, and its schema's
/// name field is the optional one it always was.
#[test]
fn a_named_street_is_not_asked_its_name() {
    let (_engine, mut records) = laid();
    let street = streets(&records)[1];
    records.set("locations", street, "name", Value::from("the old street"));
    let row = records.find("locations", street).unwrap();
    let request = renderedstep_engine::realization::Realization {
        records: &records,
        location: row,
        slots: Vec::new(),
    }
    .request(None);
    let user = request["user"].as_str().unwrap();
    assert!(!user.contains("NAME THIS"), "{user}");
    let schema = &request["schema"]["schema"];
    assert!(!schema["required"]
        .as_array()
        .unwrap()
        .contains(&Value::from("name")));
    assert_eq!(
        schema["properties"]["name"]["description"],
        "What this street is called -- ONLY when the instructions above ask you to name it. \
         Leave this out entirely otherwise. A short noun phrase a player would type to walk \
         into it, carrying the article English wants on it: \"the long street\". Never the name \
         of the town it is in, never a name this story has already given to a place, a person \
         or a thing, and never a comma."
    );
}

/// What the town holds, counted from its laid-out rows.
const THORNWICK_FACTS: &str = "Thornwick has 3 streets and a square, and 7 buildings: 3 \
                               smithies, a house, an inn, a shop and a temple.";

fn realization_user(records: &Records, location: i64) -> String {
    renderedstep_engine::realization::Realization {
        records,
        location: records.find("locations", location).unwrap(),
        slots: Vec::new(),
    }
    .request(None)["user"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The writer of a street, the square and a lot is told the town's own
/// count in one sentence: a street after the sentence naming its town, a
/// lot under its teaser. A building the world seeds, the narrator's plan
/// and every other request of the walk are told nothing of it.
#[test]
fn a_street_and_a_lot_are_told_what_the_town_holds_and_nothing_else_is() {
    let (_engine, records) = laid();
    let town = records.find("locations", THORNWICK).unwrap();
    assert_eq!(
        renderedstep_engine::town::facts(&records, town).as_deref(),
        Some(THORNWICK_FACTS)
    );
    let streets = streets(&records);
    for street in &streets {
        let user = realization_user(&records, *street);
        assert!(
            user.contains(&format!(
                "It is part of Thornwick, which is 40 by 40 paces across. {THORNWICK_FACTS} \
                 Its ways out: "
            )),
            "{user}"
        );
        assert_eq!(user.matches("Thornwick has").count(), 1);
        let row = records.find("locations", *street).unwrap();
        assert!(!Plan::of(&records, row)
            .unwrap()
            .to_prompt()
            .contains("Thornwick has"));
    }
    let lots: Vec<i64> = children(&records, THORNWICK)
        .into_iter()
        .filter(|room| !streets.contains(room) && *room != THE_SMITHY)
        .collect();
    assert_eq!(lots.len(), 4);
    for lot in lots {
        let user = realization_user(&records, lot);
        let teaser = string(records.find("locations", lot).unwrap(), "teaser");
        assert!(
            user.contains(&format!(
                "teaser: {teaser}\ntown: {THORNWICK_FACTS}\n\n## Instructions\n"
            )),
            "{user}"
        );
        assert_eq!(user.matches("Thornwick has").count(), 1);
    }
    for anchor in [THE_SHRINE, THE_INN, THE_SMITHY] {
        let user = realization_user(&records, anchor);
        assert!(!user.contains("Thornwick has"), "{user}");
        assert!(!user.contains("\ntown: "), "{user}");
    }
    let walked: Value = serde_json::from_str(
        &std::fs::read_to_string(parity_dir().join(format!("records/{SCRIPT}.json"))).unwrap(),
    )
    .unwrap();
    let told: Vec<String> = walked["steps"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|step| step["requests"].as_array().unwrap())
        .filter(|request| request.to_string().contains("Thornwick has"))
        .map(|request| {
            let user = request["user"].as_str().unwrap();
            assert_eq!(request["purpose"], "location");
            ["square", "street"]
                .into_iter()
                .find(|kind| user.contains(&format!("## Where This {} Is", upcase_first(kind))))
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(told, ["square", "street", "street", "street"]);
}

/// A town with no streets laid out yet holds nothing to count.
#[test]
fn a_town_not_yet_laid_out_is_told_nothing() {
    let (engine, _story) = opened();
    let records = engine.store().load().unwrap();
    let town = records.find("locations", THORNWICK).unwrap();
    assert_eq!(renderedstep_engine::town::facts(&records, town), None);
}
