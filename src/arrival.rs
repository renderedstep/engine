//! `Scene::Generator`'s arrival request: the moment a player walks into a
//! place, as the prompt the arrival writer is sent. It builds the request and
//! sends nothing.

use crate::data;
use crate::moment::{killed_by, one_toll};
use crate::playthrough::Game;
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::revisit::Since;
use crate::schemas;
use crate::volition;
use serde_json::{json, Value};

/// How many minutes a doorway takes, by its distance
/// (`LocationConnection::DISTANCES`).
pub const DISTANCES: [(&str, i64); 5] = [
    ("adjacent", 1),
    ("a short walk", 5),
    ("across the district", 20),
    ("a long journey", 120),
    ("days away", 2880),
];

/// And by how it is covered, as a factor on walking
/// (`LocationConnection::TRAVEL_METHODS`).
pub const TRAVEL_METHODS: [(&str, f64); 7] = [
    ("walking", 1.0),
    ("taking stairs", 1.5),
    ("climbing", 3.0),
    ("crawling", 4.0),
    ("swimming", 2.5),
    ("rowing", 0.8),
    ("riding", 0.4),
];

/// `LocationConnection.travel_minutes`.
pub fn travel_minutes(distance: &str, method: &str) -> Option<f64> {
    let base = DISTANCES.iter().find(|(key, _)| *key == distance)?.1;
    let factor = TRAVEL_METHODS.iter().find(|(key, _)| *key == method)?.1;
    Some(base as f64 * factor)
}

