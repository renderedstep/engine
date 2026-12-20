//! One typed line played the way every front end plays it
//! (`Playthrough::Turn` under `Playthrough::Session`): accepted as a
//! submission, read, refused or played, told in prose by the models, and
//! answered by the world.
//!
//! It asks through [`Models`], so the same turn plays against the live
//! models or against fixed replies. Every effect is written with its journal
//! receipt in one short transaction, and a model answer is kept only after
//! its call returns; nothing holds a transaction open across a call. When a
//! call for prose fails after an effect was written, the turn keeps the
//! engine's own words in its place and still finishes: the world answers and
//! the clock moves, and nobody gets a free turn out of a failed paragraph.

use super::{Concluded, Mechanics};
use crate::arrival::Arrival;
use crate::cascade::{Leave, ENGINE_LEAVE};
use crate::command::{self, Journal, Produced};
use crate::data;
use crate::dialogue::sanitize;
use crate::divide;
use crate::engine::Error;
use crate::facts::{self, definite_name};
use crate::grammar::{self, Grammar};
use crate::intent::Intent;
use crate::model::{Agent, Book, Call, Failure, Filed, Models};
use crate::moment::{Direction, Handled};
use crate::narrates::{self, WouldAsk};
use crate::narration;
use crate::noticed;
use crate::playthrough::Game;
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::refusal::Refusal;
use crate::revisit::{self, Since};
use crate::room::{Choice, Record, REMOVE, WAIT, WEAR};
use crate::store::{self, Store};
use crate::text::{is_blank, presence, ruby_strip};
use crate::turn::chooser;
use crate::ways;
use kept::{Kept, Settled};
use serde_json::{json, Value};

mod classify;
pub use classify::Fixed;
mod kept;
mod realize;
mod talk;
mod typed;

/// `Scene::Ending::PURPOSE`.
const ENDING: &str = "ending";

/// The narrator's pass (`Playthrough::PromptVersion::NARRATION`).
const NARRATION: &str = crate::prompt_version::NARRATION;

/// `Scene::Generator`'s pass.
const ARRIVAL: &str = "arrival";

/// The journal step holding every ability check a turn threw.
const CHECKS: &str = "checks";

/// `Scene::NARRATED_ENDING`: the label a closing scene carries once the
/// narrator's words have replaced the engine's.
const NARRATED_ENDING: &str = "ending";

/// `Story::Audit::Prose::CLOSING_MARKS`.
const CLOSING_MARKS: [char; 10] = ['"', '\'', '”', '’', '*', '_', ')', ']', '»', '›'];

/// `Story::Audit::Prose.truncated?`: a passage whose last character, after
/// trailing whitespace and closing marks, is not a full stop, a `!`, a `?`
/// or an ellipsis. A dash is judged neither way.
fn truncated(text: &str) -> bool {
    let trimmed = text
        .trim_end_matches(|c: char| crate::text::is_ruby_strip(c))
        .trim_end_matches(|c: char| CLOSING_MARKS.contains(&c) || crate::text::is_ruby_space(c));
    match trimmed.chars().next_back() {
        None => false,
        Some('-' | '—' | '–') => false,
        Some(last) => !matches!(last, '.' | '!' | '?' | '…'),
    }
}

/// `Item::Inscriber`'s purpose.
const INSCRIPTION: &str = "inscription";

/// `Item::INSCRIPTION_LIMIT`.
const INSCRIPTION_LIMIT: usize = 400;

/// `Scene::TURN_MINUTES["action"]`, in seconds.
const ACTION_SECONDS: i64 = 5 * 60;

/// How a submission ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turned {
    /// The scene the turn is answered with, if it wrote one.
    pub scene: Option<i64>,
    /// The engine's refusal, for a line it would not play.
    pub refusal: Option<Refusal>,
    /// The model answered with crisis resources, and the engine's words
    /// stand in their place (`Playthrough::SafetyNotice`).
    pub safety_notice: bool,
    /// The prose fell back on the engine's words because there is no model
    /// to ask (`Playthrough::SetupNotice`).
    pub setup: bool,
}

/// What an arrival is written from: the request, the story time it
/// happens at, the cast, the facts on the way in, the untold tolls and what
/// the people there did as the party came in, then whoever came in after it.
type ArrivalInputs = (Value, i64, Vec<i64>, Vec<String>, Vec<i64>, Vec<String>);

/// A scene a turn wrote, and what the turn knows about it beside the row.
#[derive(Clone, Debug, PartialEq)]
struct Told {
    id: i64,
    /// The tolls its paragraph told, where it did not tell them all.
    tolls: Option<Vec<i64>>,
    /// The volitions its prompt stated, where it did not state every untold
    /// one. An arrival's prompt states only the reactions to it, and the
    /// engine's own words for a line none, so the rest wait for the next
    /// paragraph that tells them.
    volitions: Option<Vec<i64>>,
    safety: bool,
    setup: bool,
}

impl Told {
    fn plain(id: i64) -> Told {
        Told {
            id,
            tolls: None,
            volitions: None,
            safety: false,
            setup: false,
        }
    }
}

enum Played {
    Scene(Told),
    Refused(Refusal),
    Nothing,
}

/// A turn in hand.
pub struct Turn<'s, 'm> {
    m: Mechanics<'s>,
    models: &'m mut dyn Models,
    on_chunk: &'m mut dyn FnMut(&str),
    journal: Option<Journal>,
    safety: bool,
    /// The classifier's conversation, when the line was read by a model.
    classifier: Option<Agent>,
    /// The journal step a stopped worker stops after, for the engine sweep.
    stop_after: Option<String>,
    /// The reading every line takes in place of the classifier's.
    fixed: Option<Fixed>,
    /// The line being played, as a typed volition request states it.
    line: Option<String>,
    /// The game, choosing the act in a game the player narrates, may walk
    /// into a room nobody has written, which writes it through the models.
    unwritten: bool,
    /// The story seconds the act's scene spends: an action's beat, or a
    /// rest's hour.
    spends: i64,
    /// The room the turn began in, once the turn has read it.
    origin: Option<Row>,
    /// What the people in the room the turn began in did on it, by id,
    /// once settled: before the turn's scene is told, wherever it is told.
    settled: Vec<i64>,
}

/// What a scene records the turn did (`scenes.resolved_action`): the
/// intent, but `search` for a search or an opening and `break` for breaking
/// a part off, which the game reports as outcomes of their own, and `wear`
/// or `remove` for a thing put on or taken off, which the game's audit
/// reads prose about dressing against.
fn resolved_action(intent: &Intent) -> &str {
    match &intent.physical {
        Some(choice) if matches!(choice.kind.as_str(), "search" | "open") => "search",
        Some(choice) if choice.kind == "break" => "break",
        Some(choice) if choice.kind == WAIT => WAIT,
        Some(choice) if choice.kind == WEAR => WEAR,
        Some(choice) if choice.kind == REMOVE => REMOVE,
        Some(choice) if choice.kind == divide::TEAR => divide::TEAR,
        Some(choice) if choice.kind == divide::SMASH => divide::SMASH,
        _ => intent.action.as_str(),
    }
}

fn model(failure: Failure) -> Error {
    Error::Model(failure)
}

/// Every string field of `content` short of the `maxLength` its schema asked
/// for (`SanitizesGeneratedText::TruncatedTextError`). A field that arrives
/// AT its cap was cut off by the provider rather than finished by the model,
/// so the answer is refused inside the ask and the next model is asked; an
/// arrival nobody could finish falls to the engine's own words. Counted on
/// the raw text, before `sanitize`, because that is what the provider
/// counted.
fn under_its_caps(call: &Call, content: &Value) -> Result<(), String> {
    let Some(properties) = call
        .schema
        .as_ref()
        .and_then(|schema| schema["schema"]["properties"].as_object())
    else {
        return Ok(());
    };
    for (key, property) in properties {
        let (Some(cap), Some(raw)) = (property["maxLength"].as_u64(), content[key].as_str()) else {
            continue;
        };
        let length = raw.chars().count() as u64;
        if length >= cap {
            return Err(format!(
                "generated text arrived at its {cap}-character cap ({length} characters), so it was cut off rather than finished"
            ));
        }
    }
    Ok(())
}

impl<'s, 'm> Turn<'s, 'm> {
    pub fn new(
        store: &'s Store,
        playthrough: i64,
        models: &'m mut dyn Models,
        on_chunk: &'m mut dyn FnMut(&str),
    ) -> Result<Turn<'s, 'm>, Error> {
        Ok(Turn {
            m: Mechanics::new(store, playthrough)?,
            models,
            on_chunk,
            journal: None,
            safety: false,
            classifier: None,
            stop_after: None,
            fixed: None,
            line: None,
            unwritten: false,
            spends: ACTION_SECONDS,
            origin: None,
            settled: Vec::new(),
        })
    }

    /// Lets the game, choosing the act in a game the player narrates, walk
    /// into a room nobody has written yet.
    pub fn walk_into_unwritten(&mut self, allowed: bool) {
        self.unwritten = allowed;
    }

