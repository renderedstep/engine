//! One typed line played with no model at all: `Playthrough::Mechanics` in
//! its `model: false` mode, over the game's own database.
//!
//! The line is read by the fixed grammar ([`crate::grammar`]) against the
//! room the player stands in, refused ([`crate::refusal`]) or played, and
//! then the world answers exactly where the Ruby engine lets it: somebody in
//! the room may speak up unasked, on a line the served turn would write a
//! paragraph for, every foe in the room the turn began in strikes, everybody
//! else there who did not speak takes a turn on volition's die, the place
//! itself takes its toll, the story's arc is read, and a fight that has ended
//! is closed with one scene.
//!
//! Every write goes to the database and to the turn's copy of the rows in the
//! same step, so what a later rule reads is what the database now says.

use crate::boxes::Spot;
use crate::engine::Error;
use crate::grammar::{self, Grammar, Reading};
use crate::intent::Intent;
use crate::physics::{Break, Landing, Reach};
use crate::playthrough::{stat_block, Condition, Game};
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::refusal::Refusal;
use crate::roll::{self, Seed};
use crate::room::{Choice, Exit, Fallen, Person, Place, Record, Room, Thing, REMOVE, WAIT, WEAR};
use crate::spot;
use crate::store::{self, Store};
use crate::text::to_sentence;
use crate::volition::{Asked, Judgment};
use crate::{data, layout, outcome, physics, plan, shuffle_connections, volition, world_mechanic};
use serde_json::Value;

pub mod chooser;
mod divide;
mod doorway;
mod notice;
mod perception;
mod search;
mod snap;
mod told;
pub mod town;
pub use told::{Fixed, Turn, Turned};

/// `Character::ABILITIES`, in order: a check's sequence is its place here.
pub const ABILITIES: [&str; 3] = ["strength", "dexterity", "will"];

/// `Character::CHECK_DIE`.
pub const CHECK_DIE: i64 = 20;

/// `Scene::TURN_MINUTES["action"]`: one beat in a room, in story minutes.
const ACTION_MINUTES: i64 = 5;

/// `Playthrough::Turn::SEQUENCE_OFFSET`: a blow's sequence starts past every
/// ability check's.
const SEQUENCE_OFFSET: i64 = ABILITIES.len() as i64 + 1;

/// `Location::HAZARDS`: a room's hazard, the ability that saves against it,
/// and when it is paid.
const ROOM_HAZARDS: [(&str, Option<&str>, &str); 4] = [
    ("flooded", Some("strength"), "on_arrival"),
    ("unlit", Some("dexterity"), "on_arrival"),
    ("silent", Some("will"), "every_turn"),
    ("airless", None, "every_turn"),
];

/// `LocationConnection::HAZARDS`: a doorway's hazard and its save.
const DOORWAY_HAZARDS: [(&str, &str); 2] = [("drop", "dexterity"), ("undertow", "strength")];

/// `Item::HEALING_POINTS`: what a healing thing mends when it is consumed.
const HEALING_POINTS: i64 = 8;

/// What a `wait` did, in the engine's words: nothing but the time it took.
pub const WAITED: &str = "You let time pass where you stand. Nothing else changed.";

/// A rest: a `wait` in a sanctuary (`locations.sanctuary`) with no foe in
/// it. What it takes in story minutes, in place of an action's beat, and
/// what it mends.
pub struct Rest {
    pub minutes: i64,
    pub mends: i64,
}

/// An hour, for one healing thing's worth.
pub const REST: Rest = Rest {
    minutes: 60,
    mends: HEALING_POINTS,
};

/// What a rest did where no narrator answers. The rest's own notice is its
/// row's ([`rested`]).
pub const RESTED: &str = "You rest here a while.";

/// What a rest did, in the engine's words, which no model is handed:
/// "Odile rested for an hour in The Stocked Floor room 4 and recovered 8 hit
/// points (14 of 18)."
pub fn rested(fullname: &str, room: &str, recovered: i64, condition: &Condition) -> String {
    format!(
        "{fullname} rested for an hour in {room} and recovered {recovered} hit point{} ({} of {}).",
        if recovered == 1 { "" } else { "s" },
        condition.hp,
        condition.max
    )
}

/// What a `wear` did, in the engine's words: "You put on the cap.", or for
/// a thing that was lying here, "You pick up the cap and put it on."
pub fn put_on(item: &Row, lying: bool) -> String {
    let name = crate::facts::own_name(item);
    if lying {
        let it = crate::wear::it(string(item, "name"));
        format!("You pick up {name} and put {it} on.")
    } else {
        format!("You put on {name}.")
    }
}

/// What a `remove` did, in the engine's words: "You take off the cap. It
/// stays in your hands."
pub fn took_off(item: &Row) -> String {
    let stays = if crate::wear::plural(string(item, "name")) {
        "They stay"
    } else {
        "It stays"
    };
    format!(
        "You take off {}. {stays} in your hands.",
        crate::facts::own_name(item)
    )
}

/// What a `take` did, in the engine's words: "You pick up the cap." or
/// "You pick up Ida's coat."
pub fn picked_up(item: &Row) -> String {
    format!("You pick up {}.", crate::facts::own_name(item))
}

/// What a `drop` did, in the engine's words: "You put down Ida's coat in
/// the Marsh Kitchen.", and ", and it breaks" where it broke.
pub fn put_down(item: &Row, here: &Row, breaks: bool) -> String {
    format!(
        "You put down {} in {}{}.",
        crate::facts::own_name(item),
        crate::moment::own_name(string(here, "name")),
        if breaks { ", and it breaks" } else { "" }
    )
}

/// What a refused line left behind, said only in this mode
/// (`Playthrough::Mechanics::ROW_WRITTEN`).
fn row_written(kind: &str) -> Option<&'static str> {
    match kind {
        "unresolved" => Some("A Playthrough::Drift row was written."),
        "named_more_than_one" => Some("A Playthrough::Overreach row was written."),
        _ => None,
    }
}

/// `Character::Check`: one d20 against one ability.
#[derive(Clone, Debug)]
pub struct Check {
    pub ability: String,
    pub score: i64,
    pub penalty: i64,
    pub die: Option<i64>,
}

impl Check {
    pub fn target(&self) -> i64 {
        self.score - self.penalty
    }

    pub fn impossible(&self) -> bool {
        self.target() <= 0
    }

    pub fn passed(&self) -> bool {
        self.die.is_some_and(|die| die <= self.target())
    }
}

impl std::fmt::Display for Check {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.die {
            None => write!(
                f,
                "{} -> {} - {} = {}, IMPOSSIBLE (no roll)",
                self.ability,
                self.score,
                self.penalty,
                self.target()
            ),
            Some(die) => write!(
                f,
                "{} -> d{CHECK_DIE}({die}) <= {} {}",
                self.ability,
                self.target(),
                if self.passed() { "PASS" } else { "FAIL" }
            ),
        }
    }
}

/// `Character#check`: none for a body with no abilities; no die is thrown
/// at a target of zero or less.
pub fn check_ability(
    character: &Row,
    ability: &str,
    penalty: i64,
    rng: &mut crate::random::Random,
) -> Option<Check> {
    if !ABILITIES.iter().all(|a| int(character, a).is_some()) {
        return None;
    }
    let score = int(character, ability)?;
    let target = score - penalty;
    let die = (target > 0).then(|| roll::die(CHECK_DIE, rng));
    Some(Check {
        ability: ability.to_string(),
        score,
        penalty,
        die,
    })
}

/// One line and what it did (`Playthrough::Mechanics::Report`, less the
/// read-out, which [`crate::outcome`] reads off the records afterwards).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub understood: Option<String>,
    pub change: Option<String>,
    pub refusal: Option<String>,
    pub note: Vec<String>,
    pub resolved_by: Option<String>,
    /// A throw's range and what it was held against, in a world with a
    /// gravity.
    pub reach: Option<Reach>,
    /// The break die thrown for a thing that came down on a floor.
    pub break_roll: Option<Break>,
}

impl Report {
    fn change(line: String, understood: Option<String>) -> Report {
        Report {
            understood,
            change: Some(line),
            ..Report::default()
        }
    }

    fn refuse(reason: String, understood: Option<String>) -> Report {
        Report {
            understood,
            refusal: Some(reason),
            ..Report::default()
        }
    }

    fn read(note: Vec<String>, understood: Option<String>) -> Report {
        Report {
            understood,
            note,
            ..Report::default()
        }
    }
}

/// One volition's result (`Playthrough::Volition::Result`), and its row.
struct Volition {
    id: i64,
    status: String,
    fact: String,
}

/// One game on one database, for the length of one line.
pub struct Mechanics<'s> {
    store: &'s Store,
    records: Records,
    playthrough: i64,
    engine_refused: bool,
    round: i64,
    tolls_before: i64,
    /// The last floor this game had reached when the line began.
    floors_before: i64,
    /// The last rest this game had taken when the line began.
    rests_before: i64,
    decision: Option<String>,
    decided: bool,
    /// What the arc concluded with on this line, if it did
    /// (`Playthrough::Arc#conclusion`).
    concluded: Option<Concluded>,
    /// Who spoke up unasked on this line, and so takes no act on it.
    spoke: Vec<i64>,
    /// Who the player talked to on this line: their answer carried the one
    /// act the exchange offered them, so they take no other act on it.
    answered: Option<i64>,
    /// The volitions the people in the room the party walked into on this
    /// line wrote as it came in: its reactions, which its arrival tells.
    /// Whoever wrote one takes no act on the line either.
    reactions: Vec<i64>,
    /// The room the party is walking into, while the people in it react:
    /// the party is counted as standing there before the move stands it
    /// there.
    arriving: Option<i64>,
    /// The room the party is walking into, while the people in the room it
    /// is leaving settle their acts before the move stands it there: the
    /// party, and whoever follows it, is counted as gone already.
    leaving_for: Option<i64>,
    /// The story time the acts being settled happen at, where it is not yet
    /// the current scene's: the time of the scene the turn is writing.
    acting_at: Option<i64>,
    /// Who decides the volition rows being written: the die, unless a typed
    /// judgment is being applied or failed.
    decider: Decider,
    /// Every ability check thrown since the journal last kept them, in the
    /// order thrown: the dice a turn's receipts must carry.
    checks: std::cell::RefCell<Vec<Check>>,
}

/// `playthrough_volitions.decided_by`: the seeded die, a typed System One
/// answer, or the die because the System One call failed, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Decider {
    #[default]
    Die,
    SystemOne,
    DieAfterFailure(String),
}

impl Decider {
    /// The die, after a typed answer that could not be read, or none.
    fn failed(reason: Option<&str>) -> Decider {
        reason.map_or(Decider::Die, |reason| {
            Decider::DieAfterFailure(reason.to_string())
        })
    }

    /// The die, where a typed answer did not replace it.
    fn after(judged: Option<&Result<Option<String>, String>>, failure: Option<&str>) -> Decider {
        match (judged, failure) {
            (Some(Err(reason)), _) => Decider::failed(Some(reason)),
            (_, failure) => Decider::failed(failure),
        }
    }
}

/// A System One failure as `system_one_error` keeps it
/// (`String#truncate(255)`).
fn truncated_reason(reason: &str) -> String {
    if reason.chars().count() <= 255 {
        return reason.to_string();
    }
    let mut kept: String = reason.chars().take(252).collect();
    kept.push_str("...");
    kept
}

/// `Playthrough::Arc::Concluded`: the ending a game reached, the outcome it
/// is, and the closing scene its sentence is written on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Concluded {
    pub ending: i64,
    pub outcome: i64,
    pub scene: i64,
}

impl<'s> Mechanics<'s> {
    /// Reads every row the loop needs, fresh.
    pub fn new(store: &'s Store, playthrough: i64) -> Result<Mechanics<'s>, Error> {
        let records = store.load()?;
        if records.find("playthroughs", playthrough).is_none() {
            return Err(Error::NoSuchPlaythrough(playthrough));
        }
        Ok(Mechanics {
            store,
            records,
            playthrough,
            engine_refused: false,
            round: 1,
            tolls_before: 0,
            floors_before: 0,
            rests_before: 0,
            decision: None,
            decided: false,
            concluded: None,
            spoke: Vec::new(),
            answered: None,
            reactions: Vec::new(),
            arriving: None,
            leaving_for: None,
            acting_at: None,
            decider: Decider::Die,
            checks: std::cell::RefCell::new(Vec::new()),
        })
    }

    /// Notes a check that was thrown, so the journal can keep it.
    fn thrown(&self, check: Option<Check>) -> Option<Check> {
        if let Some(check) = &check {
            self.checks.borrow_mut().push(check.clone());
        }
        check
    }

    /// The checks thrown since this was last asked, oldest first.
    pub(crate) fn take_checks(&self) -> Vec<Check> {
        std::mem::take(&mut *self.checks.borrow_mut())
    }

    pub fn records(&self) -> &Records {
        &self.records
    }

    pub fn playthrough(&self) -> i64 {
        self.playthrough
    }

    fn game(&self) -> Game<'_> {
        Game::new(&self.records, self.playthrough)
    }

    fn row(&self, table: &str, id: i64) -> Result<Row, Error> {
        self.records
            .find(table, id)
            .cloned()
            .ok_or_else(|| Error::Database(format!("{table} {id} is not there")))
    }

    fn insert(&mut self, table: &str, values: Vec<(&str, Value)>) -> Result<Row, Error> {
        let row = self.store.insert(table, &values)?;
        let moved = if table == "playthrough_npc_states" {
            int(&row, "character_id").map(|who| {
                (
                    who,
                    self.location_of(self.game().character(who)),
                    int(&row, "location_id"),
                )
            })
        } else {
            None
        };
        self.records.push(table, row.clone());
        if let Some((who, from, to)) = moved {
            self.person_perception_move(who, from, to)?;
        }
        self.perceive_insert(table, &row)?;
        Ok(row)
    }

    fn update(&mut self, table: &str, id: i64, values: Vec<(&str, Value)>) -> Result<(), Error> {
        let moved = if table == "playthrough_npc_states" {
            values
                .iter()
                .find(|(key, _)| *key == "location_id")
                .and_then(|(_, to)| {
                    let old = self.records.find(table, id)?;
                    Some((
                        int(old, "character_id")?,
                        int(old, "location_id"),
                        to.as_i64(),
                    ))
                })
        } else {
            None
        };
        let written = self.store.update(table, id, &values)?;
        for (column, value) in written {
            self.records.set(table, id, &column, value);
        }
        if let Some((who, from, to)) = moved {
            self.person_perception_move(who, from, to)?;
        }
        Ok(())
    }

    fn story_id(&self) -> i64 {
        self.game().story_id()
    }

    fn story_now(&self) -> i64 {
        self.game().story_now()
    }

    /// `Story#clock`: the latest story time any game of the story stands at,
    /// or the story's start ([`crate::playthrough::story_clock`]).
    fn clock(&self) -> i64 {
        crate::playthrough::story_clock(&self.records, self.game().story()).unwrap_or_default()
    }

    fn player(&self) -> Option<Row> {
        self.game().protagonist().cloned()
    }

    fn player_id(&self) -> Option<i64> {
        int(self.game().row, "character_id")
    }

    fn here(&self) -> Option<Row> {
        self.game().current_location().cloned()
    }

    pub fn over(&self) -> bool {
        int(self.game().row, "ended_at").is_some()
    }

    fn generator(&self, at: i64, sequence: i64, kind: i128) -> crate::random::Random {
        Seed {
            story: self.story_id().into(),
            playthrough: self.playthrough.into(),
            at: at.into(),
            sequence: sequence.into(),
            kind,
        }
        .generator()
    }

    // --- the line --------------------------------------------------------

    /// Plays one typed line with a fixed decision standing in for the
    /// model's answer on a conversation: one of the person's own choices
    /// (`none`, `give:<name or id>`, `follow`, `stop_following`,
    /// `ceasefire`), applied by the same effect writer a model's answer
    /// goes through. A line that is not a conversation is an error.
    pub fn run_deciding(&mut self, command: &str, decision: &str) -> Result<Report, Error> {
        self.decision = Some(decision.to_string());
        self.decided = false;
        let report = self.run(command);
        self.decision = None;
        match report {
            Ok(_) if !self.decided => Err(Error::Database(
                "a character decision needs a line that talks to somebody".into(),
            )),
            other => other,
        }
    }

    /// Plays one typed line.
    pub fn run(&mut self, command: &str) -> Result<Report, Error> {
        self.engine_refused = false;
        self.spoke.clear();
        self.answered = None;
        self.reactions.clear();
        if self.over() {
            let refusal = self.over_refusal(command);
            return Ok(Report::refuse(refusal.reason(), None));
        }
        if Grammar::new(&self.room()).parse(command).end {
            return self.end_line(command);
        }
        self.put_off_ending()?;

        self.catch_up_world()?;
        if self.floors_fall()? {
            return Ok(Report {
                note: self.collapse_note(),
                ..Report::refuse(self.over_refusal(command).reason(), None)
            });
        }
        let here = self.here();
        self.snapshot_room(here.as_ref())?;

        let room = self.room();
        let reading = if self.game().perception().is_some() && perception::action(command) {
            Reading {
                intent: Some(Intent::new("viewpoint")),
                resolved_by: Some("grammar".into()),
                ..Reading::default()
            }
        } else {
            Grammar::new(&room).parse(command)
        };

        let from = self.here();
        self.round = self.next_round();
        let game = self.playthrough;
        self.tolls_before = self
            .records
            .select("playthrough_tolls", |row| {
                int(row, "playthrough_id") == Some(game)
            })
            .iter()
            .map(|row| id(row))
            .max()
            .unwrap_or(0);
        self.floors_before = self
            .game()
            .floors_reached()
            .iter()
            .map(|row| id(row))
            .max()
            .unwrap_or(0);
        self.rests_before = self
            .game()
            .rests()
            .iter()
            .map(|row| id(row))
            .max()
            .unwrap_or(0);

        let narrates = self.game().player_narrates();
        let unnoticed = crate::noticed::refusal_for_line(&self.records, self.playthrough, command);
        let report = if let Some(refusal) = unnoticed {
            self.engine_refused = true;
            Report::refuse(refusal.text(), None)
        } else if let Some(intent) = reading.intent.as_ref().filter(|i| i.action == "viewpoint") {
            self.act(intent, command, &room, reading.understood.clone())?
        } else if self.game().perception().is_some() && crate::noticed::is_look_line(command) {
            self.notice_on_look()?;
            let words = self
                .here()
                .and_then(|r| self.game().view_in(&r))
                .map(|v| v.narrator_words())
                .unwrap_or_default();
            Report::change(words, None)
        } else if narrates && crate::noticed::is_look_line(command) {
            let seen = self.notice_on_look()?;
            let words = crate::noticed::look_words(
                from.as_ref().map_or("", |room| string(room, "name")),
                &crate::noticed::names(&self.records, &seen),
            );
            Report::change(words, None)
        } else if let Some(refusal) = &reading.refusal {
            Report {
                note: note_of(&reading),
                ..Report::refuse(refusal.clone(), reading.understood.clone())
            }
        } else if let Some((kind, amount)) = &reading.wound {
            self.wound(kind, *amount as i64, reading.understood.clone())?
        } else if let Some((ability, penalty)) = &reading.attempt {
            self.attempt(ability, *penalty as i64, reading.understood.clone())?
        } else if let Some(intent) = &reading.intent {
            self.act(intent, command, &room, reading.understood.clone())?
        } else {
            Report::read(note_of(&reading), None)
        };

        let mut report = self.answered_by_the_world(report, &reading, from.as_ref())?;
        if self.floors_fall()? {
            report.note.extend(self.collapse_note());
        }
        let stayed = self.here().map(|room| id(&room)) == from.as_ref().map(id);
        let looked = narrates && crate::noticed::is_look_line(command);
        if narrates && stayed && !looked && report.change.is_some() && !self.over() {
            self.notice_in_time(self.round)?;
        }
        Ok(Report {
            resolved_by: reading.resolved_by.clone(),
            ..report
        })
    }

    /// `/end`: the story ends on its due ending, or the line is refused
    /// while none is due.
    fn end_line(&mut self, command: &str) -> Result<Report, Error> {
        let understood = Some("end -> the story".to_string());
        if !self.end_the_story()? {
            self.engine_refused = true;
            let refusal = Refusal::nothing_due(command);
            return Ok(Report {
                resolved_by: Some("grammar".into()),
                ..Report::refuse(refusal.reason(), understood)
            });
        }
        let ended = self.ending_of_the_arc().unwrap_or_default();
        Ok(Report {
            note: vec![format!("the story is over: {ended}")],
            resolved_by: Some("grammar".into()),
            ..Report::change("ended the story".into(), understood)
        })
    }

    /// `Playthrough::Refusal.over`, out of `Playthrough::EndNotice`.
    fn over_refusal(&self, command: &str) -> Refusal {
        let person = self.player().map(|row| person_of(&row));
        Refusal::over(self.game().ended(), person.as_ref(), command)
    }

