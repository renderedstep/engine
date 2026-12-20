//! A line that names a way out by what it is rather than where it goes:
//! "go down the ladder", "descend the stair", "go outside", "walk out into
//! the street", "leave the house". No reader is handed what a way out is,
//! only where it goes, so each of these used to come back with no way out
//! at all, or with the wrong one. The engine reads them itself, out of the
//! records it already holds about each way out ([`Way`]): which way it goes
//! (`z` within one place, a floor below another), whether it is a ladder or
//! a stair (`location_connections.travel_method`), and whether it leads out
//! of the building the player stands in or out of doors.
//!
//! Only a line that moves is read ([`read`]): one that opens with a verb of
//! going, or with nothing before that verb but opening a door. Its first
//! clause is read for the words that pick a way out ([`Cue`]), and every
//! cue it carries narrows the ways out to the ones that fit them all. One
//! way out is walked. Several are refused with the ones that fit; a way
//! up or down where there is none is refused in the engine's own words.
//! Anything else -- a line that names a way out, a person or a thing here
//! by its name, or cues no way out fits together -- is left to the reader,
//! which reads names.

use crate::plan::box_of;
use crate::records::{id, int, string, Records, Row};
use crate::room::{Choice, Record, Room};
use crate::store::FLOORS;
use crate::text::ruby_downcase;

/// `scenes.resolved_by` for a line the engine read as walking a way out it
/// named by what it is ([`read`]), with no reader asked.
pub const ENGINE_WAY: &str = "engine_way";

/// The verbs a line goes somewhere with.
const GOING: &[&str] = &[
    "go", "goes", "going", "walk", "walks", "walking", "head", "heads", "step", "steps", "climb",
    "climbs", "clamber", "clambers", "descend", "descends", "ascend", "ascends", "run", "runs",
    "hurry", "hurries", "leave", "leaves", "exit", "exits", "return", "returns", "come", "comes",
    "get", "make", "slip", "creep", "sneak", "venture",
];

/// The verbs that go only on a ladder or a stair: "take the stairs", "use
/// the ladder".
const TAKING: &[&str] = &["take", "takes", "use", "uses"];

/// What may come before the verb of going: nothing but opening the way
/// ("open the door and walk out").
const BEFORE_GOING: &[&str] = &[
    "i",
    "we",
    "then",
    "and",
    "so",
    "just",
    "now",
    "quickly",
    "quietly",
    "slowly",
    "carefully",
    "open",
    "opens",
    "push",
    "pushes",
    "unlatch",
    "unlatches",
    "unbar",
    "unbars",
    "unbolt",
    "unbolts",
    "lift",
    "lifts",
    "the",
    "a",
    "an",
    "my",
    "our",
    "front",
    "back",
    "kitchen",
];

/// The words that end a line's first clause.
const CLAUSE_ENDS: &[&str] = &["and", "then", "but", "before", "after", "while"];

/// The words for a way down, and a way up.
const DOWN: &[&str] = &[
    "down",
    "downstairs",
    "downward",
    "downwards",
    "below",
    "beneath",
    "descend",
    "descends",
];
const UP: &[&str] = &[
    "up", "upstairs", "upward", "upwards", "above", "aloft", "ascend", "ascends",
];

/// The words for a stair, and for a ladder or a hatch: what a way out is
/// walked up or down by (`travel_method` "taking stairs") and what it is
/// climbed by ("climbing").
const STAIRS: &[&str] = &[
    "stair",
    "stairs",
    "staircase",
    "stairway",
    "stairwell",
    "steps",
];
const LADDERS: &[&str] = &["ladder", "ladders", "trapdoor", "hatch"];

/// Either: the words for a way out that climbs.
const CLIMBS: &[&str] = &[
    "ladder",
    "ladders",
    "trapdoor",
    "hatch",
    "stair",
    "stairs",
    "staircase",
    "stairway",
    "stairwell",
    "steps",
];

const TAKING_STAIRS: &str = "taking stairs";
const CLIMBING: &str = "climbing";

/// The words for a way out on the level.
const DOORS: &[&str] = &["door", "doors", "doorway", "threshold", "gate"];

/// The words for a way out of doors.
const OUT: &[&str] = &[
    "outside", "outdoors", "street", "streets", "road", "lane", "alley", "town", "village",
];

/// The words that make "down" and "up" a way along rather than a way down:
/// "go down the street".
const ALONG: &[&str] = &[
    "street", "streets", "road", "lane", "alley", "path", "corridor", "hall", "hallway", "passage",
    "track",
];