    /// Reads every line this turn plays as `fixed` says, wherever the
    /// classifier would have been asked. The grammar still claims a line it
    /// claims first, as it does before the classifier.
    pub fn read_as(&mut self, fixed: Option<Fixed>) {
        self.fixed = fixed;
    }

    /// Stops the turn right after this journal step commits.
    pub fn stop_after(&mut self, step: Option<&str>) {
        self.stop_after = step.map(str::to_string);
    }

    pub fn records(&self) -> &Records {
        &self.m.records
    }

    fn filed(&self, purpose: &str) -> Filed {
        Filed {
            purpose: purpose.to_string(),
            playthrough: Some(self.m.playthrough),
            character: None,
            player: int(self.m.game().row, "player_id"),
        }
    }

    // --- the journal -------------------------------------------------------

    /// `Journal.commit`: `body`'s writes and the receipt saying they happened,
    /// in one transaction, or neither. A step the journal already holds is
    /// not run again: it answers what it saved.
    fn commit<T: Kept>(
        &mut self,
        key: &str,
        body: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let value = match self.saved(key)? {
            Some(value) => value,
            None => {
                self.m.store.savepoint()?;
                let result = body(self).and_then(|value| {
                    self.keep_checks()?;
                    let receipt = value.encode();
                    if let Some(journal) = self.journal.as_mut() {
                        journal.save(self.m.store, &mut self.m.records, key, receipt)?;
                    }
                    Ok(value)
                });
                match result {
                    Ok(value) => {
                        self.m.store.release()?;
                        value
                    }
                    Err(error) => {
                        self.m.store.rollback_to();
                        self.m.take_checks();
                        return Err(error);
                    }
                }
            }
        };
        if self.journal.is_some() && self.stop_after.as_deref() == Some(key) {
            return Err(Error::Stopped(key.to_string()));
        }
        Ok(value)
    }

    /// `Journal.remember`: `body` runs with no transaction open, and what it
    /// answered is kept afterwards; a remembered answer is not asked again.
    fn remember<T: Kept>(
        &mut self,
        key: &str,
        body: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if let Some(value) = self.saved(key)? {
            return Ok(value);
        }
        let value = body(self)?;
        self.keep_checks()?;
        let receipt = value.encode();
        if let Some(journal) = self.journal.as_mut() {
            journal.save(self.m.store, &mut self.m.records, key, receipt)?;
        }
        Ok(value)
    }

    /// Every ability check the step just run threw, added to the journal's
    /// `checks` step as a `Character::Check` receipt each, in the order
    /// thrown. The protocol's rolls list is read off these receipts, so a
    /// check thrown on a turn is one the player is shown.
    fn keep_checks(&mut self) -> Result<(), Error> {
        let thrown = self.m.take_checks();
        let Some(journal) = self.journal.as_mut() else {
            return Ok(());
        };
        if thrown.is_empty() {
            return Ok(());
        }
        let mut kept = journal
            .read(CHECKS)
            .and_then(|value| value["array"].as_array().cloned())
            .unwrap_or_default();
        kept.extend(thrown.iter().map(|check| {
            command::encode::data(
                "Character::Check",
                vec![
                    ("ability", command::encode::symbol(&check.ability)),
                    ("score", Value::from(check.score)),
                    ("penalty", Value::from(check.penalty)),
                    ("die", check.die.map_or(Value::Null, Value::from)),
                ],
            )
        }));
        journal.save(
            self.m.store,
            &mut self.m.records,
            CHECKS,
            command::encode::array(kept),
        )
    }

    /// What the journal saved for `key`, read back.
    fn saved<T: Kept>(&self, key: &str) -> Result<Option<T>, Error> {
        match self.journal.as_ref().and_then(|journal| journal.read(key)) {
            Some(value) => T::decode(self, value).map(Some),
            None => Ok(None),
        }
    }

    /// Whether the journal holds `key` already.
    fn done(&self, key: &str) -> bool {
        self.journal
            .as_ref()
            .is_some_and(|journal| journal.saved(key))
    }

    // --- the submission ----------------------------------------------------

    /// `Playthrough::Turn#play` with a request token: this game's lines
    /// accepted before this one and still owed a finish are played first, in
    /// the order they were accepted, and then this one. A line already
    /// played is answered with what it produced, and plays nothing again.
    pub fn play(&mut self, line: &str, token: &str) -> Result<Turned, Error> {
        let store = self.m.store;
        let mine = command::accept(store, &mut self.m.records, self.m.playthrough, line, token)?;
        if command::overtaken(&self.m.records, &mine) {
            return Ok(turned(command::produced(&mine), false));
        }
        let mut outcome = Turned::default();
        for row in command::accepted_up_to(&self.m.records, &mine) {
            let played = self.take_turn(id(&row))?;
            if id(&row) == id(&mine) {
                outcome = played;
            }
        }
        Ok(outcome)
    }

    /// `#take_turn` through `Playthrough::Command#execute!`.
    fn take_turn(&mut self, submission: i64) -> Result<Turned, Error> {
        self.safety = false;
        self.classifier = None;
        let row = self.m.row("playthrough_commands", submission)?;
        let status = text(&row, "status").unwrap_or("pending").to_string();
        if status == "completed" {
            return Ok(turned(command::produced(&row), false));
        }
        if status == "running" && !command::recoverable(&row) {
            return Err(Error::Interrupted);
        }
        if status == "failed" && !command::recoverable(&row) {
            if text(&row, "error_kind") == Some("crisis") {
                return Err(model(Failure::Crisis(
                    "a crisis answer was suppressed".into(),
                )));
            }
            return Err(Error::PreviouslyFailed);
        }
        let journal = match row.get("journal").filter(|j| j.get("version").is_some()) {
            Some(journal) => journal.clone(),
            None => json!({ "version": 1, "steps": {} }),
        };
        self.m.update(
            "playthrough_commands",
            submission,
            vec![("status", Value::from("running")), ("journal", journal)],
        )?;
        self.journal = Some(Journal::open(
            &self.m.row("playthrough_commands", submission)?,
        ));
        let line = string(&row, "command").to_string();
        let result = self.remember("outcome", |turn| turn.play_serially(&line));
        self.journal = None;
        match result {
            Ok(played) => {
                let mut values = vec![
                    ("status", Value::from("completed")),
                    ("error_kind", Value::Null),
                ];
                let mut crisis = false;
                match &played {
                    Played::Scene(told) => {
                        values.push(("result_scene_id", Value::from(told.id)));
                        if told.setup {
                            values.push(("error_kind", Value::from("setup")));
                        }
                        if told.safety || self.safety {
                            crisis = true;
                            values.push(("error_kind", Value::from("crisis")));
                        }
                    }
                    Played::Refused(refusal) => {
                        values.push(("refusal", command::refusal_columns(refusal)));
                    }
                    Played::Nothing => {}
                }
                self.m.update("playthrough_commands", submission, values)?;
                let row = self.m.row("playthrough_commands", submission)?;
                Ok(turned(command::produced(&row), crisis))
            }
            Err(Error::Stopped(step)) => Err(Error::Stopped(step)),
            Err(error) => {
                let crisis = matches!(&error, Error::Model(failure) if failure.crisis());
                self.m.update(
                    "playthrough_commands",
                    submission,
                    vec![
                        ("status", Value::from("failed")),
                        (
                            "error_kind",
                            Value::from(if crisis { "crisis" } else { "error" }),
                        ),
                    ],
                )?;
                Err(error)
            }
        }
    }

    // --- the turn ----------------------------------------------------------

