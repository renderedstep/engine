//! `Playthrough::Moment`: what the prompts are told about the moment the
//! player is standing in, built out of the records and nothing else.

use crate::arrival::distance_of_time_in_words;
use crate::ledger;
use crate::memory::{self, CONCLUSIONS};
use crate::plan::Plan;
use crate::playthrough::{got_clear, Game};
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::room::{REMOVE, WEAR};
use crate::text::{is_blank, is_ruby_space, presence, ruby_strip, truncate};
use crate::volition;

/// How many characters of what a character already concluded a prompt may
/// carry.
pub const CONCLUSIONS_BUDGET: usize = 400;

/// And of their attributed recollections.
pub const MEMORIES_BUDGET: usize = 1_200;

/// The rows' sentences that fit the budget, in the order they were ranked,
/// then read back in id order.
fn under_memory_budget(
    rows: &[&Row],
    mut budget: usize,
    sentence: impl Fn(&Row) -> String,
) -> Vec<String> {
    let mut kept: Vec<(i64, String)> = Vec::new();
    for row in rows {
        let text = sentence(row);
        let length = text.chars().count();
        if is_blank(&text) || length > budget {
            continue;
        }
        budget -= length;
        kept.push((id(row), text));
    }
    kept.sort_by_key(|(id, _)| *id);
    kept.into_iter().map(|(_, text)| text).collect()
}

/// `#conclusions`: what this character decided, on the exchanges the chat no
/// longer replays.
pub fn conclusions(
    game: &Game,
    character: &Row,
    replayed: i64,
    query: Option<&str>,
) -> Vec<String> {
    let rows = memory::recall(game, character, query, replayed, CONCLUSIONS);
    under_memory_budget(&rows, CONCLUSIONS_BUDGET, memory::resolution)
}

/// `#recollections`: the same exchanges, attributed.
pub fn recollections(
    game: &Game,
    character: &Row,
    replayed: i64,
    query: Option<&str>,
) -> Vec<String> {
    let rows = memory::recall(game, character, query, replayed, CONCLUSIONS);
    under_memory_budget(&rows, MEMORIES_BUDGET, |row| {
        memory::recollection(game, row)
    })
}

/// How much of the player's history the narrator is given, in characters,
/// and over how many scenes (`Playthrough::RECAP_BUDGET`, `RECAP_SCENES`).
pub const RECAP_BUDGET: usize = 600;
pub const RECAP_SCENES: usize = 12;

/// Which way the one item a turn moved went (`Moment::Handled`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Taken,
    Dropped,
    Worn,
    Removed,
}

impl Direction {
    pub fn name(self) -> &'static str {
        match self {
            Direction::Taken => "taken",
            Direction::Dropped => "dropped",
            Direction::Worn => "worn",
            Direction::Removed => "removed",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Direction::Taken => "picked up just now, on this turn",
            Direction::Dropped => "put down just now, on this turn",
            Direction::Worn => "put on just now, on this turn",
            Direction::Removed => "taken off just now, on this turn",
        }
    }
}

/// The item a turn moved, marked where it now stands.
#[derive(Clone, Copy, Debug)]
pub struct Handled {
    pub item: i64,
    pub direction: Direction,
}

/// One moment of one game.
pub struct Moment<'a> {
    pub game: Game<'a>,
    pub handled: Option<Handled>,
    /// The `quest_outcomes` row this game has just reached, on the one pass
    /// that tells the story's ending.
    pub ending: Option<&'a Row>,
}

/// What heads the people's looks on a look turn, one person a line under
/// it, each in the world's own words (`characters.appearance`).
pub const LOOKS: &str = "How each of them looks:";

/// `Moment#one_toll`: one toll, and the facts about it a paragraph must not
/// contradict.
pub fn one_toll(game: &Game, toll: &Row) -> String {
    let place = game.where_it_was(toll);
    let who = string(
        game.character(int(toll, "character_id").unwrap()),
        "fullname",
    );
    if got_clear(toll) {
        return format!("{who} got clear of {place} and lost nothing.");
    }
    let damage = int(toll, "damage").unwrap();
    let fate = if int(toll, "hp_after") == Some(0) {
        "dead: that was what killed them"
    } else {
        "alive"
    };
    format!(
        "{place} cost {who} {damage} hit point{} -- {}. {who} is {fate}.",
        if damage == 1 { "" } else { "s" },
        game.toll_words(toll)
    )
}

/// A body's name for the dead line, with a nickname in brackets because
/// that is what the world's prose may call them.
fn dead_name(who: &Row) -> String {
    let name = string(who, "fullname");
    match presence(text(who, "nickname")).map(ruby_strip) {
        Some(nickname) if !is_blank(nickname) && nickname != name => {
            format!("{name} ({nickname})")
        }
        _ => name.to_string(),
    }
}