/// Words that name nothing: no name is read by one of them.
const PLAIN: &[&str] = &[
    "the", "a", "an", "of", "to", "in", "into", "on", "onto", "at", "and", "room", "my", "your",
    "his", "her", "its", "their", "our",
];

/// Which way a way out goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
}

/// What the engine knows of one way out, out of its records.
#[derive(Clone, Debug)]
pub struct Way {
    pub to: Record,
    /// Down or up, where the records say.
    pub direction: Option<Direction>,
    /// A ladder or a stair: it goes up or down, or it is climbed.
    pub climbs: bool,
    /// How it is crossed (`location_connections.travel_method`).
    pub method: String,
    /// It leads out of the building the player stands in, or out of doors.
    pub out: bool,
    /// The words of the places it leads into that the player is not in
    /// already: "Pitmouth" for the door onto one of its streets, "the first
    /// floor" for the stair onto one of its rooms.
    pub beyond: Vec<String>,
}

/// The ways out of the room the player stands in, as the records say.
pub fn ways(records: &Records, room: &Room) -> Vec<Way> {
    let Some(here) = room
        .here
        .as_ref()
        .and_then(|place| records.find("locations", place.id))
    else {
        return Vec::new();
    };
    let indoors = !outdoors(records, here);
    let building = building_around(records, here);
    room.exits
        .iter()
        .filter_map(|exit| {
            let far = records.find("locations", exit.place.id)?;
            let method = records
                .find("location_connections", exit.edge)
                .map_or("", |edge| string(edge, "travel_method"));
            let direction = direction(records, here, far);
            let climbs = direction.is_some() || [CLIMBING, TAKING_STAIRS].contains(&method);
            let leaves = building.is_some_and(|building| !within(records, far, building));
            let out = indoors && (leaves || (!climbs && outdoors(records, far)));
            // A house stands in its town too, but its door out is the way
            // into the town all the same.
            let beyond = places_around(records, far)
                .into_iter()
                .filter(|place| {
                    !inside(records, id(here), id(place))
                        || (out && crate::town::is_town(records, id(place)))
                })
                .flat_map(|place| name_words(string(place, "name")))
                .collect();
            Some(Way {
                to: Record::Place(exit.place.clone()),
                direction,
                climbs,
                method: method.to_string(),
                out,
                beyond,
            })
        })
        .collect()
}

/// Which way the way from `here` to `far` goes: by storey within one place,
/// and otherwise by how many floors down each stands.
fn direction(records: &Records, here: &Row, far: &Row) -> Option<Direction> {
    let same_place = int(here, "parent_location_id").is_some()
        && int(here, "parent_location_id") == int(far, "parent_location_id");
    let storeys = same_place
        .then(|| box_of(here).zip(box_of(far)))
        .flatten()
        .map(|(a, b)| (a.z, b.z));
    let (from, to) = storeys.unwrap_or((depth(records, here), depth(records, far)));
    match to.cmp(&from) {
        std::cmp::Ordering::Less if storeys.is_some() => Some(Direction::Down),
        std::cmp::Ordering::Greater if storeys.is_some() => Some(Direction::Up),
        // A floor deeper is further down.
        std::cmp::Ordering::Greater => Some(Direction::Down),
        std::cmp::Ordering::Less => Some(Direction::Up),
        std::cmp::Ordering::Equal => None,
    }
}

/// How many floors down a room stands: none outside every floor, one on the
/// first floor (a place with a `floors` row, or a room of it), and one more
/// for each floor whose way down leads onto it.
fn depth(records: &Records, room: &Row) -> i64 {
    let floor_of = |location: i64| {
        records.first(FLOORS, |floor| {
            let place = int(floor, "location_id");
            place == Some(location)
        })
    };
    let mut floor =
        floor_of(id(room)).or_else(|| int(room, "parent_location_id").and_then(floor_of));
    let mut depth = 0;
    // Bounded by the number of floors, so a loop of ways down ends.
    while let Some(current) = floor {
        depth += 1;
        if depth > records.table(FLOORS).len() as i64 {
            break;
        }
        let place = int(current, "location_id");
        floor = records.first(FLOORS, |above| {
            int(above, "down_location_id").is_some() && int(above, "down_location_id") == place
        });
    }
    depth
}

/// Whether a place is out of doors: a town, or a street or square of one.
fn outdoors(records: &Records, row: &Row) -> bool {
    crate::town::is_town(records, id(row))
        || (int(row, "parent_location_id")
            .is_some_and(|parent| crate::town::is_town(records, parent))
            && box_of(row).is_some())
}