    /// `#play_serially`.
    fn play_serially(&mut self, command: &str) -> Result<Played, Error> {
        self.m.spoke.clear();
        self.m.answered = None;
        self.m.reactions.clear();
        self.origin = None;
        self.settled.clear();
        let ended = self.commit("already_over", |turn| {
            Ok(turn.m.over().then(|| turn.m.over_refusal(command)))
        })?;
        if let Some(refusal) = ended {
            return Ok(Played::Refused(refusal));
        }
        if grammar::ends(command) {
            return self.end_story(command);
        }
        if self.m.ending_offered() {
            self.commit("not_yet", |turn| turn.m.put_off_ending())?;
        }
        self.commit("world_clock", |turn| turn.m.catch_up_world())?;
        if self.commit("floor_fell", |turn| turn.m.floors_fall())? {
            return Ok(Played::Refused(self.m.over_refusal(command)));
        }
        self.commit("starting_room", |turn| {
            let here = turn.m.here();
            turn.m.snapshot_room(here.as_ref())
        })?;

        // In a game the player narrates, letting the game act picks the
        // act here, kept before the turn reads it, so a resumed turn plays
        // the same pick.
        let chosen = if command == chooser::LINE && self.m.game().player_narrates() {
            let picked = self.commit("chosen", |turn| {
                let sequence = turn.journal.as_ref().map_or(0, |journal| journal.command);
                Ok(chooser::choose(&turn.m, sequence, turn.unwritten)
                    .map(|pick| (pick.intent, pick.line)))
            })?;
            match picked {
                Some(pick) => Some(pick),
                None => {
                    let refusal = Refusal::new("unplayable", "", chooser::NOTHING_TO_DO, None)
                        .expect("unplayable is a refusal's kind");
                    return Ok(Played::Refused(refusal));
                }
            }
        } else {
            None
        };
        let typed = grammar::unslashed(chosen.as_ref().map_or(command, |(_, line)| line));
        self.line = Some(typed.clone());
        // A typed line in a game the player narrates that names a thing
        // lying here unnoticed is refused before any reader is asked.
        if chosen.is_none() && self.m.game().player_narrates() {
            let unnoticed = self.commit("unnoticed", |turn| {
                Ok(noticed::refusal_for_line(
                    &turn.m.records,
                    turn.m.playthrough,
                    &typed,
                ))
            })?;
            if let Some(refusal) = unnoticed {
                return Ok(Played::Refused(refusal));
            }
        }
        let (intent, resolved_by) = self.remember("intent", |turn| match &chosen {
            Some((intent, _)) => Ok((intent.clone(), chooser::RESOLVED_BY.to_string())),
            None => turn.read_line(command),
        })?;

        let refusal = self.commit("refusal", |turn| {
            let room = turn.m.room();
            if resolved_by == ENGINE_LEAVE {
                let leaving = Grammar::new(&room).leaving(&typed).and_then(|leave| {
                    let here = room.here.as_ref().map_or("", |place| place.name.as_str());
                    Refusal::leaving(&leave, &typed, here, &room.exits_here())
                });
                if leaving.is_some() {
                    return Ok(leaving);
                }
            }
            if resolved_by == ways::ENGINE_WAY {
                let way = ways::read(&turn.m.records, &room, &typed)
                    .and_then(|way| Refusal::way(&way, &typed, &room.exits_here()));
                if way.is_some() {
                    return Ok(way);
                }
            }
            Ok(turn.m.refusal_for(&intent, &typed, &room))
        })?;
        if let Some(refusal) = refusal {
            return Ok(Played::Refused(refusal));
        }

        let from = self.commit("origin", |turn| Ok(turn.m.here()))?;
        self.origin = from.clone();
        let round = self.commit("round", |turn| Ok(turn.m.next_round()))?;
        self.m.round = round;

        let scene = if intent.action == "viewpoint" && self.m.game().perception().is_some() {
            let (_, words) =
                self.commit("perception_move", |turn| turn.m.play_view_action(&typed))?;
            if typed == "look around" {
                self.narrate(&typed, Some(words), Some(narration::LOOK), None, None)?
            } else {
                Some(self.tell_in_engine_words(&words, Some(&words))?)
            }
        } else if let Some(choice) = &intent.physical {
            self.use_physical(choice, &typed)?
        } else if let Some(Record::Place(place)) = &intent.destination {
            Some(self.move_to(place.id)?)
        } else if let Some(Record::Person(person)) = &intent.speaker {
            if intent.action == "attack" {
                let target = person.id;
                self.commit("attack", |turn| turn.m.attack(target, None).map(|_| ()))?;
                None
            } else {
                self.talk_to(person.id, &typed, None)?
            }
        } else if let Some(Record::Thing(thing)) = &intent.item {
            match intent.action.as_str() {
                "throw" => self.throw_at(thing.id, intent.at.as_ref(), &typed)?,
                "examine" => self.read_item(thing.id, &typed)?,
                "drop" => self.drop_item(thing.id, &typed)?,
                _ => self.take_item(thing.id, &typed)?,
            }
        } else if intent.action == "examine" && self.m.game().player_narrates() {
            self.look(&typed)?
        } else if intent.action == "examine" {
            // Nothing to examine was read: a look around, or at somebody.
            self.narrate(&typed, None, Some(narration::LOOK), None, None)?
        } else {
            self.narrate(&typed, None, Some(intent.action.as_str()), None, None)?
        };

        self.commit("scene_facts", |turn| {
            if let Some(told) = &scene {
                turn.scene_facts(told.id, &typed, &resolved_by, &intent)?;
            }
            Ok(())
        })?;
        self.safety = self.safety || scene.as_ref().is_some_and(|told| told.safety);
        // The act's time is spent: a floor whose countdown ran out under it
        // falls now, before anybody strikes.
        self.commit("floor_fell_after", |turn| turn.m.floors_fall())?;
        self.commit("told_tolls", |turn| turn.claim_tolls(scene.as_ref()))?;
        self.commit("told_floors", |turn| turn.claim_floors(scene.as_ref()))?;
        self.commit("told_rests", |turn| turn.claim_rests(scene.as_ref()))?;
        self.commit("told_volitions", |turn| {
            turn.claim_volitions(scene.as_ref())
        })?;
        self.commit("riposte", |turn| turn.m.riposte(from.as_ref()).map(|_| ()))?;
        if let Some(spoke) = self.saved::<Vec<i64>>("speech")? {
            self.m.spoke = spoke;
        }
        if let Some(reactions) = self.saved::<Vec<i64>>("reactions")? {
            self.m.reactions = reactions;
        }
        // A turn told by the narrator or the arrival writer settled this
        // before asking; any other (a blow, a conversation) settles it here.
        self.settle(None, None)?;
        self.commit("room_hazard", |turn| match &from {
            Some(room) => turn.m.standing(room, "every_turn"),
            None => Ok(()),
        })?;
        let conclusion = self.commit("arc", |turn| {
            turn.m.concluded = None;
            turn.m.run_arc()?;
            Ok(turn.m.concluded)
        })?;
        let ending = self.remember("ending", |turn| match conclusion {
            Some(concluded) => turn.tell_ending(concluded).map(Some),
            None => Ok(None),
        })?;
        let closing = self.commit("fight_closed", |turn| {
            Ok(turn
                .m
                .close_fight()?
                .and_then(|_| int(turn.m.game().row, "current_scene_id"))
                .map(Told::plain))
        })?;
        if self.m.game().player_narrates() {
            // A turn spent in the room notices one more thing there; a
            // turn that left it noticed the next room on the way in.
            self.commit("noticed", |turn| {
                let stayed = turn.m.here().map(|room| id(&room)) == from.as_ref().map(id);
                if !stayed || turn.m.over() {
                    let here = turn.m.here();
                    turn.m.notice_at_hand(here.as_ref())?;
                    return Ok(Vec::new());
                }
                let sequence = turn.journal.as_ref().map_or(0, |journal| journal.command);
                turn.m.notice_in_time(sequence)
            })?;
            // The player's paragraph tells the whole turn, so what the world
            // did after the act belongs to the act's scene too.
            self.commit("told_after", |turn| {
                turn.claim_tolls(scene.as_ref())?;
                turn.claim_volitions(scene.as_ref())
            })?;
        }

        if let (Some(told), Some(agent)) = (&scene, &self.classifier) {
            if classify::MODEL_PATHS.contains(&resolved_by.as_str()) {
                let mut book = Book {
                    store: self.m.store,
                    records: &mut self.m.records,
                };
                self.models.attribute(&mut book, agent, told.id)?;
            }
        }
        let outcome = match (ending, scene, closing) {
            (Some(told), _, _) | (None, Some(told), _) => Played::Scene(told),
            (None, None, Some(closed)) => Played::Scene(closed),
            (None, None, None) => Played::Nothing,
        };
        Ok(match outcome {
            Played::Scene(mut told) => {
                told.safety = told.safety || self.safety;
                Played::Scene(told)
            }
            other => other,
        })
    }

    /// `#read_line`: the grammar reads a slashed line first; everything it
    /// cannot place goes to the classifier.
    fn read_line(&mut self, command: &str) -> Result<(Intent, String), Error> {
        if self.m.game().perception().is_some() && super::perception::action(command) {
            return Ok((Intent::new("viewpoint"), "grammar".into()));
        }
        if self.m.game().player_narrates() && noticed::is_look_line(command) {
            return Ok((Intent::new("examine"), "grammar".into()));
        }
        let room = self.m.room();
        let grammar = Grammar::new(&room);
        if let Some(reading) = grammar.reading_first(command) {
            if reading.resolved() || reading.intent.as_ref().is_some_and(|i| i.action == "use") {
                return Ok((
                    reading.intent.expect("a resolved reading"),
                    "grammar".into(),
                ));
            }
            // A move onto a floor that has fallen in this game is the
            // engine's to refuse, in its own words: no reader is asked.
            let fallen = grammar.fallen_named(command);
            if fallen.is_some() && reading.refusal == fallen {
                let intent = Intent {
                    declined: fallen,
                    ..Intent::new("move")
                };
                return Ok((intent, "grammar".into()));
            }
        }
        // A line that names a way out by what it is -- down the ladder, out
        // into the street -- is the engine's too: no reader is told what a
        // way out is. The one way out that fits is walked, and anything else
        // is refused (`Refusal::way`) at the turn's refusal step.
        if let Some(way) = ways::read(&self.m.records, &room, command) {
            let destination = match way {
                ways::Reading::Through(way) => Some(*way),
                _ => None,
            };
            let intent = Intent {
                destination,
                ..Intent::new("move")
            };
            return Ok((intent, ways::ENGINE_WAY.into()));
        }
        // A line that only leaves the room it is said in is the engine's:
        // the one way out is walked, and anything else is refused with the
        // words for it (`Refusal::leaving`) at the turn's refusal step.
        if let Some(leave) = grammar.leaving(command) {
            let destination = match leave {
                Leave::Through(way) => Some(way),
                _ => None,
            };
            let intent = Intent {
                destination,
                ..Intent::new("move")
            };
            return Ok((intent, ENGINE_LEAVE.into()));
        }
        self.classify(&grammar::unslashed(command))
    }