    /// The room as the grammar reads it: the classifier's four closed sets.
    pub fn room(&self) -> Room {
        room_of(&self.records, self.playthrough)
    }

    fn story_protagonist(&self) -> Option<i64> {
        story_protagonist(&self.records, self.story_id())
    }

    /// `LocationConnection.walked`: the doorway from one room into another.
    fn walked(&self, origin: Option<&Row>, destination: Option<&Row>) -> Option<Row> {
        let (origin, destination) = (id(origin?), id(destination?));
        self.records
            .first("location_connections", |edge| {
                int(edge, "location_id") == Some(origin)
                    && int(edge, "connected_location_id") == Some(destination)
            })
            .cloned()
    }

    /// `LocationConnection#open_for?`.
    fn open_for(&self, edge: &Row) -> bool {
        open_for(&self.records, self.playthrough, edge)
    }

    // --- acting on it ------------------------------------------------------

    fn act(
        &mut self,
        intent: &Intent,
        command: &str,
        room: &Room,
        understood: Option<String>,
    ) -> Result<Report, Error> {
        if let Some(refusal) = self.refusal_for(intent, command, room) {
            self.engine_refused = true;
            let reason = [
                Some(refusal.reason()),
                row_written(&refusal.kind).map(str::to_string),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            return Ok(Report::refuse(reason, understood));
        }

        if intent.action == "viewpoint" && self.game().perception().is_some() {
            let (_, words) = self.play_view_action(command)?;
            let scene = self.write_scene(
                vec![
                    (
                        "location_id",
                        int(self.game().row, "current_location_id")
                            .map_or(Value::Null, Value::from),
                    ),
                    ("description", Value::from(words.clone())),
                    ("engine_fact", Value::from(words.clone())),
                    (
                        "story_timestamp",
                        Value::from(self.story_now() + ACTION_MINUTES * 60),
                    ),
                ],
                &[],
            )?;
            self.update(
                "playthroughs",
                self.playthrough,
                vec![("current_scene_id", Value::from(scene))],
            )?;
            return Ok(Report::change(words, understood));
        }
        if let Some(choice) = &intent.physical {
            return self.physical(choice, understood);
        }
        if let Some(Record::Place(destination)) = &intent.destination {
            return self.stand_in(destination.id, understood);
        }
        if let Some(Record::Person(person)) = &intent.speaker {
            if intent.action == "attack" {
                return self.attack(person.id, understood);
            }
            return self.talk(person.id, understood);
        }
        if let Some(Record::Thing(thing)) = &intent.item {
            return match intent.action.as_str() {
                "examine" => self.recite(thing.id, understood),
                "throw" => self.throw_it(thing.id, intent.at.as_ref(), understood),
                "drop" => self.drop(thing.id, understood),
                _ => self.take(thing.id, understood),
            };
        }
        Ok(Report::refuse(
            format!(
                "`{}` does not move anything: it is answered in prose, and this mode writes \
                 none. Nothing changed.",
                intent.action
            ),
            understood,
        ))
    }

    /// `Playthrough::Turn#refusal_for`: the reading first, the game and its
    /// closed doorways second.
    pub(crate) fn refusal_for(
        &self,
        intent: &Intent,
        command: &str,
        room: &Room,
    ) -> Option<Refusal> {
        if intent.action == "viewpoint" && self.game().perception().is_some() {
            return self
                .planned_view_action(command)
                .err()
                .and_then(|why| Refusal::new("unplayable", command, &why, None).ok());
        }
        if self.game().perception().is_some() {
            if let Some(Record::Thing(thing)) = &intent.item {
                if !thing.carried
                    && !self.perception_sees(crate::perception::state::Kind::Item, thing.id)
                {
                    return Refusal::new("unplayable", command, "The item is not in view.", None)
                        .ok();
                }
            }
        }
        if intent.refused() {
            let grammar = crate::grammar::Grammar::new(room);
            if let Some(kept) = grammar.guarded(command) {
                let thing = kept.item.as_ref()?;
                let fact = crate::refusal::still_needed(thing, &kept.kind);
                return Refusal::new("unplayable", command, &fact, None).ok();
            }
            if intent.action == "move" && intent.reached_for_nothing() {
                if let Some(fact) = grammar.fallen_named(command) {
                    return Refusal::new("unplayable", command, &fact, None).ok();
                }
            }
            let named = grammar.carried_named(command);
            return Refusal::for_intent(
                intent,
                command,
                &room.offered_for(&intent.action),
                &room.items_carried(),
                named.as_ref(),
            );
        }
        let destination = match (&intent.destination, &intent.at) {
            (Some(Record::Place(place)), _) => Some(place.id),
            (None, Some(Record::Place(place))) if intent.is_throw() => Some(place.id),
            _ => None,
        };
        if let Some(destination) = destination {
            let here = self.here();
            let far = self.records.find("locations", destination).cloned();
            if let Some(edge) = self.walked(here.as_ref(), far.as_ref()) {
                if !self.open_for(&edge) {
                    let fact = format!(
                        "The way to {} is {}. Open it before crossing or throwing anything \
                         through it.",
                        far.as_ref().map_or("", |room| string(room, "name")),
                        if text(&edge, "barrier") == Some("keyed") {
                            "locked"
                        } else {
                            "jammed"
                        }
                    );
                    return Refusal::new("unplayable", command, &fact, None).ok();
                }
            }
        }
        Refusal::unplayable(
            &intent.action,
            self.player_id().is_some(),
            self.here().is_some(),
            command,
        )
        .or_else(|| self.cannot_carry(intent, command, room))
    }

    /// The carrying gate, in a world that turns it on: a take, a throw or a
    /// wear of a thing lying here (each picks it up first), or a break, of a
    /// thing the player could not then hold, is refused before anything is
    /// thrown or moved.
    fn cannot_carry(&self, intent: &Intent, command: &str, room: &Room) -> Option<Refusal> {
        let thing = match (&intent.physical, &intent.item) {
            (Some(choice), _) if choice.kind == "break" => choice.item.as_ref()?,
            (Some(choice), _) if choice.kind == WEAR => {
                choice.item.as_ref().filter(|thing| !thing.carried)?
            }
            (None, Some(Record::Thing(thing)))
                if !thing.carried && (intent.action == "take" || intent.is_throw()) =>
            {
                thing
            }
            _ => return None,
        };
        if !crate::carry::limited(&self.records, self.story_id()) {
            return None;
        }
        let player = self.player()?;
        let strength = int(&player, "strength")?;
        let row = self.records.find("items", thing.id)?;
        let game = self.game();
        let carried = game.carried();
        let refused = crate::carry::fits_row(row, strength, &carried).err()?;
        let held: Vec<(Thing, crate::carry::Place)> = crate::carry::arranged(&carried, strength)
            .into_iter()
            .map(|(row, place)| (thing_of(row, true), place))
            .collect();
        Some(Refusal::cannot_carry(
            command,
            &thing_of(row, false),
            refused,
            strength,
            &held,
            &room.items_carried(),
        ))
    }

    /// The move with no model: the row moves and the room stays unwritten.
    fn stand_in(&mut self, destination: i64, understood: Option<String>) -> Result<Report, Error> {
        let from = self.here();
        let destination = self.entry_from(from.as_ref().map(id), destination);
        let room = self.row("locations", destination)?;
        self.snapshot_room(Some(&room))?;
        self.enter_perception(destination)?;
        self.on_arrival(&room, from.as_ref())?;
        let reacted = self.reactions(&room, None)?;
        self.notice_on_arrival(&room)?;
        self.stand_the_party_in(destination)?;
        let stub = text(&room, "detail_level") == Some("stub");
        let mut report = Report::change(
            format!(
                "moved: {} -> {}{}",
                from.as_ref().map_or("nowhere", |room| string(room, "name")),
                string(&room, "name"),
                if stub {
                    " (a stub -- nobody has written this room, and no-model mode cannot)"
                } else {
                    ""
                }
            ),
            understood,
        );
        report.note = reacted
            .iter()
            .filter(|reaction| reaction.status == "applied")
            .map(|reaction| format!("someone here: {}", reaction.fact))
            .collect();
        Ok(report)
    }

    /// `Location::Interior.way_in`: a laid-out place is walked into at its
    /// entry room, its first room with a box, and anything else at itself.
    /// A town's buildings are places inside it with no box of their own,
    /// and never its way in.
    fn way_in(&self, location: i64) -> i64 {
        let Some(place) = self.records.find("locations", location) else {
            return location;
        };
        let interior = int(place, "width").is_some() && int(place, "depth").is_some();
        let placed = plan::box_of(place).is_some();
        if !interior || placed {
            return location;
        }
        self.records
            .first("locations", |room| {
                int(room, "parent_location_id") == Some(location) && plan::box_of(room).is_some()
            })
            .map_or(location, id)
    }

    /// Where a walk from `origin` into `destination` stands: the room inside
    /// `destination` the doorway from `origin` leads to, where laying the
    /// place out moved that doorway onto one of its rooms (a town moves a
    /// building's door onto the street it fronts), and [`Mechanics::way_in`]
    /// otherwise. So the first walk through a door stands where every later
    /// walk through it does.
    pub(crate) fn entry_from(&self, origin: Option<i64>, destination: i64) -> i64 {
        let inside = |room: i64| {
            room != destination && crate::ways::inside(&self.records, room, destination)
        };
        let through = origin
            .filter(|origin| !inside(*origin) && *origin != destination)
            .and_then(|origin| {
                let edges = self.records.select("location_connections", |edge| {
                    int(edge, "location_id") == Some(origin)
                });
                let direct = edges
                    .iter()
                    .any(|edge| int(edge, "connected_location_id") == Some(destination));
                (!direct)
                    .then(|| {
                        edges
                            .iter()
                            .filter_map(|edge| int(edge, "connected_location_id"))
                            .filter(|room| inside(*room))
                            .min()
                    })
                    .flatten()
            });
        through.unwrap_or_else(|| self.way_in(destination))
    }

    /// Everybody in this game who walked into a place before it had rooms
    /// and is still standing in the place itself, now that it has them,
    /// stood in the room the door they took now leads to, as the party is
    /// ([`Mechanics::entry_from`]): the room their last walk into it set out
    /// from leads to, or the place's way in. Nobody is left where the party
    /// can never go. Returns who was moved, by `playthrough_npc_states` id.
    pub(crate) fn settle_strays(&mut self) -> Result<Vec<i64>, Error> {
        let strays: Vec<(i64, i64, i64)> = {
            let game = self.game();
            game.own("playthrough_npc_states")
                .into_iter()
                .filter_map(|state| {
                    let place = int(state, "location_id")?;
                    let who = int(state, "character_id")?;
                    let walked_from = game
                        .own("playthrough_volitions")
                        .into_iter()
                        .filter(|act| {
                            int(act, "character_id") == Some(who)
                                && text(act, "chosen") == Some(&format!("move:{place}"))
                        })
                        .max_by_key(|act| id(act))
                        .and_then(|act| int(act, "location_id"));
                    let room = self.entry_from(walked_from, place);
                    (room != place).then_some((id(state), place, room))
                })
                .collect()
        };
        let mut moved = Vec::new();
        for (state, _, room) in strays {
            self.update(
                "playthrough_npc_states",
                state,
                vec![("location_id", Value::from(room))],
            )?;
            moved.push(state);
        }
        Ok(moved)
    }

    /// `Playthrough::Turn#stand_in!`: the followers walk with the party, and
    /// the party stands in the room.
    fn stand_the_party_in(&mut self, destination: i64) -> Result<(), Error> {
        let followers: Vec<i64> = {
            let game = self.game();
            let followers: Vec<i64> = game.followers().iter().map(|who| id(who)).collect();
            game.own("playthrough_npc_states")
                .into_iter()
                .filter(|row| int(row, "character_id").is_some_and(|who| followers.contains(&who)))
                .map(id)
                .collect()
        };
        for row in followers {
            self.update(
                "playthrough_npc_states",
                row,
                vec![("location_id", Value::from(destination))],
            )?;
        }
        self.update(
            "playthroughs",
            self.playthrough,
            vec![("current_location_id", Value::from(destination))],
        )
    }

    fn take(&mut self, item: i64, understood: Option<String>) -> Result<Report, Error> {
        let row = self.row("items", item)?;
        let was = int(&row, "location_id").and_then(|room| self.records.find("locations", room));
        let was = was.map_or("nowhere".to_string(), |room| {
            string(room, "name").to_string()
        });
        self.update(
            "items",
            item,
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("character_id", Value::Null),
                ("location_id", Value::Null),
                ("x", Value::Null),
                ("y", Value::Null),
                ("within_id", Value::Null),
                ("how", Value::Null),
            ],
        )?;
        let taker = self
            .player()
            .map(|who| string(&who, "fullname").to_string())
            .unwrap_or_default();
        Ok(Report::change(
            format!(
                "took: {} (was lying in {was}, now carried by {taker})",
                string(&row, "name")
            ),
            understood,
        ))
    }

    fn drop(&mut self, item: i64, understood: Option<String>) -> Result<Report, Error> {
        let row = self.row("items", item)?;
        let here = self
            .here()
            .ok_or_else(|| Error::Database("a drop with nowhere to stand".into()))?;
        let rolled = self.land(item, &here, Landing::Dropped, None)?;
        let dropper = self.player().map_or("the party".to_string(), |who| {
            string(&who, "fullname").to_string()
        });
        let name = string(&row, "name");
        let room = string(&here, "name");
        let mut report = Report::change(
            if rolled.is_some_and(|rolled| rolled.broke) {
                format!("dropped: {name} (was carried by {dropper}, and broke in {room})")
            } else {
                format!("dropped: {name} (was carried by {dropper}, now lying in {room})")
            },
            understood,
        );
        report.note = break_note(&row, Landing::Dropped, &here, rolled);
        report.break_roll = rolled;
        Ok(report)
    }

    /// A thing coming to rest on the floor of `room`, the way `landing` says
    /// it came down, at `spot` when the engine worked out where and at a spot
    /// rolled for this game otherwise: this game's copy lies there, or, when
    /// the break die comes up at or under its share, it breaks and lies
    /// nowhere. The die is thrown out of a generator keyed on the thing, with
    /// a kind of its own; none is thrown for a thing that never breaks, or for
    /// one of the world's own rows, which no typed line may spend.
    fn land(
        &mut self,
        item: i64,
        room: &Row,
        landing: Landing,
        spot: Option<Spot>,
    ) -> Result<Option<Break>, Error> {
        let row = self.row("items", item)?;
        let share = physics::share(text(&row, "fragility"), landing, text(room, "surface"))
            .filter(|_| int(&row, "playthrough_id").is_some());
        let rolled = share.map(|share| {
            let mut rng = self.generator(self.story_now(), item, roll::BREAK);
            physics::break_roll(share, &mut rng)
        });
        if rolled.is_some_and(|rolled| rolled.broke) {
            self.spend(item, physics::BROKEN)?;
        } else {
            let spot = spot.or_else(|| self.spot_in_a_game(room, item));
            self.lay(item, room, spot)?;
        }
        Ok(rolled)
    }

    /// How a thing thrown through the way into `room` came down: it fell
    /// when the doorway is a fall that would throw dice at this world's
    /// gravity, and was thrown otherwise.
    fn landing_through(&self, here: &Row, room: &Row) -> Landing {
        let falls = self
            .walked(Some(here), Some(room))
            .filter(|edge| text(edge, "hazard") == Some(physics::FALL))
            .and_then(|_| physics::storeys(plan::storey(here), plan::storey(room)))
            .and_then(|storeys| physics::dice(storeys, self.gravity().as_deref()));
        if falls.is_some() {
            Landing::Fell
        } else {
            Landing::Thrown
        }
    }

    /// `Playthrough::Turn#put_down!`: this game's copy lies in a room, at a
    /// spot rolled for this game.
    fn put_down(&mut self, item: i64, room: &Row) -> Result<(), Error> {
        let spot = self.spot_in_a_game(room, item);
        self.lay(item, room, spot)
    }

