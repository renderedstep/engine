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
    for lot in lots {
        let row = records.find("locations", lot).unwrap();
        let kind = text(row, "kind").unwrap();
        assert!(table.contains(&kind), "{kind}");
        assert!(string(row, "name").starts_with(&format!("Thornwick {kind} ")));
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
            "What this {kind} is called -- ONLY when the instructions above ask you to name it. \
             Leave this out entirely otherwise. A short noun phrase a player would type to walk \
             into it, carrying the article English wants on it: \"the long street\". Never the \
             name of the town it is in, never a name this story has already given to a place, a \
             person or a thing, and never a comma."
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
            assert_eq!(name, outdoor_name(kind));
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
         side; to the east, Thornwick room 2; to the south, Thornwick room 4; a way out to The \
         North Road, which is outside Thornwick. Those are every way out of this square."
    );
}