    /// The columns only this place has on every branch: the line, who was
    /// there, which reader answered and what the turn did to what.
    fn scene_facts(
        &mut self,
        scene: i64,
        typed: &str,
        resolved_by: &str,
        intent: &Intent,
    ) -> Result<(), Error> {
        let (kind, subject) = match intent.subject() {
            Some(Record::Place(place)) => (Value::from("Location"), Value::from(place.id)),
            Some(Record::Person(person)) => (Value::from("Character"), Value::from(person.id)),
            Some(Record::Thing(thing)) => (Value::from("Item"), Value::from(thing.id)),
            _ => (Value::Null, Value::Null),
        };
        self.m.update(
            "scenes",
            scene,
            vec![
                ("typed", Value::from(typed)),
                ("resolved_by", Value::from(resolved_by)),
                ("resolved_action", Value::from(resolved_action(intent))),
                ("acted_on_type", kind),
                ("acted_on_id", subject),
            ],
        )?;
        let row = self.m.row("scenes", scene)?;
        let here = int(&row, "location_id")
            .and_then(|room| self.m.records.find("locations", room).cloned())
            .or_else(|| self.m.here());
        let cast: Vec<i64> = match &here {
            Some(room) => self
                .m
                .game()
                .cast_in(Some(room))
                .iter()
                .map(|who| id(who))
                .collect(),
            None => Vec::new(),
        };
        self.cast_scene(scene, &cast)
    }

    /// Sets who a scene has in it, keeping the rows already right.
    fn cast_scene(&mut self, scene: i64, cast: &[i64]) -> Result<(), Error> {
        let have: Vec<i64> = self
            .m
            .records
            .select("characters_scenes", |row| {
                int(row, "scene_id") == Some(scene)
            })
            .iter()
            .filter_map(|row| int(row, "character_id"))
            .collect();
        for who in have.iter().filter(|who| !cast.contains(who)) {
            self.m.store.connection().execute(
                "DELETE FROM characters_scenes WHERE scene_id = ?1 AND character_id = ?2",
                [scene, *who],
            )?;
            let mut rows = self.m.records.table("characters_scenes").to_vec();
            rows.retain(|row| {
                !(int(row, "scene_id") == Some(scene) && int(row, "character_id") == Some(*who))
            });
            self.m.records.set_table("characters_scenes", rows);
        }
        for who in cast.iter().filter(|who| !have.contains(who)) {
            self.m.insert(
                "characters_scenes",
                vec![
                    ("character_id", Value::from(*who)),
                    ("scene_id", Value::from(scene)),
                ],
            )?;
        }
        Ok(())
    }

    /// `#claim_tolls!`: the tolls the scene's paragraph told are told.
    fn claim_tolls(&mut self, scene: Option<&Told>) -> Result<i64, Error> {
        let Some(scene) = scene else {
            return Ok(0);
        };
        let tolls: Vec<i64> = self
            .m
            .game()
            .own("playthrough_tolls")
            .into_iter()
            .filter(|toll| int(toll, "scene_id").is_none())
            .map(id)
            .filter(|toll| scene.tolls.as_ref().is_none_or(|told| told.contains(toll)))
            .collect();
        for toll in &tolls {
            self.m.update(
                "playthrough_tolls",
                *toll,
                vec![("scene_id", Value::from(scene.id))],
            )?;
        }
        Ok(tolls.len() as i64)
    }

    /// The floors the turn reached belong to its scene, whose log entry
    /// shows what each raised in the engine's own words. No paragraph tells
    /// them, and no model is told of them.
    fn claim_floors(&mut self, scene: Option<&Told>) -> Result<i64, Error> {
        let Some(scene) = scene else {
            return Ok(0);
        };
        let reached: Vec<i64> = self
            .m
            .game()
            .floors_reached()
            .into_iter()
            .filter(|row| int(row, "scene_id").is_none())
            .map(id)
            .collect();
        for row in &reached {
            self.m.update(
                store::PLAYTHROUGH_FLOORS,
                *row,
                vec![("scene_id", Value::from(scene.id))],
            )?;
        }
        Ok(reached.len() as i64)
    }

    /// The rest the turn took belongs to its scene, whose log entry shows
    /// it in the engine's own words. No paragraph tells it, and no model is
    /// told of it.
    fn claim_rests(&mut self, scene: Option<&Told>) -> Result<i64, Error> {
        let Some(scene) = scene else {
            return Ok(0);
        };
        let rests: Vec<i64> = self
            .m
            .game()
            .rests()
            .into_iter()
            .filter(|row| int(row, "scene_id").is_none())
            .map(id)
            .collect();
        for row in &rests {
            self.m.update(
                store::PLAYTHROUGH_RESTS,
                *row,
                vec![("scene_id", Value::from(scene.id))],
            )?;
        }
        Ok(rests.len() as i64)
    }

    /// `#claim_volitions!`.
    fn claim_volitions(&mut self, scene: Option<&Told>) -> Result<i64, Error> {
        let Some(scene) = scene else {
            return Ok(0);
        };
        let acts: Vec<i64> = self
            .m
            .game()
            .own("playthrough_volitions")
            .into_iter()
            .filter(|act| int(act, "scene_id").is_none())
            .map(id)
            .filter(|act| {
                scene
                    .volitions
                    .as_ref()
                    .is_none_or(|told| told.contains(act))
            })
            .collect();
        for act in &acts {
            self.m.update(
                "playthrough_volitions",
                *act,
                vec![("scene_id", Value::from(scene.id))],
            )?;
        }
        Ok(acts.len() as i64)
    }

    // --- the branches ------------------------------------------------------

    fn use_physical(&mut self, choice: &Choice, command: &str) -> Result<Option<Told>, Error> {
        if choice.kind == "offer" {
            let recipient = choice.recipient.as_ref().map_or(0, |person| person.id);
            let item = choice.item.as_ref().map(|thing| thing.id);
            return self.talk_to(recipient, command, item);
        }
        let part = match (&choice.item, choice.kind.as_str()) {
            (Some(part), "break") => Some(self.m.row("items", part.id)?),
            _ => None,
        };
        let whole = match (&choice.item, choice.kind.as_str()) {
            (Some(thing), divide::TEAR | divide::SMASH) => Some(self.m.row("items", thing.id)?),
            _ => None,
        };
        // A rest leaves the room and its foes as they were, so a turn
        // resumed after its effect still reads it as one.
        if choice.kind == WAIT && self.m.resting() {
            self.spends = super::REST.minutes * 60;
        }
        let mut thrown = None;
        let kept::Effect { fact, .. } = self.commit("physical_effect", |turn| {
            let (status, fact) = turn.m.apply_physical(choice)?;
            thrown = turn.m.checks.borrow().last().cloned();
            Ok(kept::Effect {
                status: status.to_string(),
                fact,
            })
        })?;
        if let (Some(piece), "search" | "open") = (&choice.item, choice.kind.as_str()) {
            // The narrator is told what the search found; the engine's own
            // sentence stands only where no narrator answers.
            let row = self.m.row("items", piece.id)?;
            let told = facts::searched(
                &row,
                &self.m.found_in(piece.id),
                self.m.player().as_ref(),
                choice.kind == "open",
                text(&row, "holds") == Some("closed"),
            );
            return self.narrate(command, Some(told), Some("use"), None, Some(fact));
        }
        if choice.kind == WAIT {
            // Nothing happened but the time, so the narrator is asked as for
            // any line the engine does nothing with; the engine's sentence
            // stands only where no narrator answers. A rest's mending is
            // engine copy too: the narrator is not told of it.
            return self.narrate(command, None, None, None, Some(fact));
        }
        if matches!(choice.kind.as_str(), WEAR | REMOVE) {
            // Told in the engine's own sentence, as a take is: the sentence
            // is the whole of the act, so the scene keeps no fact beside it.
            // The moment marks the thing put on or taken off, as it marks a
            // thing picked up.
            let handled = choice.item.as_ref().map(|thing| Handled {
                item: thing.id,
                direction: if choice.kind == WEAR {
                    Direction::Worn
                } else {
                    Direction::Removed
                },
            });
            return self.tell_own_act(command, fact.clone(), None, fact, handled);
        }
        if let Some(part) = part {
            // The narrator is told what came away; the engine's own sentence
            // stands only where no narrator answers.
            if let Some(told) = self.broke_off(&part, thrown)? {
                return self.narrate(command, Some(told), Some("use"), None, Some(fact));
            }
        }
        if let Some(whole) = whole {
            // The narrator is told what the thing became; the engine's own
            // sentence stands only where no narrator answers.
            let told = self.broke_apart(&whole, &choice.kind)?;
            return self.narrate(command, Some(told), Some("use"), None, Some(fact));
        }
        self.narrate(command, Some(fact.clone()), Some("use"), None, Some(fact))
    }

