//! Perception writes belong to the same transaction as their engine action.
use super::Mechanics;
use crate::engine::Error;
use crate::perception::state::{Kind, Movement, Position, State};
use crate::perception::view::View;
use crate::records::{id, int, string, Row};

pub(super) fn action(line: &str) -> bool {
    let line = crate::grammar::unslashed(line);
    matches!(
        line.as_str(),
        "turn left"
            | "look around"
            | "turn right"
            | "turn around"
            | "step ahead"
            | "step left"
            | "step right"
            | "step back"
    ) || line.starts_with("approach ")
}

impl Mechanics<'_> {
    pub(crate) fn perception_state(&self) -> Result<Option<State>, Error> {
        State::read(self.game().row).map_err(Error::Database)
    }
    fn keep_perception(&mut self, state: &State) -> Result<(), Error> {
        self.update(
            "playthroughs",
            self.playthrough,
            vec![(
                "perception_state",
                serde_json::to_value(state).expect("perception JSON"),
            )],
        )
    }
    pub(crate) fn observe_perception(&mut self, room: &Row) -> Result<(), Error> {
        let Some(mut state) = self.perception_state()? else {
            return Ok(());
        };
        for person in self.game().characters_located_in(room) {
            if Some(id(person)) == self.player_id() {
                continue;
            }
            state.people.entry(id(person)).or_insert_with(|| {
                if int(person, "location_id") != Some(id(room)) {
                    return None;
                }
                Some(Position {
                    room: id(room),
                    x: int(person, "x")?,
                    y: int(person, "y")?,
                })
            });
        }
        let view = View::compute(&self.game(), &state, room);
        view.remember(&mut state);
        self.keep_perception(&state)
    }
    pub(crate) fn enter_perception(&mut self, destination: i64) -> Result<Option<Movement>, Error> {
        let Some(mut state) = self.perception_state()? else {
            return Ok(None);
        };
        let origin = int(self.game().row, "current_location_id");
        let movement = state.enter(&self.records, origin, destination);
        let mut followers: Vec<i64> = self.game().followers().iter().map(|who| id(who)).collect();
        followers.extend(
            self.records
                .select("characters", |p| {
                    int(p, "story_id") == Some(self.story_id())
                        && crate::records::flag(p, "is_companion")
                })
                .iter()
                .map(|p| id(p)),
        );
        followers.sort_unstable();
        followers.dedup();
        for person in followers {
            state.move_person(person, &self.records, origin, destination);
        }
        self.keep_perception(&state)?;
        self.observe_perception(&self.row("locations", destination)?)?;
        Ok(Some(movement))
    }
    pub(crate) fn person_perception_move(
        &mut self,
        who: i64,
        origin: Option<i64>,
        destination: Option<i64>,
    ) -> Result<(), Error> {
        let Some(mut state) = self.perception_state()? else {
            return Ok(());
        };
        if origin == destination {
            return Ok(());
        }
        match destination {
            Some(destination) => state.move_person(who, &self.records, origin, destination),
            None => {
                state.people.insert(who, None);
            }
        }
        self.keep_perception(&state)
    }
    pub(crate) fn planned_view_action(
        &self,
        command: &str,
    ) -> Result<(State, Movement, String), String> {
        let mut state = self
            .game()
            .perception()
            .ok_or("perception is not enabled")?;
        let room = self.here().ok_or("no current room")?;
        let stance = state
            .player
            .filter(|s| s.room == id(&room))
            .ok_or("no recorded stance in this room")?;
        let floor = crate::perception::state::indoor_floor(&self.records, &room)
            .ok_or("no recorded floor")?;
        if !floor.contains(stance.cell()) {
            return Err("recorded stance is off the floor".into());
        }
        let line = crate::grammar::unslashed(command);
        let line = if line == "look around" {
            "turn around"
        } else {
            &line
        };
        let (movement, words) = if let Some(turn) = line.strip_prefix("turn ") {
            let (quarters, words) = match turn {
                "left" => (-1, "You turn left."),
                "right" => (1, "You turn right."),
                "around" => (2, "You turn around."),
                _ => return Err("unknown turn".into()),
            };
            (state.turn(quarters)?, words.to_string())
        } else if let Some(direction) = line.strip_prefix("step ") {
            let destination =
                crate::perception::state::step(stance, direction).ok_or("invalid step")?;
            let words = match direction {
                "ahead" => "You step ahead.",
                "left" => "You step to your left.",
                "right" => "You step to your right.",
                "back" => "You step back.",
                _ => return Err("unknown step".into()),
            };
            (
                state.walk(id(&room), &floor, destination)?,
                words.to_string(),
            )
        } else if let Some(name) = line.strip_prefix("approach ") {
            let matches: Vec<_> = state
                .observations
                .iter()
                .filter(|o| {
                    o.room == id(&room)
                        && o.position.is_some()
                        && crate::text::casecmp(
                            crate::room::without_determiners(&o.name),
                            crate::room::without_determiners(name),
                        )
                })
                .cloned()
                .collect();
            let [observed] = matches.as_slice() else {
                return Err("approach needs one previously observed positioned target".into());
            };
            let position = observed.position.expect("positioned observation");
            (
                state.walk(id(&room), &floor, position.cell())?,
                format!(
                    "You walk to the last place where you saw {}.",
                    crate::moment::own_name(&observed.name)
                ),
            )
        } else {
            return Err("unknown viewpoint action".into());
        };
        Ok((state, movement, words))
    }
    pub(crate) fn play_view_action(&mut self, command: &str) -> Result<(Movement, String), Error> {
        let (state, movement, words) =
            self.planned_view_action(command).map_err(Error::Database)?;
        self.keep_perception(&state)?;
        if let Some(room) = self.here() {
            self.observe_perception(&room)?;
        }
        Ok((movement, words))
    }
    pub(crate) fn perception_room(&self) -> Option<i64> {
        self.game()
            .perception()
            .and_then(|s| s.player)
            .map(|s| s.room)
            .or(self.arriving)
            .or(self.leaving_for)
            .or_else(|| int(self.game().row, "current_location_id"))
    }

    pub(crate) fn perception_sees(&self, kind: Kind, target: i64) -> bool {
        let Some(state) = self.game().perception() else {
            return true;
        };
        let Some(room) = state
            .player
            .and_then(|s| self.records.find("locations", s.room))
        else {
            return false;
        };
        View::compute(&self.game(), &state, room).sees(kind, target)
    }
    pub(crate) fn keep_perceived_event(
        &mut self,
        table: &str,
        row: i64,
        fact: Option<String>,
        visual: bool,
    ) -> Result<(), Error> {
        let Some(mut state) = self.perception_state()? else {
            return Ok(());
        };
        if state.events.iter().any(|e| e.table == table && e.id == row) {
            return Ok(());
        }
        state.record_event(table, row, visual);
        state.events.last_mut().expect("new receipt").fact = fact;
        self.keep_perception(&state)
    }
    pub(crate) fn perceive_insert(&mut self, table: &str, row: &Row) -> Result<(), Error> {
        if self.game().perception().is_none() {
            return Ok(());
        }
        let player = self.player_id();
        let fact = match table {
            "playthrough_blows" => {
                let attacker = int(row, "attacker_id");
                let target = int(row, "target_id");
                let visible = |who: Option<i64>| {
                    who == player || who.is_some_and(|id| self.perception_sees(Kind::Person, id))
                };
                if visible(attacker) && visible(target) {
                    let name = |column| {
                        string(self.game().character(int(row, column).unwrap()), "fullname")
                            .to_string()
                    };
                    let damage = int(row, "damage").unwrap();
                    let fate = if int(row, "hp_after") == Some(0) {
                        "dead: that was the blow that killed them"
                    } else {
                        "alive"
                    };
                    Some(format!(
                        "{} struck {} for {damage} hit point{}. {} is {fate}.",
                        name("attacker_id"),
                        name("target_id"),
                        if damage == 1 { "" } else { "s" },
                        name("target_id")
                    ))
                } else if target == player {
                    Some(format!(
                        "You lost {} hit points to an attack you did not see.",
                        int(row, "damage").unwrap()
                    ))
                } else if attacker == player {
                    Some("You attacked someone outside your view. Their condition is not a visual observation.".into())
                } else {
                    None
                }
            }
            "playthrough_tolls" => {
                let who = int(row, "character_id");
                (who == player || who.is_some_and(|who| self.perception_sees(Kind::Person, who)))
                    .then(|| crate::moment::one_toll(&self.game(), row))
            }
            _ => return Ok(()),
        };
        let visual = fact.is_some()
            && (table != "playthrough_blows"
                || ["attacker_id", "target_id"].iter().all(|key| {
                    let who = int(row, key);
                    who == player || who.is_some_and(|who| self.perception_sees(Kind::Person, who))
                }));
        self.keep_perceived_event(table, id(row), fact, visual)
    }
}