    /// This game's copy of a thing lies in a room, at `spot`.
    fn lay(&mut self, item: i64, room: &Row, spot: Option<Spot>) -> Result<(), Error> {
        self.update(
            "items",
            item,
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("character_id", Value::Null),
                ("location_id", Value::from(id(room))),
                ("x", spot.map_or(Value::Null, |spot| Value::from(spot.x))),
                ("y", spot.map_or(Value::Null, |spot| Value::from(spot.y))),
                ("worn", Value::Bool(false)),
            ],
        )
    }

    /// `Location::Placement.in_a_game` for a thing.
    fn spot_in_a_game(&self, room: &Row, item: i64) -> Option<crate::boxes::Spot> {
        if let Some(state) = self.game().perception() {
            return state
                .player
                .filter(|s| s.room == id(room))
                .map(|s| s.cell());
        }
        spot::on_floor(
            int(room, "story_id").unwrap_or_default(),
            room,
            spot::Record::Item(item),
            Some(spot::Game {
                playthrough_id: self.playthrough,
                story_now: self.story_now(),
            }),
        )
    }

    /// What is written on a thing, out of the records.
    fn recite(&mut self, item: i64, understood: Option<String>) -> Result<Report, Error> {
        let row = self.row("items", item)?;
        let definite = thing_of(&row, false).definite_name();
        if !flag(&row, "readable") {
            return Ok(Report::refuse(
                format!(
                    "there is nothing written on {definite}. Looking at something that has no \
                     writing on it is prose, and this mode writes none. Nothing changed."
                ),
                understood,
            ));
        }
        let Some(words) = text(&row, "inscription").filter(|words| !crate::text::is_blank(words))
        else {
            return Ok(Report::refuse(
                format!(
                    "{definite} has writing on it and the records do not hold the words yet. \
                     Writing them down is one model call (Item::Inscriber) and this mode makes \
                     none here. Read it in the browser once and it is a record from then on."
                ),
                understood,
            ));
        };
        Ok(Report::read(
            vec![
                format!("reads: {}", string(&row, "name")),
                format!("  {words}"),
            ],
            understood,
        ))
    }

    /// Swinging at somebody, through the engine's own writer. A body with
    /// no stat block is refused here, and the world still answers.
    fn attack(&mut self, target: i64, understood: Option<String>) -> Result<Report, Error> {
        let Some(who) = self.player() else {
            return Ok(Report::refuse(
                "this playthrough has no protagonist, so there is nobody to swing".into(),
                understood,
            ));
        };
        if !stat_block(&who) {
            return Ok(Report::refuse(
                format!(
                    "{} has no stat block, so there is no hit die to hit with. \
                     `rake game:backfill_stat_blocks` rolls one, offline",
                    string(&who, "fullname")
                ),
                understood,
            ));
        }
        let target = self.row("characters", target)?;
        let here = self
            .here()
            .ok_or_else(|| Error::Database("a blow with nowhere to stand".into()))?;
        match self.strike(&who, &target, &here, None)? {
            Some(blow) => Ok(Report::change(format!("struck: {blow}"), understood)),
            None => Ok(Report::refuse(
                format!(
                    "{} has no stat block, so there is no body to hurt. \
                     `rake game:backfill_stat_blocks` rolls one, offline",
                    string(&target, "fullname")
                ),
                understood,
            )),
        }
    }

    /// Throwing something, through `Playthrough::Turn#throw_item!`: a
    /// strength check less the thing's bulk, and where it lands. A failed
    /// lift is a played turn with nothing moved, not a refusal.
    fn throw_it(
        &mut self,
        item: i64,
        at: Option<&Record>,
        understood: Option<String>,
    ) -> Result<Report, Error> {
        let (Some(thrower), Some(at)) = (self.player(), at) else {
            return Err(Error::Database("a throw with no thrower or no aim".into()));
        };
        let row = self.row("items", item)?;
        let name = string(&row, "name").to_string();
        let target = at.label();
        let thrown_die = text(&row, "bulk").and_then(|bulk| {
            let physics = crate::data::physics();
            let penalty = physics.bulk.iter().find(|(row, _)| row == bulk)?.1?;
            let die = physics.thrown_damage.iter().find(|(row, _)| row == bulk)?.1;
            Some((penalty, die))
        });
        let Some((penalty, die)) = thrown_die else {
            let attempt = format!("threw: {name} at {target}");
            return Ok(Report::read(
                vec![
                    attempt,
                    "it does not move for anybody, so no die was thrown".into(),
                ],
                understood,
            ));
        };
        let mut rng = self.generator(self.story_now(), item, roll::THROW);
        let Some(check) = self.thrown(check_ability(&thrower, "strength", penalty, &mut rng))
        else {
            return Ok(Report::refuse(
                format!(
                    "{} has no abilities, so there is no strength to throw with. \
                     `rake game:backfill_stat_blocks` rolls them, offline",
                    string(&thrower, "fullname")
                ),
                understood,
            ));
        };
        let attempt = format!("threw: {name} at {target} -- {check}");
        if !check.passed() {
            return Ok(Report::read(
                vec![
                    attempt,
                    "the lift failed: nothing was thrown and no row moved".into(),
                ],
                understood,
            ));
        }
        let measured = physics::range(
            text(&row, "bulk"),
            int(&thrower, "strength").unwrap_or_default(),
            self.gravity().as_deref(),
        )
        .map(|range| self.measure(range, at, &thrower))
        .transpose()?;
        let reach = measured.map(|(reach, _)| reach);
        let short = measured.and_then(|(_, short)| short);
        let rolled;
        let floor;
        let landed = match (at, short) {
            (_, Some(spot)) => {
                let here = self
                    .here()
                    .ok_or_else(|| Error::Database("a throw with nowhere to stand".into()))?;
                rolled = self.land(item, &here, Landing::Thrown, Some(spot))?;
                floor = (Landing::Thrown, here.clone());
                let (range, distance) = reach
                    .map(|reach| (reach.range, reach.distance.unwrap_or_default()))
                    .unwrap_or_default();
                let aim = match at {
                    Record::Person(person) => person.fullname.clone(),
                    _ => "the way out".to_string(),
                };
                let lying = if rolled.is_some_and(|rolled| rolled.broke) {
                    "broke".to_string()
                } else {
                    format!("is lying in {}", string(&here, "name"))
                };
                format!(
                    "it fell short, carrying {} of the {} to {aim}, hit nobody and {lying}",
                    count(range, "pace"),
                    count(distance, "pace")
                )
            }
            (Record::Person(person), None) => {
                let here = self
                    .here()
                    .ok_or_else(|| Error::Database("a throw with nowhere to stand".into()))?;
                rolled = self.land(item, &here, Landing::Thrown, None)?;
                floor = (Landing::Thrown, here.clone());
                let damage = roll::die(die, &mut rng);
                let target_row = self.row("characters", person.id)?;
                let blow = self.strike(&thrower, &target_row, &here, Some(damage))?;
                let game = self.playthrough;
                let struck = blow.and_then(|_| {
                    self.records
                        .table("playthrough_blows")
                        .iter()
                        .rev()
                        .find(|row| int(row, "playthrough_id") == Some(game))
                        .cloned()
                });
                let lying = if rolled.is_some_and(|rolled| rolled.broke) {
                    "broke"
                } else {
                    "is lying at their feet"
                };
                match struck {
                    Some(blow) => {
                        let condition = Condition {
                            hp: int(&blow, "hp_after").unwrap_or_default(),
                            max: self.game().max_hp(&target_row).unwrap_or_default(),
                        };
                        format!(
                            "it hit {who} for {} and {lying}; {who} is {}",
                            int(&blow, "damage").unwrap_or_default(),
                            condition.in_words(),
                            who = person.fullname
                        )
                    }
                    None => format!(
                        "it hit {} and {lying}; there is no stat block to hurt",
                        person.fullname
                    ),
                }
            }
            (Record::Place(place), None) => {
                let room = self.row("locations", place.id)?;
                let here = self
                    .here()
                    .ok_or_else(|| Error::Database("a throw with nowhere to stand".into()))?;
                let landing = self.landing_through(&here, &room);
                rolled = self.land(item, &room, landing, None)?;
                floor = (landing, room);
                if rolled.is_some_and(|rolled| rolled.broke) {
                    format!("it went through into {} and broke", place.name)
                } else {
                    format!("it went through and is lying in {}", place.name)
                }
            }
            _ => {
                return Err(Error::Database(
                    "a throw at something that is not an aim".into(),
                ))
            }
        };
        let mut note = vec![attempt];
        note.extend(reach.map(|reach| range_note(&row, reach, &target, self.gravity())));
        note.extend(break_note(&row, floor.0, &floor.1, rolled));
        Ok(Report {
            understood,
            change: Some(landed),
            note,
            reach,
            break_roll: rolled,
            ..Report::default()
        })
    }

    /// A throw's range held against the room it was thrown in: the paces from
    /// where the thrower stands to what the thing was thrown at, and where it
    /// comes down when it carries less far. Nothing is measured, and the
    /// range is only told, in a room with no box, or at a way out with no
    /// doorway in this room's walls (a stair, a window, a way out of a
    /// building's room to a place that stands on its own). A way out of a
    /// room that stands on its own leaves at the cell of its door
    /// (`layout::doors_of`), and a way with no door cell is only told.
    fn measure(
        &self,
        range: i64,
        at: &Record,
        thrower: &Row,
    ) -> Result<(Reach, Option<Spot>), Error> {
        let told = (
            Reach {
                range,
                distance: None,
            },
            None,
        );
        let Some((here, room)) = self
            .here()
            .and_then(|here| plan::box_of(&here).map(|room| (here, room)))
        else {
            return Ok(told);
        };
        let from = self.stands_at(thrower, &here, &room);
        let to = match at {
            Record::Person(person) => {
                let target = self.row("characters", person.id)?;
                Some((self.stands_at(&target, &here, &room), 0))
            }
            Record::Place(place) if layout::stands_alone(&here) => {
                let way = self.records.first("location_connections", |edge| {
                    int(edge, "location_id") == Some(id(&here))
                        && int(edge, "connected_location_id") == Some(place.id)
                });
                way.and_then(|way| {
                    layout::doors_of(&self.records, self.story_id(), &here)
                        .into_iter()
                        .find(|(found, _)| *found == id(way))
                        .and_then(|(_, door)| door)
                })
                .map(|door| (door.cell, 1))
            }
            Record::Place(place) => {
                let other = self.row("locations", place.id)?;
                if crate::region::shaped(&here) || crate::region::shaped(&other) {
                    if int(&here, "parent_location_id") != int(&other, "parent_location_id") {
                        None
                    } else {
                        crate::region::Region::of(&here)
                            .expect("validated floor shape")
                            .zip(crate::region::Region::of(&other).expect("validated floor shape"))
                            .and_then(|(a, b)| a.beside_door(&b, from))
                            .map(|beside| (beside, 1))
                    }
                } else {
                    plan::box_of(&other)
                        .filter(|_| !layout::stands_alone(&other))
                        .and_then(|other| physics::by_the_way_out(&room, &other, from))
                        .map(|beside| (beside, 1))
                }
            }
            _ => None,
        };
        let Some((to, through)) = to else {
            return Ok(told);
        };
        let reach = Reach {
            range,
            distance: Some(physics::paces(from, to) + through),
        };
        let landing = reach.short().then(|| {
            let landing = spot::along(from, to, range);
            if crate::region::shaped(&here) {
                crate::region::Region::of(&here)
                    .expect("validated floor shape")
                    .expect("placed room")
                    .clamp(landing)
            } else {
                landing
            }
        });
        Ok((reach, landing))
    }

    /// Where somebody stands in a laid-out room: the spot their row keeps,
    /// when it keeps one in this room, and otherwise the one
    /// `Location::Placement.in_a_game` would roll them for this game at this
    /// moment, which is worked out and never written (the player's never is).
    fn stands_at(&self, who: &Row, here: &Row, room: &crate::boxes::Box) -> Spot {
        if let Some(state) = self.game().perception() {
            let position = if Some(id(who)) == self.player_id() {
                state.player.map(crate::perception::state::Position::from)
            } else {
                state.people.get(&id(who)).copied().flatten()
            };
            if let Some(position) = position.filter(|p| p.room == id(here)) {
                return position.cell();
            }
        }
        let kept = match (int(who, "x"), int(who, "y")) {
            (Some(x), Some(y)) if int(who, "location_id") == Some(id(here)) => Some(Spot { x, y }),
            _ => None,
        }
        .filter(|spot| {
            if crate::region::shaped(here) {
                crate::region::Region::of(here)
                    .expect("validated floor shape")
                    .is_some_and(|r| r.contains(*spot))
            } else {
                room.contains(*spot)
            }
        });
        kept.unwrap_or_else(|| {
            spot::on_floor(
                int(here, "story_id").unwrap_or_default(),
                here,
                spot::Record::Character(id(who)),
                Some(spot::Game {
                    playthrough_id: self.playthrough,
                    story_now: self.story_now(),
                }),
            )
            .expect("a room with a box places")
        })
    }

    /// A physical attempt through `Playthrough::PhysicalAction#apply!`. A
    /// failed check is a played turn with nothing changed; an attempt the
    /// room no longer offers is refused, and the world does not answer.
    fn physical(&mut self, choice: &Choice, understood: Option<String>) -> Result<Report, Error> {
        if choice.kind == "offer" {
            let recipient = choice.recipient.as_ref().map_or(0, |person| person.id);
            return self.talk(recipient, understood);
        }
        let (status, fact) = self.apply_physical(choice)?;
        match status {
            "applied" => Ok(Report::change(fact, understood)),
            "failed" => Ok(Report::read(vec![fact], understood)),
            _ => {
                self.engine_refused = true;
                Ok(Report::refuse(fact, understood))
            }
        }
    }

    /// `Playthrough::PhysicalAction#apply!`: the attempt, if the room still
    /// offers it, and what happened, as its status (`applied`, `failed` or
    /// `rejected`) and the fact the engine states.
    pub(crate) fn apply_physical(
        &mut self,
        choice: &Choice,
    ) -> Result<(&'static str, String), Error> {
        let offered = self.room().physical_actions();
        let Some(choice) = offered.into_iter().find(|offer| offer == choice) else {
            return Ok((
                "rejected",
                "That physical action is unavailable. No item or passage changed.".into(),
            ));
        };
        let item = choice.item.as_ref().map(|thing| thing.id);
        match choice.kind.as_str() {
            "consume" => {
                let item = item.unwrap_or_default();
                let row = self.row("items", item)?;
                let healing = if text(&row, "use_kind") == Some("healing") {
                    HEALING_POINTS
                } else {
                    0
                };
                let player = self.player();
                let before = player
                    .as_ref()
                    .and_then(|who| self.condition_of(who))
                    .map(|c| c.hp);
                if before.is_none() && healing > 0 {
                    return Ok((
                        "rejected",
                        "Your condition is unavailable, so the healing item was not consumed."
                            .into(),
                    ));
                }
                if let Some(who) = &player {
                    self.mend(who, healing)?;
                }
                let gained = match (
                    before,
                    player.as_ref().and_then(|who| self.condition_of(who)),
                ) {
                    (Some(before), Some(after)) => after.hp - before,
                    _ => 0,
                };
                self.spend(item, "consumed")?;
                Ok((
                    "applied",
                    format!(
                        "You consumed {}. It is gone from your possessions. You recovered \
                         {gained} hit points.",
                        string(&row, "name")
                    ),
                ))
            }
            "burn" => {
                let item = item.unwrap_or_default();
                let name = string(&self.row("items", item)?, "name").to_string();
                self.spend(item, "burned")?;
                let tool = choice
                    .tool
                    .as_ref()
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                Ok((
                    "applied",
                    format!(
                        "You burned {name} using {tool}. The burned item is gone; you still \
                         carry {tool}."
                    ),
                ))
            }
            "unlock" | "pick" | "pry" | "force" => self.open_passage(&choice),
            "search" | "open" => self.search(&choice),
            "break" => self.snap(&choice),
            crate::divide::TEAR | crate::divide::SMASH => self.divide(&choice),
            WAIT if self.resting() => self.rest(),
            WAIT => Ok(("applied", WAITED.into())),
            WEAR => self.put_on(item.unwrap_or_default()),
            REMOVE => self.take_off(item.unwrap_or_default()),
            _ => Ok((
                "rejected",
                "The item remains in your hands until its recipient accepts it.".into(),
            )),
        }
    }

    /// Whether a `wait` here is a rest: the room is a sanctuary, nobody in
    /// it is fighting the party, and the player stands in it alive, with a
    /// stat block to mend. A wait is the same act either way, never refused.
    pub(crate) fn resting(&self) -> bool {
        let game = self.game();
        let Some(here) = game.current_location() else {
            return false;
        };
        flag(here, "sanctuary")
            && game.foes_in(Some(here)).is_empty()
            && self
                .player()
                .and_then(|who| self.condition_of(&who))
                .is_some_and(|condition| !condition.dead())
    }

    /// A rest: the player mends `REST.mends`, up to their maximum, and the
    /// game keeps its row of `playthrough_rests`, which the notice is said
    /// from. A database without the table keeps no row and says nothing.
    /// The time it takes is the told turn's to spend.
    fn rest(&mut self) -> Result<(&'static str, String), Error> {
        let who = self.player().expect("a resting player");
        let before = self
            .condition_of(&who)
            .expect("a resting player's condition");
        let after = self.mend(&who, REST.mends)?.unwrap_or(before);
        if self.store.has(store::PLAYTHROUGH_RESTS) {
            let room = int(self.game().row, "current_location_id").expect("a room to rest in");
            self.insert(
                store::PLAYTHROUGH_RESTS,
                vec![
                    ("playthrough_id", Value::from(self.playthrough)),
                    ("location_id", Value::from(room)),
                    ("recovered", Value::from(after.hp - before.hp)),
                    ("hp_after", Value::from(after.hp)),
                    ("story_timestamp", Value::from(self.story_now())),
                ],
            )?;
        }
        Ok(("applied", RESTED.into()))
    }

    /// A thing put on: one lying here is picked up as part of the same act,
    /// as a throw picks up what it throws, and then it is worn.
    fn put_on(&mut self, item: i64) -> Result<(&'static str, String), Error> {
        let row = self.row("items", item)?;
        let lying = int(&row, "location_id").is_some();
        if lying {
            self.take(item, None)?;
        }
        self.update("items", item, vec![("worn", Value::Bool(true))])?;
        Ok(("applied", put_on(&row, lying)))
    }

    /// A worn thing taken off: it stays in the party's hands.
    fn take_off(&mut self, item: i64) -> Result<(&'static str, String), Error> {
        let row = self.row("items", item)?;
        self.update("items", item, vec![("worn", Value::Bool(false))])?;
        Ok(("applied", took_off(&row)))
    }

    /// `PhysicalAction#spend!`: a thing used up leaves every place.
    fn spend(&mut self, item: i64, disposition: &str) -> Result<(), Error> {
        self.update(
            "items",
            item,
            vec![
                ("disposition", Value::from(disposition)),
                ("character_id", Value::Null),
                ("location_id", Value::Null),
                ("x", Value::Null),
                ("y", Value::Null),
                ("within_id", Value::Null),
                ("how", Value::Null),
                ("worn", Value::Bool(false)),
            ],
        )
    }

    /// `PhysicalAction#open_passage!`: a key opens a lock outright; picking,
    /// prising and forcing each take a check. The way opens both ways, for
    /// this game only, and nobody crosses it.
    fn open_passage(&mut self, choice: &Choice) -> Result<(&'static str, String), Error> {
        let Some(edge) = &choice.connection else {
            return Err(Error::Database("a passage with no doorway".into()));
        };
        let check = if choice.kind == "unlock" {
            None
        } else {
            let ability = if choice.kind == "pick" {
                "dexterity"
            } else {
                "strength"
            };
            let penalty = if choice.kind == "force" { 4 } else { 0 };
            match self.player() {
                Some(who) => self.check(&who, ability, penalty),
                None => None,
            }
        };
        if choice.kind != "unlock" && !check.as_ref().is_some_and(Check::passed) {
            let told = check.as_ref().map_or(String::new(), ToString::to_string);
            return Ok((
                "failed",
                format!(
                    "You tried to {}. {told}. The way remains closed; you stay here.",
                    crate::text::ruby_downcase(&choice.name())
                ),
            ));
        }
        let means = match choice.kind.as_str() {
            "unlock" => "key",
            "pick" => "lockpick",
            "pry" => "lever",
            _ => "force",
        };
        let forward = self.row("location_connections", edge.edge)?;
        let reverse = self
            .records
            .first("location_connections", |row| {
                int(row, "location_id") == int(&forward, "connected_location_id")
                    && int(row, "connected_location_id") == int(&forward, "location_id")
            })
            .cloned();
        let game = self.playthrough;
        for doorway in [Some(forward), reverse].into_iter().flatten() {
            let opened = self
                .records
                .first("playthrough_passages", |row| {
                    int(row, "playthrough_id") == Some(game)
                        && int(row, "location_connection_id") == Some(id(&doorway))
                })
                .is_some();
            if opened {
                continue;
            }
            self.insert(
                "playthrough_passages",
                vec![
                    ("playthrough_id", Value::from(game)),
                    ("location_connection_id", Value::from(id(&doorway))),
                    ("opened_at", Value::from(self.story_now())),
                    ("means", Value::from(means)),
                    (
                        "opened_by_item_id",
                        choice
                            .tool
                            .as_ref()
                            .map_or(Value::Null, |tool| Value::from(tool.id)),
                    ),
                ],
            )?;
        }
        let here = self
            .here()
            .map_or(String::new(), |room| string(&room, "name").to_string());
        Ok((
            "applied",
            format!(
                "You opened the way to {}.{} You have not crossed it; you remain in {here}.",
                edge.place.name,
                check.map_or(String::new(), |check| format!(" {check}."))
            ),
        ))
    }

    /// Talking is prose, and this mode writes none, unless a fixed decision
    /// stands in for the person's answer.
    fn talk(&mut self, character: i64, understood: Option<String>) -> Result<Report, Error> {
        let person = self.row("characters", character)?;
        if let Some(decision) = self.decision.clone() {
            self.decided = true;
            self.answered = Some(character);
            return self.decide_for(&person, &decision, understood);
        }
        Ok(Report::refuse(
            format!(
                "{} is here and the classifier resolved them, but talking is prose and \
                 this mode writes none. Nothing changed. Play the browser game to speak to \
                 somebody.",
                string(&person, "fullname")
            ),
            understood,
        ))
    }

    /// `Playthrough::NpcAction#choices`: token => sentence, in order.
    /// `Playthrough::NpcAction#choices`, with accepting a thing the player is offering first
    /// among them when the offer still stands.
    fn npc_choices_offering(&self, character: &Row, offered: Option<i64>) -> Vec<(String, String)> {
        let mut available = vec![(
            "none".to_string(),
            "Speak without transferring anything or changing an agreement.".to_string(),
        )];
        let game = self.game();
        let here = game.current_location();
        let present = !self.over()
            && Some(id(character)) != self.player_id()
            && int(character, "story_id") == Some(self.story_id())
            && game
                .cast_in(here)
                .iter()
                .any(|who| id(who) == id(character));
        if !present {
            return available;
        }
        let player = self
            .player()
            .map(|who| string(&who, "fullname").to_string());
        let party = player.clone().unwrap_or_else(|| "the player".to_string());
        if let Some(item) =
            offered.and_then(|item| game.carried().into_iter().find(|row| id(row) == item))
        {
            available.push((
                format!("accept:{}", id(item)),
                format!(
                    "Accept the offered {} from {}; it becomes yours.",
                    string(item, "name"),
                    player.clone().unwrap_or_default()
                ),
            ));
        }
        if let (Some(player), Some(receiver)) = (&player, game.protagonist()) {
            let carried = game.carried();
            for item in game.items_held_by(character) {
                if !crate::carry::may_hold(&self.records, self.story_id(), receiver, item, &carried)
                {
                    continue;
                }
                available.push((
                    format!("give:{}", id(item)),
                    format!("Give {} to {player}.", string(item, "name")),
                ));
            }
        }
        let foe = game
            .foes_in(here)
            .iter()
            .any(|who| id(who) == id(character));
        let state = game
            .own("playthrough_npc_states")
            .into_iter()
            .find(|row| int(row, "character_id") == Some(id(character)));
        let following = match state {
            Some(row) => flag(row, "following"),
            None => flag(character, "is_companion"),
        };
        if foe {
            available.push((
                "ceasefire".into(),
                format!("Stop fighting {party}; another attack can break the truce."),
            ));
        } else if following {
            available.push((
                "stop_following".into(),
                format!(
                    "Stay in {} when the player leaves.",
                    here.map_or("", |room| string(room, "name"))
                ),
            ));
        } else {
            available.push((
                "follow".into(),
                format!("Accompany {party} when they leave this room."),
            ));
        }
        available
    }

    /// `EngineSweep::Conversation#talk` and `Playthrough::NpcAction#apply!`:
    /// the decision applied, then reported as a change, a refusal or a note.
    fn decide_for(
        &mut self,
        character: &Row,
        decision: &str,
        understood: Option<String>,
    ) -> Result<Report, Error> {
        let mut choice = decision.to_string();
        if let Some(name) = decision.strip_prefix("give:") {
            if let Some(item) = self
                .game()
                .items_held_by(character)
                .into_iter()
                .find(|item| string(item, "name") == name)
            {
                choice = format!("give:{}", id(item));
            }
        }
        let (_, status, fact) = self.apply_npc(character, &choice, None)?;
        Ok(match status {
            "none" => Report::read(vec![fact], understood),
            "rejected" => Report::refuse(fact, understood),
            _ => Report::change(fact, understood),
        })
    }

    /// `Playthrough::NpcAction#apply!`: the one choice a person made, if it
    /// is still one of theirs, as its token, status and receipt.
    pub(crate) fn apply_npc(
        &mut self,
        character: &Row,
        choice: &str,
        offered: Option<i64>,
    ) -> Result<(String, &'static str, String), Error> {
        let who = string(character, "fullname").to_string();
        let choice = choice.to_string();
        if choice == "none" {
            return Ok((
                choice,
                "none",
                format!("{who} changes no possessions, travel agreement or ceasefire."),
            ));
        }
        if !self
            .npc_choices_offering(character, offered)
            .iter()
            .any(|(token, _)| *token == choice)
        {
            return Ok((
                choice,
                "rejected",
                "The proposed action was rejected: it is unavailable. No possessions, travel \
                 agreement or ceasefire changed."
                    .into(),
            ));
        }
        let party = self.player().map_or("the player".to_string(), |row| {
            string(&row, "fullname").to_string()
        });
        let here = self.here();
        let here_id = here.as_ref().map(id);
        let here_name = here
            .as_ref()
            .map_or(String::new(), |room| string(room, "name").to_string());
        let fact = match choice.split_once(':') {
            Some(("accept", item)) => {
                let item = item.parse::<i64>().unwrap_or_default();
                let name = string(&self.row("items", item)?, "name").to_string();
                self.update(
                    "items",
                    item,
                    vec![
                        ("character_id", Value::from(id(character))),
                        ("location_id", Value::Null),
                        ("x", Value::Null),
                        ("y", Value::Null),
                        ("within_id", Value::Null),
                        ("how", Value::Null),
                        ("worn", Value::Bool(false)),
                    ],
                )?;
                format!(
                    "{who} accepted {name}; the player no longer carries it and {who} now holds it."
                )
            }
            Some(("give", item)) => {
                let item = item.parse::<i64>().unwrap_or_default();
                let name = string(&self.row("items", item)?, "name").to_string();
                self.update(
                    "items",
                    item,
                    vec![
                        ("character_id", Value::Null),
                        ("location_id", Value::Null),
                        ("x", Value::Null),
                        ("y", Value::Null),
                        ("within_id", Value::Null),
                        ("how", Value::Null),
                        ("worn", Value::Bool(false)),
                    ],
                )?;
                format!("{who} gave {name} to {party}; the player now carries it.")
            }
            _ => {
                let at = self.location_of(character).or(here_id);
                let state = self.npc_state(character, at)?;
                match choice.as_str() {
                    "follow" => {
                        self.update(
                            "playthrough_npc_states",
                            id(&state),
                            vec![
                                ("following", Value::Bool(true)),
                                ("location_id", here_id.map_or(Value::Null, Value::from)),
                            ],
                        )?;
                        format!("{who} is now accompanying {party} and will travel with them.")
                    }
                    "stop_following" => {
                        self.update(
                            "playthrough_npc_states",
                            id(&state),
                            vec![
                                ("following", Value::Bool(false)),
                                ("location_id", here_id.map_or(Value::Null, Value::from)),
                            ],
                        )?;
                        format!("{who} stopped accompanying the player and remains in {here_name}.")
                    }
                    _ => {
                        let player = self.player_id();
                        let target = id(character);
                        let last = self
                            .game()
                            .own("playthrough_blows")
                            .into_iter()
                            .filter(|blow| {
                                int(blow, "attacker_id") == player
                                    && player.is_some()
                                    && int(blow, "target_id") == Some(target)
                            })
                            .map(id)
                            .max()
                            .unwrap_or(0);
                        self.update(
                            "playthrough_npc_states",
                            id(&state),
                            vec![
                                ("ceasefire", Value::Bool(true)),
                                ("peace_after_blow_id", Value::from(last)),
                            ],
                        )?;
                        format!(
                            "{who} stopped fighting the player. The ceasefire holds unless the \
                             player attacks again."
                        )
                    }
                }
            }
        };
        Ok((choice, "applied", fact))
    }

    /// Hurting or mending the player, through the engine's own writers.
    fn wound(
        &mut self,
        kind: &str,
        amount: i64,
        understood: Option<String>,
    ) -> Result<Report, Error> {
        let Some(who) = self.player() else {
            return Ok(Report::refuse(
                format!("this playthrough has no protagonist, so there is no body to {kind}"),
                understood,
            ));
        };
        let fullname = string(&who, "fullname").to_string();
        let Some(before) = self.game().vitals_for(&who) else {
            return Ok(Report::refuse(
                format!(
                    "{fullname} has no stat block, so there is nothing to {kind}. \
                     `rake game:backfill_stat_blocks` rolls one, offline"
                ),
                understood,
            ));
        };
        let harm = kind == "harm";
        let after = if harm {
            self.harm(&who, amount)?
        } else {
            self.mend(&who, amount)?
        }
        .expect("a body with a stat block has a condition");
        Ok(Report::change(
            format!(
                "{}: {fullname} {} -> {}{}{}",
                if harm { "harmed" } else { "mended" },
                before.in_words(),
                after.in_words(),
                if self.over() {
                    ". THIS PLAYTHROUGH IS OVER -- every line from here is refused"
                } else {
                    ""
                },
                if after.dead() && !harm {
                    " (nothing changed: death is terminal and a mend never raises the dead)"
                } else {
                    ""
                }
            ),
            understood,
        ))
    }

    /// One d20 against one of the player's abilities. It writes nothing.
    fn attempt(
        &mut self,
        ability: &str,
        penalty: i64,
        understood: Option<String>,
    ) -> Result<Report, Error> {
        let Some(who) = self.player() else {
            return Ok(Report::refuse(
                "this playthrough has no protagonist, so there is nobody to check".into(),
                understood,
            ));
        };
        let fullname = string(&who, "fullname").to_string();
        let Some(result) = self.check(&who, ability, penalty) else {
            return Ok(Report::refuse(
                format!(
                    "{fullname} has no abilities, so there is nothing to check. \
                     `rake game:backfill_stat_blocks` rolls them, offline"
                ),
                understood,
            ));
        };
        if result.impossible() {
            return Ok(Report::refuse(
                format!(
                    "{fullname} cannot do it at all: {ability} {} less a penalty of {} is {}, \
                     and no d{CHECK_DIE} comes up that low. No die was thrown.",
                    result.score,
                    result.penalty,
                    result.target()
                ),
                understood,
            ));
        }
        Ok(Report::read(vec![format!("check {result}")], understood))
    }

    /// `Playthrough::Turn#check`: seeded off the story's clock and the
    /// ability's place in the list.
    fn check(&self, character: &Row, ability: &str, penalty: i64) -> Option<Check> {
        let sequence = ABILITIES
            .iter()
            .position(|a| *a == ability)
            .map_or(0, |index| index as i64 + 1);
        let mut rng = self.generator(self.clock(), sequence, 0);
        self.thrown(check_ability(character, ability, penalty, &mut rng))
    }

    // --- bodies --------------------------------------------------------------

    /// `Playthrough::Vitals.instantiate!`: this game's row for a body, made
    /// at full health the first time. None for a body with no stat block.
    fn vitals_row(&mut self, character: &Row) -> Result<Option<Row>, Error> {
        if !stat_block(character) {
            return Ok(None);
        }
        let game = self.playthrough;
        let who = id(character);
        if let Some(row) = self.records.first("playthrough_vitals", |row| {
            int(row, "playthrough_id") == Some(game) && int(row, "character_id") == Some(who)
        }) {
            return Ok(Some(row.clone()));
        }
        let full = self.game().max_hp(character);
        let row = self.insert(
            "playthrough_vitals",
            vec![
                ("playthrough_id", Value::from(game)),
                ("character_id", Value::from(who)),
                ("hp_current", Value::from(full)),
            ],
        )?;
        Ok(Some(row))
    }

    fn condition_of(&self, character: &Row) -> Option<Condition> {
        self.game().vitals_for(character)
    }

    /// `Playthrough::Turn#harm!`: the last hit point, the body letting go of
    /// what it held, and the game's end if it was the player's.
    fn harm(&mut self, character: &Row, amount: i64) -> Result<Option<Condition>, Error> {
        let Some(row) = self.vitals_row(character)? else {
            return Ok(None);
        };
        let hp = int(&row, "hp_current").unwrap_or_default();
        let after = (hp - amount).max(0);
        if after != hp {
            self.update(
                "playthrough_vitals",
                id(&row),
                vec![("hp_current", Value::from(after))],
            )?;
        }
        if after <= 0 {
            self.keep_npc_body(character)?;
            self.spill(character)?;
            if Some(id(character)) == self.player_id() {
                self.end_game(self.story_now())?;
            }
        }
        Ok(self.condition_of(character))
    }

    /// `Playthrough::Turn#mend!`: a mend never raises the dead.
    fn mend(&mut self, character: &Row, amount: i64) -> Result<Option<Condition>, Error> {
        let Some(row) = self.vitals_row(character)? else {
            return Ok(None);
        };
        let hp = int(&row, "hp_current").unwrap_or_default();
        if hp <= 0 {
            return Ok(self.condition_of(character));
        }
        let after = (hp + amount).min(self.game().max_hp(character).unwrap_or(hp));
        if after != hp {
            self.update(
                "playthrough_vitals",
                id(&row),
                vec![("hp_current", Value::from(after))],
            )?;
        }
        Ok(self.condition_of(character))
    }

    /// `Playthrough#end!`.
    fn end_game(&mut self, at: i64) -> Result<(), Error> {
        if self.over() {
            return Ok(());
        }
        self.update(
            "playthroughs",
            self.playthrough,
            vec![("ended_at", Value::from(at))],
        )
    }

    /// `Playthrough#location_of`.
    fn location_of(&self, character: &Row) -> Option<i64> {
        if int(character, "story_id") != Some(self.story_id()) {
            return None;
        }
        let game = self.playthrough;
        let who = id(character);
        if let Some(state) = self.records.first("playthrough_npc_states", |row| {
            int(row, "playthrough_id") == Some(game) && int(row, "character_id") == Some(who)
        }) {
            return int(state, "location_id");
        }
        if Some(who) == self.player_id() || flag(character, "is_companion") {
            return int(self.game().row, "current_location_id");
        }
        int(character, "location_id")
    }

    /// `Playthrough#keep_npc_body!`: a body stays where it fell, in this game.
    fn keep_npc_body(&mut self, character: &Row) -> Result<(), Error> {
        if Some(id(character)) == self.player_id() || flag(character, "is_protagonist") {
            return Ok(());
        }
        let location = self.location_of(character);
        let row = self.npc_state(character, location)?;
        self.update(
            "playthrough_npc_states",
            id(&row),
            vec![
                ("location_id", location.map_or(Value::Null, Value::from)),
                ("following", Value::Bool(false)),
            ],
        )
    }

    /// This game's row for somebody, made where they stand the first time
    /// (`find_or_create_by!`).
    fn npc_state(&mut self, character: &Row, location: Option<i64>) -> Result<Row, Error> {
        let game = self.playthrough;
        let who = id(character);
        if let Some(row) = self.records.first("playthrough_npc_states", |row| {
            int(row, "playthrough_id") == Some(game) && int(row, "character_id") == Some(who)
        }) {
            return Ok(row.clone());
        }
        self.insert(
            "playthrough_npc_states",
            vec![
                ("playthrough_id", Value::from(game)),
                ("character_id", Value::from(who)),
                ("location_id", location.map_or(Value::Null, Value::from)),
            ],
        )
    }

    /// `Playthrough::Turn#spill!`: what a body held lies where it fell.
    fn spill(&mut self, character: &Row) -> Result<(), Error> {
        let Some(room) = self.location_of(character) else {
            return Ok(());
        };
        let room = self.row("locations", room)?;
        let held: Vec<i64> = self
            .game()
            .items_held_by(character)
            .iter()
            .map(|item| id(item))
            .collect();
        for item in held {
            self.put_down(item, &room)?;
        }
        Ok(())
    }

    // --- the world's turn ----------------------------------------------------

    /// `Story#catch_up_world!`: the mechanics that have come due, then every
    /// scheduled event the clock has passed.
    fn catch_up_world(&mut self) -> Result<(), Error> {
        let now = self.clock();
        let story = self.story_id();
        let start = self.start_time();
        let mechanics: Vec<Row> = self
            .records
            .select("world_mechanics", |row| int(row, "story_id") == Some(story))
            .into_iter()
            .cloned()
            .collect();
        for mechanic in mechanics {
            let Some(from) = int(&mechanic, "last_run_at").or(start) else {
                continue;
            };
            if now <= from {
                continue;
            }
            // `WorldMechanic::CADENCES` and `::KINDS` are the whole catalogue,
            // and the model refuses a row naming anything else, so a row that
            // does is not a world this engine can move: the turn fails, as
            // the Ruby engine's `fetch` on either table fails it.
            let Some(cadence) = text(&mechanic, "cadence").and_then(world_mechanic::cadence) else {
                return Err(Error::Database(format!(
                    "the world mechanic {} runs {:?}, which is not a cadence a world mechanic has",
                    string(&mechanic, "name"),
                    string(&mechanic, "cadence")
                )));
            };
            for at in cadence.pending_boundaries(from, now) {
                if text(&mechanic, "kind") != Some("shuffle_connections") {
                    return Err(Error::Database(format!(
                        "the world mechanic {} is of kind {:?}, which is not a kind a world mechanic has",
                        string(&mechanic, "name"),
                        string(&mechanic, "kind")
                    )));
                }
                self.shuffle_connections(&mechanic, at)?;
                self.update(
                    "world_mechanics",
                    id(&mechanic),
                    vec![("last_run_at", Value::from(at))],
                )?;
            }
        }
        let mut due: Vec<(i64, i64)> = self
            .records
            .select("world_events", |row| {
                int(row, "story_id") == Some(story)
                    && int(row, "fired_at").is_none()
                    && int(row, "scheduled_for").is_some_and(|at| at <= now)
            })
            .iter()
            .map(|row| (int(row, "scheduled_for").unwrap_or_default(), id(row)))
            .collect();
        due.sort();
        for (_, event) in due {
            self.update("world_events", event, vec![("fired_at", Value::from(now))])?;
        }
        Ok(())
    }

    /// `WorldMechanic::ShuffleConnections#run!`: the mobile rooms' doorways
    /// onto anchored rooms turned, each doorway keeping its own state and
    /// this world's games keeping the passages they opened, and one event
    /// saying what moved.
    fn shuffle_connections(&mut self, mechanic: &Row, at: i64) -> Result<(), Error> {
        let story = self.story_id();
        let mut locations: Vec<(i64, bool, String)> = self
            .records
            .select("locations", |row| int(row, "story_id") == Some(story))
            .iter()
            .map(|row| {
                (
                    id(row),
                    flag(row, "mobile"),
                    string(row, "name").to_string(),
                )
            })
            .collect();
        locations.sort_by_key(|(room, _, _)| *room);
        let ids: Vec<i64> = locations.iter().map(|(room, _, _)| *room).collect();
        let doorways: Vec<Row> = self
            .records
            .select("location_connections", |row| {
                int(row, "location_id").is_some_and(|room| ids.contains(&room))
            })
            .into_iter()
            .cloned()
            .collect();
        let graph = shuffle_connections::Graph {
            story_id: story,
            locations: locations
                .iter()
                .map(|(room, mobile, _)| (*room, *mobile))
                .collect(),
            connections: doorways
                .iter()
                .map(|row| {
                    (
                        int(row, "location_id").unwrap_or_default(),
                        int(row, "connected_location_id").unwrap_or_default(),
                    )
                })
                .collect(),
        };
        let edges = graph.anchor_edges();
        if edges.len() < 2 {
            return Ok(());
        }
        let Some(arrangement) = graph.choose_arrangement(&edges, at) else {
            return Ok(());
        };
        let rows: Vec<Row> = edges
            .iter()
            .map(|&(from, to)| {
                doorways
                    .iter()
                    .find(|row| {
                        int(row, "location_id") == Some(from)
                            && int(row, "connected_location_id") == Some(to)
                    })
                    .cloned()
                    .expect("an anchor edge is a doorway")
            })
            .collect();
        let moves: Vec<(Row, i64, i64)> = rows
            .into_iter()
            .zip(arrangement)
            .filter_map(|(edge, to)| {
                let from = int(&edge, "connected_location_id")?;
                (from != to).then_some((edge, from, to))
            })
            .collect();
        if moves.is_empty() {
            return Ok(());
        }

        let states: Vec<[Doorway; 2]> = moves
            .iter()
            .map(|(edge, _, _)| self.doorway_state(edge))
            .collect();
        for (edge, from, _) in &moves {
            let room = int(edge, "location_id").unwrap_or_default();
            self.remove_edge(room, *from)?;
        }
        for ((edge, _, to), state) in moves.iter().zip(states) {
            let room = int(edge, "location_id").unwrap_or_default();
            for ((a, b), doorway) in [(room, *to), (*to, room)].into_iter().zip(state) {
                // The doorway that stays in its room keeps the door it had
                // (`doorway_state`); the one into the room it now joins is
                // given its own, as any doorway written from a room that
                // stands on its own is.
                let mut values = doorway.values;
                let time = travel_time(&values);
                values.push(("location_id", Value::from(a)));
                values.push(("connected_location_id", Value::from(b)));
                values.push(("time_to_travel", time));
                let written = id(&self.insert("location_connections", values)?);
                doorway::record_doors(
                    &mut doorway::Rows {
                        store: self.store,
                        records: &mut self.records,
                    },
                    a,
                    Some(written),
                )?;
                for mut opening in doorway.openings {
                    opening.push(("location_connection_id", Value::from(written)));
                    self.insert("playthrough_passages", opening)?;
                }
            }
        }

        let name = |room: i64| {
            locations
                .iter()
                .find(|(id, _, _)| *id == room)
                .map_or("somewhere unrecorded".to_string(), |(_, _, name)| {
                    name.clone()
                })
        };
        let summary = moves
            .iter()
            .map(|(edge, from, to)| {
                format!(
                    "{} now opens onto {} instead of {}.",
                    name(int(edge, "location_id").unwrap_or_default()),
                    name(*to),
                    name(*from)
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let event = self.insert(
            "world_events",
            vec![
                ("world_mechanic_id", Value::from(id(mechanic))),
                ("story_id", Value::from(story)),
                ("source", Value::from("world_mechanic")),
                ("occurred_at", Value::from(at)),
                ("summary", Value::from(summary)),
            ],
        )?;
        let mut touched: Vec<i64> = moves
            .iter()
            .flat_map(|(edge, from, to)| [int(edge, "location_id").unwrap_or_default(), *from, *to])
            .collect();
        touched.sort();
        touched.dedup();
        for room in touched {
            self.insert(
                "locations_world_events",
                vec![
                    ("location_id", Value::from(room)),
                    ("world_event_id", Value::from(id(&event))),
                ],
            )?;
        }
        Ok(())
    }

    /// `ShuffleConnections#doorway_state`: what a doorway and its way back
    /// carry, and the passages every game opened through them. A way back
    /// that was never written is made from the doorway, with no hazard.
    fn doorway_state(&self, edge: &Row) -> [Doorway; 2] {
        let reverse = self
            .records
            .first("location_connections", |row| {
                int(row, "location_id") == int(edge, "connected_location_id")
                    && int(row, "connected_location_id") == int(edge, "location_id")
            })
            .cloned();
        [Some(edge.clone()), reverse].map(|row| {
            let own_side = row.as_ref().is_some_and(|row| id(row) == id(edge));
            let written = row.is_some();
            let source = row.unwrap_or_else(|| edge.clone());
            let mut columns: Vec<&str> =
                vec!["distance", "travel_method", "barrier", "key_template_id"];
            if written {
                columns.extend(["id", "created_at", "hazard", "hazard_die"]);
            }
            // Only the doorway that stays in its room keeps its door.
            if own_side {
                columns.extend(
                    crate::layout::DOOR_COLUMNS
                        .iter()
                        .filter(|column| source.contains_key(**column)),
                );
            }
            let values = columns
                .into_iter()
                .map(|column| (column, source.get(column).cloned().unwrap_or(Value::Null)))
                .collect();
            let openings = self
                .records
                .select("playthrough_passages", |passage| {
                    int(passage, "location_connection_id") == Some(id(&source))
                })
                .into_iter()
                .map(|passage| {
                    PASSAGE_COLUMNS
                        .iter()
                        .filter(|column| written || **column != "id")
                        .map(|column| {
                            (
                                *column,
                                passage.get(*column).cloned().unwrap_or(Value::Null),
                            )
                        })
                        .collect()
                })
                .collect();
            Doorway { values, openings }
        })
    }

    /// `ShuffleConnections#remove_edge`: a doorway both ways gone, its tolls
    /// kept with no doorway, its passages with it.
    fn remove_edge(&mut self, room: i64, far: i64) -> Result<(), Error> {
        let rows: Vec<i64> = self
            .records
            .select("location_connections", |row| {
                let pair = (int(row, "location_id"), int(row, "connected_location_id"));
                pair == (Some(room), Some(far)) || pair == (Some(far), Some(room))
            })
            .into_iter()
            .map(id)
            .collect();
        for row in rows {
            let tolls: Vec<i64> = self
                .records
                .select("playthrough_tolls", |toll| {
                    int(toll, "location_connection_id") == Some(row)
                })
                .into_iter()
                .map(id)
                .collect();
            for toll in tolls {
                self.update(
                    "playthrough_tolls",
                    toll,
                    vec![("location_connection_id", Value::Null)],
                )?;
            }
            let passages: Vec<i64> = self
                .records
                .select("playthrough_passages", |passage| {
                    int(passage, "location_connection_id") == Some(row)
                })
                .into_iter()
                .map(id)
                .collect();
            for passage in passages {
                self.records.remove("playthrough_passages", passage);
            }
            self.store.delete("location_connections", row)?;
            self.records.remove("location_connections", row);
        }
        Ok(())
    }

    /// `Playthrough::Fight#next_round`.
    fn next_round(&self) -> i64 {
        self.game()
            .own("playthrough_blows")
            .into_iter()
            .filter(|blow| int(blow, "scene_id").is_none())
            .filter_map(|blow| int(blow, "round"))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// `Playthrough::Mechanics#answered_by_the_world`.
    fn answered_by_the_world(
        &mut self,
        report: Report,
        reading: &Reading,
        from: Option<&Row>,
    ) -> Result<Report, Error> {
        let Some(intent) = &reading.intent else {
            return Ok(report);
        };
        if intent.refused() || self.engine_refused {
            return Ok(report);
        }

        let mut volitions = Vec::new();
        if tells(intent) {
            let here = self.here();
            volitions.extend(self.speech(here.as_ref(), addressee(intent), None)?);
        }
        let blows = self.riposte(from)?;
        volitions.extend(self.volitions(from, None)?);
        if let Some(room) = from {
            self.standing(room, "every_turn")?;
        }
        let beats = self.run_arc()?;
        let closing = self.close_fight()?;
        let tolls_before = self.tolls_before;
        let taken: Vec<String> = {
            let view = self.game();
            view.own("playthrough_tolls")
                .into_iter()
                .filter(|toll| id(toll) > tolls_before)
                .map(|toll| view.toll_to_s(toll))
                .collect()
        };
        let floors_before = self.floors_before;
        let raised: Vec<String> = {
            let view = self.game();
            view.floors_reached()
                .into_iter()
                .filter(|row| id(row) > floors_before)
                .filter_map(|row| view.floor_to_s(row))
                .collect()
        };
        let ended = if self.over() {
            self.ending_of_the_arc()
        } else {
            None
        };
        let due = if self.ending_offered() && !beats.is_empty() {
            self.due_ending()
                .and_then(|due| int(&due, "quest_outcome_id"))
                .and_then(|outcome| self.records.find("quest_outcomes", outcome))
                .map(|outcome| string(outcome, "summary").to_string())
        } else {
            None
        };
        let rests_before = self.rests_before;
        let rested: Vec<String> = {
            let view = self.game();
            view.rests()
                .into_iter()
                .filter(|row| id(row) > rests_before)
                .filter_map(|row| view.rest_to_s(row))
                .collect()
        };
        // A shout the player is not where to hear is not told.
        let acts: Vec<&Volition> = {
            let view = self.game();
            let room = int(view.row, "current_location_id");
            volitions
                .iter()
                .filter(|v| v.status == "applied")
                .filter(|v| {
                    self.records
                        .find("playthrough_volitions", v.id)
                        .is_none_or(|row| volition::told_in(&view, row, room))
                })
                .collect()
        };
        if blows.is_empty()
            && closing.is_none()
            && taken.is_empty()
            && raised.is_empty()
            && rested.is_empty()
            && beats.is_empty()
            && ended.is_none()
            && acts.is_empty()
        {
            return Ok(report);
        }

        let mut notes = report.note.clone();
        notes.extend(raised.iter().map(|raised| format!("the game: {raised}")));
        notes.extend(rested.iter().map(|rest| format!("the game: {rest}")));
        notes.extend(blows.iter().map(|blow| format!("answered: {blow}")));
        notes.extend(acts.iter().map(|act| format!("someone here: {}", act.fact)));
        notes.extend(taken.iter().map(|toll| format!("the world: {toll}")));
        notes.extend(beats.iter().map(|beat| format!("the story: {beat}")));
        if let Some(closing) = closing {
            notes.push(format!("the fight is over: {closing}"));
        }
        if let Some(ended) = ended {
            notes.push(format!("the story is over: {ended}"));
        }
        if let Some(due) = due {
            notes.push(format!("the story can end here (/end): {due}"));
        }
        Ok(Report {
            note: notes,
            ..report
        })
    }

    /// `Playthrough::Riposte#run!`: every live foe in the room the turn
    /// began in strikes the player once.
    fn riposte(&mut self, location: Option<&Row>) -> Result<Vec<String>, Error> {
        let (Some(location), Some(target)) = (location, self.player()) else {
            return Ok(Vec::new());
        };
        if self.over() {
            return Ok(Vec::new());
        }
        let foes: Vec<Row> = self
            .game()
            .foes_in(Some(location))
            .into_iter()
            .cloned()
            .collect();
        let mut blows = Vec::new();
        for foe in foes {
            if self.over() {
                break;
            }
            if let Some(blow) = self.strike(&foe, &target, location, None)? {
                blows.push(blow);
            }
        }
        Ok(blows)
    }

    /// `Playthrough::Turn#strike!`: one blow, seeded off the story's time
    /// and how many blows this game has seen. None when either body has no
    /// stat block. Returns the blow as the engine says it.
    fn strike(
        &mut self,
        attacker: &Row,
        target: &Row,
        room: &Row,
        damage: Option<i64>,
    ) -> Result<Option<String>, Error> {
        if !stat_block(attacker) {
            return Ok(None);
        }
        let sequence = SEQUENCE_OFFSET + self.game().own("playthrough_blows").len() as i64;
        let damage = damage.unwrap_or_else(|| {
            let mut rng = self.generator(self.story_now(), sequence, 0);
            roll::die(int(attacker, "hit_die").unwrap_or_default(), &mut rng)
        });
        let Some(after) = self.harm(target, damage)? else {
            return Ok(None);
        };
        self.provoke(target)?;
        let round = self.round;
        self.insert(
            "playthrough_blows",
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("attacker_id", Value::from(id(attacker))),
                ("target_id", Value::from(id(target))),
                ("location_id", Value::from(id(room))),
                ("damage", Value::from(damage)),
                ("hp_after", Value::from(after.hp)),
                ("round", Value::from(round)),
                ("sequence", Value::from(sequence)),
                ("story_timestamp", Value::from(self.story_now())),
            ],
        )?;
        Ok(Some(blow_to_s(
            string(attacker, "fullname"),
            target,
            damage,
            after.hp,
            round,
            after.max,
        )))
    }

    /// `Playthrough::Turn#provoke!`: this game remembers who was struck.
    fn provoke(&mut self, character: &Row) -> Result<(), Error> {
        let Some(row) = self.vitals_row(character)? else {
            return Ok(());
        };
        if int(&row, "provoked_at").is_none() {
            self.update(
                "playthrough_vitals",
                id(&row),
                vec![("provoked_at", Value::from(self.story_now()))],
            )?;
        }
        Ok(())
    }

    /// Somebody in the room the player stands in may speak up unasked,
    /// before the paragraph that tells it is written: each person there, in
    /// id order, takes one throw of the speech die until as many have spoken
    /// as one turn allows. The person the player is talking to does not
    /// interrupt their own exchange. The die decides whether somebody
    /// speaks; with a typed `judgment` of what [`Mechanics::speakers`] named,
    /// System One decides what, or that they say nothing after all, and a
    /// failed one leaves it to the die. Returns what was said, and remembers
    /// who said it, so that nobody who spoke also acts on this line.
    fn speech(
        &mut self,
        location: Option<&Row>,
        addressee: Option<i64>,
        judgment: Option<&Judgment>,
    ) -> Result<Vec<Volition>, Error> {
        let Some(location) = location else {
            return Ok(Vec::new());
        };
        let mut said = Vec::new();
        for (who, thrown) in self.speakers(Some(location), addressee) {
            let (token, decider) = match judgment {
                None => (Some(thrown), Decider::Die),
                Some(Judgment::Failed(reason)) => (Some(thrown), Decider::failed(Some(reason))),
                Some(judgment) => match judgment.of(id(&who)).and_then(|j| j.speech.as_ref()) {
                    Some(Ok(typed)) => (typed.clone(), Decider::SystemOne),
                    Some(Err(reason)) => (Some(thrown), Decider::failed(Some(reason))),
                    None => (Some(thrown), Decider::Die),
                },
            };
            // Saying nothing writes nothing, and leaves them their act.
            let Some(token) = token else {
                continue;
            };
            let spoken = self.deciding(decider, |m| m.apply_speech(&who, location, &token))?;
            said.push(spoken);
            self.spoke.push(id(&who));
        }
        Ok(said)
    }

    /// Who the speech die lets speak up unasked in the room the player
    /// stands in on this line, in id order and no more than one turn allows,
    /// with what the die would have each say. Nothing is written: saying
    /// something moves nothing, so what one says changes nobody else's
    /// throw. Nothing here asks a model.
    pub(crate) fn speakers(
        &self,
        location: Option<&Row>,
        addressee: Option<i64>,
    ) -> Vec<(Row, String)> {
        let Some(location) = location else {
            return Vec::new();
        };
        if self.over() {
            return Vec::new();
        }
        let cast: Vec<Row> = {
            let player = self.player_id();
            self.game()
                .cast_in(Some(location))
                .into_iter()
                .filter(|who| {
                    Some(id(who)) != player
                        && !flag(who, "is_protagonist")
                        && Some(id(who)) != addressee
                        && volition::speech_weights(text(who, "desire_pursuit")).is_some()
                })
                .cloned()
                .collect()
        };
        let mut admitted = Vec::new();
        for who in cast {
            if admitted.len() as i64 >= data::speech().max_speakers.turn {
                break;
            }
            if let Some(token) = self.speak(&who, location) {
                admitted.push((who, token));
            }
        }
        admitted
    }

    /// Writes the volition rows `body` writes as decided by `decider`.
    fn deciding<T>(&mut self, decider: Decider, body: impl FnOnce(&mut Self) -> T) -> T {
        self.decider = decider;
        let done = body(self);
        self.decider = Decider::Die;
        done
    }

    /// The speech die for one person, seeded off the story's time and who
    /// is speaking, apart from the act die, so an act it leaves alone rolls
    /// as it did before anybody spoke. On an arrival it throws over what may
    /// be said to a party walking in, at the arrival's weight of silence.
    fn speak(&self, character: &Row, location: &Row) -> Option<String> {
        let mut rng = self.generator(self.story_now(), id(character), roll::SPEECH);
        let game = self.game();
        if self.arriving.is_some() {
            return volition::throw_arrival_speech(&game, character, location, &mut rng);
        }
        let silent = data::speech().silent.turn;
        volition::throw_speech(&game, character, location, silent, &mut rng)
    }

    /// What somebody said, if it is still theirs to say, and its record
    /// either way. Saying it moves nothing.
    fn apply_speech(
        &mut self,
        character: &Row,
        location: &Row,
        chosen: &str,
    ) -> Result<Volition, Error> {
        let offered = if self.arriving.is_some() {
            volition::arrival_speech_choices(&self.game(), character, location)
        } else {
            volition::speech_choices(&self.game(), character, location)
        };
        let Some((_, fact)) = offered.into_iter().find(|(token, _)| token == chosen) else {
            let fact = format!(
                "{} was going to act and could not: the act is no longer available. \
                 Nothing moved.",
                string(character, "fullname")
            );
            return self.record_volition(character, location, chosen, "rejected", fact, "none");
        };
        let serves = volition::speech_weights(text(character, "desire_pursuit"))
            .zip(volition::speech_shape(chosen))
            .is_some_and(|(row, shape)| weight_of(row, shape) > 0);
        self.record_volition(
            character,
            location,
            chosen,
            "applied",
            fact,
            if serves { "conscious" } else { "none" },
        )
    }

    /// The people in the room the party is walking into react to it, before
    /// its arrival is written, so the arrival tells what they did: each, in
    /// id order, takes one throw of the speech die at the arrival's weight
    /// of saying nothing, until as many have spoken as an arrival allows, and
    /// whoever stays silent takes a turn on the act die instead, with a kind
    /// of its own so it throws apart from any later act. The party is
    /// counted as already standing in the room, so what needs the player
    /// present is offered. Somebody fighting the party may only speak: a foe
    /// swings, on the next line and from the riposte, and does not wander
    /// off. The followers walking in with the party are still in the room
    /// being left, so they do not react to it. With a typed `judgment` of
    /// what [`Mechanics::arrival_asked`] asked, System One decides what the
    /// die let somebody say and, pressured enough, what anybody does; a
    /// failed one leaves every reaction to the die. Returns every reaction,
    /// and remembers their rows, so the arrival claims exactly those and
    /// nobody who reacted also acts on this line.
    fn reactions(
        &mut self,
        destination: &Row,
        judgment: Option<&Judgment>,
    ) -> Result<Vec<Volition>, Error> {
        self.reactions.clear();
        if self.over() {
            return Ok(Vec::new());
        }
        let (cast, fighting) = self.reaction_cast(destination);
        self.arriving = Some(id(destination));
        let reacted = match judgment {
            Some(judgment @ Judgment::Answered(_)) => {
                self.react_as_judged(&cast, &fighting, destination, judgment)
            }
            Some(Judgment::Failed(reason)) => {
                let decider = Decider::failed(Some(reason));
                self.deciding(decider, |m| m.react(&cast, &fighting, destination))
            }
            None => self.react(&cast, &fighting, destination),
        };
        self.arriving = None;
        let reacted = reacted?;
        self.reactions = reacted.iter().map(|reaction| reaction.id).collect();
        Ok(reacted)
    }

    /// Who may react to the party walking into `destination`, in id order,
    /// and which of them are fighting it.
    fn reaction_cast(&self, destination: &Row) -> (Vec<Row>, Vec<i64>) {
        let game = self.game();
        let player = self.player_id();
        let cast = game
            .cast_in(Some(destination))
            .into_iter()
            .filter(|who| {
                Some(id(who)) != player
                    && !flag(who, "is_protagonist")
                    && (volition::speech_weights(text(who, "desire_pursuit")).is_some()
                        || weights_for(text(who, "desire_pursuit")).is_some())
            })
            .cloned()
            .collect();
        let fighting = game
            .foes_in(Some(destination))
            .iter()
            .map(|who| id(who))
            .collect();
        (cast, fighting)
    }

    /// What a typed judgment of the party walking into `destination` asks
    /// about each person who may react, in id order: the acts on offer to
    /// anybody not fighting it, and what may be said by whoever the speech
    /// die lets speak, no more than an arrival allows. The die is thrown on
    /// the room as the party finds it, before anybody reacts. Nothing is
    /// written.
    pub(crate) fn arrival_asked(&mut self, destination: &Row) -> Vec<Asked> {
        if self.over() {
            return Vec::new();
        }
        let (cast, fighting) = self.reaction_cast(destination);
        self.arriving = Some(id(destination));
        let mut speakers = 0;
        let mut asked = Vec::new();
        for who in cast {
            let speech = if speakers < data::speech().max_speakers.arrival
                && self.speak(&who, destination).is_some()
            {
                speakers += 1;
                Some(volition::arrival_speech_options(
                    &self.game(),
                    &who,
                    destination,
                ))
            } else {
                None
            };
            let acts = (!fighting.contains(&id(&who))
                && weights_for(text(&who, "desire_pursuit")).is_some())
            .then(|| volition::arrival_choices(&self.game(), &who, destination));
            if acts.is_some() || speech.is_some() {
                asked.push(Asked {
                    character: who,
                    acts,
                    speech,
                });
            }
        }
        self.arriving = None;
        asked
    }

    fn react(
        &mut self,
        cast: &[Row],
        fighting: &[i64],
        destination: &Row,
    ) -> Result<Vec<Volition>, Error> {
        let mut reacted = Vec::new();
        let mut speakers = 0;
        for who in cast {
            if self.over() {
                break;
            }
            if speakers < data::speech().max_speakers.arrival {
                if let Some(token) = self.speak(who, destination) {
                    reacted.push(self.apply_speech(who, destination, &token)?);
                    speakers += 1;
                    continue;
                }
            }
            if !fighting.contains(&id(who)) {
                reacted.extend(self.decide(who, destination)?);
            }
        }
        Ok(reacted)
    }

    /// [`Mechanics::react`] as a typed judgment answered it: whoever the die
    /// let speak says what System One chose, or, saying nothing, acts; an
    /// answer that could not be read is the die's. Everybody else not
    /// fighting the party acts, as System One chose where it was pressured
    /// enough to, and as the die throws where it was not.
    fn react_as_judged(
        &mut self,
        cast: &[Row],
        fighting: &[i64],
        destination: &Row,
        judgment: &Judgment,
    ) -> Result<Vec<Volition>, Error> {
        let mut reacted = Vec::new();
        for who in cast {
            if self.over() {
                break;
            }
            let judged = judgment.of(id(who));
            let speech = match judged.and_then(|judged| judged.speech.as_ref()) {
                Some(Ok(Some(token))) => Some((token.clone(), Decider::SystemOne)),
                Some(Err(reason)) => self
                    .speak(who, destination)
                    .map(|token| (token, Decider::failed(Some(reason)))),
                Some(Ok(None)) | None => None,
            };
            if let Some((token, decider)) = speech {
                let spoken =
                    self.deciding(decider, |m| m.apply_speech(who, destination, &token))?;
                reacted.push(spoken);
                continue;
            }
            if !fighting.contains(&id(who)) {
                let act = judged.and_then(|judged| judged.act.as_ref());
                reacted.extend(self.decide_as_judged(who, destination, act, None)?);
            }
        }
        Ok(reacted)
    }

    /// One person's act, as System One chose it where it answered pressured
    /// enough to, and otherwise the die's, saying why where it failed.
    fn decide_as_judged(
        &mut self,
        character: &Row,
        location: &Row,
        act: Option<&Result<Option<String>, String>>,
        failure: Option<&str>,
    ) -> Result<Option<Volition>, Error> {
        if let Some(Ok(Some(token))) = act {
            let token = token.clone();
            return self
                .deciding(Decider::SystemOne, |m| {
                    m.apply_volition(character, location, &token)
                })
                .map(Some);
        }
        let decider = Decider::after(act, failure);
        self.deciding(decider, |m| m.decide(character, location))
    }

    /// Who reacted to the party walking in on this line.
    fn reactors(&self) -> Vec<i64> {
        self.reactions
            .iter()
            .filter_map(|row| self.records.find("playthrough_volitions", *row))
            .filter_map(|row| int(row, "character_id"))
            .collect()
    }

    /// The acts on offer to somebody, with the party where it stands, or,
    /// while the people in the room it walks into react, already there, or,
    /// while the people in the room it walks out of settle theirs, gone.
    pub(crate) fn acts_offered(&self, character: &Row, location: &Row) -> Vec<(String, String)> {
        if self.arriving.is_some() {
            volition::arrival_choices(&self.game(), character, location)
        } else if let Some(party) = self.leaving_for {
            volition::leaving_choices(&self.game(), character, location, party)
        } else {
            volition::choices(&self.game(), character, location)
        }
    }

    /// [`Mechanics::volitions`] settled before the turn's scene is told, so
    /// its narrator is told what they did: at `at`, the story time of the
    /// scene being written, and on a move with the party counted as already
    /// in `leaving_for`. Answers the rows it wrote, by id.
    pub(crate) fn settle(
        &mut self,
        location: Option<&Row>,
        judgment: Option<&Judgment>,
        leaving_for: Option<i64>,
        at: Option<i64>,
    ) -> Result<Vec<i64>, Error> {
        self.leaving_for = leaving_for;
        self.acting_at = at;
        let settled = self.volitions(location, judgment);
        self.leaving_for = None;
        self.acting_at = None;
        Ok(settled?.iter().map(|act| act.id).collect())
    }

    /// Sets where the party is counted while the people it is walking away
    /// from are asked what they do, for a typed request built outside
    /// [`Mechanics::settle`].
    pub(crate) fn leaving_for(&mut self, party: Option<i64>) {
        self.leaving_for = party;
    }

    /// `Playthrough::Volition.run!`: everybody else in the room the turn
    /// began in takes a turn on volition's die. With a typed `judgment` of
    /// what [`Mechanics::volition_cast`] named, the act System One chose
    /// replaces the die's wherever it read the person pressured enough, and
    /// a failed one leaves every act to the die, saying why on each row.
    /// Whoever spoke up on this line, answered the player on it, or reacted
    /// to the party walking in, has made their one choice for it already.
    fn volitions(
        &mut self,
        location: Option<&Row>,
        judgment: Option<&Judgment>,
    ) -> Result<Vec<Volition>, Error> {
        let Some(location) = location else {
            return Ok(Vec::new());
        };
        let failure = match judgment {
            Some(Judgment::Failed(reason)) => Some(reason.as_str()),
            _ => None,
        };
        let mut results = Vec::new();
        for who in self.volition_cast(Some(location)) {
            let act = judgment
                .and_then(|judgment| judgment.of(id(&who)))
                .and_then(|judged| judged.act.as_ref());
            if let Some(result) = self.decide_as_judged(&who, location, act, failure)? {
                results.push(result);
            }
        }
        Ok(results)
    }

    /// Who takes a turn on volition's die in the room the turn began in, in
    /// id order: everybody there with a pursuit but the player, anybody
    /// fighting the party, and whoever already made their choice for this
    /// line.
    pub(crate) fn volition_cast(&self, location: Option<&Row>) -> Vec<Row> {
        let Some(location) = location else {
            return Vec::new();
        };
        if self.over() {
            return Vec::new();
        }
        let reacted = self.reactors();
        let game = self.game();
        let fighting: Vec<i64> = game
            .foes_in(Some(location))
            .iter()
            .map(|who| id(who))
            .collect();
        let player = self.player_id();
        // Whoever walks with a party leaving the room leaves with it.
        let following: Vec<i64> = match self.leaving_for {
            Some(_) => game.followers().iter().map(|who| id(who)).collect(),
            None => Vec::new(),
        };
        let mut cast: Vec<&Row> = game
            .cast_in(Some(location))
            .into_iter()
            .filter(|who| {
                Some(id(who)) != player
                    && !flag(who, "is_protagonist")
                    && !fighting.contains(&id(who))
                    && !following.contains(&id(who))
                    && !self.spoke.contains(&id(who))
                    && self.answered != Some(id(who))
                    && !reacted.contains(&id(who))
                    && weights_for(text(who, "desire_pursuit")).is_some()
            })
            .collect();
        cast.sort_by_key(|who| id(who));
        cast.into_iter().cloned().collect()
    }

    /// `Playthrough::Volition#decide!`: one weighted draw over the acts on
    /// offer, seeded off the story's time and who is choosing.
    fn decide(&mut self, character: &Row, location: &Row) -> Result<Option<Volition>, Error> {
        let Some(row) = weights_for(text(character, "desire_pursuit")) else {
            return Ok(None);
        };
        // A shout is System One's to choose: the die throws over the rest.
        let choices: Vec<(String, String)> = self
            .acts_offered(character, location)
            .into_iter()
            .filter(|(token, _)| !volition::is_shout(token))
            .collect();
        if choices.is_empty() {
            return Ok(None);
        }
        let base = data::weights().base;
        let weights: Vec<i64> = choices
            .iter()
            .map(|(token, _)| base + weight_of(row, shape_of(token)))
            .collect();
        let kind = if self.arriving.is_some() {
            roll::REACTION
        } else {
            roll::VOLITION
        };
        let at = self.acting_at.unwrap_or_else(|| self.story_now());
        let mut rng = self.generator(at, id(character), kind);
        let chosen = choices[roll::weighted_one_of(choices.len(), &weights, &mut rng)]
            .0
            .clone();
        self.apply_volition(character, location, &chosen).map(Some)
    }

    /// `Playthrough::Volition#apply!`: the act, if it is still on offer, and
    /// its record either way.
    fn apply_volition(
        &mut self,
        character: &Row,
        location: &Row,
        chosen: &str,
    ) -> Result<Volition, Error> {
        if self.game().perception().is_none() {
            return self.apply_volition_effect(character, location, chosen);
        }
        let actor_seen =
            self.perception_sees(crate::perception::state::Kind::Person, id(character));
        let item_seen = chosen
            .strip_prefix("take:")
            .and_then(|n| n.parse().ok())
            .is_none_or(|item| self.perception_sees(crate::perception::state::Kind::Item, item));
        let result = self.apply_volition_effect(character, location, chosen)?;
        let row = self.row("playthrough_volitions", result.id)?;
        let room = self.perception_room();
        let heard = room.is_some_and(|room| volition::heard(&self.game(), &row, room));
        let fact = if result.status != "applied" {
            None
        } else if chosen.starts_with("move:") {
            actor_seen.then(|| format!("{} moved out of view. Do not infer where they went or their current condition.",string(character,"fullname")))
        } else if (actor_seen && item_seen) || heard || chosen.starts_with("give:") {
            Some(result.fact.clone())
        } else {
            None
        };
        let visual = fact.is_some() && actor_seen && item_seen;
        self.keep_perceived_event("playthrough_volitions", result.id, fact, visual)?;
        Ok(result)
    }

    fn apply_volition_effect(
        &mut self,
        character: &Row,
        location: &Row,
        chosen: &str,
    ) -> Result<Volition, Error> {
        let who = string(character, "fullname").to_string();
        let here = string(location, "name").to_string();
        if chosen == volition::WAIT {
            let fact = format!("{who} stayed in {here} and changed nothing.");
            return self.record_volition(character, location, chosen, "none", fact, "none");
        }
        let offered = self.acts_offered(character, location);
        if !offered.iter().any(|(token, _)| token == chosen) {
            let fact = format!(
                "{who} was going to act and could not: the act is no longer available. \
                 Nothing moved."
            );
            return self.record_volition(character, location, chosen, "rejected", fact, "none");
        }
        let player = self
            .player()
            .map(|row| string(&row, "fullname").to_string())
            .unwrap_or_default();
        let (shape, target) = match chosen.split_once(':') {
            Some((shape, target)) => (shape, target.parse::<i64>().ok()),
            None => (chosen, None),
        };
        let fact = match (shape, target) {
            ("move", Some(way)) => {
                let destination = self.row("locations", way)?;
                let state = self.volition_state(character, location)?;
                // Through the door as the party walks it: into a place laid
                // out since the door was drawn, onto the room it leads to.
                let stands = self.entry_from(Some(id(location)), way);
                self.update(
                    "playthrough_npc_states",
                    id(&state),
                    vec![
                        ("location_id", Value::from(stands)),
                        ("following", Value::Bool(false)),
                    ],
                )?;
                format!(
                    "{who} walked out of {here} to {} and is no longer in {here}.",
                    string(&destination, "name")
                )
            }
            ("take", Some(item)) => {
                let name = string(&self.row("items", item)?, "name").to_string();
                self.update(
                    "items",
                    item,
                    vec![
                        ("character_id", Value::from(id(character))),
                        ("location_id", Value::Null),
                        ("x", Value::Null),
                        ("y", Value::Null),
                        ("within_id", Value::Null),
                        ("how", Value::Null),
                    ],
                )?;
                format!("{who} picked up {name} in {here} and now holds it.")
            }
            ("give", Some(item)) => {
                let name = string(&self.row("items", item)?, "name").to_string();
                self.update(
                    "items",
                    item,
                    vec![
                        ("character_id", Value::Null),
                        ("location_id", Value::Null),
                        ("x", Value::Null),
                        ("y", Value::Null),
                        ("within_id", Value::Null),
                        ("how", Value::Null),
                        ("worn", Value::Bool(false)),
                    ],
                )?;
                format!("{who} handed {name} to {player}; the player now carries it.")
            }
            ("follow", None) => {
                let state = self.volition_state(character, location)?;
                let party = self
                    .arriving
                    .or(self.leaving_for)
                    .or_else(|| int(self.game().row, "current_location_id"));
                self.update(
                    "playthrough_npc_states",
                    id(&state),
                    vec![
                        ("following", Value::Bool(true)),
                        ("location_id", party.map_or(Value::Null, Value::from)),
                    ],
                )?;
                format!("{who} decided to go with {player} and will travel with them.")
            }
            ("stop_following", None) => {
                let state = self.volition_state(character, location)?;
                self.update(
                    "playthrough_npc_states",
                    id(&state),
                    vec![
                        ("following", Value::Bool(false)),
                        ("location_id", Value::from(id(location))),
                    ],
                )?;
                format!("{who} stopped accompanying the player and remains in {here}.")
            }
            // Talk: nothing moves, and who hears it is told where it is
            // told ([`volition::heard`]).
            (volition::SHOUT, Some(there)) => {
                let there = string(&self.row("locations", there)?, "name").to_string();
                volition::shout_fact(&who, &here, &player, &there)
            }
            _ => return Err(Error::Database(format!("volition offered {chosen}"))),
        };
        let serves = weights_for(text(character, "desire_pursuit"))
            .map_or(0, |row| weight_of(row, shape))
            > 0;
        self.record_volition(
            character,
            location,
            chosen,
            "applied",
            fact,
            if serves { "conscious" } else { "none" },
        )
    }

    /// `Volition#state!`: this game's row for somebody, made where the game
    /// last saw them.
    fn volition_state(&mut self, character: &Row, location: &Row) -> Result<Row, Error> {
        let at = self.location_of(character).or(Some(id(location)));
        self.npc_state(character, at)
    }

    fn record_volition(
        &mut self,
        character: &Row,
        location: &Row,
        chosen: &str,
        status: &str,
        fact: String,
        serves: &str,
    ) -> Result<Volition, Error> {
        let decided_by = match &self.decider {
            Decider::Die => "die",
            Decider::SystemOne => "system_one",
            Decider::DieAfterFailure(_) => "die_after_system_one_failed",
        };
        let mut values = vec![
            ("playthrough_id", Value::from(self.playthrough)),
            ("character_id", Value::from(id(character))),
            ("location_id", Value::from(id(location))),
            ("chosen", Value::from(chosen)),
            ("status", Value::from(status)),
            ("fact", Value::from(fact.clone())),
            ("serves", Value::from(serves)),
            ("round", Value::from(self.round)),
            ("decided_by", Value::from(decided_by)),
        ];
        if let Decider::DieAfterFailure(reason) = &self.decider {
            values.push(("system_one_error", Value::from(truncated_reason(reason))));
        }
        let row = self.insert("playthrough_volitions", values)?;
        if chosen.starts_with("speak:") && self.game().perception().is_some() {
            let room = self.perception_room();
            let perceived = (status == "applied" && volition::told_in(&self.game(), &row, room))
                .then(|| fact.clone());
            self.keep_perceived_event("playthrough_volitions", id(&row), perceived, false)?;
        }
        Ok(Volition {
            id: id(&row),
            status: status.to_string(),
            fact,
        })
    }

    /// `Playthrough::Hazards#on_arrival!`, after the floor is reached: the
    /// doorway walked, then the room. A floor's level is the game's before
    /// anything on its way in costs a hit point, so every toll and blow of
    /// the turn is said against the same maximum.
    fn on_arrival(&mut self, destination: &Row, from: Option<&Row>) -> Result<(), Error> {
        self.reach_floor(destination)?;
        if let Some(edge) = self.walked(from, Some(destination)) {
            let save = text(&edge, "hazard")
                .and_then(|hazard| DOORWAY_HAZARDS.iter().find(|(key, _)| *key == hazard));
            if text(&edge, "hazard") == Some(physics::FALL) {
                self.fall(&edge, from, destination)?;
            } else if let (Some((hazard, save)), Some(die)) = (save, int(&edge, "hazard_die")) {
                self.take_toll(hazard, die, Some(save), destination, Some(id(&edge)))?;
            }
        }
        self.standing(destination, "on_arrival")
    }

    /// The first time this game stands on a floor (a place with a `floors`
    /// row, or a room of one), its row of `playthrough_floors`: when it
    /// arrived, and on a floor that raises a level (`floors.levels_up`),
    /// the level it raised the player to, one past the level the game had,
    /// with the player healed to full at once: before the way in or the room
    /// costs anything, and before anybody strikes. A floor is reached once a
    /// game: walking back onto it writes
    /// nothing and raises nothing. A database without the table keeps no
    /// row and raises nobody.
    fn reach_floor(&mut self, room: &Row) -> Result<(), Error> {
        if !self.store.has(store::PLAYTHROUGH_FLOORS) || self.over() {
            return Ok(());
        }
        let Some(floor) = crate::playthrough::floor_of(&self.records, room).cloned() else {
            return Ok(());
        };
        let place = int(&floor, "location_id");
        if self
            .game()
            .floors_reached()
            .iter()
            .any(|reached| int(reached, "location_id") == place)
        {
            return Ok(());
        }
        let player = self.player().filter(stat_block);
        let level = player
            .as_ref()
            .filter(|_| flag(&floor, "levels_up"))
            .and_then(|who| self.game().level(who))
            .map(|level| (level + 1).min(crate::playthrough::HIGHEST_LEVEL));
        self.insert(
            store::PLAYTHROUGH_FLOORS,
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("location_id", Value::from(place)),
                ("arrived_at", Value::from(self.story_now())),
                ("level", Value::from(level)),
            ],
        )?;
        if let (Some(_), Some(who)) = (level, &player) {
            let full = self.game().max_hp(who).unwrap_or_default();
            self.mend(who, full)?;
        }
        Ok(())
    }

    /// Every floor this game has reached whose countdown has run out by
    /// story time now (`Game::falls_at`) falls in this game: its row keeps
    /// the time it gave way (`fell_at`), nobody on it is alive in this game
    /// from then on, and no way out leads onto it. A player standing on it
    /// falls with it: dead, and the game over. Asked before a line is read
    /// and again once the line's time is spent; a rest that runs past the
    /// countdown is not refused, and is fatal. The world's rows are never
    /// touched, so every other game sees the floor whole. True when it took
    /// the player. A database without the column keeps no countdown.
    pub(crate) fn floors_fall(&mut self) -> Result<bool, Error> {
        if !self.store.has_column(store::PLAYTHROUGH_FLOORS, "fell_at") || self.over() {
            return Ok(false);
        }
        let now = self.story_now();
        let due: Vec<(i64, i64)> = {
            let game = self.game();
            game.floors_reached()
                .into_iter()
                .filter(|row| int(row, "fell_at").is_none())
                .filter_map(|row| Some((id(row), game.falls_at(row)?)))
                .filter(|(_, at)| *at <= now)
                .collect()
        };
        for (row, at) in due {
            self.update(
                store::PLAYTHROUGH_FLOORS,
                row,
                vec![("fell_at", Value::from(at))],
            )?;
        }
        let here = self.here();
        if !here.as_ref().is_some_and(|room| self.game().fallen(room)) {
            return Ok(false);
        }
        if let Some(player) = self.player() {
            if let Some(vitals) = self.vitals_row(&player)? {
                let hp = int(&vitals, "hp_current").unwrap_or_default();
                self.harm(&player, hp)?;
            }
        }
        self.end_game(now)?;
        Ok(true)
    }

    /// The engine-alone note for a floor that gave way under the player.
    fn collapse_note(&self) -> Vec<String> {
        self.game()
            .collapse_to_s()
            .map(|fell| format!("the game: {fell}"))
            .into_iter()
            .collect()
    }

    /// A fall through a doorway: the storeys between its two rooms at the
    /// world's gravity, a dexterity save and then the dice, out of a
    /// generator keyed on the doorway. Nothing is thrown or written in a
    /// world with no gravity, or through a doorway that does not go down.
    fn fall(&mut self, edge: &Row, from: Option<&Row>, room: &Row) -> Result<(), Error> {
        let storeys = physics::storeys(from.and_then(plan::storey), plan::storey(room));
        let gravity = self.gravity();
        let Some(dice) = storeys.and_then(|storeys| physics::dice(storeys, gravity.as_deref()))
        else {
            return Ok(());
        };
        let Some(who) = self.player() else {
            return Ok(());
        };
        if self.over() {
            return Ok(());
        }
        let mut rng = self.generator(self.story_now(), id(edge), roll::FALL);
        let fall = physics::fall(dice, &who, &mut rng);
        self.thrown(fall.save.clone());
        self.write_toll(
            &who,
            physics::FALL,
            fall.saved(),
            fall.damage,
            room,
            Some(id(edge)),
        )
    }

    /// `universes.gravity`: how strongly things fall in this story's world,
    /// or none.
    fn gravity(&self) -> Option<String> {
        let universe = int(self.game().story(), "universe_id")?;
        let universe = self.records.find("universes", universe)?;
        text(universe, "gravity").map(str::to_string)
    }

    /// `Playthrough::Hazards#standing`: a room's own hazard, at its moment.
    fn standing(&mut self, room: &Row, moment: &str) -> Result<(), Error> {
        let entry = text(room, "hazard")
            .and_then(|hazard| ROOM_HAZARDS.iter().find(|(key, _, _)| *key == hazard));
        let (Some((hazard, save, when)), Some(die)) = (entry, int(room, "hazard_die")) else {
            return Ok(());
        };
        if *when != moment {
            return Ok(());
        }
        self.take_toll(hazard, die, *save, room, None)
    }

    /// `Playthrough::Hazards#take!`: a save if the hazard allows one, the die
    /// if it fails, and the toll either way.
    fn take_toll(
        &mut self,
        hazard: &str,
        die: i64,
        save: Option<&str>,
        room: &Row,
        connection: Option<i64>,
    ) -> Result<(), Error> {
        let Some(who) = self.player() else {
            return Ok(());
        };
        if self.over() {
            return Ok(());
        }
        let mut rng = self.generator(self.story_now(), self.next_toll(), 0);
        let check = self.thrown(save.and_then(|save| check_ability(&who, save, 0, &mut rng)));
        let saved = check.as_ref().is_some_and(Check::passed);
        let damage = if saved { 0 } else { roll::die(die, &mut rng) };
        self.write_toll(&who, hazard, saved, damage, room, connection)
    }

    /// `Playthrough::Toll.next_sequence`: this game's tolls count down from -1.
    fn next_toll(&self) -> i64 {
        -(self.game().own("playthrough_tolls").len() as i64 + 1)
    }

    /// What a hazard took off the player, through the one hit-point writer,
    /// and the toll that records it.
    fn write_toll(
        &mut self,
        who: &Row,
        hazard: &str,
        saved: bool,
        damage: i64,
        room: &Row,
        connection: Option<i64>,
    ) -> Result<(), Error> {
        let sequence = self.next_toll();
        let Some(after) = self.harm(who, damage)? else {
            return Ok(());
        };
        self.insert(
            "playthrough_tolls",
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("character_id", Value::from(id(who))),
                ("location_id", Value::from(id(room))),
                (
                    "location_connection_id",
                    connection.map_or(Value::Null, Value::from),
                ),
                ("hazard", Value::from(hazard)),
                ("saved", Value::Bool(saved)),
                ("damage", Value::from(damage)),
                ("hp_after", Value::from(after.hp)),
                ("sequence", Value::from(sequence)),
                ("story_timestamp", Value::from(self.story_now())),
            ],
        )?;
        Ok(())
    }

    /// The story's open arcs, lowest id first (`Playthrough::Arc#quests`).
    fn open_arcs(&self) -> Vec<Row> {
        let story = self.story_id();
        self.records
            .select("quests", |row| {
                int(row, "story_id") == Some(story) && text(row, "status") == Some("open")
            })
            .into_iter()
            .cloned()
            .collect()
    }

    /// `Playthrough::Arc#main_arc`: the open arc with no parent.
    fn open_main_arc(&self) -> Option<Row> {
        self.open_arcs()
            .into_iter()
            .find(|quest| int(quest, "parent_quest_id").is_none())
    }

    fn reached_steps(&self) -> Vec<i64> {
        self.game()
            .own("playthrough_beats")
            .iter()
            .filter_map(|beat| int(beat, "quest_step_id"))
            .collect()
    }

    /// `Quest#next_step_for`: the lowest beat this game has not reached.
    fn next_step(&self, quest: &Row) -> Option<Row> {
        let reached = self.reached_steps();
        outcome::steps(&self.records, quest)
            .into_iter()
            .filter(|step| !reached.contains(&id(step)))
            .min_by_key(|step| int(step, "position"))
            .cloned()
    }

    fn start_time(&self) -> Option<i64> {
        int(self.game().story(), "start_time")
    }

    /// `Playthrough::Arc#reached?`: the step's own trigger is met, and the
    /// companion it names, if any, is with the player as it is.
    fn beat_reached(&self, step: &Row) -> bool {
        self.trigger_met(step) && self.companion_with_player(step)
    }

    /// Whether the person a step names as its `companion_id` is with the
    /// player: one of [`Game::followers`], in the room, alive, following and
    /// not a foe. A step that names nobody needs nobody.
    fn companion_with_player(&self, step: &Row) -> bool {
        int(step, "companion_id").is_none_or(|companion| self.with_player(companion))
    }

    /// Whether this person is one of the player's followers as things stand.
    fn with_player(&self, who: i64) -> bool {
        self.game()
            .followers()
            .iter()
            .any(|follower| id(follower) == who)
    }

    /// The step's own trigger, whoever is with the player.
    fn trigger_met(&self, step: &Row) -> bool {
        if text(step, "trigger_kind") == Some("time_passed") {
            return match (self.start_time(), int(step, "minutes")) {
                (Some(start), Some(minutes)) => self.story_now() >= start + minutes * 60,
                _ => false,
            };
        }
        let Some(target) = int(step, "target_id") else {
            return false;
        };
        match text(step, "trigger_kind") {
            Some("reach_location") => {
                text(step, "target_type") == Some("Location")
                    && self.records.find("locations", target).is_some()
                    && int(self.game().row, "current_location_id") == Some(self.way_in(target))
            }
            Some("speak_to") => {
                let Some(scene) = int(self.game().row, "current_scene_id") else {
                    return false;
                };
                self.records
                    .first("interactions", |row| {
                        int(row, "scene_id") == Some(scene)
                            && int(row, "character_id") == Some(target)
                    })
                    .is_some()
            }
            Some("hold_item") => self
                .game()
                .carried()
                .iter()
                .any(|item| int(item, "template_id") == Some(target)),
            _ => false,
        }
    }

    /// `Playthrough::Arc#run!`: the beats this line reached, by summary,
    /// and the ending if the main arc is finished.
    fn run_arc(&mut self) -> Result<Vec<String>, Error> {
        let quests = self.open_arcs();
        if quests.is_empty() {
            return Ok(Vec::new());
        }
        if self.over() {
            self.record_failure()?;
            return Ok(Vec::new());
        }
        let mut reached = self.reached_steps();
        let mut beats = Vec::new();
        for quest in &quests {
            let steps: Vec<Row> = outcome::steps(&self.records, quest)
                .into_iter()
                .cloned()
                .collect();
            for step in steps {
                if reached.contains(&id(&step)) || !self.beat_reached(&step) {
                    continue;
                }
                self.insert(
                    "playthrough_beats",
                    vec![
                        ("playthrough_id", Value::from(self.playthrough)),
                        ("quest_step_id", Value::from(id(&step))),
                        ("reached_at", Value::from(self.story_now())),
                    ],
                )?;
                reached.push(id(&step));
                beats.push(string(&step, "summary").to_string());
            }
        }
        self.fall_due()?;
        Ok(beats)
    }

    /// `Playthrough::Arc#satisfies?`.
    fn satisfies(&self, outcome: &Row) -> bool {
        match text(outcome, "condition") {
            Some("slower_than") => match (self.start_time(), int(outcome, "minutes")) {
                (Some(start), Some(minutes)) => self.story_now() > start + minutes * 60,
                _ => false,
            },
            Some("out_of_order") => {
                let Some(quest) =
                    int(outcome, "quest_id").and_then(|quest| self.records.find("quests", quest))
                else {
                    return false;
                };
                let steps = outcome::steps(&self.records, quest);
                let mut beats: Vec<(i64, i64, i64)> = self
                    .game()
                    .own("playthrough_beats")
                    .into_iter()
                    .filter_map(|beat| {
                        let step = steps
                            .iter()
                            .find(|step| Some(id(step)) == int(beat, "quest_step_id"))?;
                        Some((
                            int(beat, "reached_at").unwrap_or_default(),
                            id(beat),
                            int(step, "position").unwrap_or_default(),
                        ))
                    })
                    .collect();
                beats.sort();
                let positions: Vec<i64> = beats.iter().map(|(_, _, position)| *position).collect();
                let mut sorted = positions.clone();
                sorted.sort();
                positions != sorted
            }
            Some("while_alive") => self.alive_at_beat(outcome),
            // Asked when the ending falls due, which is the turn the arc's
            // last beat is reached: whether the outcome's `character` is with
            // the player as it is reached.
            Some("with_you") => {
                int(outcome, "character_id").is_some_and(|who| self.with_player(who))
            }
            _ => false,
        }
    }

    /// `Playthrough::Arc#alive_at_beat?`: whether the outcome's `character`
    /// was still alive when this game reached the beat at its
    /// `step_position`. The blow or the toll that took their last hit point
    /// is the record of when they died; a blow is stamped with the minute its
    /// turn began and a beat with the minute its turn ended, so a death
    /// strictly before the beat is a death before it. A body at zero with no
    /// such record died at a moment nobody can read, and does not count.
    fn alive_at_beat(&self, outcome: &Row) -> bool {
        let (Some(quest), Some(position), Some(character)) = (
            int(outcome, "quest_id").and_then(|quest| self.records.find("quests", quest)),
            int(outcome, "step_position"),
            int(outcome, "character_id"),
        ) else {
            return false;
        };
        let Some(step) = outcome::steps(&self.records, quest)
            .into_iter()
            .find(|step| int(step, "position") == Some(position))
        else {
            return false;
        };
        let Some(reached) = self
            .game()
            .own("playthrough_beats")
            .into_iter()
            .find(|beat| int(beat, "quest_step_id") == Some(id(step)))
            .and_then(|beat| int(beat, "reached_at"))
        else {
            return false;
        };
        let killing = |table: &str, column: &str| {
            self.game()
                .own(table)
                .into_iter()
                .filter(|row| {
                    int(row, column) == Some(character) && int(row, "hp_after") == Some(0)
                })
                .filter_map(|row| int(row, "story_timestamp"))
                .min()
        };
        let died = [
            killing("playthrough_blows", "target_id"),
            killing("playthrough_tolls", "character_id"),
        ]
        .into_iter()
        .flatten()
        .min();
        match died {
            Some(died) => died >= reached,
            None => !self
                .records
                .find("characters", character)
                .and_then(|who| self.game().vitals_for(who))
                .is_some_and(|condition| condition.dead()),
        }
    }

    /// The main arc's last beat is met: its outcome is decided now, so that
    /// nothing played after can change which ending the game reaches, and
    /// kept as due. Nothing ends here: the player ends the story with
    /// `/end` ([`Mechanics::end_the_story`]).
    fn fall_due(&mut self) -> Result<(), Error> {
        let Some(arc) = self.open_main_arc() else {
            return Ok(());
        };
        if self.over()
            || self.due_ending().is_some()
            || outcome::steps(&self.records, &arc).is_empty()
            || self.next_step(&arc).is_some()
        {
            return Ok(());
        }
        let Some(reached) = self.outcome_reached(&arc) else {
            return Ok(());
        };
        self.insert(
            "playthrough_due_endings",
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("quest_outcome_id", Value::from(id(&reached))),
                ("due_at", Value::from(self.story_now())),
            ],
        )?;
        Ok(())
    }

    /// This game's due ending, while it is not over.
    pub(crate) fn due_ending(&self) -> Option<Row> {
        self.game()
            .own("playthrough_due_endings")
            .into_iter()
            .next()
            .cloned()
    }

    /// Whether the story waits on the player's answer to its due ending: due,
    /// and neither taken nor put off.
    pub(crate) fn ending_offered(&self) -> bool {
        !self.over()
            && self
                .due_ending()
                .is_some_and(|due| int(&due, "declined_at").is_none())
    }

    /// "Not yet": the player played on past the offer, so it is not made
    /// again. `/end` still ends the story with the outcome decided when it
    /// fell due.
    pub(crate) fn put_off_ending(&mut self) -> Result<(), Error> {
        if !self.ending_offered() {
            return Ok(());
        }
        let due = self.due_ending().map(|due| id(&due)).unwrap_or_default();
        let at = self.story_now();
        self.update(
            "playthrough_due_endings",
            due,
            vec![("declined_at", Value::from(at))],
        )
    }

    /// `/end`: the story ends with the outcome decided when it fell due,
    /// written exactly as a finished arc has always been written. False, and
    /// nothing written, when no ending is due.
    pub(crate) fn end_the_story(&mut self) -> Result<bool, Error> {
        let Some(arc) = self.open_main_arc() else {
            return Ok(false);
        };
        let due = self
            .due_ending()
            .and_then(|due| int(&due, "quest_outcome_id"))
            .and_then(|outcome| self.records.find("quest_outcomes", outcome))
            .cloned();
        let Some(reached) = due.filter(|_| !self.over()) else {
            return Ok(false);
        };
        self.conclude(arc, reached)?;
        Ok(true)
    }

    /// `Playthrough::Arc#outcome`: the first conditional outcome whose rule
    /// holds now, else the default.
    fn outcome_reached(&self, arc: &Row) -> Option<Row> {
        let quest = id(arc);
        let outcomes: Vec<Row> = self
            .records
            .select("quest_outcomes", |row| int(row, "quest_id") == Some(quest))
            .into_iter()
            .cloned()
            .collect();
        outcomes
            .iter()
            .filter(|outcome| text(outcome, "condition").is_some_and(|c| !c.is_empty()))
            .find(|outcome| self.satisfies(outcome))
            .or_else(|| outcomes.iter().find(|outcome| flag(outcome, "is_default")))
            .or_else(|| outcomes.first())
            .cloned()
    }

    /// `Playthrough::Arc#conclude!`: the main arc finished, its ending
    /// recorded, the closing scene written and the game ended.
    fn conclude(&mut self, arc: Row, reached: Row) -> Result<(), Error> {
        let at = self.story_now();
        let story = self.story_id();
        let ending = self.insert(
            "playthrough_endings",
            vec![
                ("playthrough_id", Value::from(self.playthrough)),
                ("quest_outcome_id", Value::from(id(&reached))),
                ("reached_at", Value::from(at)),
            ],
        )?;
        if !self.quest_event_recorded() {
            self.insert(
                "world_events",
                vec![
                    ("story_id", Value::from(story)),
                    ("playthrough_id", Value::from(self.playthrough)),
                    ("source", Value::from("quest")),
                    ("occurred_at", Value::from(at)),
                    (
                        "summary",
                        Value::from(format!(
                            "{} was finished ({}): {}",
                            string(&arc, "title"),
                            string(&reached, "name"),
                            string(&reached, "summary")
                        )),
                    ),
                ],
            )?;
        }
        let ramification = (
            int(&reached, "ramification_minutes"),
            text(&reached, "ramification_summary").filter(|words| !crate::text::is_blank(words)),
        );
        if let (Some(minutes), Some(summary)) = ramification {
            self.insert(
                "world_events",
                vec![
                    ("story_id", Value::from(story)),
                    ("source", Value::from("quest")),
                    ("occurred_at", Value::from(at)),
                    ("scheduled_for", Value::from(at + minutes * 60)),
                    ("summary", Value::from(summary)),
                ],
            )?;
        }
        let summary = string(&reached, "summary").to_string();
        let here = int(self.game().row, "current_location_id");
        let scene = self.write_scene(
            vec![
                ("location_id", here.map_or(Value::Null, Value::from)),
                ("description", Value::from(summary.clone())),
                ("summary", Value::from(summary.clone())),
                ("engine_fact", Value::from(summary)),
                ("story_timestamp", Value::from(at)),
                ("resolved_action", Value::from("conclude")),
            ],
            &[],
        )?;
        self.update(
            "playthroughs",
            self.playthrough,
            vec![("current_scene_id", Value::from(scene))],
        )?;
        self.concluded = Some(Concluded {
            ending: id(&ending),
            outcome: id(&reached),
            scene,
        });
        self.end_game(at)
    }

    fn quest_event_recorded(&self) -> bool {
        let story = self.story_id();
        let game = self.playthrough;
        self.records
            .first("world_events", |row| {
                int(row, "story_id") == Some(story)
                    && int(row, "playthrough_id") == Some(game)
                    && text(row, "source") == Some("quest")
            })
            .is_some()
    }

    /// `Playthrough::Arc#record_failure!`: a game that ended short of its
    /// arc's ending says where it stopped, once.
    fn record_failure(&mut self) -> Result<(), Error> {
        let Some(arc) = self.open_main_arc() else {
            return Ok(());
        };
        if outcome::steps(&self.records, &arc).is_empty()
            || self.ending_of_the_arc().is_some()
            || self.quest_event_recorded()
        {
            return Ok(());
        }
        let progress = match self.next_step(&arc) {
            None => "every beat was reached and the ending was never written".to_string(),
            Some(step) => format!("it stopped at {}", string(&step, "summary")),
        };
        let at = int(self.game().row, "ended_at").unwrap_or_else(|| self.story_now());
        self.insert(
            "world_events",
            vec![
                ("story_id", Value::from(self.story_id())),
                ("playthrough_id", Value::from(self.playthrough)),
                ("source", Value::from("quest")),
                ("occurred_at", Value::from(at)),
                (
                    "summary",
                    Value::from(format!(
                        "{} was left unfinished: {progress}.",
                        string(&arc, "title")
                    )),
                ),
            ],
        )?;
        Ok(())
    }

    /// `Playthrough::Arc#ending`: this game's ending of the open main arc,
    /// as its outcome's own words (`Playthrough::Ending#to_s`).
    fn ending_of_the_arc(&self) -> Option<String> {
        let quest = id(&self.open_main_arc()?);
        self.game()
            .own("playthrough_endings")
            .into_iter()
            .find_map(|ending| {
                let outcome = self
                    .records
                    .find("quest_outcomes", int(ending, "quest_outcome_id")?)?;
                (int(outcome, "quest_id") == Some(quest))
                    .then(|| string(outcome, "summary").to_string())
            })
    }

    /// Writes a scene after the current one, with the people in it, and
    /// stamps the room's visit (`Scene#mark_location_visit`). Returns its id.
    fn write_scene(&mut self, mut values: Vec<(&str, Value)>, cast: &[i64]) -> Result<i64, Error> {
        let previous = int(self.game().row, "current_scene_id");
        let at = values
            .iter()
            .find(|(column, _)| *column == "story_timestamp")
            .and_then(|(_, value)| value.as_i64());
        let room = values
            .iter()
            .find(|(column, _)| *column == "location_id")
            .and_then(|(_, value)| value.as_i64());
        values.push(("story_id", Value::from(self.story_id())));
        values.push((
            "previous_scene_id",
            previous.map_or(Value::Null, Value::from),
        ));
        let scene = id(&self.insert("scenes", values)?);
        for who in cast {
            self.insert(
                "characters_scenes",
                vec![
                    ("character_id", Value::from(*who)),
                    ("scene_id", Value::from(scene)),
                ],
            )?;
        }
        if let (Some(room), Some(at)) = (room, at) {
            self.update(
                "locations",
                room,
                vec![("last_protagonist_visit", Value::from(at))],
            )?;
        }
        Ok(scene)
    }

    /// `Playthrough::Fight#close!`: a fight that has ended is closed with
    /// one scene carrying what it cost. Returns the scene's description.
    fn close_fight(&mut self) -> Result<Option<String>, Error> {
        let blows: Vec<Row> = self
            .game()
            .own("playthrough_blows")
            .into_iter()
            .filter(|blow| int(blow, "scene_id").is_none())
            .cloned()
            .collect();
        let Some(first) = blows.first() else {
            return Ok(None);
        };
        let here = self.row("locations", int(first, "location_id").unwrap_or_default())?;
        let party_here = int(self.game().row, "current_location_id") == Some(id(&here));
        let over = self.over() || !party_here || self.game().foes_in(Some(&here)).is_empty();
        if !over {
            return Ok(None);
        }
        let now = self.here().unwrap_or_else(|| here.clone());
        let mut rounds: Vec<i64> = Vec::new();
        for round in blows.iter().filter_map(|blow| int(blow, "round")) {
            if !rounds.contains(&round) {
                rounds.push(round);
            }
        }
        let rounds = rounds.len() as i64;
        let party = self.player_id();
        let opponent = blows
            .iter()
            .rev()
            .find(|blow| int(blow, "attacker_id") == party && party.is_some())
            .and_then(|blow| int(blow, "target_id"))
            .or_else(|| blows.last().and_then(|blow| int(blow, "attacker_id")));
        let ending = self.fight_ending(&blows, party_here);
        let told: Vec<String> = blows
            .iter()
            .map(|blow| {
                let attacker = self
                    .records
                    .find("characters", int(blow, "attacker_id").unwrap_or_default())
                    .map_or("", |row| string(row, "fullname"))
                    .to_string();
                let target = self
                    .records
                    .find("characters", int(blow, "target_id").unwrap_or_default())
                    .cloned()
                    .unwrap_or_default();
                blow_to_s(
                    &attacker,
                    &target,
                    int(blow, "damage").unwrap_or_default(),
                    int(blow, "hp_after").unwrap_or_default(),
                    int(blow, "round").unwrap_or_default(),
                    self.game()
                        .max_hp_at(&target, int(blow, "story_timestamp"))
                        .unwrap_or_default(),
                )
            })
            .collect();
        let name = string(&here, "name").to_string();
        let description = [
            Some(format!(
                "The fight in {name} is over after {}.",
                count(rounds, "round")
            )),
            ending.clone(),
            Some(format!(
                "{} landed: {}.",
                count(blows.len() as i64, "blow"),
                told.join("; ")
            )),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
        let summary = format!(
            "A fight in {name}: {} over {}. {}",
            count(blows.len() as i64, "blow"),
            count(rounds, "round"),
            ending.unwrap_or_default()
        );
        let cast: Vec<i64> = self
            .game()
            .cast_in(Some(&now))
            .iter()
            .map(|who| id(who))
            .collect();
        let at = self.story_now() + ACTION_MINUTES * 60 * rounds;
        let scene = self.write_scene(
            vec![
                ("location_id", Value::from(id(&now))),
                ("description", Value::from(description.clone())),
                ("summary", Value::from(summary)),
                ("story_timestamp", Value::from(at)),
                ("resolved_action", Value::from("attack")),
                (
                    "acted_on_type",
                    opponent.map_or(Value::Null, |_| Value::from("Character")),
                ),
                ("acted_on_id", opponent.map_or(Value::Null, Value::from)),
            ],
            &cast,
        )?;
        for blow in &blows {
            self.update(
                "playthrough_blows",
                id(blow),
                vec![("scene_id", Value::from(scene))],
            )?;
        }
        self.update(
            "playthroughs",
            self.playthrough,
            vec![("current_scene_id", Value::from(scene))],
        )?;
        Ok(Some(description))
    }

    /// `Playthrough::Fight#ending`: who died, or why nobody did.
    fn fight_ending(&self, blows: &[Row], party_here: bool) -> Option<String> {
        let party = self.player();
        let mut people: Vec<i64> = party.iter().map(id).collect();
        for blow in blows {
            for column in ["attacker_id", "target_id"] {
                if let Some(who) = int(blow, column) {
                    if !people.contains(&who) {
                        people.push(who);
                    }
                }
            }
        }
        let dead: Vec<Row> = people
            .into_iter()
            .filter_map(|who| self.records.find("characters", who).cloned())
            .filter(|who| self.condition_of(who).is_some_and(|c| c.dead()))
            .collect();
        if let Some(party) = &party {
            if dead.iter().any(|who| id(who) == id(party)) {
                return Some(format!("{} is dead.", string(party, "fullname")));
            }
        }
        let names: Vec<String> = dead
            .iter()
            .map(|who| string(who, "fullname").to_string())
            .collect();
        match names.len() {
            0 if party_here => Some("Nobody was killed: the fighting stopped.".into()),
            0 => Some("Nobody was killed: the party is no longer standing in it.".into()),
            1 => Some(format!("{} is dead.", names[0])),
            _ => Some(format!("{} are dead.", to_sentence(&names))),
        }
    }

    // --- the snapshot --------------------------------------------------------

    /// `Playthrough::Snapshot#of_the_party!`: this game's copies of what the
    /// protagonist starts out carrying, and the protagonist's body.
    pub fn snapshot_party(&mut self) -> Result<(), Error> {
        let Some(protagonist) = self.story_protagonist() else {
            return Ok(());
        };
        let templates = self.templates_held_by(protagonist);
        self.copy_all(templates.into_iter().map(|t| (t, Into::Hands)).collect())?;
        let who = self.row("characters", protagonist)?;
        self.vitals_row(&who)?;
        Ok(())
    }

    /// `Playthrough::Snapshot#of_the_room!`: this game's copies of what lies
    /// in a room and what its people hold, and a body for each of them. What
    /// lies inside a closed piece is not among them: a game copies that when
    /// it searches the piece (`search`).
    pub fn snapshot_room(&mut self, location: Option<&Row>) -> Result<(), Error> {
        let Some(location) = location else {
            return Ok(());
        };
        let here = id(location);
        let shut = |item: &Row| {
            text(item, "how") == Some("in")
                && int(item, "within_id")
                    .and_then(|piece| self.records.find("items", piece))
                    .is_some_and(|piece| text(piece, "holds") == Some("closed"))
        };
        let mut wanted: Vec<(i64, Into)> = self
            .records
            .select("items", |item| {
                int(item, "location_id") == Some(here)
                    && int(item, "character_id").is_none()
                    && int(item, "playthrough_id").is_none()
                    && text(item, "disposition") == Some("intact")
                    && !shut(item)
            })
            .iter()
            .map(|item| (id(item), Into::Room(here)))
            .collect();
        let people: Vec<(i64, bool)> = self
            .game()
            .characters_located_in(location)
            .iter()
            .map(|who| (id(who), flag(who, "is_protagonist")))
            .collect();
        for (person, protagonist) in people {
            let into = if protagonist {
                Into::Hands
            } else {
                Into::Person(person)
            };
            wanted.extend(
                self.templates_held_by(person)
                    .into_iter()
                    .map(|t| (t, into)),
            );
        }
        self.copy_all(wanted)?;
        let bodies: Vec<Row> = self
            .records
            .select("characters", |who| int(who, "location_id") == Some(here))
            .into_iter()
            .cloned()
            .collect();
        for who in bodies {
            self.vitals_row(&who)?;
        }
        self.observe_perception(location)
    }

    fn templates_held_by(&self, character: i64) -> Vec<i64> {
        self.records
            .select("items", |item| {
                int(item, "character_id") == Some(character)
                    && int(item, "playthrough_id").is_none()
                    && text(item, "disposition") == Some("intact")
            })
            .iter()
            .map(|item| id(item))
            .collect()
    }

    fn copy_all(&mut self, candidates: Vec<(i64, Into)>) -> Result<(), Error> {
        let game = self.playthrough;
        let mut copied: Vec<i64> = self
            .records
            .select("items", |item| int(item, "playthrough_id") == Some(game))
            .iter()
            .filter_map(|item| int(item, "template_id"))
            .collect();
        // A room's fixtures first, so a thing lying on one finds this game's
        // copy of it already there.
        let mut wanted: Vec<(i64, Into)> = candidates
            .into_iter()
            .filter(|(template, _)| !copied.contains(template))
            .collect();
        wanted.sort_by_key(|(template, _)| {
            self.records
                .find("items", *template)
                .is_none_or(|row| text(row, "tier") != Some(crate::kit::FIXTURE))
        });
        for (template, into) in wanted {
            if copied.contains(&template) {
                continue;
            }
            copied.push(template);
            let source = self.row("items", template)?;
            let mut values: Vec<(&str, Value)> = source
                .iter()
                .filter(|(column, _)| {
                    !NOT_COPIED.contains(&column.as_str()) && !WITHIN.contains(&column.as_str())
                })
                .map(|(column, value)| (column_name(column), value.clone()))
                .collect();
            values.push(("playthrough_id", Value::from(game)));
            values.push(("template_id", Value::from(template)));
            match into {
                Into::Hands => {}
                Into::Room(room) => values.push(("location_id", Value::from(room))),
                Into::Person(who) => values.push(("character_id", Value::from(who))),
            }
            let within = self.copy_within(&source, into);
            values.push(("within_id", within.map_or(Value::Null, Value::from)));
            values.push(("how", within.map_or(Value::Null, |_| source["how"].clone())));
            self.insert("items", values)?;
        }
        Ok(())
    }

    /// `Item::Snapshot#within_for`: this game's copy of the fixture a
    /// template lies on or in, standing in the room its copy goes to, or the
    /// floor.
    fn copy_within(&self, source: &Row, into: Into) -> Option<i64> {
        let fixture = int(source, "within_id")?;
        let Into::Room(room) = into else {
            return None;
        };
        let game = self.playthrough;
        self.records
            .first("items", |item| {
                int(item, "playthrough_id") == Some(game)
                    && int(item, "template_id") == Some(fixture)
                    && int(item, "location_id") == Some(room)
                    && int(item, "character_id").is_none()
                    && text(item, "disposition") == Some("intact")
            })
            .map(id)
    }
}

