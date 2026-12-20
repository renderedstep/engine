//! `Playthrough::Volition::SystemOne` inside a turn: one typed request about
//! the people a volition slot decides for, asked through the turn's models
//! before the slot's rows are written, so no transaction is held open while
//! it waits. The die decides whatever the answer does not, and every way the
//! call fails ends at the die ([`volition::Judgment::Failed`]).

use super::Turn;
use crate::model::Book;
use crate::records::Row;
use crate::volition::{self, Asked, Judgment};

/// The purpose a System One receipt files unprompted speech under.
const VOLITION_SPEECH: &str = "volition_speech";

/// The purpose a System One receipt files what bystanders do under.
const VOLITION_ACTS: &str = "volition_acts";

/// The purpose a System One receipt files reactions to an arrival under.
const VOLITION_REACTIONS: &str = "volition_reactions";

impl Turn<'_, '_> {
    /// System One's judgment of `asked` in `location`, filed under
    /// `purpose`, or none when System One is off or nobody is asked anything.
    fn judged(&mut self, asked: &[Asked], location: &Row, purpose: &str) -> Option<Judgment> {
        let line = self.line.clone();
        self.judged_as(asked, location, purpose, line.as_deref())
    }

    /// [`Turn::judged`], with `action` as what the player did.
    fn judged_as(
        &mut self,
        asked: &[Asked],
        location: &Row,
        purpose: &str,
        action: Option<&str>,
    ) -> Option<Judgment> {
        if asked.is_empty() || !self.models.system_one() {
            return None;
        }
        let request = volition::typed_request(&self.m.game(), asked, location, action);
        let questions = &request["questions"];
        if questions.as_object().is_none_or(|map| map.is_empty()) {
            return None;
        }
        let filed = self.filed(purpose);
        let mut book = Book {
            store: self.m.store,
            records: &mut self.m.records,
        };
        let reply = self
            .models
            .ask_questions(&mut book, &filed, &request["state"], questions);
        Some(volition::judge(asked, questions, reply.as_ref()))
    }

    /// The typed judgment of what the people the speech die lets speak in
    /// the room the player stands in say, before the step writes it.
    pub(super) fn judged_speech(&mut self, addressee: Option<i64>) -> Option<Judgment> {
        let here = self.m.here()?;
        let asked: Vec<Asked> = self
            .m
            .speakers(Some(&here), addressee)
            .into_iter()
            .map(|(who, _)| {
                let speech = volition::speech_options(&self.m.game(), &who, &here);
                Asked {
                    character: who,
                    acts: None,
                    speech: Some(speech),
                }
            })
            .collect();
        self.judged(&asked, &here, VOLITION_SPEECH)
    }

    /// The typed judgment of what the people in the room the turn began in
    /// do, before the volition step writes it.
    pub(super) fn judged_acts(&mut self, from: Option<&Row>) -> Option<Judgment> {
        let from = from?;
        let asked: Vec<Asked> = self
            .m
            .volition_cast(Some(from))
            .into_iter()
            .map(|who| {
                let acts = self.m.acts_offered(&who, from);
                Asked {
                    character: who,
                    acts: Some(acts),
                    speech: None,
                }
            })
            .collect();
        self.judged(&asked, from, VOLITION_ACTS)
    }

    /// The typed judgment of how the people in the room the party walks
    /// into react to it, before the reactions step writes them. They are
    /// told what they see, the party walking in, and not the line the player
    /// typed: a line names where the player means to go, and was read as
    /// where the people there should go too.
    pub(super) fn judged_reactions(&mut self, destination: &Row) -> Option<Judgment> {
        let asked = self.m.arrival_asked(destination);
        let seen = volition::walked_in(&self.m.game());
        self.judged_as(&asked, destination, VOLITION_REACTIONS, Some(&seen))
    }
}