    /// The fact a narrator is handed after a `break`, or none where the
    /// piece cannot be found. `part` is the part's row as the turn found it,
    /// and `thrown` the check the attempt threw, or none on a turn resumed
    /// after its effect, which reads the check back off the journal; the
    /// row it found then has come away already, so the piece is the one
    /// here its kit key names. The check says only whether it was beyond them.
    fn broke_off(&self, part: &Row, thrown: Option<super::Check>) -> Result<Option<String>, Error> {
        let player = self.m.player();
        let able = player
            .as_ref()
            .is_some_and(|who| super::ABILITIES.iter().all(|a| int(who, a).is_some()));
        let check = thrown.or_else(|| {
            self.journal
                .as_ref()
                .and_then(|journal| journal.read(CHECKS))
                .and_then(kept::last_check)
                .filter(|_| able)
        });
        let Some(piece) = int(part, "within_id").or_else(|| self.piece_keyed(part)) else {
            return Ok(None);
        };
        let now = self.m.row("items", id(part))?;
        let outcome = if text(&now, "how") == Some(crate::kit::ATTACHED) {
            if check.as_ref().is_some_and(super::Check::impossible) {
                facts::Snapped::Beyond
            } else {
                facts::Snapped::Held
            }
        } else if text(&now, "disposition") == Some(crate::physics::BROKEN) {
            facts::Snapped::InPieces
        } else {
            facts::Snapped::InHand
        };
        let name = string(part, "name");
        let left = self
            .m
            .room()
            .parts
            .iter()
            .filter(|other| {
                other.piece.as_ref().map(|(id, _)| *id) == Some(piece) && other.name == name
            })
            .count() as i64;
        let before = left + i64::from(!outcome.held());
        Ok(Some(facts::broke_off(
            part,
            &self.m.row("items", piece)?,
            player.as_ref(),
            outcome,
            before,
            left,
        )))
    }

    /// The fact a narrator is handed after a `tear` or a `smash`: whether it
    /// came apart, read off the thing's row now, and what it left. `whole`
    /// is the thing's row as the turn found it. What it left is the newest
    /// row of this game's of the name its material leaves.
    fn broke_apart(&self, whole: &Row, kind: &str) -> Result<String, Error> {
        let player = self.m.player();
        let now = self.m.row("items", id(whole))?;
        let pieces = (text(&now, "disposition") == Some(divide::DIVIDED))
            .then(|| {
                let material = text(whole, "material")?;
                let name = divide::leaves_name(divide::act(material, kind)?, string(whole, "name"));
                self.m
                    .records()
                    .select("items", |item| {
                        int(item, "playthrough_id") == Some(self.m.playthrough)
                            && string(item, "name") == name
                    })
                    .into_iter()
                    .max_by_key(|item| id(item))
                    .cloned()
            })
            .flatten();
        let carried = int(whole, "location_id").is_none() && int(whole, "character_id").is_none();
        Ok(facts::divided(
            whole,
            kind,
            player.as_ref(),
            pieces.as_ref(),
            carried,
        ))
    }

    /// The fixed piece lying here that a part's kit key names it attached
    /// to (`<kind>/<piece>/attached/<part>` on `<kind>/<piece>`).
    fn piece_keyed(&self, part: &Row) -> Option<i64> {
        let (key, _) = text(part, "kit_key")?.split_once(&format!("/{}/", crate::kit::ATTACHED))?;
        let here = self.m.here().map(|room| id(&room));
        self.m
            .records()
            .first("items", |item| {
                int(item, "playthrough_id") == Some(self.m.playthrough)
                    && int(item, "location_id") == here
                    && text(item, "tier") == Some(crate::kit::FIXTURE)
                    && text(item, "kit_key") == Some(key)
            })
            .map(id)
    }

    fn take_item(&mut self, item: i64, command: &str) -> Result<Option<Told>, Error> {
        let row = self.m.row("items", item)?;
        let from = self.m.here();
        let taker = self.m.player();
        self.commit("take", |turn| turn.m.take(item, None).map(|_| ()))?;
        let fact = facts::taken(&row, taker.as_ref(), from.as_ref());
        let words = super::picked_up(&row);
        self.tell_own_act(
            command,
            words,
            Some(fact.clone()),
            fact,
            Some(Handled {
                item,
                direction: Direction::Taken,
            }),
        )
    }

    /// A thing put on, taken off, picked up or put down: told in the
    /// engine's own sentence `words`, which the scene keeps with `kept` as
    /// its fact. No narrator ever tells the act. Where somebody or something
    /// else did a thing the game recorded and no scene has told (spoke up,
    /// acted, struck, or the place took its toll), the narrator is asked to
    /// tell only that, and what it writes follows the sentence; where
    /// nothing did, nobody is asked.
    ///
    /// A turn played on a fixed reading is a bench measuring the narrator's
    /// request, and a game the player narrates keeps the request it would
    /// have sent, so both ask as for any other line, with `told` as what has
    /// already happened and the sentence where no narrator answers.
    fn tell_own_act(
        &mut self,
        command: &str,
        words: String,
        kept: Option<String>,
        told: String,
        handled: Option<Handled>,
    ) -> Result<Option<Told>, Error> {
        if self.done("narrated") {
            return self.saved("narrated").map(Option::flatten);
        }
        if self.fixed.is_some() || self.m.game().player_narrates() {
            return self.narrate(command, Some(told), None, handled, Some(words));
        }
        self.speak_up(None)?;
        self.settle(None, Some(self.scene_at()))?;
        let Some(call) = narration::reaction_call(self.m.game(), &words, handled) else {
            return self.tell_in_engine_words(&words, kept.as_deref()).map(Some);
        };
        // The sentence leads the stream, so what streamed is what the scene
        // keeps; a narrator that sends nothing leaves the sentence alone.
        let lead = format!("{words}\n\n");
        let mut agent = Agent::new(self.filed(NARRATION));
        let asked = {
            let on_chunk = &mut *self.on_chunk;
            let mut led = false;
            let mut streamed = |chunk: &str| {
                if !led {
                    led = true;
                    on_chunk(&lead);
                }
                on_chunk(chunk);
            };
            let mut book = Book {
                store: self.m.store,
                records: &mut self.m.records,
            };
            self.models
                .ask(&mut book, &mut agent, &call, None, Some(&mut streamed))
        };
        let (text, failed) = match asked {
            Ok(answer) if !is_blank(answer.text()) => (format!("{lead}{}", answer.text()), None),
            Ok(_) => (words, Some(Failure::Rejected("Narration was blank".into()))),
            Err(failure) => (words, Some(failure)),
        };
        self.keep_narration(&text, kept.as_deref(), failed, &agent)
            .map(Some)
    }

    fn drop_item(&mut self, item: i64, command: &str) -> Result<Option<Told>, Error> {
        let row = self.m.row("items", item)?;
        let here = self
            .m
            .here()
            .ok_or_else(|| Error::Database("a drop with nowhere to stand".into()))?;
        let dropper = self.m.player();
        self.commit("drop", |turn| {
            turn.m.drop(item, None).map(|report| report.break_roll)
        })?;
        if broken(&self.m.row("items", item)?) {
            let fact = facts::dropped_and_broke(&row, &here, dropper.as_ref());
            let words = super::put_down(&row, &here, true);
            return self.tell_own_act(command, words, Some(fact.clone()), fact, None);
        }
        let fact = facts::dropped(&row, &here, dropper.as_ref());
        let words = super::put_down(&row, &here, false);
        self.tell_own_act(
            command,
            words,
            Some(fact.clone()),
            fact,
            Some(Handled {
                item,
                direction: Direction::Dropped,
            }),
        )
    }

    /// `#read_item`: what is written on a thing, out of the records.
    fn read_item(&mut self, item: i64, command: &str) -> Result<Option<Told>, Error> {
        let row = self.m.row("items", item)?;
        if !flag(&row, "readable") {
            let carried = int(&row, "character_id").is_none() && int(&row, "location_id").is_none();
            let fact = facts::examined(&row, self.m.player().as_ref(), carried);
            let words = facts::examined_words(&row);
            return self.narrate(command, Some(fact), Some("examine"), None, Some(words));
        }
        let (words, inscriber) = self.inscribe(item)?;
        let fact = facts::read(&row, &words);
        let fallback = format!("On {} you read: {words}", definite_name(&row));
        let told = self.narrate(command, Some(fact), None, None, Some(fallback))?;
        if let (Some(told), Some(agent)) = (&told, &inscriber) {
            let mut book = Book {
                store: self.m.store,
                records: &mut self.m.records,
            };
            self.models.attribute(&mut book, agent, told.id)?;
        }
        Ok(told)
    }

