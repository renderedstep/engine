//! `Scene::Narrator#prompt_for`: the narrator's request for one typed line,
//! the moment it happens in and what the engine already did; and
//! `Scene::Ending#prompt_for`, the request for a game's last paragraph.
//!
//! The turn asks for it once it has written the line's effect and settled
//! what everybody else in the room does on it, so the moment is read off the
//! rows as they stand after those writes, and what the others did that the
//! player could see is told after the player's own act. A caller holding a
//! staged position's rows builds the same request with nothing played.

use crate::data;
use crate::facts;
use crate::model::Call;
use crate::moment::{Handled, Moment};
use crate::playthrough::Game;
use crate::records::Row;

/// The kind of turn that looks around the room, or at somebody in it: a
/// look the classifier read with no thing to examine. Its request tells how
/// each person here looks ([`crate::moment::LOOKS`]).
pub const LOOK: &str = "look";

/// The narrator's prompt for `command` in the moment `game` stands in.
pub fn prompt(
    game: Game,
    command: &str,
    fact: Option<&str>,
    doing: Option<&str>,
    handled: Option<Handled>,
) -> String {
    let moment = Moment {
        game,
        handled,
        ending: None,
    };
    let context = moment.line_context(doing == Some(LOOK));
    facts::framing_seen(&context, command, fact, doing, &moment.acts_seen())
}

/// The whole call: the narrator's instructions and [`prompt`]. It carries no
/// schema, because the narration streams.
pub fn call(
    game: Game,
    command: &str,
    fact: Option<&str>,
    doing: Option<&str>,
    handled: Option<Handled>,
) -> Call {
    Call {
        system: Some(data::narrator_instructions().to_string()),
        ..Call::prompt(prompt(game, command, fact, doing, handled))
    }
}

/// The call on a turn the player put something on, took it off, picked it
/// up or put it down, whose act the game told in its own line `act`: the
/// narrator's instructions and the moment, asking it to tell only what else
/// the game recorded. None when nothing else was recorded, which asks no
/// narrator at all.
pub fn reaction_call(game: Game, act: &str, handled: Option<Handled>) -> Option<Call> {
    let moment = Moment {
        game,
        handled,
        ending: None,
    };
    let recorded = moment.recorded_besides();
    if recorded.is_empty() {
        return None;
    }
    Some(Call {
        system: Some(data::narrator_instructions().to_string()),
        ..Call::prompt(facts::reaction_framing(
            &moment.narration_context(true, true),
            act,
            &recorded,
        ))
    })
}

/// The last paragraph's call, on the line that concluded the story's arc:
/// the ending's instructions and the moment with the outcome `outcome` (a
/// `quest_outcomes` row) this game reached.
pub fn ending_call(game: Game, outcome: &Row) -> Call {
    let moment = Moment {
        game,
        handled: None,
        ending: Some(outcome),
    };
    Call {
        system: Some(data::ending_instructions().to_string()),
        ..Call::prompt(format!(
            "{}\n\nWrite the ending.\n",
            moment.narration_context(true, true)
        ))
    }
}