/// One side of a doorway as a shuffle rewrites it: its columns, and the
/// passages opened through it.
struct Doorway {
    values: Vec<(&'static str, Value)>,
    openings: Vec<Vec<(&'static str, Value)>>,
}

/// A passage's columns, less its doorway.
const PASSAGE_COLUMNS: [&str; 7] = [
    "id",
    "playthrough_id",
    "means",
    "opened_at",
    "opened_by_item_id",
    "created_at",
    "updated_at",
];

/// `LocationConnection#derive_time_to_travel`: a doorway's journey in words.
fn travel_time(values: &[(&str, Value)]) -> Value {
    let column = |name: &str| {
        values
            .iter()
            .find(|(column, _)| *column == name)
            .and_then(|(_, value)| value.as_str())
    };
    let (Some(distance), Some(method)) = (column("distance"), column("travel_method")) else {
        return Value::Null;
    };
    let Some(minutes) = crate::arrival::travel_minutes(distance, method) else {
        return Value::Null;
    };
    Value::from(if minutes < 1.0 {
        "under a minute".to_string()
    } else if minutes < 2.0 {
        "about a minute".to_string()
    } else if minutes < 60.0 {
        format!("about {} minutes", minutes.round() as i64)
    } else if minutes < 120.0 {
        "about an hour".to_string()
    } else if minutes < 1440.0 {
        format!("about {} hours", (minutes / 60.0).round() as i64)
    } else if minutes < 2880.0 {
        "about a day".to_string()
    } else {
        format!("about {} days", (minutes / 1440.0).round() as i64)
    })
}

/// Where a copied thing goes.
#[derive(Clone, Copy)]
enum Into {
    Hands,
    Room(i64),
    Person(i64),
}

/// `Item::NOT_COPIED`. A game's copy of a piece starts unsearched, whether
/// or not the world's piece has had its inside drawn.
const NOT_COPIED: [&str; 9] = [
    "character_id",
    "location_id",
    "id",
    "noticed_at",
    "searched_at",
    "playthrough_id",
    "template_id",
    "created_at",
    "updated_at",
];

/// The two columns a copy translates rather than brings along: the fixture a
/// thing lies on or in is this game's copy of it.
const WITHIN: [&str; 2] = ["within_id", "how"];

/// A column name as a `'static` string, for the columns an item copies.
fn column_name(column: &str) -> &'static str {
    const COLUMNS: [&str; 22] = [
        "bulk",
        "combustible",
        "description",
        "disposition",
        "footprint_depth",
        "footprint_width",
        "fragility",
        "hold",
        "holds",
        "inscription",
        "kit_key",
        "material",
        "name",
        "properties",
        "readable",
        "supply",
        "tier",
        "use_kind",
        "wear",
        "worn",
        "x",
        "y",
    ];
    COLUMNS
        .iter()
        .find(|name| **name == column)
        .copied()
        .unwrap_or_else(|| panic!("items has a column {column} this engine does not copy"))
}

/// The read-out of a break roll, or nothing where no die was thrown: the
/// thing's fragility, how it came down and on what, and the die against its
/// share.
fn break_note(item: &Row, landing: Landing, room: &Row, rolled: Option<Break>) -> Vec<String> {
    let Some(rolled) = rolled else {
        return Vec::new();
    };
    let floor = match text(room, "surface") {
        Some(surface) => format!("a {surface} floor"),
        None => "the floor".to_string(),
    };
    vec![format!(
        "break: {} -- {}, {} on {floor}: d{}({}) <= {} {}",
        string(item, "name"),
        text(item, "fragility").unwrap_or_default(),
        landing.name(),
        physics::break_die(),
        rolled.die,
        rolled.share,
        if rolled.broke { "BROKE" } else { "HELD" }
    )]
}

/// The read-out of a throw's range: the thing's bulk, how far it carries
/// at this world's gravity, and what that was held against.
fn range_note(item: &Row, reach: Reach, target: &str, gravity: Option<String>) -> String {
    let measured = match reach.distance {
        Some(distance) => format!(
            "{} to {target}, {}",
            count(distance, "pace"),
            if reach.short() { "SHORT" } else { "REACHED" }
        ),
        None => "no floor plan to hold it against".to_string(),
    };
    format!(
        "range: {} -- {}, {} at {} gravity; {measured}",
        string(item, "name"),
        text(item, "bulk").unwrap_or_default(),
        count(reach.range, "pace"),
        gravity.unwrap_or_default()
    )
}

/// The help text, where a reading carries it.
fn note_of(reading: &Reading) -> Vec<String> {
    if reading.help {
        grammar::HELP.iter().map(|line| line.to_string()).collect()
    } else {
        Vec::new()
    }
}

/// A person as the grammar reads them.
/// The room a game stands in, read off its rows with nothing played: the
/// ways out, who is here, what is lying here and what the party carries
/// (`Playthrough::Classifier`'s closed sets). [`Mechanics::room`] answers
/// this, and so does a caller holding a staged position's rows and no
/// database.
///
/// In a game the player narrates, the things lying here are only those it
/// has noticed ([`crate::noticed`]), so every reader of a line, and every
/// panel, lists what the player has noticed and nothing else.
pub fn room_of(records: &Records, playthrough: i64) -> Room {
    let game = Game::new(records, playthrough);
    let whole = whole_room_of(records, playthrough);
    // What lies here noticed is what lies here, less what was not noticed.
    let lying: Vec<Thing> = game
        .items_noticed_in(game.current_location())
        .into_iter()
        .filter_map(|item| whole.lying.iter().find(|thing| thing.id == id(item)))
        .cloned()
        .collect();
    // A part is seen when the piece it is attached to is.
    let parts = whole
        .parts
        .iter()
        .filter(|part| {
            part.piece
                .as_ref()
                .is_some_and(|(piece, _)| lying.iter().any(|thing| thing.id == *piece))
        })
        .cloned()
        .collect();
    Room {
        lying,
        parts,
        ..whole
    }
}

/// [`room_of`] with every thing lying here, noticed or not.
pub fn whole_room_of(records: &Records, playthrough: i64) -> Room {
    let game = Game::new(records, playthrough);
    let here = game.current_location();
    let story_protagonist = story_protagonist(records, game.story_id());
    let ways = here.map_or_else(Vec::new, |room| exits_of(records, room));
    let mut fallen = Vec::new();
    for (_, far) in ways.iter().filter(|(_, far)| game.fallen(far)) {
        let floor = game
            .reached(far)
            .and_then(|row| int(row, "location_id"))
            .and_then(|floor| records.find("locations", floor));
        let name = floor.map_or("", |floor| string(floor, "name"));
        for place in std::iter::once(far).chain(floor) {
            if !fallen
                .iter()
                .any(|known: &Fallen| known.place.id == id(place))
            {
                fallen.push(Fallen {
                    place: Place {
                        id: id(place),
                        name: string(place, "name").to_string(),
                    },
                    floor: name.to_string(),
                });
            }
        }
    }
    let exits = match here {
        None => Vec::new(),
        Some(_) => ways
            .into_iter()
            .filter(|(_, far)| !game.fallen(far))
            .map(|(edge, far)| Exit {
                place: Place {
                    id: id(&far),
                    name: string(&far, "name").to_string(),
                },
                barrier: if open_for(records, playthrough, &edge) {
                    "open".to_string()
                } else {
                    string(&edge, "barrier").to_string()
                },
                edge: id(&edge),
                key: int(&edge, "key_template_id"),
            })
            .collect(),
    };
    let bound = bound_things(records, playthrough);
    let abilities = game
        .protagonist()
        .filter(|who| ABILITIES.iter().all(|a| int(who, a).is_some()))
        .map(|who| {
            ABILITIES
                .iter()
                .filter_map(|a| int(who, a).map(|score| ((*a).to_string(), score)))
                .collect()
        })
        .unwrap_or_default();
    Room {
        protagonist: game.protagonist().map(person_of),
        here: here.map(|room| Place {
            id: id(room),
            name: string(room, "name").to_string(),
        }),
        exits,
        fallen,
        cast: game
            .cast_in(here)
            .into_iter()
            .filter(|who| Some(id(who)) != story_protagonist)
            .map(person_of)
            .collect(),
        lying: game
            .items_lying_in(here)
            .into_iter()
            .map(|item| bind(thing_of(item, false), &bound))
            .collect(),
        carried: game
            .carried()
            .into_iter()
            .map(|item| bind(thing_of(item, true), &bound))
            .collect(),
        parts: game
            .parts_in(here)
            .into_iter()
            .map(|item| part_of(records, item))
            .collect(),
        abilities,
        over: int(game.row, "ended_at").is_some(),
    }
}

/// A part as the break attempts read it: a thing, with the piece it is
/// attached to and how hard it holds.
fn part_of(records: &Records, row: &Row) -> Thing {
    let piece = int(row, "within_id").and_then(|piece| records.find("items", piece));
    Thing {
        piece: piece.map(|piece| (id(piece), string(piece, "name").to_string())),
        hold: text(row, "hold").map(str::to_string),
        ..thing_of(row, false)
    }
}

/// The story's protagonist, by id.
fn story_protagonist(records: &Records, story: i64) -> Option<i64> {
    records
        .first("characters", |row| {
            int(row, "story_id") == Some(story) && flag(row, "is_protagonist")
        })
        .map(id)
}

/// A room's doorways and the rooms beyond them, by the far room's id.
fn exits_of(records: &Records, room: &Row) -> Vec<(Row, Row)> {
    let here = id(room);
    let mut ways: Vec<(Row, Row)> = records
        .select("location_connections", |edge| {
            int(edge, "location_id") == Some(here)
        })
        .into_iter()
        .filter_map(|edge| {
            let far = records.find("locations", int(edge, "connected_location_id")?)?;
            Some((edge.clone(), far.clone()))
        })
        .collect();
    ways.sort_by_key(|(_, far)| id(far));
    ways
}

/// `LocationConnection#open_for?`.
pub(crate) fn open_for(records: &Records, playthrough: i64, edge: &Row) -> bool {
    let story = Some(Game::new(records, playthrough).story_id());
    let in_story = |column: &str| {
        int(edge, column)
            .and_then(|room| records.find("locations", room))
            .is_some_and(|room| int(room, "story_id") == story)
    };
    if !in_story("location_id") || !in_story("connected_location_id") {
        return false;
    }
    text(edge, "barrier") == Some("open")
        || records
            .first("playthrough_passages", |row| {
                int(row, "location_connection_id") == Some(id(edge))
                    && int(row, "playthrough_id") == Some(playthrough)
            })
            .is_some()
}

pub fn person_of(row: &Row) -> Person {
    Person {
        id: id(row),
        fullname: string(row, "fullname").to_string(),
        nickname: text(row, "nickname")
            .filter(|name| !crate::text::is_blank(name))
            .map(str::to_string),
        called: called_of(row),
    }
}

/// The other names a person is called by (`characters.called`, a JSON array
/// of strings): none where the column is missing, null or not such an
/// array, and no blank one.
pub fn called_of(row: &Row) -> Vec<String> {
    text(row, "called")
        .and_then(|json| serde_json::from_str::<Vec<Value>>(json).ok())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| name.as_str().map(str::to_string))
        .filter(|name| !crate::text::is_blank(name))
        .collect()
}