    /// `Item::Inscriber#inscribe!`: the words on a readable thing, written
    /// down once. A thing that holds words answers them with no call; one
    /// that has none is asked for them, and they are kept on it and on the
    /// world's own copy, if that has none either, before any prose. Hands
    /// back the agent that asked, for the scene to claim.
    fn inscribe(&mut self, item: i64) -> Result<(String, Option<Agent>), Error> {
        let row = self.m.row("items", item)?;
        if let Some(words) = presence(text(&row, "inscription")) {
            return Ok((words.to_string(), None));
        }
        let call = Call {
            system: Some(data::inscriber_instructions().to_string()),
            schema: Some(crate::schemas::item_inscription()),
            ..Call::prompt(self.inscription_prompt(&row))
        };
        let mut agent = Agent::new(self.filed(INSCRIPTION));
        let mut verified = None;
        let mut verify = |content: &Value| {
            let raw = content["inscription"].as_str().unwrap_or_default();
            let length = raw.chars().count();
            if length >= INSCRIPTION_LIMIT {
                return Err(format!(
                    "generated text arrived at its {INSCRIPTION_LIMIT}-character cap ({length} characters), so it was cut off rather than finished"
                ));
            }
            verified = Some(sanitize(raw));
            Ok(())
        };
        {
            let mut book = Book {
                store: self.m.store,
                records: &mut self.m.records,
            };
            self.models
                .ask(&mut book, &mut agent, &call, Some(&mut verify), None)
                .map_err(model)?;
        }
        let words = verified.unwrap_or_default();
        if is_blank(&words) {
            return Err(model(Failure::SchemaIgnored(format!(
                "the inscription for {} came back empty",
                crate::text::inspect(string(&row, "name"))
            ))));
        }
        self.m.store.savepoint()?;
        let written = (|| {
            self.m.update(
                "items",
                item,
                vec![("inscription", Value::from(words.as_str()))],
            )?;
            let template = int(&row, "template_id")
                .and_then(|template| self.m.records.find("items", template))
                .filter(|template| {
                    flag(template, "readable") && presence(text(template, "inscription")).is_none()
                })
                .map(id);
            if let Some(template) = template {
                self.m.update(
                    "items",
                    template,
                    vec![("inscription", Value::from(words.as_str()))],
                )?;
            }
            Ok(())
        })();
        match written {
            Ok(()) => self.m.store.release()?,
            Err(error) => {
                self.m.store.rollback_to();
                return Err(error);
            }
        }
        Ok((words, Some(agent)))
    }

    /// `Item::Inscriber#prompt`: the world, the thing, and where it is,
    /// which is what whoever wrote on it would have known.
    fn inscription_prompt(&self, row: &Row) -> String {
        let records = &self.m.records;
        let room = int(row, "location_id").and_then(|room| records.find("locations", room));
        let holder = int(row, "character_id").and_then(|who| records.find("characters", who));
        let story = room
            .and_then(|room| int(room, "story_id"))
            .or_else(|| holder.and_then(|who| int(who, "story_id")))
            .or_else(|| {
                int(row, "playthrough_id")
                    .and_then(|game| records.find("playthroughs", game))
                    .and_then(|game| int(game, "story_id"))
            })
            .and_then(|story| records.find("stories", story));
        let context = match story {
            None => String::new(),
            Some(story) => {
                let details = int(story, "universe_id")
                    .and_then(|universe| records.find("universes", universe))
                    .map(|universe| {
                        crate::arrival::prompt_details(
                            records,
                            universe,
                            &[
                                "physics",
                                "technology",
                                "geographies",
                                "race_names",
                                "civilizations",
                            ],
                        )
                    })
                    .unwrap_or_default();
                format!(
                    "## Universe Details\n{details}\n\n## Story Details\ntitle: {}\ngenre: {}\npreface: {}\nsummary: {}\n",
                    string(story, "title"),
                    string(story, "genre"),
                    string(story, "preface"),
                    string(story, "summary"),
                )
            }
        };
        let whereabouts = match room {
            None => format!("where it is: {}", whereabouts(records, row)),
            Some(room) => format!(
                "where it is: {}\n{}: {}",
                whereabouts(records, row),
                string(room, "name"),
                presence(text(room, "description")).unwrap_or(string(room, "teaser"))
            ),
        };
        let name = string(row, "name");
        format!(
            "{context}\n\n## The Thing\nname: {name}\nwhat it is: {}\n{whereabouts}\n\n## Instructions\n\
             Write what is written on the {name}.\n\
             - The text itself, as it appears on the object. Not a description of it\n\
             - Consistent with the world above and with what the thing is\n\
             - Whoever wrote it wrote it before now, for their own reasons, and not for\n  \
             the person reading it\n\
             - It may be a few words, a line, or a short paragraph. Short is usual\n\
             - Respect the stated length\n",
            string(row, "description")
        )
    }

    /// `#move_to`: the room realized, walked into at its way in, paid for,
    /// reacted to by the people in it, and the arrival told.
    fn move_to(&mut self, destination: i64) -> Result<Told, Error> {
        if self.done("moved") {
            return self.saved("moved").map(|told| told.expect("a saved step"));
        }
        // What the game saw of the room it is walking out of, kept before
        // anything of the move is written: what a later return compares.
        self.commit(revisit::LEFT, |turn| Ok(revisit::Seen::of(&turn.m.game())))?;
        let mut realizers = Vec::new();
        realizers.extend(self.realize(destination)?);
        // Through the door walked: laying the place out may have moved it
        // onto one of its rooms, and the walk stands where it now leads.
        let origin = self.m.here().map(|room| id(&room));
        let entry = self.m.entry_from(origin, destination);
        if entry != destination {
            realizers.extend(self.realize(entry)?);
        }
        let destination = entry;
        let room = self.m.row("locations", destination)?;
        if text(&room, "detail_level") != Some("realized") {
            return Err(Error::Database(format!(
                "{} was not written out, so there is nowhere to stand",
                string(&room, "name")
            )));
        }
        // Whoever walked into a place before it had rooms stands in the room
        // their door now leads to, before anybody is counted as here.
        self.commit("strays", |turn| turn.m.settle_strays())?;

        self.commit("destination_snapshot", |turn| {
            turn.m.snapshot_room(Some(&room))
        })?;
        if self.m.game().perception().is_some() {
            self.commit("perception_entry", |turn| {
                turn.m.enter_perception(destination)
            })?;
        }
        // What has changed in the room since the game last left it, as it
        // stands before anybody there reacts to the party coming in: what
        // the arrival writer is told changed.
        let since = self.commit(revisit::SINCE, |turn| {
            Ok(revisit::since(&turn.m.game(), &room))
        })?;
        self.commit("arrival_cost", |turn| {
            let from = turn.m.here();
            turn.m.on_arrival(&room, from.as_ref())
        })?;
        // Kept by the journal, so a worker killed after it never throws the
        // dice again, and the arrival it resumes into tells the same rows.
        let judgment = if self.done("reactions") {
            None
        } else {
            self.judged_reactions(&room)
        };
        let reactions = self.commit("reactions", |turn| {
            let room = turn.m.row("locations", destination)?;
            turn.m.reactions(&room, judgment.as_ref())?;
            Ok(turn.m.reactions.clone())
        })?;
        self.m.reactions = reactions;
        if self.m.game().player_narrates() {
            self.commit("noticed_on_arrival", |turn| {
                let room = turn.m.row("locations", destination)?;
                turn.m.notice_on_arrival(&room)
            })?;
        }
        // The people left behind act before the arrival is written, so it
        // tells whoever came in after the party, at the arrival's own time.
        let (_, at, ..) = self.arrival(destination, None)?;
        self.settle(Some(destination), Some(at))?;

        let told = if self.m.game().player_narrates() {
            self.commit(narrates::WOULD_ASK, |turn| {
                let (request, ..) = turn.arrival(destination, since.as_ref())?;
                Ok(WouldAsk::new(ARRIVAL, &Call::from_request(&request)))
            })?;
            self.arrive_without_prose(destination, None)?
        } else {
            match self.arrive(destination, since.as_ref()) {
                Ok(told) => told,
                Err(Error::Model(failure)) => {
                    self.arrive_without_prose(destination, Some(failure))?
                }
                Err(other) => return Err(other),
            }
        };
        self.commit("moved", |turn| {
            turn.m.stand_the_party_in(destination)?;
            turn.m.update(
                "playthroughs",
                turn.m.playthrough,
                vec![("current_scene_id", Value::from(told.id))],
            )?;
            Ok(told.clone())
        })?;
        for agent in &realizers {
            let mut book = Book {
                store: self.m.store,
                records: &mut self.m.records,
            };
            self.models.attribute(&mut book, agent, told.id)?;
        }
        let description = string(&self.m.row("scenes", told.id)?, "description").to_string();
        (self.on_chunk)(&description);
        Ok(told)
    }