/// The building a room stands inside, where it stands inside one: its
/// parent, where that is neither a town nor a floor.
fn building_around(records: &Records, room: &Row) -> Option<i64> {
    let parent = int(room, "parent_location_id")?;
    let place = records.find("locations", parent)?;
    let floor = records
        .first(FLOORS, |floor| int(floor, "location_id") == Some(parent))
        .is_some();
    (!floor && !crate::town::is_town(records, parent) && box_of(place).is_none()).then_some(parent)
}

/// The places a room stands inside, nearest first.
fn places_around<'r>(records: &'r Records, room: &Row) -> Vec<&'r Row> {
    let mut around = Vec::new();
    let mut at = int(room, "parent_location_id");
    while let Some(place) = at.and_then(|parent| records.find("locations", parent)) {
        if around.len() >= 16 {
            break;
        }
        around.push(place);
        at = int(place, "parent_location_id");
    }
    around
}

/// Whether `room` is the place `place` or stands inside it.
fn within(records: &Records, room: &Row, place: i64) -> bool {
    inside(records, id(room), place)
}

/// Whether the location `room` is the place `place` or stands inside it, at
/// any depth.
pub fn inside(records: &Records, room: i64, place: i64) -> bool {
    let mut at = Some(room);
    let mut steps = 0;
    while let Some(location) = at {
        if location == place {
            return true;
        }
        steps += 1;
        if steps > 16 {
            return false;
        }
        at = records
            .find("locations", location)
            .and_then(|row| int(row, "parent_location_id"));
    }
    false
}

/// What a line that names a way out by what it is comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    /// The one way out that fits, to be walked.
    Through(Box<Record>),
    /// More than one way out fits: these.
    Which(Vec<Record>),
    /// There is no way out that goes this way at all.
    Nowhere(Direction),
}

/// The words of a line, downcased, each with what is not a letter or a
/// digit trimmed off its ends, and a clause break where punctuation ended
/// one.
fn words_of(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    for raw in ruby_downcase(line)
        .replace('\u{2019}', "'")
        .split_whitespace()
    {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric());
        if !word.is_empty() {
            words.push(word.to_string());
        }
        if raw.ends_with([',', ';', '.', '!', '?']) {
            words.push(",".to_string());
        }
    }
    words
}

/// The words a record is named by, less the words that name nothing and the
/// words for what a way out is.
fn name_words(name: &str) -> Vec<String> {
    words_of(&name.replace('-', " "))
        .into_iter()
        .map(|word| word.trim_end_matches("'s").to_string())
        .filter(|word| word.len() >= 3)
        .filter(|word| !PLAIN.contains(&word.as_str()))
        .filter(|word| !cue_word(word))
        .collect()
}

fn cue_word(word: &str) -> bool {
    [DOWN, UP, CLIMBS, DOORS, OUT, ALONG]
        .iter()
        .any(|list| list.contains(&word))
}

/// Whether `word` is `name` or its plural.
fn same_word(word: &str, name: &str) -> bool {
    word == name || word.trim_end_matches('s') == name.trim_end_matches('s')
}

/// The first clause of a line that moves: the words from its verb of going
/// to the end of that clause, or `None` for a line that does not move.
fn going_clause(words: &[String]) -> Option<&[String]> {
    let at = words.iter().position(|word| {
        GOING.contains(&word.as_str())
            || DOWN.contains(&word.as_str())
            || UP.contains(&word.as_str())
            || word == "outside"
            || word == "out"
    })?;
    let opens = &words[..at];
    if !opens.iter().all(|word| {
        BEFORE_GOING.contains(&word.as_str())
            || DOORS.contains(&word.as_str())
            || CLIMBS.contains(&word.as_str())
            || word == ","
    }) {
        return None;
    }
    let rest = &words[at..];
    let end = rest
        .iter()
        .skip(1)
        .position(|word| word == "," || CLAUSE_ENDS.contains(&word.as_str()))
        .map_or(rest.len(), |end| end + 1);
    Some(&rest[..end])
}

/// Whether a line of `taking` words goes on a ladder or a stair: "take the
/// stairs down".
fn taken_clause(words: &[String]) -> Option<&[String]> {
    let first = words.first()?;
    if !TAKING.contains(&first.as_str()) {
        return None;
    }
    let object = words
        .iter()
        .skip(1)
        .find(|word| !PLAIN.contains(&word.as_str()))?;
    CLIMBS.contains(&object.as_str()).then_some(words)
}

