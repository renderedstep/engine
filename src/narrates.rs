//! A game the player narrates (`playthroughs.mode = player_narrates`): what
//! the player writes from, which scene waits for their paragraph, and the
//! paragraph kept beside the scene.
//!
//! THE PARAGRAPH IS PROSE AND NOTHING ELSE. It is kept in
//! `playthrough_paragraphs` with its author, never in the scene, and no rule
//! and no prompt reads it: the scene keeps the engine's own words, and a
//! later prompt is told the engine's fact for the turn
//! (`moment::Moment::narration_context`). The game checks the paragraph
//! against the turn's facts on its side and keeps what it found in `audit`.
//!
//! THE CARD IS THE ENGINE'S PLAYER-FACING WORDS, not the narrator's facts:
//! what the protagonist did, as the scene says it; what the arrival found;
//! on a return, what has changed since the game last left the room;
//! what the turn noticed for the first time;
//! what the people there did; what the world took; who was hit; and how the
//! story ended, where it did.
//!
//! THE REQUEST IS BUILT AND NEVER SENT. A turn the game chose builds the
//! request a narrator would have been sent for it, at the point in the turn
//! a narrated game sends it, keeps it in the turn's journal
//! ([`WOULD_ASK`], and [`WOULD_END`] for a turn that closed the story), and
//! sends nothing. The paragraph's row carries those requests and the
//! narrator's prompt digest beside the player's words, so each paragraph is
//! a reference written against the very request a model would have answered.
//! The row also says what the player let it be used for ([`Consent`]).
//!
//! WRITING MODE KEEPS ITS ROWS HERE TOO. In the owner's own game the model
//! narrates, the owner keeps, edits or rewrites a model's draft of any
//! paragraph of the log ([`Revise`], [`draft`]), and of what a person said
//! in a conversation ([`reply`]); the row is their version, beside the
//! scene as a paragraph the player wrote is, with which of the three it was
//! (`revision`), and a person's line names the person (`character_id`). The
//! scene and the conversation keep the drafts, and no prompt reads the row.

use crate::model::Call;
use crate::playthrough::Game;
use crate::prompt_version;
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::turn::chooser;
use serde_json::{json, Value};

/// Who wrote a paragraph (`playthrough_paragraphs.author`).
pub const PLAYER: &str = "player";

/// The journal step a chosen turn keeps the request for its act in: the
/// narrator's, or the arrival writer's on a turn that walked into a room.
pub const WOULD_ASK: &str = "would_ask";

/// The journal step a chosen turn that closed the story keeps the request
/// for the game's last paragraph in.
pub const WOULD_END: &str = "would_end";

/// What the player let their paragraph be used for
/// (`playthrough_paragraphs.consent`). Nothing but the game, unless the
/// caller says otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Consent {
    /// Kept for the game alone, and in no set.
    #[default]
    None,
    /// The owner's own paragraph, which they keep as reference material for
    /// the narrator in a set of their own that is never published.
    Owner,
}

impl Consent {
    pub fn as_str(self) -> &'static str {
        match self {
            Consent::None => "none",
            Consent::Owner => "owner",
        }
    }

    pub fn parse(word: &str) -> Option<Consent> {
        match word {
            "none" => Some(Consent::None),
            "owner" => Some(Consent::Owner),
            _ => None,
        }
    }
}

/// A request a narrator would have been sent for a chosen turn, built and
/// not sent: which pass it is for (`narration`, `arrival` or `ending`) and
/// the call as a builder states it (`{system, user, schema, history}`).
#[derive(Clone, Debug, PartialEq)]
pub struct WouldAsk {
    pub purpose: String,
    pub request: Value,
}

impl WouldAsk {
    pub fn new(purpose: &str, call: &Call) -> WouldAsk {
        WouldAsk {
            purpose: purpose.to_string(),
            request: call.to_request(),
        }
    }

    /// The prompt digest of the pass it stands in for
    /// ([`prompt_version::digest`]), as a narrated turn's verdict records
    /// it.
    pub fn prompt_digest(&self) -> Option<String> {
        prompt_version::digest(&self.purpose, self.request["system"].as_str())
    }

    /// As the paragraph's row keeps it: `{purpose, prompt_digest, request}`.
    pub fn to_json(&self) -> Value {
        json!({
            "purpose": self.purpose,
            "prompt_digest": self.prompt_digest(),
            "request": self.request,
        })
    }

    /// As a journal step keeps it: the JSON text of its purpose and request.
    pub fn to_journal(&self) -> Value {
        Value::String(json!({ "purpose": self.purpose, "request": self.request }).to_string())
    }

    /// The inverse of [`WouldAsk::to_journal`].
    pub fn from_journal(value: &Value) -> Option<WouldAsk> {
        let kept: Value = serde_json::from_str(value.as_str()?).ok()?;
        Some(WouldAsk {
            purpose: kept["purpose"].as_str()?.to_string(),
            request: kept.get("request")?.clone(),
        })
    }
}