/// "killed by <attacker> <how long> ago", off the last recorded blow that
/// took `body` to nothing, measured to `now`. None when no blow did: a body
/// a hazard killed, or one a world was written with.
pub fn killed_by(game: &Game, body: &Row, now: Option<i64>) -> Option<String> {
    let blow = game
        .own("playthrough_blows")
        .into_iter()
        .filter(|blow| int(blow, "target_id") == Some(id(body)) && int(blow, "hp_after") == Some(0))
        .max_by_key(|blow| (int(blow, "sequence"), id(blow)))?;
    if !game.witnessed("playthrough_blows", id(blow)) {
        return None;
    }
    let attacker = int(blow, "attacker_id")?;
    let killer = if let Some(state) = game.perception() {
        if Some(attacker) == int(game.row, "character_id") {
            string(game.character(attacker), "fullname").to_string()
        } else {
            state
                .observations
                .iter()
                .find(|o| o.kind == crate::perception::state::Kind::Person && o.id == attacker)?
                .name
                .clone()
        }
    } else {
        string(game.character(attacker), "fullname").to_string()
    };
    Some(match (now, int(blow, "story_timestamp")) {
        (Some(now), Some(at)) => format!(
            "killed by {killer} {} ago",
            distance_of_time_in_words((now - at) as f64)
        ),
        _ => format!("killed by {killer}"),
    })
}

/// What a prompt puts before an earlier scene's words where a model wrote
/// them: whatever a model added (a kettle, a shawl, a coat swaying with no
/// breeze) is not the game's record of what happened.
pub const EARLIER_NARRATION: &str = "Earlier narration, not a record:";

/// `Scene.recap_line`: a scene's summary, or its first sentence.
pub fn recap_line(scene: &Row) -> Option<String> {
    if let Some(summary) = presence(text(scene, "summary")) {
        return Some(ruby_strip(summary).to_string());
    }
    let description = ruby_strip(string(scene, "description"));
    let first = first_sentence(description);
    let line = truncate(first, 200);
    (!is_blank(&line)).then_some(line)
}

/// A scene's line in the recap of a game the player narrates: its summary,
/// else the first sentence of the engine's fact for the turn, else of the
/// engine's own words the scene keeps.
fn engine_recap_line(scene: &Row) -> Option<String> {
    if let Some(summary) = presence(text(scene, "summary")) {
        return Some(ruby_strip(summary).to_string());
    }
    let told = presence(text(scene, "engine_fact")).unwrap_or(string(scene, "description"));
    let line = truncate(first_sentence(ruby_strip(told)), 200);
    (!is_blank(&line)).then_some(line)
}

/// The text up to the first ASCII whitespace run that follows ".", "!" or
/// "?" (`split(/(?<=[.!?])\s+/).first`).
fn first_sentence(text: &str) -> &str {
    let mut previous = None;
    for (at, c) in text.char_indices() {
        if is_ruby_space(c) && matches!(previous, Some('.' | '!' | '?')) {
            return &text[..at];
        }
        previous = Some(c);
    }
    text
}

impl<'a> Moment<'a> {
    pub fn new(game: Game<'a>) -> Moment<'a> {
        Moment {
            game,
            handled: None,
            ending: None,
        }
    }

    fn records(&self) -> &'a Records {
        self.game.records
    }