/// The cues a clause carries, each the ways out it fits.
fn fitting<'w>(clause: &[String], room: &Room, records: &Records, ways: &'w [Way]) -> Cues<'w> {
    let has = |list: &[&str]| clause.iter().any(|word| list.contains(&word.as_str()));
    let along = has(ALONG);
    let mut direction = None;
    if !along {
        if has(DOWN) {
            direction = Some(Direction::Down);
        } else if has(UP) {
            direction = Some(Direction::Up);
        }
    }
    // "out", unless it is "out of": "get out of here" leaves, and does not
    // say out of doors.
    let out_word = clause
        .iter()
        .enumerate()
        .any(|(at, word)| word == "out" && clause.get(at + 1).map(String::as_str) != Some("of"));
    let names_building = room
        .here
        .as_ref()
        .and_then(|place| records.find("locations", place.id))
        .and_then(|here| building_around(records, here))
        .and_then(|building| records.find("locations", building))
        .is_some_and(|building| {
            let named = name_words(string(building, "name"));
            clause
                .iter()
                .any(|word| named.iter().any(|name| same_word(word, name)))
        });
    let out = out_word || has(OUT) || names_building;
    let mut cues = Vec::new();
    if let Some(direction) = direction {
        cues.push(Cue::Direction(direction));
    }
    if has(STAIRS) {
        cues.push(Cue::Stair);
    } else if has(LADDERS) {
        cues.push(Cue::Ladder);
    }
    if has(DOORS) {
        cues.push(Cue::Door);
    }
    if out {
        cues.push(Cue::Out);
    }
    Cues { cues, ways }
}

/// A word that picks a way out by what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cue {
    Direction(Direction),
    /// That way, or a stair or a ladder whose way the records do not say:
    /// two places nobody laid out in storeys or floors are joined by a stair
    /// that goes down from one of them all the same.
    Toward(Direction),
    /// A stair: a way out taken by its stairs, or one up or down that is not
    /// climbed.
    Stair,
    /// A ladder or a hatch: a way out climbed, or one up or down that is not
    /// taken by stairs.
    Ladder,
    /// Either, where neither word fits a way out on its own: a loft reached
    /// only by its ladder is still "down the stairs" from it.
    Climbs,
    Door,
    Out,
}

impl Cue {
    fn fits(self, way: &Way) -> bool {
        match self {
            Cue::Direction(direction) => way.direction == Some(direction),
            Cue::Toward(direction) => {
                way.direction == Some(direction) || (way.direction.is_none() && way.climbs)
            }
            Cue::Stair => {
                way.method == TAKING_STAIRS || (way.direction.is_some() && way.method != CLIMBING)
            }
            Cue::Ladder => {
                way.method == CLIMBING || (way.direction.is_some() && way.method != TAKING_STAIRS)
            }
            Cue::Climbs => way.climbs,
            Cue::Door => !way.climbs,
            Cue::Out => way.out,
        }
    }

    /// The cue with a stair or a ladder read as either, and a way up or down
    /// as one whose way is not known too.
    fn loosened(self) -> Cue {
        match self {
            Cue::Stair | Cue::Ladder => Cue::Climbs,
            Cue::Direction(direction) => Cue::Toward(direction),
            other => other,
        }
    }
}

struct Cues<'w> {
    cues: Vec<Cue>,
    ways: &'w [Way],
}

/// Whether the clause names anything by its own name: a way out, a person
/// here, or a thing here or carried. Such a line is the reader's. A word of
/// the building's own name ("leave the Marsh house") names the building,
/// which is a way out of it, not one of its rooms.
fn names_something(clause: &[String], room: &Room, records: &Records) -> bool {
    let building: Vec<String> = room
        .here
        .as_ref()
        .and_then(|place| records.find("locations", place.id))
        .and_then(|here| building_around(records, here))
        .and_then(|building| records.find("locations", building))
        .map(|building| name_words(string(building, "name")))
        .unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for exit in &room.exits {
        names.extend(name_words(&exit.place.name));
    }
    for person in &room.cast {
        for name in person.names() {
            names.extend(name_words(&name));
        }
    }
    for thing in room.lying.iter().chain(&room.carried) {
        names.extend(name_words(&thing.name));
    }
    names.retain(|name| !building.contains(name));
    clause
        .iter()
        .any(|word| names.iter().any(|name| same_word(word, name)))
}