/// The requests a narrator would have been sent for the turn the game chose
/// that `scene` answered, in the order a narrated game sends them: the act's,
/// then the ending's where the turn closed the story. Empty for any other
/// scene, and for a turn played before the game kept them.
pub fn would_ask(records: &Records, playthrough: i64, scene: i64) -> Vec<WouldAsk> {
    let Some(command) = records.first("playthrough_commands", |row| {
        int(row, "playthrough_id") == Some(playthrough)
            && int(row, "result_scene_id") == Some(scene)
            && text(row, "command") == Some(chooser::LINE)
    }) else {
        return Vec::new();
    };
    let steps = &command["journal"]["steps"];
    [WOULD_ASK, WOULD_END]
        .iter()
        .filter_map(|step| WouldAsk::from_journal(&steps[*step]))
        .collect()
}

/// The actions a scene the arc closed the story on carries.
const CLOSING: [&str; 2] = ["conclude", "ending"];

/// What the player writes a turn's paragraph from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FactsCard {
    /// The scene the paragraph is for: the one the turn was answered with.
    pub scene: i64,
    /// What the protagonist did, in the engine's words.
    pub act: String,
    /// On an arrival, what the records said on the way in, one fact a line.
    pub found: Vec<String>,
    /// What the people there did, each in the words its row keeps.
    pub people: Vec<String>,
    /// What a hazard or a doorway took from somebody.
    pub tolls: Vec<String>,
    /// Who was hit, and how they are.
    pub wounds: Vec<String>,
    /// The story's closing words, where the turn ended it.
    pub ending: Option<String>,
    /// What the turn noticed first, in the order it did: on the way in, on a
    /// look, and on the time it spent in the room ([`crate::noticed`]).
    pub noticed: Vec<String>,
    /// On a walk back into a room this game left before, what has changed
    /// there since among what it saw, one fact a line, or
    /// [`crate::revisit::UNCHANGED`] when nothing has ([`crate::revisit`]).
    /// Empty on any other turn.
    pub changed: Vec<String>,
}

/// The scenes this game was answered with on the turns the game chose, in
/// the order they were played.
pub fn chosen_scenes(records: &Records, playthrough: i64) -> Vec<i64> {
    records
        .select("playthrough_commands", |row| {
            int(row, "playthrough_id") == Some(playthrough)
                && text(row, "command") == Some(chooser::LINE)
                && text(row, "status") == Some("completed")
        })
        .iter()
        .filter_map(|row| int(row, "result_scene_id"))
        .collect()
}

/// The player's paragraph for a scene of this game, if they wrote one or
/// made a draft theirs ([`Revise`]). Only this game's: a story's opening
/// scene is every game's first. A row for one person's line of the scene
/// (`character_id`) is not the paragraph.
pub fn paragraph(records: &Records, playthrough: i64, scene: i64) -> Option<&Row> {
    records.first("playthrough_paragraphs", |row| {
        int(row, "playthrough_id") == Some(playthrough)
            && int(row, "scene_id") == Some(scene)
            && text(row, "author") == Some(PLAYER)
            && int(row, "character_id").is_none()
    })
}

/// The owner's version of what one person said in a scene of this game
/// ([`Revise`], [`reply`]), if they made it theirs: the row beside the scene
/// with that person's `character_id`. Only this game's, as with
/// [`paragraph`].
pub fn line(records: &Records, playthrough: i64, scene: i64, character: i64) -> Option<&Row> {
    records.first("playthrough_paragraphs", |row| {
        int(row, "playthrough_id") == Some(playthrough)
            && int(row, "scene_id") == Some(scene)
            && text(row, "author") == Some(PLAYER)
            && int(row, "character_id") == Some(character)
    })
}

/// What a person said in a conversation of this game, as the model wrote
/// it in their own voice (`interactions.action`, the first of the two
/// passes of a conversation): the draft of their line, in a game the model
/// narrates. The scene is in the game's log ([`Game::scene_chain`]) and
/// the person answered in it. None for a scene where they did not answer,
/// for a reply with no words, for a scene of another game, and in a game
/// the player narrates.
///
/// A NARRATION THAT FAILED LEAVES THE LINE A DRAFT. The scene then holds
/// the engine's words in place of the narrator's ([`draft`] is none), but
/// the person's answer came first and is still the model's.
pub fn reply(records: &Records, playthrough: i64, scene: i64, character: i64) -> Option<&str> {
    let game = Game::new(records, playthrough);
    if game.player_narrates() || !game.scene_chain().iter().any(|row| id(row) == scene) {
        return None;
    }
    records
        .first("interactions", |row| {
            int(row, "scene_id") == Some(scene) && int(row, "character_id") == Some(character)
        })
        .and_then(|row| text(row, "action"))
        .filter(|words| !words.trim().is_empty())
}