/// Universe fields as a prompt reads them (`Universe#prompt_details`), for
/// one audience's list of fields.
pub fn prompt_details(records: &Records, universe: &Row, fields: &[&str]) -> String {
    let races: Vec<&Row> = records.select("races", |race| {
        int(race, "universe_id") == Some(id(universe))
    });
    let lines: Vec<String> = fields
        .iter()
        .map(|field| match *field {
            "races" => format!(
                "races:\n{}",
                races
                    .iter()
                    .map(|race| format!(
                        "{} -- {}",
                        string(race, "name"),
                        string(race, "description")
                    ))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            "race_names" => format!(
                "races: {}",
                races
                    .iter()
                    .map(|race| string(race, "name"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            other => format!("{other}: {}", string(universe, other)),
        })
        .collect();
    lines.join("\n") + "\n"
}

/// Rails' `distance_of_time_in_words` for a span of seconds, as the arrival
/// writer calls it: the span taken as a time after the epoch, in UTC.
pub fn distance_of_time_in_words(seconds: f64) -> String {
    let minutes = (seconds.abs() / 60.0).round() as i64;
    match minutes {
        0 => "less than a minute".into(),
        1 => "1 minute".into(),
        2..=44 => format!("{minutes} minutes"),
        45..=89 => "about 1 hour".into(),
        90..=1439 => format!("about {} hours", (minutes as f64 / 60.0).round() as i64),
        1440..=2519 => "1 day".into(),
        2520..=43199 => format!("{} days", (minutes as f64 / 1440.0).round() as i64),
        43200..=86399 => format!(
            "about {} month{}",
            (minutes as f64 / 43200.0).round() as i64,
            {
                if (minutes as f64 / 43200.0).round() as i64 == 1 {
                    ""
                } else {
                    "s"
                }
            }
        ),
        86400..=525599 => format!("{} months", (minutes as f64 / 43200.0).round() as i64),
        _ => years_in_words(seconds, minutes),
    }
}

/// `MINUTES_IN_YEAR`, `MINUTES_IN_QUARTER_YEAR` and
/// `MINUTES_IN_THREE_QUARTERS_YEAR` of Rails' date helper.
const MINUTES_IN_YEAR: i64 = 525_600;
const MINUTES_IN_QUARTER_YEAR: i64 = 131_400;
const MINUTES_IN_THREE_QUARTERS_YEAR: i64 = 394_200;

/// The year and month of a moment, as whole seconds since the epoch in UTC.
fn year_and_month(seconds: i64) -> (i64, i64) {
    let days = seconds.div_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month)
}

/// The branch of `distance_of_time_in_words` past a year: whole years,
/// counted once the leap days between the two moments are taken off.
fn years_in_words(seconds: f64, minutes: i64) -> String {
    let (from, to) = if seconds < 0.0 {
        (seconds.floor() as i64, 0)
    } else {
        (0, seconds.floor() as i64)
    };
    let (mut from_year, from_month) = year_and_month(from);
    if from_month >= 3 {
        from_year += 1;
    }
    let (mut to_year, to_month) = year_and_month(to);
    if to_month < 3 {
        to_year -= 1;
    }
    let leaps = |year: i64| year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let leap_years = if from_year > to_year {
        0
    } else {
        leaps(to_year) - leaps(from_year - 1)
    };
    let offset = minutes - leap_years * 1440;
    let remainder = offset.rem_euclid(MINUTES_IN_YEAR);
    let years = offset.div_euclid(MINUTES_IN_YEAR);
    let (words, count) = if remainder < MINUTES_IN_QUARTER_YEAR {
        ("about", years)
    } else if remainder < MINUTES_IN_THREE_QUARTERS_YEAR {
        ("over", years)
    } else {
        ("almost", years + 1)
    };
    format!("{words} {count} year{}", if count == 1 { "" } else { "s" })
}

/// The arrival being written: which room, from which scene, in which game.
pub struct Arrival<'a> {
    pub records: &'a Records,
    pub location: &'a Row,
    pub previous_scene: Option<&'a Row>,
    /// None for an arrival no game is standing in, such as a story's opening.
    pub game: Option<Game<'a>>,
    pub opening: bool,
    /// The volitions the people here wrote as the party came in, by id: the
    /// reactions this arrival tells. Empty for an arrival nobody reacted to.
    pub reactions: &'a [i64],
    /// What has changed in the room since this game last left it, as the
    /// move found it before anybody there reacted ([`crate::revisit`]).
    /// None where the game kept no record of leaving it.
    pub since: Option<&'a Since>,
}

impl<'a> Arrival<'a> {
    fn story(&self) -> &'a Row {
        self.records
            .find("stories", int(self.location, "story_id").unwrap())
            .expect("the room's story")
    }

    fn story_protagonist(&self) -> Option<&'a Row> {
        let story = int(self.location, "story_id");
        self.records.first("characters", |row| {
            int(row, "story_id") == story && flag(row, "is_protagonist")
        })
    }

    fn origin(&self) -> Option<&'a Row> {
        match self.game {
            Some(game) => game.current_location(),
            None => self
                .previous_scene
                .and_then(|scene| int(scene, "location_id"))
                .and_then(|id| self.records.find("locations", id)),
        }
    }

    /// `#story_timestamp`: when the player arrives.
    pub fn story_timestamp(&self) -> f64 {
        let story = self.story();
        if self.opening {
            return int(story, "start_time").unwrap() as f64;
        }
        let Some(previous) = self.previous_scene else {
            return crate::playthrough::story_clock(self.records, story).unwrap() as f64;
        };
        let origin = self.origin().map(id);
        let edge = self.records.first("location_connections", |edge| {
            int(edge, "location_id") == origin
                && int(edge, "connected_location_id") == Some(id(self.location))
        });
        let adjacent = DISTANCES[0].1 as f64;
        let minutes = edge
            .and_then(|edge| {
                travel_minutes(string(edge, "distance"), string(edge, "travel_method"))
            })
            .unwrap_or(adjacent);
        int(previous, "story_timestamp").unwrap() as f64 + minutes * 60.0
    }

    /// `#characters_present`: the cast the arrival introduces.
    pub fn characters_present(&self) -> Vec<&'a Row> {
        if let Some(game) = self.game {
            return game.cast_on_arrival(self.location);
        }
        let story = int(self.location, "story_id");
        let mut present: Vec<&'a Row> = Vec::new();
        let mut add = |row: &'a Row| {
            if !present.iter().any(|seen| id(seen) == id(row)) {
                present.push(row);
            }
        };
        if let Some(protagonist) = self.story_protagonist() {
            add(protagonist);
        }
        for row in self.records.select("characters", |row| {
            int(row, "story_id") == story && flag(row, "is_companion")
        }) {
            add(row);
        }
        for row in self.records.select("characters", |row| {
            int(row, "location_id") == Some(id(self.location))
        }) {
            add(row);
        }
        present
    }

    fn cast_list(&self, cast: &[&Row]) -> String {
        let protagonist = self.story_protagonist().map(id);
        let lines: Vec<String> = cast
            .iter()
            .map(|character| {
                let race = int(character, "race_id")
                    .and_then(|race| self.records.find("races", race))
                    .map(|race| string(race, "name"))
                    .unwrap_or("");
                let line = format!(
                    "{} ({}), {race}",
                    string(character, "fullname"),
                    string(character, "nickname")
                );
                if Some(id(character)) == protagonist {
                    format!("{line} -- the player, the one arriving")
                } else {
                    line
                }
            })
            .collect();
        if !lines.is_empty() {
            return lines.join("\n");
        }
        if self.game.is_some() {
            "Nobody is alive here.".into()
        } else {
            "Nobody but the player.".into()
        }
    }

    fn exit_names(&self) -> String {
        let here = Some(id(self.location));
        let names: Vec<String> = self
            .records
            .select("location_connections", |edge| {
                int(edge, "location_id") == here
            })
            .iter()
            .map(|edge| {
                crate::town::way_out_name(
                    self.records,
                    self.location,
                    self.records
                        .find("locations", int(edge, "connected_location_id").unwrap())
                        .unwrap(),
                )
            })
            .collect();
        if names.is_empty() {
            "None written yet.".into()
        } else {
            names.join(", ")
        }
    }

    fn lead_in(&self) -> String {
        let Some(previous) = self.previous_scene else {
            return "Nothing. This is where the story opens.".into();
        };
        let coming_from = match self.origin() {
            Some(from) if id(from) != id(self.location) => {
                format!("The player has come from {}. ", string(from, "name"))
            }
            _ => String::new(),
        };
        let summary = crate::text::presence(crate::records::text(previous, "summary"))
            .unwrap_or_else(|| string(previous, "description"));
        format!("{coming_from}{summary}")
    }

    /// When this game last stood here: the story time of the latest scene
    /// in its own chain that was set in this room. The room's
    /// `last_protagonist_visit` is written by every game played in the
    /// world, so it cannot say whether this one has been here.
    fn last_visit(&self) -> Option<i64> {
        let here = Some(id(self.location));
        let mut scene = self.previous_scene;
        while let Some(current) = scene {
            if int(current, "location_id") == here {
                if let Some(at) = int(current, "story_timestamp") {
                    return Some(at);
                }
            }
            scene = int(current, "previous_scene_id")
                .and_then(|previous| self.records.find("scenes", previous));
        }
        None
    }

    /// A return the game kept a record of leaving is told what changed
    /// ([`Arrival::since_last_here`]) and that nothing else did; a return it
    /// kept none of is told to claim no change at all.
    fn arrival_instructions(&self, at: f64) -> String {
        let Some(visit) = self.last_visit() else {
            return data::scene_generator("arrival_first").to_string();
        };
        let key = if self.since.is_some() {
            "arrival_returning"
        } else {
            "arrival_returning_unrecorded"
        };
        data::scene_generator(key)
            .replace("%{elapsed}", &distance_of_time_in_words(at - visit as f64))
    }

    /// "Since You Were Last Here": what the move found changed, one engine
    /// fact a line, or that nothing the player saw has; none on a first
    /// visit, or where the game kept no record of leaving.
    ///
    /// The move compared the room as it stood when the party came in, before
    /// anybody left behind acted, so somebody who walks in after the party
    /// was not here yet. Whatever it found of each of `walked_in` is left
    /// out: their coming in is told under "After You Come In", and only
    /// there.
    fn since_last_here(&self, walked_in: &[i64]) -> Option<String> {
        let since = self.since.filter(|_| self.last_visit().is_some())?;
        if self.game.is_some_and(|g| g.perception().is_some()) {
            let lines: Vec<_> = since
                .changes
                .iter()
                .filter(|c| !(c.subject.0 == "characters" && walked_in.contains(&c.subject.1)))
                .map(|c| c.fact.as_str())
                .collect();
            return (!lines.is_empty()).then(|| lines.join("\n"));
        }
        let changes: Vec<&crate::revisit::Change> = since
            .changes
            .iter()
            .filter(|change| {
                !(change.subject.0 == "characters" && walked_in.contains(&change.subject.1))
            })
            .collect();
        let compared = "The game kept what the player saw here when they last left, and compared\n\
                        it with what is here now.";
        Some(if changes.is_empty() {
            format!("{compared} Nothing the player saw has changed.")
        } else {
            format!(
                "{compared} These are the only changes. Narrate them as\n\
                 what the player notices on coming back, in the order given.\n{}",
                changes
                    .iter()
                    .map(|change| format!("- {}", change.fact))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        })
    }

    /// `Scene::ArrivalContext#facts`: what the records say on the way in.
    pub fn facts(&self) -> Option<Vec<String>> {
        self.facts_before(&[])
    }

    /// [`Arrival::facts`] as the party finds the room on coming in, before
    /// any of `walked_in` comes in after it: none of them is among the
    /// people here.
    fn facts_before(&self, walked_in: &[i64]) -> Option<Vec<String>> {
        let game = self.game?;
        if let Some(view) = game.view_in(self.location) {
            let mut parts = vec![view.narrator_words()];
            if let Some(condition) = game.protagonist().and_then(|p| game.vitals_for(p)) {
                parts.push(format!("You are {}.", condition.in_words()));
            }
            for who in game
                .characters_located_in(self.location)
                .into_iter()
                .filter(|p| view.sees(crate::perception::state::Kind::Person, id(p)))
            {
                if let Some(c) = game.vitals_for(who).filter(|c| !c.unhurt()) {
                    parts.push(format!("{} is {}.", string(who, "fullname"), c.in_words()));
                }
            }
            let names: Vec<_> = game
                .carried()
                .into_iter()
                .map(|i| string(i, "name"))
                .collect();
            parts.push(format!(
                "You are carrying: {}.",
                if names.is_empty() {
                    "nothing".into()
                } else {
                    names.join(", ")
                }
            ));
            parts.extend(
                game.own("playthrough_tolls")
                    .into_iter()
                    .filter(|r| int(r, "scene_id").is_none())
                    .filter_map(|r| {
                        game.perceived_fact("playthrough_tolls", id(r))
                            .map(str::to_string)
                    }),
            );
            return Some(parts);
        }
        let mut parts = Vec::new();
        let player = game.protagonist();
        if let Some(condition) = player.and_then(|who| game.vitals_for(who)) {
            parts.push(format!("You are {}.", condition.in_words()));
        }
        let names = |people: &[&Row]| {
            people
                .iter()
                .map(|who| string(who, "fullname"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let others: Vec<&Row> = game
            .cast_on_arrival(self.location)
            .into_iter()
            .filter(|who| Some(id(who)) != player.map(id))
            .filter(|who| !walked_in.contains(&id(who)))
            .collect();
        parts.push(if others.is_empty() {
            "Nobody else is alive here.".into()
        } else {
            format!("Also here: {}. Nobody else is alive here.", names(&others))
        });
        for person in &others {
            if let Some(condition) = game.vitals_for(person).filter(|c| !c.unhurt()) {
                parts.push(format!(
                    "{} is {}.",
                    string(person, "fullname"),
                    condition.in_words()
                ));
            }
        }
        let dead: Vec<&Row> = game
            .characters_located_in(self.location)
            .into_iter()
            .filter(|who| game.vitals_for(who).is_some_and(|c| c.dead()))
            .collect();
        if !dead.is_empty() {
            // Who killed each, where a blow did: the room may still be
            // described as if they stood in it, and nothing else on the way
            // in says how they came to lie there.
            let now = Some(self.story_timestamp() as i64);
            let killed: Vec<Option<String>> = dead
                .iter()
                .map(|body| killed_by(&game, body, now))
                .collect();
            let told = if killed.iter().all(Option::is_none) {
                names(&dead)
            } else {
                dead.iter()
                    .zip(&killed)
                    .map(|(body, clause)| match clause {
                        Some(clause) => format!("{}, {clause}", string(body, "fullname")),
                        None => string(body, "fullname").to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            parts.push(format!("Dead here: {told}. They cannot speak or act."));
        }
        let items = |items: Vec<&Row>| {
            let names: Vec<&str> = items.iter().map(|item| string(item, "name")).collect();
            if names.is_empty() {
                "nothing".to_string()
            } else {
                names.join(", ")
            }
        };
        // A fixed piece is not a thing lying here: it is told on a line of its
        // own, as the narrator is told it, only when the room has one.
        let (fixed, loose): (Vec<&Row>, Vec<&Row>) = game
            .items_noticed_in(Some(self.location))
            .into_iter()
            .partition(|item| text(item, "tier") == Some(crate::kit::FIXTURE));
        if !fixed.is_empty() {
            let attached = crate::facts::attached(&fixed, &game.parts_in(Some(self.location)));
            parts.push(format!("Fixed here, and not takeable: {}.", items(fixed)));
            parts.extend(attached);
        }
        parts.push(format!("Lying here: {}.", items(loose)));
        parts.push(format!("You are carrying: {}.", items(game.carried())));
        for toll in game
            .own("playthrough_tolls")
            .into_iter()
            .filter(|toll| int(toll, "scene_id").is_none())
        {
            parts.push(one_toll(&game, toll));
        }
        Some(parts)
    }

    /// What the people here did as the party came in, in id order: the fact
    /// of each reaction that went through. Silence wrote no row, and a
    /// reaction that stayed put or could not be taken tells nothing.
    pub fn reacted(&self) -> Vec<String> {
        if let Some(game) = self.game.filter(|g| g.perception().is_some()) {
            return self
                .reactions
                .iter()
                .filter_map(|id| {
                    game.perceived_fact("playthrough_volitions", *id)
                        .map(str::to_string)
                })
                .collect();
        }
        let mut rows: Vec<&Row> = self
            .reactions
            .iter()
            .filter_map(|reaction| self.records.find("playthrough_volitions", *reaction))
            .filter(|row| crate::records::text(row, "status") == Some("applied"))
            .collect();
        rows.sort_by_key(|row| id(row));
        rows.iter()
            .map(|row| string(row, "fact").to_string())
            .collect()
    }

    /// Who walked in after the party, or was heard, in id order: of
    /// `settled`, what the people it left behind did on the same line (by
    /// id), the fact of each walk into this room and of each shout heard in
    /// it ([`volition::heard`]). Anything else they did happened out of the
    /// player's sight and hearing, and is not told.
    pub fn after(&self, settled: &[i64]) -> Vec<String> {
        if let Some(game) = self.game.filter(|g| g.perception().is_some()) {
            return settled
                .iter()
                .filter_map(|id| {
                    game.perceived_fact("playthrough_volitions", *id)
                        .map(str::to_string)
                })
                .collect();
        }
        let heard = |row: &Row| {
            self.game
                .as_ref()
                .is_some_and(|game| volition::heard(game, row, id(self.location)))
        };
        let mut rows: Vec<&Row> = self
            .applied(settled)
            .into_iter()
            .filter(|row| self.walks_in(row) || heard(row))
            .collect();
        rows.sort_by_key(|row| id(row));
        rows.iter()
            .map(|row| string(row, "fact").to_string())
            .collect()
    }

    /// The acts of `settled` that went through.
    fn applied(&self, settled: &[i64]) -> Vec<&'a Row> {
        settled
            .iter()
            .filter_map(|act| self.records.find("playthrough_volitions", *act))
            .filter(|row| text(row, "status") == Some("applied"))
            .collect()
    }

    /// Whether an act is a walk into this room.
    fn walks_in(&self, act: &Row) -> bool {
        text(act, "chosen") == Some(format!("move:{}", id(self.location)).as_str())
    }

    /// Who of `settled` walked into this room after the party, by character
    /// id: told coming in under "After You Come In", so not among the people
    /// already here, nor among what changed since the player was last here.
    fn walked_in(&self, settled: &[i64]) -> Vec<i64> {
        self.applied(settled)
            .into_iter()
            .filter(|row| self.walks_in(row))
            .filter_map(|row| int(row, "character_id"))
            .collect()
    }

    /// `#arrival_prompt`.
    pub fn prompt(&self) -> String {
        self.prompt_after(&[])
    }

    /// [`Arrival::prompt`], telling after the arrival whoever of `settled`
    /// walked in after the party ([`Arrival::after`]). With nobody, it is
    /// [`Arrival::prompt`] word for word.
    ///
    /// Each walk-in is told once, coming in after the party: the people
    /// here, the records on the way in and what changed since the player
    /// was last here all stand as the party found the room, before anybody
    /// came in behind it.
    pub fn prompt_after(&self, settled: &[i64]) -> String {
        if self.game.is_some_and(|g| g.perception().is_some()) {
            return self.perceived_prompt(settled);
        }
        let story = self.story();
        let universe = self
            .records
            .find("universes", int(story, "universe_id").unwrap())
            .expect("the story's universe");
        let at = self.story_timestamp();
        let walked_in = self.walked_in(settled);
        let present: Vec<&Row> = self
            .characters_present()
            .into_iter()
            .filter(|who| !walked_in.contains(&id(who)))
            .collect();
        let cast = self.cast_list(&present);
        let after = self.after(settled);
        // Who is here stands as listed, unless the block after the records
        // tells somebody walking in after the party or calling from the next
        // room: that block is the one exception, said only where it is sent.
        let exception = if after.is_empty() {
            ""
        } else {
            ". The one exception\n  \
             is \"After You Come In\" below: tell each line of it as it says"
        };
        let mut prompt = format!(
            "## Universe Details\n{}\n## Story Details\ntitle: {}\ngenre: {}\nsummary: {}\n\n\
             ## The Place\nname: {}\ndescription: {}\nlore: {}\nways out: {}\n\n\
             ## Who Is Here\n{}\n\n## Just Before This\n{}\n\n## Instructions\n{}\n\
             - Address the player as \"you\", in the present tense\n\
             - One paragraph. Do not re-describe the place item by item -- the\n  \
             description above is already what is here, and your job is the moment\n  \
             of coming into it\n\
             - Anyone listed above is here; write them as already present, not as\n  \
             arriving. Do not add a person who is not on that list{exception}\n\
             - Do not name a way out that is not on the list above\n\
             - Respect the stated length of each field\n",
            prompt_details(self.records, universe, &["physics", "technology"]),
            string(story, "title"),
            string(story, "genre"),
            string(story, "summary"),
            string(self.location, "name"),
            string(self.location, "description"),
            string(self.location, "lore"),
            self.exit_names(),
            cast,
            self.lead_in(),
            self.arrival_instructions(at),
        );
        if let Some(facts) = self.facts_before(&walked_in) {
            prompt.push_str(&format!(
                "\n## Current State On Arrival\n\
                 The place description is the world's original account. These current records\n\
                 take precedence over its claims about people, items and wounds. Narrate the\n\
                 recorded crossing result as part of this arrival.\n{}\n",
                facts.join("\n")
            ));
        }
        if let Some(since) = self.since_last_here(&walked_in) {
            prompt.push_str(&format!("\n## Since You Were Last Here\n{since}\n"));
        }
        let reacted = self.reacted();
        if !reacted.is_empty() {
            prompt.push_str(&format!(
                "\n## As You Come In\n\
                 These people reacted to your arrival, recorded by the game. Narrate each as \
                 part of this arrival, in the order given. Anyone below who walked out is seen \
                 leaving as you come in; add nobody else. Nothing anyone says changes what is \
                 recorded above.\n{}\n",
                reacted.join("\n")
            ));
        }
        if !after.is_empty() {
            prompt.push_str(&format!(
                "\n## After You Come In\n\
                 Recorded by the game. Narrate each after your arrival, in the order given, \
                 and name each in the summary too: \
                 whoever walked in comes in after you.\n{}\n",
                after.join("\n")
            ));
        }
        // What the player calls each person the request names, right after
        // the people here, as the narrator's moment says it.
        let player = self
            .game
            .and_then(|game| game.protagonist())
            .or_else(|| self.story_protagonist())
            .map(id);
        let story = int(self.location, "story_id").expect("the room's story");
        if let Some(called) = crate::moment::called_for(self.records, story, player, &prompt) {
            let who = format!("## Who Is Here\n{cast}\n\n");
            prompt = prompt.replacen(&who, &format!("## Who Is Here\n{cast}\n\n{called}\n\n"), 1);
        }
        prompt
    }

    fn perceived_prompt(&self, settled: &[i64]) -> String {
        let story = self.story();
        let universe = self
            .records
            .find("universes", int(story, "universe_id").expect("universe"))
            .expect("universe row");
        let mut prompt = format!("## Universe Details\n{}\n## Story Details\ntitle: {}\ngenre: {}\nsummary: {}\n\n## Current View\n{}\n\n## Instructions\n{}\n- Address the player as \"you\", in the present tense\n- One paragraph. Tell the moment of arriving from the recorded current view.\n- Respect the stated length of each field\n",
            prompt_details(self.records,universe,&["physics","technology"]),string(story,"title"),string(story,"genre"),string(story,"summary"),
            self.facts().unwrap_or_default().join("\n"),crate::perception::view::INSTRUCTION);
        if let Some(changes) = self.since_last_here(&self.walked_in(settled)) {
            prompt.push_str(&format!("\n## Since You Were Last Here\n{changes}\n"));
        }
        let events: Vec<_> = self
            .reacted()
            .into_iter()
            .chain(self.after(settled))
            .collect();
        if !events.is_empty() {
            prompt.push_str(&format!("\n## As You Come In\n{}\n", events.join("\n")));
        }
        prompt
    }

    /// The request as a kept set stores it: `{system, user, schema, history}`.
    pub fn request(&self) -> Value {
        self.request_after(&[])
    }

    /// [`Arrival::request`] with [`Arrival::prompt_after`] as its prompt.
    pub fn request_after(&self, settled: &[i64]) -> Value {
        json!({
            "system": data::scene_generator("system_prompt"),
            "user": self.prompt_after(settled),
            "schema": schemas::scene(),
            "history": [],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{distance_of_time_in_words, Arrival};
    use crate::records::Records;
    use serde_json::json;

    /// This game's last visit is read off its own scenes, whatever another
    /// game stamped on the room.
    #[test]
    fn a_visit_is_the_latest_scene_of_this_game_set_in_the_room() {
        let records = Records::from_json(&json!({
            "locations": [
                {"id": 1, "last_protagonist_visit": 900},
                {"id": 2, "last_protagonist_visit": 950}
            ],
            "scenes": [
                {"id": 10, "location_id": 1, "story_timestamp": 100, "previous_scene_id": null},
                {"id": 11, "location_id": 2, "story_timestamp": 160, "previous_scene_id": 10},
                {"id": 12, "location_id": 1, "story_timestamp": 220, "previous_scene_id": 11},
                {"id": 13, "location_id": 3, "story_timestamp": 280, "previous_scene_id": 12}
            ]
        }));
        let arrival = |room: usize, from: usize| Arrival {
            records: &records,
            location: &records.table("locations")[room],
            previous_scene: Some(&records.table("scenes")[from]),
            game: None,
            opening: false,
            reactions: &[],
            since: None,
        };
        assert_eq!(arrival(0, 3).last_visit(), Some(220));
        assert_eq!(arrival(1, 3).last_visit(), Some(160));
        assert_eq!(arrival(1, 0).last_visit(), None);
    }

    /// What Rails' helper says for the same spans, handed seconds, in UTC.
    #[test]
    fn words_a_span_of_years_as_rails_does() {
        for (seconds, words) in [
            (31_536_000_i64, "about 1 year"),
            (31_536_001, "about 1 year"),
            (36_000_000, "about 1 year"),
            (42_000_000, "over 1 year"),
            (60_000_000, "almost 2 years"),
            (157_939_200, "about 5 years"),
            (94_608_000, "almost 3 years"),
            (316_224_000, "about 10 years"),
            (2_160_000_000, "over 68 years"),
        ] {
            assert_eq!(
                distance_of_time_in_words(seconds as f64),
                words,
                "{seconds}"
            );
        }
    }
}