/// Whether every word of the clause is one the engine reads here: a verb of
/// going, a word that picks a way out, a word that names nothing, or a word
/// of the room's own name or the building's around it ("go down the pit"
/// at the pit-head, "leave the house"). A word it does not know may name a
/// way out it cannot see ("go through the cellar door" where no cellar is),
/// so such a line is the reader's. `beyond` is every word of the places the
/// ways out lead into ([`Way::beyond`]), which are known too.
fn every_word_known(clause: &[String], room: &Room, records: &Records, beyond: &[String]) -> bool {
    let here = room
        .here
        .as_ref()
        .and_then(|place| records.find("locations", place.id));
    let mut own: Vec<String> = Vec::new();
    if let Some(here) = here {
        own.extend(name_words(string(here, "name")));
        if let Some(building) =
            building_around(records, here).and_then(|building| records.find("locations", building))
        {
            own.extend(name_words(string(building, "name")));
        }
    }
    clause.iter().all(|word| {
        let word = word.as_str();
        GOING.contains(&word)
            || TAKING.contains(&word)
            || BEFORE_GOING.contains(&word)
            || PLAIN.contains(&word)
            || ALSO_READ.contains(&word)
            || cue_word(word)
            || word == "out"
            || own.iter().chain(beyond).any(|name| same_word(word, name))
    })
}

/// Words a line of going carries that pick nothing and name nothing.
const ALSO_READ: &[&str] = &[
    "through", "thru", "out", "from", "by", "via", "back", "again", "way", "here", "there", "this",
    "that", "me", "myself", "along", "across", "over", "off", "toward", "towards", "main", "it",
];

/// Whether a line names anything a physical attempt acts on: the thing, the
/// person it is offered to, the tool, the piece a part comes off, or, for an
/// attempt on a doorway, the place beyond it or the door itself. A reader's
/// pick of an attempt the line names nothing of ("open the door and walk
/// out", read as opening the crock of oats) is not played
/// ([`crate::classifier::read_locally`]). A record named only by words too
/// short to read is taken as named.
pub fn names_attempt(choice: &Choice, line: &str) -> bool {
    let words = words_of(&crate::grammar::unslashed(line));
    let mut names: Vec<String> = Vec::new();
    for record in choice.records().iter().chain(choice.piece().iter()) {
        let labels = match record {
            Record::Person(person) => person.names(),
            other => vec![other.label()],
        };
        let mut words_of_record: Vec<String> = Vec::new();
        for label in labels {
            words_of_record.extend(
                words_of(&label)
                    .into_iter()
                    .map(|word| word.trim_end_matches("'s").to_string())
                    .filter(|word| word.len() >= 3 && !PLAIN.contains(&word.as_str())),
            );
        }
        if words_of_record.is_empty() {
            return true;
        }
        names.extend(words_of_record);
    }
    if choice.connection.is_some() {
        names.extend(DOORS.iter().chain(CLIMBS).map(|word| word.to_string()));
    }
    names.is_empty()
        || words
            .iter()
            .any(|word| names.iter().any(|name| same_word(word, name)))
}