    /// What the arrival writer is told, and what the scene it writes keeps:
    /// the request, the time, the cast, the facts and the untold tolls.
    /// `since` is what the move found changed, which only the request reads.
    fn arrival(&self, destination: i64, since: Option<&Since>) -> Result<ArrivalInputs, Error> {
        let records = &self.m.records;
        let location = records
            .find("locations", destination)
            .ok_or_else(|| Error::Database(format!("locations {destination} is not there")))?;
        let game = Game::new(records, self.m.playthrough);
        let arrival = Arrival {
            records,
            location,
            previous_scene: game.current_scene(),
            game: Some(game),
            opening: false,
            reactions: &self.m.reactions,
            since,
        };
        let cast: Vec<i64> = arrival
            .characters_present()
            .iter()
            .map(|who| id(who))
            .collect();
        let facts = arrival.facts().unwrap_or_default();
        let tolls: Vec<i64> = game
            .own("playthrough_tolls")
            .into_iter()
            .filter(|toll| int(toll, "scene_id").is_none())
            .map(id)
            .collect();
        Ok((
            arrival.request_after(&self.settled),
            arrival.story_timestamp().round() as i64,
            cast,
            facts,
            tolls,
            arrival
                .reacted()
                .into_iter()
                .chain(arrival.after(&self.settled))
                .collect(),
        ))
    }

    /// The acts an arrival's scene answers for: the reactions it tells, and
    /// everything the people left behind did on the line, told where the
    /// player saw it (whoever came in after the party) and otherwise never.
    fn arrival_acts(&self) -> Vec<i64> {
        self.m
            .reactions
            .iter()
            .chain(&self.settled)
            .copied()
            .collect()
    }

    /// `Scene::Generator#generate!`.
    fn arrive(&mut self, destination: i64, since: Option<&Since>) -> Result<Told, Error> {
        if self.done("arrival") {
            return self
                .saved("arrival")
                .map(|told| told.expect("a saved step"));
        }
        let (request, at, cast, facts, tolls, _) = self.arrival(destination, since)?;
        let mut agent = Agent::new(self.filed(ARRIVAL));
        let call = Call::from_request(&request);
        let mut book = Book {
            store: self.m.store,
            records: &mut self.m.records,
        };
        let mut verify = |content: &Value| under_its_caps(&call, content);
        let answer = self
            .models
            .ask(&mut book, &mut agent, &call, Some(&mut verify), None)
            .map_err(model)?;
        let field = |key: &str| sanitize(answer.content[key].as_str().unwrap_or_default());
        let (description, summary) = (field("description"), field("summary"));
        let told = self.commit("arrival", |turn| {
            let scene = turn.persist_arrival(
                destination,
                &description,
                &summary,
                at,
                &cast,
                &facts,
                false,
            )?;
            Ok(Told {
                tolls: Some(tolls),
                volitions: Some(turn.arrival_acts()),
                ..Told::plain(scene)
            })
        })?;
        let mut book = Book {
            store: self.m.store,
            records: &mut self.m.records,
        };
        self.models.attribute(&mut book, &agent, told.id)?;
        Ok(told)
    }