/// A thing as the grammar reads it.
pub fn thing_of(row: &Row, carried: bool) -> Thing {
    Thing {
        id: id(row),
        name: string(row, "name").to_string(),
        bulk: text(row, "bulk").unwrap_or("handy").to_string(),
        use_kind: text(row, "use_kind").unwrap_or("ordinary").to_string(),
        combustible: flag(row, "combustible"),
        carried,
        template: int(row, "template_id"),
        holds: (text(row, "tier") == Some(crate::kit::FIXTURE))
            .then(|| text(row, "holds").map(str::to_string))
            .flatten(),
        searched: int(row, "searched_at").is_some(),
        piece: None,
        hold: None,
        wear: crate::wear::place_of(row).map(str::to_string),
        worn: carried && crate::wear::worn(row),
        material: text(row, "material").map(str::to_string),
        fixture: text(row, "tier") == Some(crate::kit::FIXTURE),
        bound: false,
    }
}

/// The things an open beat of the story is bound to, by id: the target of
/// each step of an open arc this game has not reached that names a thing.
/// A game's copy is bound by its template's id.
fn bound_things(records: &Records, playthrough: i64) -> Vec<i64> {
    let game = Game::new(records, playthrough);
    let story = game.story_id();
    let reached: Vec<i64> = game
        .own("playthrough_beats")
        .iter()
        .filter_map(|beat| int(beat, "quest_step_id"))
        .collect();
    records
        .select("quests", |quest| {
            int(quest, "story_id") == Some(story) && text(quest, "status") == Some("open")
        })
        .into_iter()
        .flat_map(|quest| outcome::steps(records, quest))
        .filter(|step| !reached.contains(&id(step)) && text(step, "target_type") == Some("Item"))
        .filter_map(|step| int(step, "target_id"))
        .collect()
}

