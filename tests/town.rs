//! A town laid out before a word of it is written: A Town of Three Streets
//! (Thornwick: three streets and a square; the North Road its way in; the
//! Shrine and the Inn joined to it by a doorway, the Smithy a building of
//! it with none) drawn a plan, kept, and laid out as the world's loader
//! would and on the turn somebody first walks in, and the rows read back.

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
/// and every row of the plan drawn for it, less what writing a room
/// changes (its name, words and checkpoint) and the timestamps, as text,
/// in id order.
fn layout_rows(conn: &Connection) -> Vec<String> {
    let mut found = Vec::new();
    for (table, columns) in [
        (
            "town_strips",
            "id, town_id, position, kind, x, y, width, depth, name, street",
        ),
        (
            "plots",
            "id, town_id, position, strip, side, x, y, width, depth, door_x, door_y, kind, building_id, street_id",
        ),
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

/// Three streets and a square, drawn as the square, a street of the high
/// street, a yard and a side street, each a room of the town with a box
/// inside its footprint, under the name the plan gave it; every one
/// reachable from the square over the town's own doorways; none past the
/// plan's doorway cap, every doorway both ways; and nothing left leading to
/// the town place itself.
#[test]
fn every_strip_is_reachable_and_none_passes_its_cap() {
    let (_engine, records) = laid();
    let streets = streets(&records);
    assert_eq!(streets.len(), 4);
    let town = records.find("locations", THORNWICK).unwrap();
    let (width, depth) = (int(town, "width").unwrap(), int(town, "depth").unwrap());
    let rooms: Vec<(&str, &str)> = streets
        .iter()
        .map(|room| {
            let row = records.find("locations", *room).unwrap();
            (string(row, "name"), text(row, "kind").unwrap())
        })
        .collect();
    assert_eq!(
        rooms,
        [
            ("the square", "square"),
            ("the east way", "street"),
            ("the east yard", "courtyard"),
            ("the east alley", "street")
        ]
    );
    for room in &streets {
        let row = records.find("locations", *room).unwrap();
        assert_eq!(text(row, "detail_level"), Some("stub"));
        assert_eq!(int(row, "z"), Some(0));
        assert!(int(row, "x").unwrap() + int(row, "width").unwrap() <= width);
        assert!(int(row, "y").unwrap() + int(row, "depth").unwrap() <= depth);
        let out = doorways_from(&records, *room).len();
        assert!(
            out <= renderedstep_engine::town::DESIGNED_MAX_EXITS,
            "room {room}: {out}"
        );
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

/// The plan the town was drawn is kept as its own rows, as a designed
/// plan's are: a strip for each room, in order, with the room's box, kind
/// and name, a street its own street and the square and the yard none; and
/// a plot for every building on it, each with the stretch it fronts and
/// the building on it -- an anchor's its own, every other one the lot dealt
/// onto it -- and the side it stands on and its door from the plot.
#[test]
fn the_plan_drawn_is_kept_as_the_towns_strips_and_plots() {
    let (_engine, records) = laid();
    let streets = streets(&records);
    let mut strips: Vec<_> = records.table("town_strips").iter().collect();
    strips.sort_by_key(|row| int(row, "position"));
    assert_eq!(strips.len(), streets.len());
    for (strip, room) in strips.iter().zip(&streets) {
        let room = records.find("locations", *room).unwrap();
        for column in ["x", "y", "width", "depth"] {
            assert_eq!(int(strip, column), int(room, column), "{column}");
        }
        assert_eq!(text(strip, "kind"), text(room, "kind"));
        assert_eq!(text(strip, "name"), Some(string(room, "name")));
        let street = (text(strip, "kind") == Some("street")).then(|| string(room, "name"));
        assert_eq!(text(strip, "street"), street);
    }
    let plots = records.table("plots");
    assert_eq!(plots.len(), 16);
    let mut standing: Vec<i64> = Vec::new();
    for plot in plots {
        let street = int(plot, "street_id").expect("every plot is stood on");
        let building = int(plot, "building_id").expect("every plot holds a building");
        assert!(streets.contains(&street));
        assert!(
            doorways_from(&records, street).contains(&building),
            "the building opens off the stretch its plot fronts"
        );
        let (wall, door) = renderedstep_engine::town::frontage_of(&records, building).unwrap();
        let side = text(plot, "side").unwrap();
        assert_eq!(wall, renderedstep_engine::town::facing(side));
        assert!(door.x >= 0 && door.y >= 0);
        standing.push(building);
    }
    for anchor in [THE_SHRINE, THE_INN, THE_SMITHY] {
        assert!(standing.contains(&anchor), "{anchor} has a plot");
        let plot = renderedstep_engine::town::plot_of(&records, anchor).unwrap();
        let row = records.find("locations", anchor).unwrap();
        assert_eq!(int(plot, "width"), int(row, "width"));
        assert_eq!(int(plot, "depth"), int(row, "depth"));
        assert_eq!(text(plot, "kind"), None);
    }
}

/// The way in arrives on the square; each building the file joined to the
/// town, and the one it made a building of the town, stands on a plot of
/// the square by one doorway each way, with its own kind and words; and
/// every other plot is a lot: a building stub of the town, of a kind of the
/// table, with its plot's footprint and one doorway to the street it
/// fronts, named on that street.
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
        assert_eq!(out[0], streets[0], "{anchor} fronts the square");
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
            name.starts_with("the ") && name.contains(&format!(" {kind} on the ")),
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
    // Each lot is named on the street it fronts, counted along it: "the"
    // one of its kind there, or the first, second and on.
    assert_eq!(
        names,
        [
            "the first house on the square",
            "the second house on the square",
            "the first house on the east way",
            "the second house on the east way",
            "the workshop on the east way",
            "the third house on the east way",
            "the fourth house on the east way",
            "the house on the east yard",
            "the workshop on the east alley",
            "the first house on the east alley",
            "the second house on the east alley",
            "the third house on the east alley",
            "the smithy on the east alley"
        ]
    );
}

/// A name the story already gives is never given again: with a place
/// called "the square" in the story, the town's square takes another name
/// of its closed list; and with one called "the first house on the
/// square", the square's two houses are its second and third.
#[test]
fn a_name_the_story_holds_is_passed_over() {
    let laid_beside = |name: &str| {
        let (mut engine, story) = opened();
        engine
            .store()
            .connection()
            .execute(
                "INSERT INTO locations (story_id, name, detail_level, created_at, updated_at) \
                 VALUES (?1, ?2, 'stub', '2026-01-01', '2026-01-01')",
                rusqlite::params![story, name],
            )
            .unwrap();
        engine.lay_out_towns(story, false).unwrap();
        engine.store().load().unwrap()
    };
    let records = laid_beside("The Square");
    let square = string(
        records.find("locations", streets(&records)[0]).unwrap(),
        "name",
    );
    assert!(
        ["the town square", "the open square"].contains(&square),
        "{square}"
    );
    let records = laid_beside("The First House On The Square");
    let houses: Vec<&str> = children(&records, THORNWICK)
        .into_iter()
        .map(|room| records.find("locations", room).unwrap())
        .filter(|row| text(row, "kind") == Some("house"))
        .map(|row| string(row, "name"))
        .filter(|name| name.ends_with(" on the square"))
        .collect();
    assert_eq!(
        houses,
        [
            "the second house on the square",
            "the third house on the square"
        ]
    );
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
    assert_eq!(dump["location"]["name"], "the square");
    // The first entry also writes the square it stands on, which changes
    // none of the columns the layout decides.
    assert_eq!(layout_rows(walked.store().connection()), rows);
}

/// No strip of a laid-out town is asked for its ways out: walking into
/// each of the four writes it with one call, and the walk's recorded
/// requests hold no exits request at all.
#[test]
fn no_street_gets_an_exits_call() {
    let records: Value = serde_json::from_str(
        &std::fs::read_to_string(parity_dir().join(format!("records/{SCRIPT}.json"))).unwrap(),
    )
    .unwrap();
    let steps = records["steps"].as_array().unwrap();
    for step in [&steps[0], &steps[1], &steps[2], &steps[4]] {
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

/// The writer of a street, the square or a yard is told where it is out of
/// doors and never asked its name, which the plan gave it, and the writer
/// of a room of a building in the same town is asked as every room is.
#[test]
fn a_strip_is_written_out_of_doors_and_never_asked_its_name() {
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
        let kind = ["square", "street", "courtyard", "room"]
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
            // Every strip of the walk has the plan's name, so the name is
            // the optional field and never asked for.
            assert_eq!(name, outdoor_name(kind));
            let required = &request["schema"]["schema"]["required"];
            assert!(!required.as_array().unwrap().contains(&Value::from("name")));
            assert!(!user.contains("NAME THIS"), "{user}");
        }
    }
    assert_eq!(kinds, ["square", "street", "courtyard", "street", "room"]);
}

fn upcase_first(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// A street is told its size, its town, where it runs, which way the other
/// strips lie and which side each building fronts it on, and never a wall,
/// a door, a stair or a storey; a room of a building in the same town is
/// told the indoor sentences as before.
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
        assert!(said.contains("It is part of Thornwick, which is 66 by 57 paces across."));
        assert!(
            said.ends_with(&format!("Those are every way out of this {kind}.")),
            "{said}"
        );
    }
    let told = |room: usize| {
        let row = records.find("locations", streets(&records)[room]).unwrap();
        Plan::of(&records, row).unwrap().to_prompt()
    };
    assert_eq!(
        told(0),
        "This square is 26 by 28 paces -- about 20 by 21 metres. It is part of Thornwick, \
         which is 66 by 57 paces across. Its ways out: The Inn, which fronts it on the north \
         side; The Shrine, which fronts it on the north side; to the east, the east way; The \
         Smithy, which fronts it on the south side; a house, which fronts it on the south side; \
         a house, which fronts it on the south side; a way out to The North Road, which is \
         outside Thornwick. Those are every way out of this square."
    );
    assert_eq!(
        told(3),
        "This street is 6 by 31 paces -- about 5 by 23 metres. It is part of Thornwick, which \
         is 66 by 57 paces across. It is all of the east alley, which runs south from the east \
         way. Its ways out: to the north, the east way; a smithy, which fronts it on the east \
         side; a house, which fronts it on the east side; a house, which fronts it on the west \
         side; a house, which fronts it on the west side; a workshop, which fronts it on the \
         west side. Those are every way out of this street."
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

/// Whether `text` holds a placeholder of `town`: a street's ("Ashby room
/// 2") or a lot's as lots were once named ("Ashby house 1").
fn placeholder_in(text: &str) -> Option<String> {
    let town = "Ashby";
    let mut words = text
        .split(|c: char| c.is_whitespace() || c == '"' || c == '\\')
        .filter(|word| !word.is_empty())
        .peekable();
    while let Some(word) = words.next() {
        if word != town {
            continue;
        }
        let mut ahead = words.clone();
        if let (Some(sort), Some(number)) = (ahead.next(), ahead.next()) {
            if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
                return Some(format!("{town} {sort} {number}"));
            }
        }
    }
    None
}

/// A street or square nobody named -- a strip of a designed plan with no
/// name (A Planned Town's Ashby) -- whose answer names it with nothing the
/// engine keeps (no name, a name with the town's in it, a name already
/// taken) is asked the very same request once more, and takes that
/// answer's name when it is kept; failing that, or when the second call
/// fails, it takes the first free name of its closed list by the side of
/// the town it lies on. No room of the walk is left under its placeholder,
/// the facts paragraph says the name it took, and no request names another
/// room by a placeholder.
#[test]
fn a_town_room_with_no_usable_name_is_asked_again_then_takes_a_closed_name() {
    let source = format!(
        "story: A Planned Town\nsteps:\n{}{}{}",
        naming_step("square", "Ashby", &[None, Some(UNANSWERED)]),
        naming_step(
            "street-a",
            "Ashby room 2",
            &[Some("the Ashby row"), Some("The Square")]
        ),
        naming_step(
            "street-b",
            "Ashby room 3",
            &[Some("the square"), Some("the barrel walk")]
        ),
    );
    let script = parity::Script::parse("names", &source).unwrap();
    let mut engine = open_world(
        &std::fs::read_to_string(parity_dir().join("worlds/a-planned-town.sql")).unwrap(),
    )
    .unwrap();
    let recorded = parity::play_recording(&mut engine, &script)
        .map_err(|(_, step, error)| format!("{step}: {error:?}"))
        .unwrap();
    let named: Vec<&str> = recorded
        .iter()
        .map(|step| step.dump["location"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(named, ["the square", "the north street", "the barrel walk"]);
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
    for name in named {
        assert!(
            records
                .first("locations", |row| string(row, "name") == name)
                .is_some(),
            "{name}"
        );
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

/// A narrator is told a strip of a drawn town by the name its plan gave
/// it, a lot by its kind, and anything else by its name.
#[test]
fn a_narrator_is_told_strips_by_name_and_lots_by_kind() {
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
            "The Inn",
            "The Smithy",
            "the east way",
            "a house",
            "a house"
        ]
    );
    assert_eq!(told(streets[2]), ["the east way", "a house"]);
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

/// The square, walked into first, in Thornwick as it is and in the same
/// world naming `hand` as its technology: the kit rows written, by name, in
/// the order written.
fn square_kit(technology: Option<&str>) -> Vec<String> {
    let script = parity::load_script(&parity_dir().join(format!("scripts/{SCRIPT}.yml"))).unwrap();
    let mut sql = world();
    if let Some(technology) = technology {
        sql.push_str(&format!(
            "\nALTER TABLE universes ADD COLUMN technology_level varchar;\n\
             UPDATE universes SET technology_level = '{technology}';\n"
        ));
    }
    let mut walked = open_world(&sql).unwrap();
    let dump = parity::play_one(&mut walked, &script, 1, DEFAULT_PLAYER).unwrap();
    assert_eq!(dump["location"]["name"], "the square");
    let conn = walked.store().connection();
    let mut statement = conn
        .prepare(
            "SELECT items.name FROM items JOIN locations ON locations.id = items.location_id \
             WHERE locations.name = 'the square' AND items.kit_key IS NOT NULL \
             AND items.playthrough_id IS NULL ORDER BY items.id",
        )
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A world that names `hand` stocks its square with what one of muscle and
/// fire can make: the fountain, the lamp post, the timetable go, and what
/// else stands and lies there is what the same square holds in a world that
/// names nothing. A world naming `print`, or none, is stocked as always.
#[test]
fn a_square_in_a_world_of_hand_tools_holds_nothing_it_could_not_make() {
    let always = square_kit(None);
    assert!(
        always.iter().any(|name| name == "fountain"),
        "the square comes up with a fountain: {always:?}"
    );
    let hand = square_kit(Some("hand"));
    let kept: Vec<String> = always
        .iter()
        .filter(|name| renderedstep_engine::kit::fits(name, Some("hand")))
        .cloned()
        .collect();
    assert_eq!(hand, kept);
    assert!(hand.len() < always.len());
    assert_eq!(square_kit(Some("print")), always);
}