/// What a line that names a way out by what it is comes to in this room, or
/// `None` for a line that is the reader's: one that does not move, names
/// something by its name, or carries no cue, or cues that no way out fits
/// together.
pub fn read(records: &Records, room: &Room, line: &str) -> Option<Reading> {
    room.here.as_ref()?;
    let words = words_of(&crate::grammar::unslashed(line));
    let clause = going_clause(&words).or_else(|| taken_clause(&words))?;
    let ways = ways(records, room);
    let beyond: Vec<String> = ways.iter().flat_map(|way| way.beyond.clone()).collect();
    if names_something(clause, room, records) || !every_word_known(clause, room, records, &beyond) {
        return None;
    }
    // A line naming the place a way out leads into ("down to the first
    // floor", "out to Pitmouth") picks the ways into it.
    let names_beyond = |way: &Way| {
        way.beyond
            .iter()
            .any(|name| clause.iter().any(|word| same_word(word, name)))
    };
    let named_beyond = ways.iter().any(names_beyond);
    let cues = fitting(clause, room, records, &ways);
    if cues.cues.is_empty() && !named_beyond {
        return None;
    }
    let fitting_all = |cues: &[Cue]| -> Vec<&Way> {
        ways.iter()
            .filter(|way| cues.iter().all(|cue| cue.fits(way)))
            .filter(|way| !named_beyond || names_beyond(way))
            .collect()
    };
    let mut fit = fitting_all(&cues.cues);
    if fit.is_empty() {
        let loosened: Vec<Cue> = cues.cues.iter().map(|cue| cue.loosened()).collect();
        fit = fitting_all(&loosened);
    }
    match fit.as_slice() {
        [one] => Some(Reading::Through(Box::new(one.to.clone()))),
        [] => {
            // A way down where nothing goes down, or may, is the engine's to
            // say; any other cue that fits nothing is left to the reader.
            let direction = cues.cues.iter().find_map(|cue| match cue {
                Cue::Direction(direction) => Some(*direction),
                _ => None,
            })?;
            let none_that_way = !cues.ways.iter().any(|way| Cue::Toward(direction).fits(way));
            none_that_way.then_some(Reading::Nowhere(direction))
        }
        several => Some(Reading::Which(
            several.iter().map(|way| way.to.clone()).collect(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::{Exit, Person, Place, Thing};
    use serde_json::json;

    /// The Marsh house in Pitmouth, the pit-head and the first floor below
    /// it, as the playtest found them: the kitchen with its ladder up to the
    /// loft and its door onto the cobbled lane, the loft with its ladder
    /// down, and the pit-head with its stair down onto the first floor and
    /// its way onto the square.
    fn pitmouth() -> Records {
        let place =
            |id: i64, name: &str, parent: Option<i64>, z: Option<i64>, kind: Option<&str>| {
                json!({"id": id, "name": name, "parent_location_id": parent,
                   "x": z.map(|_| 0), "y": z.map(|_| 0), "z": z,
                   "width": 6, "depth": 5, "kind": kind, "story_id": 1})
            };
        let edge = |id: i64, from: i64, to: i64, method: &str| {
            json!({"id": id, "location_id": from, "connected_location_id": to,
                   "travel_method": method, "distance": "adjacent", "barrier": "open"})
        };
        Records::from_json(&json!({
            "locations": [
                place(1, "The Marsh Kitchen", Some(2), Some(0), None),
                place(2, "The Marsh House", Some(3), None, Some("house")),
                place(3, "Pitmouth", None, None, None),
                place(11, "The Pit-Head", None, Some(0), None),
                place(12, "The First Floor", None, None, Some("warren")),
                place(13, "The Marsh Loft", Some(2), Some(1), None),
                place(14, "the miners square", Some(3), Some(0), Some("square")),
                place(20, "the cobbled lane", Some(3), Some(0), Some("street")),
                place(26, "the shelf room", Some(12), Some(0), Some("cave")),
            ],
            "location_connections": [
                edge(9, 1, 13, "climbing"),
                edge(10, 13, 1, "climbing"),
                edge(26, 11, 14, "walking"),
                edge(28, 1, 20, "walking"),
                edge(54, 11, 26, "taking stairs"),
                edge(53, 26, 11, "taking stairs"),
            ],
            "towns": [{"id": 1, "location_id": 3, "streets": 6, "square": true}],
            "floors": [{"id": 1, "location_id": 12, "rooms": 1, "down_location_id": null}],
        }))
    }

    fn room_at(records: &Records, here: i64) -> Room {
        let place = |row: &Row| Place {
            id: id(row),
            name: string(row, "name").to_string(),
        };
        let here_row = records.find("locations", here).unwrap();
        let exits = records
            .select("location_connections", |edge| {
                int(edge, "location_id") == Some(here)
            })
            .into_iter()
            .map(|edge| Exit {
                place: place(
                    records
                        .find("locations", int(edge, "connected_location_id").unwrap())
                        .unwrap(),
                ),
                barrier: "open".into(),
                edge: id(edge),
                key: None,
            })
            .collect();
        Room {
            here: Some(place(here_row)),
            exits,
            ..Room::default()
        }
    }

    fn read_in(here: i64, line: &str) -> Option<Reading> {
        let records = pitmouth();
        read(&records, &room_at(&records, here), line)
    }

    fn through(here: i64, line: &str) -> Option<String> {
        match read_in(here, line) {
            Some(Reading::Through(record)) => Some(record.label()),
            _ => None,
        }
    }

    #[test]
    fn a_ladder_down_is_the_way_down() {
        for line in [
            "go down the ladder",
            "climb down the ladder",
            "go downstairs",
            "go down",
            "Go down the ladder and then walk out into the town",
            "down",
        ] {
            assert_eq!(
                through(13, line).as_deref(),
                Some("The Marsh Kitchen"),
                "{line}"
            );
        }
    }

    #[test]
    fn the_stair_at_the_pit_head_goes_down_onto_the_floor() {
        for line in [
            "go down the stair",
            "go down the pit",
            "descend the stair",
            "go down",
            "take the stairs down",
        ] {
            assert_eq!(
                through(11, line).as_deref(),
                Some("the shelf room"),
                "{line}"
            );
        }
        assert_eq!(
            through(26, "go up the stair").as_deref(),
            Some("The Pit-Head")
        );
        assert_eq!(
            through(11, "go outside").as_deref(),
            Some("the miners square")
        );
    }

    #[test]
    fn the_door_to_the_street_is_the_way_out_of_the_house() {
        for line in [
            "open the door and walk out into the street",
            "walk out into the street",
            "go outside",
            "leave the house",
            "go out the door",
            "go out",
            "step outside",
            "go down the street",
        ] {
            assert_eq!(
                through(1, line).as_deref(),
                Some("the cobbled lane"),
                "{line}"
            );
        }
        // The town the door leads into, by its own name, once its streets
        // have names of their own.
        assert_eq!(
            through(1, "go to Pitmouth").as_deref(),
            Some("the cobbled lane")
        );
        assert_eq!(
            through(1, "climb the ladder").as_deref(),
            Some("The Marsh Loft")
        );
        assert_eq!(through(1, "go upstairs").as_deref(), Some("The Marsh Loft"));
    }

    #[test]
    fn a_way_down_where_there_is_none_is_said() {
        assert_eq!(
            read_in(1, "go downstairs"),
            Some(Reading::Nowhere(Direction::Down))
        );
        assert_eq!(
            read_in(13, "go up the ladder"),
            Some(Reading::Nowhere(Direction::Up))
        );
    }

    #[test]
    fn a_line_that_names_its_way_or_does_not_move_is_the_readers() {
        // By name: the reader reads names.
        assert_eq!(read_in(1, "go up to the loft"), None);
        assert_eq!(read_in(11, "go down to the shelf room"), None);
        // The floor the stair leads into is not one of the ways out by name:
        // its way down is.
        assert_eq!(
            through(11, "go down to the first floor").as_deref(),
            Some("the shelf room")
        );
        // Not a move at all.
        assert_eq!(read_in(1, "open the door"), None);
        assert_eq!(read_in(1, "look out of the window"), None);
        assert_eq!(read_in(1, "pick up the lamp and go outside"), None);
        assert_eq!(read_in(1, "tell my mother I am going down the pit"), None);
        // "Out of" a room only leaves it: the engine's leaving rule says.
        assert_eq!(read_in(1, "get out of here"), None);
        // No cue.
        assert_eq!(read_in(1, "go"), None);
        // A word the engine cannot place may name a way out it cannot see.
        assert_eq!(read_in(1, "go through the cellar door"), None);
        assert_eq!(read_in(1, "go out the back window"), None);
    }

    #[test]
    fn a_line_naming_a_person_or_a_thing_here_is_the_readers() {
        let records = pitmouth();
        let mut room = room_at(&records, 11);
        room.cast.push(Person {
            id: 3,
            fullname: "Old Hesk".into(),
            nickname: Some("Hesk".into()),
            called: Vec::new(),
        });
        room.lying.push(Thing::new(40, "miner's lamp", false));
        assert_eq!(read(&records, &room, "walk up to Hesk"), None);
        assert_eq!(read(&records, &room, "go down with the lamp"), None);
        assert_eq!(
            read(&records, &room, "go down the stair"),
            Some(Reading::Through(Box::new(Record::Place(Place {
                id: 26,
                name: "the shelf room".into()
            }))))
        );
    }

    #[test]
    fn several_ways_that_fit_are_each_offered() {
        let mut records = pitmouth();
        records.push(
            "location_connections",
            json!({"id": 29, "location_id": 1, "connected_location_id": 14,
                   "travel_method": "walking", "distance": "adjacent", "barrier": "open"})
            .as_object()
            .unwrap()
            .clone(),
        );
        let room = room_at(&records, 1);
        let place = |id: i64, name: &str| {
            Record::Place(Place {
                id,
                name: name.into(),
            })
        };
        assert_eq!(
            read(&records, &room, "go outside"),
            Some(Reading::Which(vec![
                place(20, "the cobbled lane"),
                place(14, "the miners square")
            ]))
        );
        // The ladder is still the one way up.
        assert_eq!(
            read(&records, &room, "climb the ladder"),
            Some(Reading::Through(Box::new(place(13, "The Marsh Loft"))))
        );
    }

    /// A farm loft with a stair down to the kitchen and its window climbed
    /// down to the yard, as A Window Over the Yard has it.
    #[test]
    fn a_stair_and_a_ladder_down_are_told_apart() {
        let place = |id: i64, name: &str, z: i64| {
            json!({"id": id, "name": name, "parent_location_id": 2, "x": 0, "y": 0, "z": z,
                   "width": 6, "depth": 6, "story_id": 1})
        };
        let edge = |id: i64, from: i64, to: i64, method: &str| {
            json!({"id": id, "location_id": from, "connected_location_id": to,
                   "travel_method": method, "distance": "adjacent", "barrier": "open"})
        };
        let records = Records::from_json(&json!({
            "locations": [
                {"id": 2, "name": "Halloway Farm", "width": 12, "depth": 12, "story_id": 1},
                place(3, "The Loft", 1),
                place(4, "The Kitchen", 0),
                place(5, "The Yard", 0),
            ],
            "location_connections": [
                edge(5, 4, 3, "taking stairs"),
                edge(6, 3, 4, "taking stairs"),
                edge(7, 5, 3, "climbing"),
                edge(8, 3, 5, "climbing"),
            ],
        }));
        let loft = room_at(&records, 3);
        let walked = |line: &str| match read(&records, &loft, line) {
            Some(Reading::Through(record)) => Some(record.label()),
            _ => None,
        };
        assert_eq!(walked("go down the stairs").as_deref(), Some("The Kitchen"));
        assert_eq!(walked("climb down the ladder").as_deref(), Some("The Yard"));
        assert!(matches!(
            read(&records, &loft, "go down"),
            Some(Reading::Which(both)) if both.len() == 2
        ));
        // A loft reached only by a ladder is still "down the stairs" from it.
        assert_eq!(
            through(13, "go down the stairs").as_deref(),
            Some("The Marsh Kitchen")
        );
    }

    /// Two places nobody laid out, joined by a stair: neither has a storey
    /// nor a floor, so which way the stair goes is not on the records.
    #[test]
    fn a_stair_whose_way_is_not_known_is_still_the_way_down() {
        let place = |id: i64, name: &str| json!({"id": id, "name": name, "story_id": 1});
        let edge = |id: i64, from: i64, to: i64, method: &str| {
            json!({"id": id, "location_id": from, "connected_location_id": to,
                   "travel_method": method, "distance": "adjacent", "barrier": "open"})
        };
        let records = Records::from_json(&json!({
            "locations": [
                place(1, "Location 1"),
                place(2, "The Sunken Stair"),
                place(3, "The Gallery"),
            ],
            "location_connections": [
                edge(5, 1, 2, "taking stairs"),
                edge(6, 1, 3, "walking"),
                edge(7, 3, 1, "walking"),
            ],
        }));
        let room = room_at(&records, 1);
        let walked = |line: &str| match read(&records, &room, line) {
            Some(Reading::Through(record)) => Some(record.label()),
            _ => None,
        };
        for line in [
            "take the stairs down",
            "go down",
            "go up the stairs",
            "go downstairs",
        ] {
            assert_eq!(walked(line).as_deref(), Some("The Sunken Stair"), "{line}");
        }
        // A door that is walked through goes neither up nor down, and with
        // no stair nobody can say there is a way down to be had.
        let gallery = room_at(&records, 3);
        assert_eq!(
            read(&records, &gallery, "go down"),
            Some(Reading::Nowhere(Direction::Down))
        );
        // Where one stair's way is known, the way down is that one.
        assert_eq!(through(11, "go down").as_deref(), Some("the shelf room"));
    }

    fn attempt(kind: &str, item: Option<&str>, connection: Option<&str>) -> Choice {
        Choice {
            kind: kind.into(),
            item: item.map(|name| Thing::new(94, name, false)),
            recipient: None,
            connection: connection.map(|name| Exit {
                place: Place {
                    id: 20,
                    name: name.into(),
                },
                barrier: "jammed".into(),
                edge: 28,
                key: None,
            }),
            tool: None,
        }
    }

    #[test]
    fn an_attempt_is_played_only_on_a_line_that_names_what_it_acts_on() {
        let crock = attempt("open", Some("crock of oats"), None);
        assert!(!names_attempt(
            &crock,
            "open the door and walk out into the street"
        ));
        assert!(!names_attempt(&crock, "open the door"));
        assert!(names_attempt(&crock, "open the crock"));
        assert!(names_attempt(&crock, "lift the lid off the oats"));
        let door = attempt("force", None, Some("the cobbled lane"));
        assert!(names_attempt(&door, "force the door"));
        assert!(names_attempt(
            &door,
            "shoulder the way to the cobbled lane open"
        ));
        assert!(!names_attempt(&door, "force the crock"));
    }

    #[test]
    fn out_of_doors_already_nothing_is_outside() {
        let records = pitmouth();
        let room = room_at(&records, 14);
        assert_eq!(read(&records, &room, "go outside"), None);
        assert_eq!(
            read(&records, &room, "leave the house"),
            None,
            "no house stands around a square"
        );
    }
}