/// A thing as [`bound_things`] marks it.
fn bind(mut thing: Thing, bound: &[i64]) -> Thing {
    thing.bound = bound.contains(&thing.id) || thing.template.is_some_and(|t| bound.contains(&t));
    thing
}

/// Whether the served turn writes a paragraph for this reading, which is
/// where somebody may speak up: every branch but an attack and a walk.
fn tells(intent: &Intent) -> bool {
    if intent.physical.is_some() {
        return true;
    }
    if let Some(Record::Place(_)) = &intent.destination {
        return false;
    }
    !matches!(&intent.speaker, Some(Record::Person(_)) if intent.action == "attack")
}

/// The person a reading talks to, who does not speak up on their own
/// exchange: the one spoken to, or the one offered a thing.
fn addressee(intent: &Intent) -> Option<i64> {
    if let Some(choice) = &intent.physical {
        return (choice.kind == "offer")
            .then(|| choice.recipient.as_ref().map(|person| person.id))
            .flatten();
    }
    match &intent.speaker {
        Some(Record::Person(person)) if intent.action != "attack" => Some(person.id),
        _ => None,
    }
}

/// A pursuit's row of weights, or none for a pursuit the table lacks
/// (`Volition::Weights.row_for`).
fn weights_for(pursuit: Option<&str>) -> Option<&'static [(String, i64)]> {
    let pursuit = pursuit?;
    data::weights()
        .table
        .iter()
        .find(|(name, _)| name == pursuit)
        .map(|(_, row)| row.as_slice())
}