    fn location(&self) -> Option<&'a Row> {
        self.game.current_location()
    }

    fn protagonist(&self) -> Option<&'a Row> {
        self.game.protagonist()
    }

    /// `#narration_context(plan:, arc:)`.
    pub fn narration_context(&self, plan: bool, arc: bool) -> String {
        self.context(plan, arc, false, true)
    }

    /// The moment a narrated line is told in: the narration context, less
    /// what the others here did on the turn, which the narrator is told
    /// after the player's own act instead ([`Moment::acts_seen`]). On a look
    /// turn (`looking`) it also says how each person here looks ([`LOOKS`]).
    pub fn line_context(&self, looking: bool) -> String {
        self.context(true, true, looking, false)
    }

    fn context(&self, plan: bool, arc: bool, looking: bool, acts: bool) -> String {
        if self.game.perception().is_some() {
            return self.perception_context(arc, looking, acts);
        }
        let story = self.game.story();
        let mut parts = vec![
            format!(
                "Story: {} ({})",
                string(story, "title"),
                string(story, "genre")
            ),
            format!("Premise: {}", string(story, "summary")),
        ];
        if let Some(location) = self.location() {
            parts.push(format!(
                "The player is in {}: {}",
                string(location, "name"),
                string(location, "description")
            ));
            let exits: Vec<String> = self
                .game
                .exits()
                .iter()
                .map(|way| crate::town::way_out_name(self.records(), location, way))
                .collect();
            let exits = exits.join(", ");
            parts.push(format!(
                "Ways out of here: {}. There are no others.",
                if exits.is_empty() { "none" } else { &exits }
            ));
            if plan {
                if let Some(facts) = Plan::of(self.records(), location) {
                    parts.push(facts.to_narrator_prompt());
                }
            }
        }
        if let Some(protagonist) = self.protagonist() {
            parts.push(format!(
                "The player is {}.",
                string(protagonist, "fullname")
            ));
            if let Some(condition) = self.game.vitals_for(protagonist) {
                parts.push(format!(
                    "{} is {}.",
                    string(protagonist, "fullname"),
                    condition.in_words()
                ));
            }
        }
        if arc {
            if let Some(beat) = self.next_beat() {
                parts.push(format!("The story is asking for: {beat}"));
            }
            if let Some(ending) = self.ending {
                parts.push(format!(
                    "The story has ended: {}",
                    string(ending, "summary")
                ));
            }
        }
        let others = self.others();
        let dead = match self.ending {
            Some(_) => self.dead_here(),
            None => self.dead_fact(),
        };
        // The ending's pass keeps its own words: its sets were bought on them.
        let alive = dead.is_some() && self.ending.is_none();
        parts.push(match (others.is_empty(), alive) {
            (true, false) => "Nobody else is here.".into(),
            (true, true) => "Nobody else is alive here.".into(),
            (false, false) => format!("Also here: {}. Nobody else is present.", name_list(&others)),
            (false, true) => format!(
                "Also here: {}. Nobody else is alive here.",
                name_list(&others)
            ),
        });
        // Said after the whole moment is built, here, for whoever it names:
        // right after the people here and before how they look, which a
        // narrator measured dropping when it came first (his look around
        // the kitchen told "your mother" and none of her looks, 6 of 6).
        let called_at = parts.len();
        if looking {
            parts.extend(looks(&others));
        }
        parts.extend(dead);
        parts.extend(self.conditions_of_others());
        parts.extend(self.struck_fact());
        parts.extend(self.toll_fact());
        if acts {
            parts.extend(self.volition_fact());
        }
        // A fixed piece is not a thing lying here: it is told on a line of its
        // own, only when the room has one, so a room with none is asked for in
        // exactly the words it was before any room was furnished.
        let (fixed, loose): (Vec<&Row>, Vec<&Row>) = self
            .game
            .items_lying_in(self.location())
            .into_iter()
            .partition(|item| text(item, "tier") == Some(crate::kit::FIXTURE));
        if !fixed.is_empty() {
            parts.push(format!(
                "Fixed here, and not takeable: {}.",
                self.item_list(&fixed)
            ));
            let attached = self.game.parts_in(self.location());
            parts.extend(crate::facts::attached(&fixed, &attached));
        }
        let floor = self.item_list(&loose);
        parts.push(format!(
            "Lying here, and takeable: {}.",
            if floor.is_empty() { "nothing" } else { &floor }
        ));
        // A worn thing is told on a line of its own, only while something is
        // worn, so a player wearing nothing is told exactly what they were
        // before anything could be worn.
        let held: Vec<&Row> = self
            .game
            .carried()
            .into_iter()
            .filter(|item| !crate::wear::worn(item))
            .collect();
        let carried = self.item_list(&held);
        parts.push(format!(
            "The player is carrying: {}.",
            if carried.is_empty() {
                "nothing"
            } else {
                &carried
            }
        ));
        let worn = self.game.worn();
        if !worn.is_empty() {
            parts.push(format!("The player is wearing: {}.", self.item_list(&worn)));
        }
        if let Some(previous) = self.what_just_happened() {
            parts.push(format!(
                "The turn before this one: {}",
                self.just_happened(previous)
            ));
        }
        if let Some(recap) = self.recap() {
            parts.push(format!("Earlier, in order:\n{recap}"));
        }
        if let Some(called) = self.called(&parts) {
            parts.insert(called_at, called);
        }
        parts.join("\n\n")
    }

    /// The opt-in path never supplies whole-room prose, omniscient lists or
    /// legacy scene summaries. It projects only the shared view and kept
    /// observation-time event facts; old games use `context` unchanged.
    fn perception_context(&self, arc: bool, looking: bool, acts: bool) -> String {
        let story = self.game.story();
        let mut parts = vec![
            format!(
                "Story: {} ({})",
                string(story, "title"),
                string(story, "genre")
            ),
            format!("Premise: {}", string(story, "summary")),
            crate::perception::view::INSTRUCTION.into(),
        ];
        if let Some(view) = self.location().and_then(|r| self.game.view_in(r)) {
            parts.push(view.narrator_words());
        }
        if let Some(player) = self.protagonist() {
            parts.push(format!("The player is {}.", string(player, "fullname")));
            if let Some(c) = self.game.vitals_for(player) {
                parts.push(format!(
                    "{} is {}.",
                    string(player, "fullname"),
                    c.in_words()
                ));
            }
        }
        if arc {
            if let Some(beat) = self.next_beat() {
                parts.push(format!("The story is asking for: {beat}"));
            }
            if let Some(ending) = self.ending {
                parts.push(format!(
                    "The story has ended: {}",
                    string(ending, "summary")
                ));
            }
        }
        if looking {
            parts.extend(looks(&self.others()));
        }
        parts.extend(self.dead_fact());
        parts.extend(self.conditions_of_others());
        parts.extend(self.struck_fact());
        parts.extend(self.toll_fact());
        if acts {
            parts.extend(self.volition_fact());
        }
        let held: Vec<_> = self
            .game
            .carried()
            .into_iter()
            .filter(|i| !crate::wear::worn(i))
            .collect();
        let carried = self.item_list(&held);
        parts.push(format!(
            "The player is carrying: {}.",
            if carried.is_empty() {
                "nothing"
            } else {
                &carried
            }
        ));
        let worn = self.game.worn();
        if !worn.is_empty() {
            parts.push(format!("The player is wearing: {}.", self.item_list(&worn)));
        }
        parts.join("\n\n")
    }

    /// [`called_for`] the people `parts` names.
    fn called(&self, parts: &[String]) -> Option<String> {
        called_for(
            self.records(),
            self.game.story_id(),
            self.protagonist().map(id),
            &parts.join("\n\n"),
        )
    }

    /// `#character_context(character, replayed:, query:)`.
    pub fn character_context(&self, character: &Row, replayed: i64, query: Option<&str>) -> String {
        let mut lines = Vec::new();
        if let Some(location) = self.location() {
            lines.push(format!("Where you are: {}.", string(location, "name")));
        }
        lines.push(format!(
            "The time is about {}.",
            time_of_day(self.game.story_now())
        ));
        let company: Vec<&Row> = self
            .others()
            .into_iter()
            .filter(|other| id(other) != id(character))
            .collect();
        if !company.is_empty() {
            lines.push(format!(
                "Also here, besides the two of you: {}.",
                name_list(&company)
            ));
        }
        lines.extend(self.personal_facts(character));
        if self.witnessed_current_scene(character) {
            lines.extend(self.last_attempt());
            lines.extend(self.last_reading());
        }
        let remembered = recollections(&self.game, character, replayed, query);
        if let (false, Some(protagonist)) = (remembered.is_empty(), self.protagonist()) {
            let listed: Vec<String> = remembered
                .iter()
                .map(|sentence| format!("- {sentence}"))
                .collect();
            lines.push(format!(
                "Your recollections of earlier exchanges with {}. \
                 These are what you heard and believed then, not independent proof of the speaker's claims:\n{}",
                string(protagonist, "fullname"),
                listed.join("\n")
            ));
        }
        lines.join("\n")
    }

    /// `#personal_facts`: what this person's own body and eyes hold.
    pub fn personal_facts(&self, character: &Row) -> Vec<String> {
        let cast = self.game.cast_in(self.location());
        if !cast.iter().any(|who| id(who) == id(character)) {
            return Vec::new();
        }
        let mut lines = Vec::new();
        if let Some(own) = self.game.vitals_for(character) {
            lines.push(format!("Your own condition: {}.", own.in_words()));
        }
        let Some(protagonist) = self.protagonist() else {
            return lines;
        };
        let player = string(protagonist, "fullname");
        if self
            .game
            .foes_in(self.location())
            .iter()
            .any(|who| id(who) == id(character))
        {
            lines.push(format!("You are currently fighting {player}."));
        } else if self.game.ceasefire_with(id(character)) {
            lines.push(format!(
                "You have a ceasefire with {player}; it still holds."
            ));
        }
        lines.extend(ledger::recall(&self.game, character, self.location()));
        lines
    }

    fn witnessed_current_scene(&self, character: &Row) -> bool {
        let Some(scene) = self.game.current_scene() else {
            return false;
        };
        let (scene, who) = (Some(id(scene)), Some(id(character)));
        self.records()
            .first("characters_scenes", |row| {
                int(row, "scene_id") == scene && int(row, "character_id") == who
            })
            .is_some()
    }

    fn others(&self) -> Vec<&'a Row> {
        if self.location().is_none() {
            return Vec::new();
        }
        let player = self.protagonist().map(id);
        self.game
            .cast_in(self.location())
            .into_iter()
            .filter(|who| Some(id(who)) != player)
            .filter(|who| {
                self.location()
                    .and_then(|r| self.game.view_in(r))
                    .is_none_or(|v| v.sees(crate::perception::state::Kind::Person, id(who)))
            })
            .collect()
    }

    /// The dead lying in this room, on the ending's pass alone: the last
    /// paragraph is written once with nothing after it to correct it, and
    /// the room's own description and the ending's sentence may still speak
    /// of them standing. A nickname goes in brackets, because that is what
    /// the world's prose may call them. Never the player, who is "you" and
    /// has a condition line of their own. The arrival's sentence, otherwise.
    fn dead_here(&self) -> Option<String> {
        let dead: Vec<String> = self.dead_bodies().into_iter().map(dead_name).collect();
        if dead.is_empty() {
            return None;
        }
        Some(format!(
            "Dead here: {}. They cannot speak or act.",
            dead.join(", ")
        ))
    }

    /// The same sentence on every pass but the ending's, each body with the
    /// blow that killed it where the game recorded one: who struck it, and
    /// how long ago. The blows are told on the turn they land and the
    /// fight's closing scene on the turn after; from then on the fight is a
    /// recap line that names the dead and not the killer, and this is what
    /// still says it.
    fn dead_fact(&self) -> Option<String> {
        let now = self.game.story_time();
        let dead: Vec<String> = self
            .dead_bodies()
            .into_iter()
            .map(|body| match killed_by(&self.game, body, now) {
                Some(clause) => format!("{}, {clause}", dead_name(body)),
                None => dead_name(body),
            })
            .collect();
        if dead.is_empty() {
            return None;
        }
        Some(format!(
            "Dead here: {}. They cannot speak or act.",
            dead.join("; ")
        ))
    }

    /// The dead lying in this room, never the player.
    fn dead_bodies(&self) -> Vec<&'a Row> {
        let Some(location) = self.location() else {
            return Vec::new();
        };
        let player = self.protagonist().map(id);
        self.game
            .characters_located_in(location)
            .into_iter()
            .filter(|who| Some(id(who)) != player)
            .filter(|who| self.game.vitals_for(who).is_some_and(|c| c.dead()))
            .filter(|who| {
                self.game
                    .view_in(location)
                    .is_none_or(|v| v.sees(crate::perception::state::Kind::Person, id(who)))
            })
            .collect()
    }

    fn conditions_of_others(&self) -> Vec<String> {
        let fighting: Vec<i64> = self
            .game
            .foes_in(self.location())
            .iter()
            .map(|who| id(who))
            .collect();
        self.others()
            .iter()
            .filter_map(|person| {
                let state = self.game.vitals_for(person)?;
                let foe = fighting.contains(&id(person));
                if state.unhurt() && !foe {
                    return None;
                }
                Some(format!(
                    "{} is {}{}.",
                    string(person, "fullname"),
                    state.in_words(),
                    if foe { " and is fighting you" } else { "" }
                ))
            })
            .collect()
    }

    /// What the game recorded as happening besides the player's act and no
    /// scene has told yet: every blow, then every toll, then every applied
    /// act of somebody else's, each in the sentence the moment states it
    /// in. Empty when nothing waits to be told.
    pub fn recorded_besides(&self) -> Vec<String> {
        let mut told = self.blows_told();
        told.extend(self.tolls_told());
        told.extend(self.acts_seen().into_iter().map(str::to_string));
        told
    }

    fn blows_told(&self) -> Vec<String> {
        if self.game.perception().is_some() {
            return self
                .game
                .own("playthrough_blows")
                .into_iter()
                .filter(|r| int(r, "scene_id").is_none())
                .filter_map(|r| {
                    self.game
                        .perceived_fact("playthrough_blows", id(r))
                        .map(str::to_string)
                })
                .collect();
        }
        self.game
            .own("playthrough_blows")
            .into_iter()
            .filter(|blow| int(blow, "scene_id").is_none())
            .map(|blow| {
                let name = |column: &str| {
                    string(self.game.character(int(blow, column).unwrap()), "fullname")
                };
                let damage = int(blow, "damage").unwrap();
                let fate = if int(blow, "hp_after") == Some(0) {
                    "dead: that was the blow that killed them"
                } else {
                    "alive"
                };
                format!(
                    "{} struck {} for {damage} hit point{}. {} is {fate}.",
                    name("attacker_id"),
                    name("target_id"),
                    if damage == 1 { "" } else { "s" },
                    name("target_id")
                )
            })
            .collect()
    }

    fn struck_fact(&self) -> Option<String> {
        let told = self.blows_told();
        if told.is_empty() {
            return None;
        }
        Some(format!(
            "Blows landed, recorded by the game: {} Those are the numbers and they do not change. \
             Do not decide who lives, who dies, or how much anything hurt.",
            told.join(" ")
        ))
    }

    /// What the others did that no scene has told yet, all of it seen by the
    /// player: the people of the room a line began in act before it is told
    /// (or, on a line told no other way, after it, the player still there),
    /// and a move's arrival answers for whatever they did out of its sight.
    /// A shout is told only where the player hears it
    /// ([`volition::told_in`]); one they cannot hear is told nowhere.
    pub fn acts_seen(&self) -> Vec<&'a str> {
        if self.game.perception().is_some() {
            return self
                .game
                .own("playthrough_volitions")
                .into_iter()
                .filter(|r| int(r, "scene_id").is_none() && text(r, "status") == Some("applied"))
                .filter_map(|r| self.game.perceived_fact("playthrough_volitions", id(r)))
                .collect();
        }
        let room = int(self.game.row, "current_location_id");
        self.game
            .own("playthrough_volitions")
            .into_iter()
            .filter(|row| int(row, "scene_id").is_none() && text(row, "status") == Some("applied"))
            .filter(|row| volition::told_in(&self.game, row, room))
            .map(|row| string(row, "fact"))
            .collect()
    }

    fn volition_fact(&self) -> Option<String> {
        let acts = self.acts_seen();
        if acts.is_empty() {
            return None;
        }
        Some(format!(
            "Also on this turn, recorded by the game, and to be told: {}",
            acts.join(" ")
        ))
    }

    fn tolls_told(&self) -> Vec<String> {
        if self.game.perception().is_some() {
            return self
                .game
                .own("playthrough_tolls")
                .into_iter()
                .filter(|r| int(r, "scene_id").is_none())
                .filter_map(|r| {
                    self.game
                        .perceived_fact("playthrough_tolls", id(r))
                        .map(str::to_string)
                })
                .collect();
        }
        self.game
            .own("playthrough_tolls")
            .into_iter()
            .filter(|toll| int(toll, "scene_id").is_none())
            .map(|toll| one_toll(&self.game, toll))
            .collect()
    }

    fn toll_fact(&self) -> Option<String> {
        let told = self.tolls_told();
        if told.is_empty() {
            return None;
        }
        Some(format!(
            "The place itself, recorded by the game: {} Those are the numbers and they do not change. \
             Do not decide how much anything hurt, and do not write a wound the game did not record.",
            told.join(" ")
        ))
    }

    fn last_attempt(&self) -> Option<String> {
        let protagonist = self.protagonist()?;
        let typed = ruby_strip(
            self.game
                .current_scene()
                .map(|s| string(s, "typed"))
                .unwrap_or(""),
        );
        if is_blank(typed) {
            return None;
        }
        Some(format!(
            "What {} did a moment ago: \"{}\"",
            string(protagonist, "fullname"),
            truncate(typed, 200)
        ))
    }

    fn last_reading(&self) -> Option<String> {
        let scene = self.game.current_scene()?;
        if text(scene, "resolved_action") != Some("examine")
            || text(scene, "acted_on_type") != Some("Item")
        {
            return None;
        }
        let item = self.records().find("items", int(scene, "acted_on_id")?)?;
        if !flag(item, "readable") || is_blank(string(item, "inscription")) {
            return None;
        }
        let reader = self
            .protagonist()
            .map(|who| string(who, "fullname"))
            .unwrap_or("The person you are speaking to");
        Some(format!(
            "What {reader} was reading a moment ago: {}, which says, word for word: \"{}\"",
            definite_name(string(item, "name")),
            string(item, "inscription")
        ))
    }

    /// What a prompt is told a scene was. In a game the player narrates it
    /// is the engine's fact for the turn, or its own words where it stated
    /// none, and never anybody's paragraph. Otherwise it is the scene's own
    /// words, labelled as earlier narration where a model wrote them.
    fn told(&self, scene: &'a Row) -> String {
        if self.game.player_narrates() {
            if let Some(fact) = presence(text(scene, "engine_fact")) {
                return fact.to_string();
            }
        }
        self.labelled(scene, string(scene, "description"))
    }

    /// `words`, one of `scene`'s, with the label for earlier narration in
    /// front where a model wrote the scene.
    fn labelled(&self, scene: &Row, words: &str) -> String {
        if self.model_wrote(scene) {
            format!("{EARLIER_NARRATION} {words}")
        } else {
            words.to_string()
        }
    }

    /// Whether a model wrote the words `scene` keeps. In a game the model
    /// narrates every scene is a model's words but the engine's own: words
    /// standing in for a model that failed, words that are the scene's
    /// fact (the arc's conclusion), and a put on, take off, pick up or put
    /// down told in the game's line with no model's answer attributed to it
    /// (one with a reaction, or narrated before the game told these acts
    /// itself, has one). A game the player narrates keeps the engine's
    /// words, never the player's.
    fn model_wrote(&self, scene: &Row) -> bool {
        if self.game.player_narrates() || flag(scene, "engine_fallback") {
            return false;
        }
        let words = ruby_strip(string(scene, "description"));
        if presence(text(scene, "engine_fact")).is_some_and(|fact| ruby_strip(fact) == words) {
            return false;
        }
        let own_act = matches!(
            text(scene, "resolved_action"),
            Some("take" | "drop" | WEAR | REMOVE)
        );
        !own_act || self.answered(scene)
    }

    /// Whether a model's answer is attributed to `scene`.
    fn answered(&self, scene: &Row) -> bool {
        self.records()
            .first("messages", |message| {
                int(message, "scene_id") == Some(id(scene))
                    && text(message, "role") == Some("assistant")
            })
            .is_some()
    }

    /// What the request is told just happened. The ending is told the
    /// concluding turn's fact rather than its paragraph, unless that turn
    /// was a move, whose fact is a list of the room, or stated none.
    fn just_happened(&self, scene: &'a Row) -> String {
        if self.ending.is_some() && text(scene, "resolved_action") != Some("move") {
            if let Some(fact) = presence(text(scene, "engine_fact")) {
                return fact.to_string();
            }
        }
        self.told(scene)
    }

    fn what_just_happened(&self) -> Option<&'a Row> {
        let scene = self.game.current_scene()?;
        if self.ending.is_none() {
            return Some(scene);
        }
        int(scene, "previous_scene_id").and_then(|id| self.records().find("scenes", id))
    }

    /// `Playthrough::Arc#next_step`'s summary: the main open arc's first
    /// step by position this game has not reached.
    pub fn next_beat(&self) -> Option<String> {
        let story = Some(self.game.story_id());
        let arc = self.records().first("quests", |quest| {
            int(quest, "story_id") == story
                && text(quest, "status") == Some("open")
                && int(quest, "parent_quest_id").is_none()
        })?;
        let reached: Vec<i64> = self
            .game
            .own("playthrough_beats")
            .iter()
            .filter_map(|beat| int(beat, "quest_step_id"))
            .collect();
        let mut steps = self.records().select("quest_steps", |step| {
            int(step, "quest_id") == Some(id(arc)) && !reached.contains(&id(step))
        });
        steps.sort_by_key(|step| int(step, "position"));
        steps
            .first()
            .map(|step| string(step, "summary").to_string())
    }

    /// `Playthrough#recap`: the turns before this one, newest kept first,
    /// inside the budget.
    fn recap(&self) -> Option<String> {
        let mut chain = self.game.scene_chain();
        if let Some(current) = self.game.current_scene() {
            if let Some(at) = chain.iter().position(|scene| id(scene) == id(current)) {
                chain.truncate(at);
            }
        }
        let start = chain.len().saturating_sub(RECAP_SCENES);
        let mut room = RECAP_BUDGET;
        let mut dropped = 0;
        let mut lines = Vec::new();
        let told_by_the_player = self.game.player_narrates();
        for scene in chain[start..].iter().rev() {
            let line = if told_by_the_player {
                engine_recap_line(scene)
            } else {
                recap_line(scene)
            };
            let Some(line) = line else {
                continue;
            };
            // The label is not counted, so labelling a line never leaves a
            // turn out.
            let length = line.chars().count();
            if length > room {
                dropped += 1;
                continue;
            }
            room -= length;
            lines.push(self.labelled(scene, &line));
        }
        if lines.is_empty() {
            return None;
        }
        lines.reverse();
        let text = lines.join("\n");
        Some(if dropped > 0 {
            format!(
                "({dropped} earlier turn{} left out)\n{text}",
                if dropped == 1 { "" } else { "s" }
            )
        } else {
            text
        })
    }

    fn item_list(&self, items: &[&Row]) -> String {
        items
            .iter()
            .map(|item| match self.handled {
                Some(handled) if handled.item == id(item) => {
                    format!("{} ({})", string(item, "name"), handled.direction.note())
                }
                _ => string(item, "name").to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn name_list(people: &[&Row]) -> String {
    people
        .iter()
        .map(|person| match presence(text(person, "nickname")) {
            Some(nickname) => format!("{} ({nickname})", string(person, "fullname")),
            None => string(person, "fullname").to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the player calls `person`: the first of their `characters.called`,
/// or none.
pub fn player_calls(person: &Row) -> Option<String> {
    crate::turn::called_of(person)
        .first()
        .map(|called| ruby_strip(called).to_string())
}

/// What the player calls each person of story `story` but the player that
/// `told` names, a line a person in the narrator's words (`called.person`),
/// and that anyone else keeps their own name (`called.others`). None when
/// it names nobody the player calls anything, so such a request is told in
/// the words it always was. The narrator's moment and the arrival writer's
/// request both say it.
pub fn called_for(
    records: &Records,
    story: i64,
    player: Option<i64>,
    told: &str,
) -> Option<String> {
    let mut people = records.select("characters", |who| {
        int(who, "story_id") == Some(story) && Some(id(who)) != player
    });
    people.sort_by_key(|who| id(who));
    let lines: Vec<String> = people
        .into_iter()
        .filter_map(|who| {
            let called = player_calls(who)?;
            let named = [
                Some(string(who, "fullname")),
                presence(text(who, "nickname")),
            ]
            .into_iter()
            .flatten()
            .any(|name| names(told, name));
            if !named {
                return None;
            }
            let them = crate::dialogue::pronouns_of(who).map_or("them", |forms| forms.object);
            Some(called_line(string(who, "fullname"), &called, them))
        })
        .collect();
    (!lines.is_empty()).then(|| called_lines(&lines))
}

/// The narrator's line (`called.person`) for `name`, whom the player calls
/// `called`, with `them` their object pronoun.
pub fn called_line(name: &str, called: &str, them: &str) -> String {
    crate::data::narrator_called("person")
        .replace("%{name}", name)
        .replace("%{Called}", &crate::text::upcase_first(called))
        .replace("%{called}", called)
        .replace("%{them}", them)
}

/// The people's [`called_line`]s, a line each, and that anyone else keeps
/// their own name (`called.others`).
pub fn called_lines(lines: &[String]) -> String {
    format!(
        "{}\n{}",
        lines.join("\n"),
        crate::data::narrator_called("others")
    )
}

/// Whether `told` says `name` as a name of its own, not inside a longer
/// word: "Annis" is in "Annis turns" and "Annis Marsh", not in "Annison".
fn names(told: &str, name: &str) -> bool {
    let name = ruby_strip(name);
    !name.is_empty()
        && told.match_indices(name).any(|(at, _)| {
            let before = told[..at].chars().next_back();
            let after = told[at + name.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

/// [`LOOKS`] and a line for each of `people` the world says the look of,
/// in its words. None when it says nobody's, so a look among people the
/// world gave no looks is asked for in the words it always was.
fn looks(people: &[&Row]) -> Option<String> {
    let lines: Vec<String> = people
        .iter()
        .filter_map(|person| {
            let appearance = presence(text(person, "appearance")).map(ruby_strip)?;
            Some(format!("{}: {appearance}", string(person, "fullname")))
        })
        .collect();
    (!lines.is_empty()).then(|| format!("{LOOKS}\n{}", lines.join("\n")))
}

/// `Item#definite_name`: "the" and the name without its own article.
pub fn definite_name(name: &str) -> String {
    let lowered = name.to_ascii_lowercase();
    for article in ["a", "an", "the"] {
        if lowered.starts_with(article) {
            let rest = &name[article.len()..];
            let trimmed = rest.trim_start_matches(is_ruby_space);
            if trimmed.len() < rest.len() && !trimmed.is_empty() {
                return format!("the {trimmed}");
            }
        }
    }
    format!("the {name}")
}

/// What a sentence in the engine's own words calls a thing: its
/// [`definite_name`], but a name that opens with somebody's own name in the
/// possessive ("Perrin's private index") is definite already and takes no
/// "the". A common noun's keeps it: "the clerk's ledger", "the Ward Office
/// 12 daybook". A proper name, one that arrived without an article and with
/// every word capitalized but "of", "and" and "the" ("Excalibur", "Marsh
/// Kitchen"), takes none either, while a name that came with its own "The"
/// keeps it, lowered for the middle of a sentence: "the Marsh Kitchen".
pub fn own_name(name: &str) -> String {
    let definite = definite_name(name);
    let bare = &definite["the ".len()..];
    let possessive = bare.split_whitespace().next().is_some_and(|word| {
        word.starts_with(char::is_uppercase)
            && ["'s", "\u{2019}s", "s'", "s\u{2019}"]
                .iter()
                .any(|ending| word.len() > ending.len() && word.ends_with(ending))
    });
    let proper = bare == name
        && name.starts_with(char::is_uppercase)
        && name.split_whitespace().all(|word| {
            !word.starts_with(char::is_lowercase) || ["of", "and", "the"].contains(&word)
        });
    if possessive || proper {
        bare.to_string()
    } else {
        definite
    }
}

/// `strftime("%-l %P")` in UTC: the hour on a twelve-hour clock and "am" or
/// "pm".
pub fn time_of_day(at: i64) -> String {
    let hour = at.rem_euclid(86_400) / 3_600;
    let twelve = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{twelve} {}", if hour < 12 { "am" } else { "pm" })
}

/// `strftime("%-l:%M %P")` in UTC: [`time_of_day`] to the minute, "8:25 am".
pub fn clock_time(at: i64) -> String {
    let (hour, rest) = time_of_day(at)
        .split_once(' ')
        .map(|(hour, rest)| (hour.to_string(), rest.to_string()))
        .unwrap_or_default();
    format!("{hour}:{:02} {rest}", at.rem_euclid(3_600) / 60)
}