    /// `Scene::Generator#fallback!`: the arrival in the engine's own words,
    /// and what the people there did as the party came in. In a game the
    /// player narrates these are the arrival's words, not a fallback, and
    /// the player's paragraph tells the rest.
    fn arrive_without_prose(
        &mut self,
        destination: i64,
        failure: Option<Failure>,
    ) -> Result<Told, Error> {
        let (_, at, cast, facts, tolls, reacted) = self.arrival(destination, None)?;
        let name = string(&self.m.row("locations", destination)?, "name").to_string();
        let description = std::iter::once(format!("You arrive at {name}."))
            .chain(facts.iter().cloned())
            .chain(reacted)
            .collect::<Vec<_>>()
            .join(" ");
        let safety = failure.as_ref().is_some_and(Failure::crisis);
        let setup = failure == Some(Failure::NoModel);
        let told_by_the_player = self.m.game().player_narrates();
        self.commit("arrival", |turn| {
            let scene = turn.persist_arrival(
                destination,
                &description,
                &description,
                at,
                &cast,
                &facts,
                !told_by_the_player,
            )?;
            Ok(Told {
                id: scene,
                tolls: (!told_by_the_player).then_some(tolls),
                volitions: (!told_by_the_player).then(|| turn.arrival_acts()),
                safety,
                setup,
            })
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn persist_arrival(
        &mut self,
        destination: i64,
        description: &str,
        summary: &str,
        at: i64,
        cast: &[i64],
        facts: &[String],
        fallback: bool,
    ) -> Result<i64, Error> {
        let mut values = vec![
            ("location_id", Value::from(destination)),
            ("description", Value::from(description)),
            ("summary", Value::from(summary)),
            (
                "engine_fact",
                if facts.is_empty() {
                    Value::Null
                } else {
                    Value::from(facts.join("\n"))
                },
            ),
            ("is_opening", Value::Bool(false)),
            ("story_timestamp", Value::from(at)),
        ];
        if fallback {
            values.push(("engine_fallback", Value::Bool(true)));
        }
        self.m.write_scene(values, cast)
    }

    /// Whoever speaks up unasked in the room the player stands in, before the
    /// paragraph that tells it is asked for, so it is told on this turn.
    /// Kept by the journal, so a worker killed after it never throws the
    /// die again.
    fn speak_up(&mut self, addressee: Option<i64>) -> Result<(), Error> {
        let judgment = if self.done("speech") {
            None
        } else {
            self.judged_speech(addressee)
        };
        let spoke = self.commit("speech", |turn| {
            let here = turn.m.here();
            turn.m.speech(here.as_ref(), addressee, judgment.as_ref())?;
            Ok(turn.m.spoke.clone())
        })?;
        self.m.spoke = spoke;
        Ok(())
    }

    /// What everybody else in the room the turn began in does on it
    /// (`Playthrough::Volition.run!`), once a turn: settled before the
    /// turn's scene is told, so whatever tells it is told what of it the
    /// player could see. `leaving_for` is the room a move walks into, where
    /// the party already counts as standing; `at` is the story time of the
    /// scene being told, which the die is thrown at. Kept by the journal,
    /// so a resumed turn settles nothing twice and tells the same acts.
    fn settle(&mut self, leaving_for: Option<i64>, at: Option<i64>) -> Result<(), Error> {
        let origin = self.origin.clone();
        let judgment = if self.done("volition") {
            None
        } else {
            self.m.leaving_for(leaving_for);
            let judged = self.judged_acts(origin.as_ref());
            self.m.leaving_for(None);
            judged
        };
        let Settled(settled) = self.commit("volition", |turn| {
            turn.m
                .settle(origin.as_ref(), judgment.as_ref(), leaving_for, at)
                .map(Settled)
        })?;
        self.settled = settled;
        Ok(())
    }

    /// The story time of the scene the turn is writing for its line.
    fn scene_at(&self) -> i64 {
        self.m.story_now() + self.spends
    }

    /// `Scene::Narrator#narrate`: prose for the line, streamed as it comes,
    /// or the engine's own sentence when there is one and the call failed.
    fn narrate(
        &mut self,
        command: &str,
        fact: Option<String>,
        doing: Option<&str>,
        handled: Option<Handled>,
        fallback: Option<String>,
    ) -> Result<Option<Told>, Error> {
        if self.done("narrated") {
            return self.saved("narrated").map(Option::flatten);
        }
        self.speak_up(None)?;
        self.settle(None, Some(self.scene_at()))?;
        if self.m.game().perception().is_some() {
            self.commit("perception_observed", |turn| {
                if let Some(room) = turn.m.here() {
                    turn.m.observe_perception(&room)?;
                }
                Ok(())
            })?;
        }
        let fallback = if doing == Some(narration::LOOK) && self.m.game().perception().is_some() {
            self.m
                .here()
                .and_then(|room| self.m.game().view_in(&room))
                .map(|view| match &fact {
                    Some(fact) => format!("{fact}\n\n{}", view.narrator_words()),
                    None => view.narrator_words(),
                })
        } else {
            fallback
        };
        if self.m.game().player_narrates() {
            // What the narrator would have been sent here, built and never
            // sent: the player's paragraph is written against it.
            self.commit(narrates::WOULD_ASK, |turn| {
                let call = narration::call(turn.m.game(), command, fact.as_deref(), doing, handled);
                Ok(WouldAsk::new(NARRATION, &call))
            })?;
            let words = fallback.unwrap_or_else(|| crate::refusal::UNCHANGED.to_string());
            return self.tell_in_engine_words(&words, fact.as_deref()).map(Some);
        }
        let call = narration::call(self.m.game(), command, fact.as_deref(), doing, handled);
        let mut agent = Agent::new(self.filed(NARRATION));
        let asked = {
            let on_chunk = &mut *self.on_chunk;
            let mut book = Book {
                store: self.m.store,
                records: &mut self.m.records,
            };
            self.models
                .ask(&mut book, &mut agent, &call, None, Some(on_chunk))
        };
        let (mut text, mut failed) = match asked {
            Ok(answer) => (answer.text().to_string(), None),
            Err(failure) => match &fallback {
                Some(words) => (words.clone(), Some(failure)),
                None => return Err(model(failure)),
            },
        };
        if is_blank(&text) {
            match &fallback {
                Some(words) => {
                    text = words.clone();
                    failed = Some(Failure::Rejected("Narration was blank".into()));
                }
                None => return Err(model(Failure::Rejected("Narration was blank".into()))),
            }
        }
        self.keep_narration(&text, fact.as_deref(), failed, &agent)
            .map(Some)
    }

    /// The scene a narrator's answer writes: `text` as its words and `fact`
    /// as what the game did. `failed` is why the words are the engine's
    /// own, if they are; then the scene tells none of the tolls or acts
    /// waiting, which wait for the next paragraph.
    fn keep_narration(
        &mut self,
        text: &str,
        fact: Option<&str>,
        failed: Option<Failure>,
        agent: &Agent,
    ) -> Result<Told, Error> {
        let used_fallback = failed.is_some();
        let safety = failed.as_ref().is_some_and(Failure::crisis);
        let setup = failed == Some(Failure::NoModel);
        let told = self.commit("narrated", |turn| {
            let here = turn.m.here().map(|room| id(&room));
            let at = turn.m.story_now() + turn.spends;
            let mut values = vec![
                ("location_id", here.map_or(Value::Null, Value::from)),
                ("description", Value::from(text)),
                ("engine_fact", fact.map_or(Value::Null, Value::from)),
                ("engine_fallback", Value::Bool(used_fallback)),
                ("story_timestamp", Value::from(at)),
            ];
            values.retain(|(column, value)| !(*column == "location_id" && value.is_null()));
            let scene = turn.m.write_scene(values, &[])?;
            turn.m.update(
                "playthroughs",
                turn.m.playthrough,
                vec![("current_scene_id", Value::from(scene))],
            )?;
            Ok(Told {
                id: scene,
                tolls: used_fallback.then(Vec::new),
                volitions: used_fallback.then(Vec::new),
                safety,
                setup,
            })
        })?;
        let mut book = Book {
            store: self.m.store,
            records: &mut self.m.records,
        };
        self.models.attribute(&mut book, agent, told.id)?;
        Ok(told)
    }

    /// A look around the room, in a game the player narrates: everything in
    /// plain sight is noticed, and the scene says what was.
    fn look(&mut self, command: &str) -> Result<Option<Told>, Error> {
        if self.done("narrated") {
            return self.saved("narrated").map(Option::flatten);
        }
        let seen = self.commit("looked", |turn| turn.m.notice_on_look())?;
        let room = self
            .m
            .here()
            .map(|room| string(&room, "name").to_string())
            .unwrap_or_default();
        let words = self
            .m
            .here()
            .and_then(|room| self.m.game().view_in(&room))
            .map(|view| view.narrator_words())
            .unwrap_or_else(|| noticed::look_words(&room, &noticed::names(&self.m.records, &seen)));
        self.narrate(command, None, Some(narration::LOOK), None, Some(words))
    }

    /// The scene of a line in a game the player narrates: the engine's own
    /// words for it, and no narrator asked. Nothing failed, so the words are
    /// not a fallback; the player's paragraph tells the turn, every toll and
    /// act of it.
    fn tell_in_engine_words(&mut self, words: &str, fact: Option<&str>) -> Result<Told, Error> {
        self.commit("narrated", |turn| {
            let here = turn.m.here().map(|room| id(&room));
            let at = turn.m.story_now() + turn.spends;
            let mut values = vec![
                ("location_id", here.map_or(Value::Null, Value::from)),
                ("description", Value::from(words)),
                ("engine_fact", fact.map_or(Value::Null, Value::from)),
                ("engine_fallback", Value::Bool(false)),
                ("story_timestamp", Value::from(at)),
            ];
            values.retain(|(column, value)| !(*column == "location_id" && value.is_null()));
            let scene = turn.m.write_scene(values, &[])?;
            turn.m.update(
                "playthroughs",
                turn.m.playthrough,
                vec![("current_scene_id", Value::from(scene))],
            )?;
            Ok(Told::plain(scene))
        })
    }

    /// `/end`: the story ends on the ending it fell due with, and the last
    /// paragraph is told over it as on any ending; refused while none is due.
    /// The line writes no scene of its own, so the ending is told over the
    /// turn that met the last beat.
    fn end_story(&mut self, command: &str) -> Result<Played, Error> {
        let conclusion = self.commit("arc", |turn| {
            turn.m.concluded = None;
            turn.m.end_the_story()?;
            Ok(turn.m.concluded)
        })?;
        let Some(concluded) = conclusion else {
            let typed = grammar::unslashed(command);
            return Ok(Played::Refused(Refusal::nothing_due(&typed)));
        };
        let told = self.remember("ending", |turn| turn.tell_ending(concluded))?;
        Ok(Played::Scene(told))
    }

    /// `Scene::Ending#narrate!`: the last paragraph of the game, written by
    /// the narrator over the closing scene the arc already wrote. Every way
    /// the call can fail, and a paragraph that stops mid-sentence, leaves
    /// the engine's own sentence standing on the scene.
    fn tell_ending(&mut self, concluded: Concluded) -> Result<Told, Error> {
        if let Some(told) = self.saved::<Told>("ending_scene")? {
            return Ok(told);
        }
        let outcome = self.m.row("quest_outcomes", concluded.outcome)?;
        if self.m.game().player_narrates() {
            self.commit(narrates::WOULD_END, |turn| {
                let call = narration::ending_call(turn.m.game(), &outcome);
                Ok(WouldAsk::new(ENDING, &call))
            })?;
            return Ok(Told::plain(concluded.scene));
        }
        let call = narration::ending_call(self.m.game(), &outcome);
        let mut agent = Agent::new(self.filed(ENDING));
        let asked = {
            let on_chunk = &mut *self.on_chunk;
            let mut book = Book {
                store: self.m.store,
                records: &mut self.m.records,
            };
            self.models
                .ask(&mut book, &mut agent, &call, None, Some(on_chunk))
        };
        let prose = asked
            .ok()
            .map(|answer| ruby_strip(answer.text()).to_string())
            .filter(|text| !is_blank(text) && !truncated(text));
        let Some(prose) = prose else {
            return Ok(Told::plain(concluded.scene));
        };
        let told = self.commit("ending_scene", |turn| {
            turn.m.update(
                "scenes",
                concluded.scene,
                vec![
                    ("description", Value::from(prose.as_str())),
                    ("resolved_action", Value::from(NARRATED_ENDING)),
                ],
            )?;
            Ok(Told::plain(concluded.scene))
        })?;
        let mut book = Book {
            store: self.m.store,
            records: &mut self.m.records,
        };
        self.models.attribute(&mut book, &agent, told.id)?;
        Ok(told)
    }
}

fn turned(produced: Produced, crisis: bool) -> Turned {
    match produced {
        Produced::Scene {
            id,
            crisis: kept,
            setup,
        } => Turned {
            scene: Some(id),
            refusal: None,
            safety_notice: kept || crisis,
            setup,
        },
        Produced::Refused(refusal) => Turned {
            refusal: Some(refusal),
            ..Turned::default()
        },
        Produced::Nothing => Turned::default(),
    }
}

/// Whether a thing broke: its disposition, off the row.
pub(super) fn broken(item: &Row) -> bool {
    text(item, "disposition") == Some(crate::physics::BROKEN)
}

/// `Item#whereabouts`: where a thing is, and whose layer of the world it
/// belongs to.
fn whereabouts(records: &Records, item: &Row) -> String {
    let intact = text(item, "disposition") == Some("intact");
    let instance = int(item, "playthrough_id").is_some();
    let holder = int(item, "character_id").and_then(|who| records.find("characters", who));
    let room = int(item, "location_id").and_then(|room| records.find("locations", room));
    let place = match (intact, holder, room) {
        (true, Some(who), _) => format!("held by {}", string(who, "fullname")),
        (true, None, Some(room)) => format!("lying in {}", string(room, "name")),
        (true, None, None) if instance => "in the party's hands".to_string(),
        _ => "nowhere".to_string(),
    };
    let layer = match int(item, "playthrough_id") {
        None => "the world's own".to_string(),
        Some(game) => format!(
            "playthrough #{game}'s{}",
            int(item, "template_id")
                .map(|template| format!(" copy of #{template}"))
                .unwrap_or_default()
        ),
    };
    format!("{place} ({layer})")
}