/// `"1 round"`, `"2 rounds"`.
fn count(number: i64, noun: &str) -> String {
    format!("{number} {noun}{}", if number == 1 { "" } else { "s" })
}

/// `Playthrough::Volition.shape_of`: `move:12` is a `move`.
fn shape_of(token: &str) -> &str {
    token.split(':').next().unwrap_or_default()
}

fn weight_of(row: &[(String, i64)], shape: &str) -> i64 {
    row.iter()
        .find(|(name, _)| name == shape)
        .map_or(0, |(_, weight)| *weight)
}

/// `Playthrough::Blow#to_s`: `max` is what the target could take when the
/// blow landed ([`Game::max_hp_at`]).
pub(crate) fn blow_to_s(
    attacker: &str,
    target: &Row,
    damage: i64,
    hp_after: i64,
    round: i64,
    max: i64,
) -> String {
    let condition = Condition { hp: hp_after, max };
    format!(
        "{attacker} hit {} for {damage} (round {round}); {} is {}",
        string(target, "fullname"),
        string(target, "fullname"),
        condition.in_words()
    )
}

#[cfg(test)]
mod own_act_lines {
    use super::{picked_up, put_down, put_on, took_off};
    use crate::records::Row;
    use serde_json::json;

    fn named(name: &str) -> Row {
        json!({ "name": name }).as_object().unwrap().clone()
    }