/// What the owner did with a model's draft of a paragraph, in a game the
/// model narrates (writing mode): the words the row keeps, and the word
/// `playthrough_paragraphs.revision` keeps for it.
///
/// THE DRAFT STAYS IN THE SCENE. The row is the owner's version beside it,
/// as a paragraph the player wrote is, and no rule and no prompt reads it:
/// a later prompt is still told the scene's own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revise<'a> {
    /// "These words are mine now": the row keeps a copy of the draft.
    Keep,
    /// The draft, changed: the row keeps the changed words.
    Edit(&'a str),
    /// Words written in place of the draft, from an empty box.
    Rewrite(&'a str),
}

impl Revise<'_> {
    /// The column's value: `kept`, `edited` or `rewritten`. A paragraph the
    /// player wrote in a game they narrate has none.
    pub fn as_str(self) -> &'static str {
        match self {
            Revise::Keep => "kept",
            Revise::Edit(_) => "edited",
            Revise::Rewrite(_) => "rewritten",
        }
    }

    /// Every value the column holds.
    pub const ALL: [&'static str; 3] = ["kept", "edited", "rewritten"];
}

/// The scenes whose words are the engine's own and no model's
/// (`Scene::ENGINE_AUTHORED`): a blow, a hazard's toll, and the arc's
/// closing words.
const ENGINE_AUTHORED: [&str; 3] = ["attack", "hazard", "conclude"];

/// The draft a model wrote for a scene of this game, in a game the model
/// narrates: the scene's words, where the scene is in the game's log
/// ([`Game::scene_chain`], the opening among them) and a model wrote them.
/// None for engine copy ([`ENGINE_AUTHORED`], or the engine's words in place
/// of a narration that failed), for a scene with no words, for a scene of
/// another game, and in a game the player narrates, whose scenes keep the
/// engine's words.
pub fn draft(records: &Records, playthrough: i64, scene: i64) -> Option<&str> {
    let game = Game::new(records, playthrough);
    if game.player_narrates() {
        return None;
    }
    let row = game
        .scene_chain()
        .into_iter()
        .find(|row| id(row) == scene)?;
    if flag(row, "engine_fallback")
        || ENGINE_AUTHORED.contains(&text(row, "resolved_action").unwrap_or(""))
    {
        return None;
    }
    text(row, "description").filter(|words| !words.trim().is_empty())
}

/// The scene waiting for the player's paragraph: the latest turn the game
/// chose, until a paragraph is written for it. None in a game the player
/// does not narrate.
pub fn waiting(records: &Records, playthrough: i64) -> Option<i64> {
    if !Game::new(records, playthrough).player_narrates() {
        return None;
    }
    chosen_scenes(records, playthrough)
        .last()
        .copied()
        .filter(|scene| paragraph(records, playthrough, *scene).is_none())
}

/// The card for a scene a turn the game chose was answered with; none for
/// any other scene.
pub fn card(records: &Records, playthrough: i64, scene: i64) -> Option<FactsCard> {
    if !chosen_scenes(records, playthrough).contains(&scene) {
        return None;
    }
    let game = Game::new(records, playthrough);
    let answered = records.find("scenes", scene)?;
    // A turn that ended the story is answered with the closing scene, which
    // the arc wrote after the act's own.
    let (acted, ending) = if CLOSING.contains(&text(answered, "resolved_action").unwrap_or("")) {
        let act =
            int(answered, "previous_scene_id").and_then(|before| records.find("scenes", before));
        (act, Some(string(answered, "description").to_string()))
    } else {
        (Some(answered), None)
    };
    let mut card = FactsCard {
        scene,
        ending,
        noticed: crate::noticed::names(
            records,
            &crate::noticed::noticed_on(records, playthrough, scene),
        ),
        ..FactsCard::default()
    };
    let Some(acted) = acted else {
        return Some(card);
    };
    let told_here = |table: &str| -> Vec<&Row> {
        game.own(table)
            .into_iter()
            .filter(|row| int(row, "scene_id") == Some(id(acted)))
            .collect()
    };
    if text(acted, "resolved_action") == Some("move") {
        let room = int(acted, "location_id").and_then(|room| records.find("locations", room));
        card.act = format!(
            "You arrive at {}.",
            room.map_or("", |room| string(room, "name"))
        );
        card.found = text(acted, "engine_fact")
            .map(|facts| facts.lines().map(str::to_string).collect())
            .unwrap_or_default();
        card.changed = crate::revisit::since_on(records, playthrough, scene)
            .map(|since| since.facts())
            .unwrap_or_default();
    } else {
        card.act = string(acted, "description").to_string();
    }
    card.people = told_here("playthrough_volitions")
        .into_iter()
        .filter(|row| text(row, "status") == Some("applied"))
        .map(|row| string(row, "fact").to_string())
        .collect();
    card.tolls = told_here("playthrough_tolls")
        .into_iter()
        .map(|toll| game.toll_to_s(toll))
        .collect();
    card.wounds = told_here("playthrough_blows")
        .into_iter()
        .filter_map(|blow| {
            let attacker = records.find("characters", int(blow, "attacker_id")?)?;
            let target = records.find("characters", int(blow, "target_id")?)?;
            Some(crate::turn::blow_to_s(
                string(attacker, "fullname"),
                target,
                int(blow, "damage")?,
                int(blow, "hp_after")?,
                int(blow, "round")?,
                game.max_hp_at(target, int(blow, "story_timestamp"))
                    .unwrap_or_default(),
            ))
        })
        .collect();
    Some(card)
}