    /// A possessive, a proper name and an ordinary noun, with what each
    /// line calls them.
    const NAMES: [(&str, &str); 3] = [
        ("Ida's coat", "Ida's coat"),
        ("Excalibur", "Excalibur"),
        ("lamp", "the lamp"),
    ];

    #[test]
    fn each_own_act_line_names_the_thing_as_a_sentence_would() {
        let here = named("The Marsh Kitchen");
        for (name, called) in NAMES {
            let item = named(name);
            assert_eq!(put_on(&item, false), format!("You put on {called}."));
            assert_eq!(
                took_off(&item),
                format!("You take off {called}. It stays in your hands.")
            );
            assert_eq!(picked_up(&item), format!("You pick up {called}."));
            assert_eq!(
                put_down(&item, &here, false),
                format!("You put down {called} in the Marsh Kitchen.")
            );
            assert_eq!(
                put_down(&item, &here, true),
                format!("You put down {called} in the Marsh Kitchen, and it breaks.")
            );
        }
    }

    #[test]
    fn a_room_keeps_its_name_mid_sentence() {
        let coat = named("Ida's coat");
        assert_eq!(
            put_down(&coat, &named("Marsh Kitchen"), false),
            "You put down Ida's coat in Marsh Kitchen."
        );
        assert_eq!(
            put_down(&coat, &named("Ida's Kitchen"), false),
            "You put down Ida's coat in Ida's Kitchen."
        );
    }
}
