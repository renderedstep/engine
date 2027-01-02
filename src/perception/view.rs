//! One computed view for narration, arrival, notice and discovery. The audit
//! can name hidden record IDs; the narrator projection cannot read their rows.

use super::state::{indoor_floor, Kind, Observation, Position, State};
use super::{
    bearing, cell_view, opening_bearing, opening_view, Bearing, Opening, Stance, Visibility,
};
use crate::playthrough::Game;
use crate::records::{id, int, string, text, Row};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const INSTRUCTION: &str = "Describe only what is in view as seen now. A known person, thing or way out that is out of view is not a new observation. Do not reveal an unseen person's presence, actions or condition unless the recorded event says the player perceived them.";
pub const UNKNOWN_STANCE: &str = "The player's position and facing in this room are not recorded. Do not assign left, right, ahead or behind, or claim that a person or thing is in view.";
pub const UNKNOWN_FLOOR: &str =
    "A wall-based view is not available here. Do not claim that a person or thing is in view.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Knowledge {
    VisibleNow,
    KnownOutOfView,
    NeverSeen,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audit {
    pub kind: Kind,
    pub id: i64,
    pub visibility: Visibility,
    pub knowledge: Knowledge,
}

/// Only observed names and positions enter a model-facing projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub observation: Observation,
    pub bearing: Bearing,
    pub fixed: bool,
    pub broken: bool,
    pub holder: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remembered {
    pub observation: Observation,
    /// Static doors may have a bearing. Never use live positions of unseen
    /// people/items to compute their remembered bearing or current room.
    pub bearing: Option<Bearing>,
}

#[derive(Clone, Debug)]
pub struct View {
    pub room: i64,
    pub name: String,
    pub shape: Option<(&'static str, &'static str)>,
    pub floor_known: bool,
    pub stance: Option<Stance>,
    pub visible: Vec<Seen>,
    pub remembered: Vec<Remembered>,
    pub audit: Vec<Audit>,
}

impl View {
    pub fn compute(game: &Game, state: &State, room: &Row) -> Self {
        let floor = indoor_floor(game.records, room);
        let stance = state
            .player
            .filter(|s| s.room == id(room) && floor.as_ref().is_some_and(|r| r.contains(s.cell())));
        let mut view = Self {
            room: id(room),
            name: string(room, "name").into(),
            shape: floor
                .as_ref()
                .map(|r| r.shape_words().unwrap_or(("a", "rectangular"))),
            floor_known: floor.is_some(),
            stance,
            visible: vec![],
            remembered: vec![],
            audit: vec![],
        };
        let classify = |position: Option<Position>| {
            floor.as_ref().map_or(Visibility::Unknown, |r| {
                cell_view(
                    r,
                    stance,
                    position.filter(|p| p.room == id(room)).map(Position::cell),
                )
            })
        };
        for person in game.characters_located_in(room) {
            if Some(id(person)) == int(game.row, "character_id") {
                continue;
            }
            let position = state.people.get(&id(person)).copied().flatten();
            let visibility = classify(position);
            view.push(state, Kind::Person, id(person), visibility, || Seen {
                observation: Observation {
                    kind: Kind::Person,
                    id: id(person),
                    name: string(person, "fullname").into(),
                    room: id(room),
                    position,
                    portal: None,
                },
                bearing: bearing(
                    stance.expect("visible stance"),
                    position.expect("visible cell").cell(),
                ),
                fixed: false,
                broken: false,
                holder: None,
            });
        }
        let present: BTreeSet<_> = game
            .characters_located_in(room)
            .into_iter()
            .map(id)
            .collect();
        for item in game.own("items").into_iter().filter(|item| {
            (int(item, "location_id") == Some(id(room))
                || int(item, "character_id").is_some_and(|who| present.contains(&who))
                || int(item, "within_id").is_some())
                && matches!(
                    text(item, "disposition"),
                    Some("intact" | crate::physics::BROKEN)
                )
        }) {
            let position =
                item_position(game, state, item, id(room), &present, &mut BTreeSet::new());
            let visibility = classify(position);
            view.push(state, Kind::Item, id(item), visibility, || Seen {
                observation: Observation {
                    kind: Kind::Item,
                    id: id(item),
                    name: string(item, "name").into(),
                    room: id(room),
                    position,
                    portal: None,
                },
                bearing: bearing(
                    stance.expect("visible stance"),
                    position.expect("visible cell").cell(),
                ),
                fixed: text(item, "tier") == Some(crate::kit::FIXTURE),
                broken: text(item, "disposition") == Some(crate::physics::BROKEN),
                holder: int(item, "character_id")
                    .map(|who| string(game.character(who), "fullname").to_string()),
            });
        }
        for edge in game.records.select("location_connections", |e| {
            int(e, "location_id") == Some(id(room))
        }) {
            let Some(other) = int(edge, "connected_location_id")
                .and_then(|id| game.records.find("locations", id))
            else {
                continue;
            };
            if game.fallen(other) {
                continue;
            }
            let opening = (|| {
                if int(room, "parent_location_id").is_none() {
                    return super::lone_opening(game.records, room, id(edge));
                }
                let parent = int(room, "parent_location_id")?;
                if int(other, "parent_location_id") != Some(parent) {
                    return None;
                }
                Opening::between(floor.as_ref()?, &indoor_floor(game.records, other)?)
            })();
            let visibility = match (&floor, opening) {
                (Some(floor), Some(opening)) => opening_view(floor, stance, opening),
                _ => Visibility::Unknown,
            };
            view.push(state, Kind::Door, id(edge), visibility, || Seen {
                observation: Observation {
                    kind: Kind::Door,
                    id: id(edge),
                    name: string(other, "name").into(),
                    room: id(room),
                    position: None,
                    portal: opening.map(|o| super::state::PortalMemory::of(o, id(other))),
                },
                bearing: opening_bearing(
                    stance.expect("visible stance"),
                    opening.expect("visible opening"),
                ),
                fixed: true,
                broken: false,
                holder: None,
            });
            if let Some(remembered) = view
                .remembered
                .iter_mut()
                .find(|r| r.observation.kind == Kind::Door && r.observation.id == id(edge))
            {
                remembered.bearing = stance
                    .zip(remembered.observation.portal)
                    .map(|(s, p)| opening_bearing(s, p.opening()));
            }
        }
        // Memories are selected by their observed room, never by a live cast
        // query. A hidden departure therefore reveals no negative observation.
        let carried: BTreeSet<_> = game.carried().into_iter().map(id).collect();
        for observation in state
            .observations
            .iter()
            .filter(|o| o.room == id(room) && !(o.kind == Kind::Item && carried.contains(&o.id)))
        {
            if view.visible.iter().any(|v| {
                v.observation.kind == observation.kind && v.observation.id == observation.id
            }) || view.remembered.iter().any(|v| {
                v.observation.kind == observation.kind && v.observation.id == observation.id
            }) {
                continue;
            }
            view.remembered.push(Remembered {
                observation: observation.clone(),
                bearing: stance
                    .zip(observation.portal)
                    .map(|(s, p)| opening_bearing(s, p.opening())),
            });
        }
        view.visible
            .sort_by_key(|v| (v.observation.kind, v.observation.id));
        view.remembered
            .sort_by_key(|v| (v.observation.kind, v.observation.id));
        view
    }

    fn push(
        &mut self,
        state: &State,
        kind: Kind,
        id: i64,
        visibility: Visibility,
        seen: impl FnOnce() -> Seen,
    ) {
        let memory = state
            .observations
            .iter()
            .find(|o| o.kind == kind && o.id == id && o.room == self.room);
        let knowledge = match (visibility, memory.is_some()) {
            (Visibility::Visible, _) => Knowledge::VisibleNow,
            (Visibility::Unknown, _) => Knowledge::Unknown,
            (_, true) => Knowledge::KnownOutOfView,
            (_, false) => Knowledge::NeverSeen,
        };
        self.audit.push(Audit {
            kind,
            id,
            visibility,
            knowledge,
        });
        if visibility == Visibility::Visible {
            self.visible.push(seen());
        } else if let Some(observation) = memory {
            self.remembered.push(Remembered {
                observation: observation.clone(),
                bearing: None,
            });
        }
    }

    pub fn sees(&self, kind: Kind, id: i64) -> bool {
        self.visible
            .iter()
            .any(|v| v.observation.kind == kind && v.observation.id == id)
    }

    /// Call within the engine action's transaction, never while building a
    /// prompt. A read cannot discover entities or mutate a game's history.
    pub fn remember(&self, state: &mut State) {
        for seen in &self.visible {
            state.remember(seen.observation.clone());
        }
    }

    pub fn narrator_words(&self) -> String {
        let mut lines = vec![match self.shape {
            Some((article, shape)) => format!("You are in {}, {article} {shape} room.", self.name),
            None => format!("You are in {}.", self.name),
        }];
        if !self.floor_known {
            lines.push(UNKNOWN_FLOOR.into());
        } else if self.stance.is_none() {
            lines.push(UNKNOWN_STANCE.into());
        }
        for door in self
            .visible
            .iter()
            .filter(|s| s.observation.kind == Kind::Door)
        {
            lines.push(format!(
                "The door to {} is {}, within view.",
                door.observation.name,
                door.bearing.words()
            ));
        }
        for door in self
            .remembered
            .iter()
            .filter(|s| s.observation.kind == Kind::Door)
        {
            lines.push(match door.bearing {
                Some(bearing) => format!(
                    "The known door to {} is {}, out of view.",
                    door.observation.name,
                    bearing.words()
                ),
                None => format!(
                    "The way to {} is known, but its position from here is not recorded.",
                    door.observation.name
                ),
            });
        }
        for kind in [Kind::Person, Kind::Item] {
            let seen: Vec<_> = self
                .visible
                .iter()
                .filter(|s| s.observation.kind == kind)
                .collect();
            if seen.is_empty() && self.stance.is_some() {
                lines.push(
                    if kind == Kind::Person {
                        "No one else is in view."
                    } else {
                        "No floor things are in view."
                    }
                    .into(),
                );
            }
            for s in seen {
                lines.push(if kind == Kind::Person {
                    format!("You can see {} {}.", s.observation.name, s.bearing.words())
                } else {
                    format!(
                        "The {} is {}, within view.",
                        s.observation.name,
                        s.bearing.words()
                    )
                });
                if kind == Kind::Item && s.fixed {
                    lines.push("It is fixed in place and is not takeable.".into());
                }
                if let Some(holder) = &s.holder {
                    lines.push(format!(
                        "{holder} has {} now.",
                        crate::moment::definite_name(&s.observation.name)
                    ));
                }
                if kind == Kind::Item && s.broken {
                    lines.push(crate::text::upcase_first(&format!(
                        "{} lies broken.",
                        crate::moment::definite_name(&s.observation.name)
                    )));
                }
            }
        }
        for memory in self
            .remembered
            .iter()
            .filter(|m| m.observation.kind != Kind::Door)
        {
            let o = &memory.observation;
            lines.push(if o.kind == Kind::Person {
                format!("{} is known from an earlier observation, but is not in view. Do not infer their current whereabouts or condition.",o.name)
            } else {
                format!("The {} is known from an earlier observation, but is not in view. Do not infer its current whereabouts or state.",o.name)
            });
        }
        lines.join("\n")
    }
}

fn item_position(
    game: &Game,
    state: &State,
    item: &Row,
    room: i64,
    present: &BTreeSet<i64>,
    visited: &mut BTreeSet<i64>,
) -> Option<Position> {
    if !visited.insert(id(item)) {
        return None;
    }
    if let Some(parent) = int(item, "within_id") {
        // Contents of an unsearched container are not a new sighting merely
        // because the container is visible. Attached parts inherit the spot.
        let parent = game.records.find("items", parent)?;
        if text(item, "how") == Some("in")
            && text(parent, "holds") == Some("closed")
            && int(parent, "searched_at").is_none()
        {
            return None;
        }
        if int(parent, "playthrough_id") != Some(game.id()) {
            return None;
        }
        return item_position(game, state, parent, room, present, visited);
    }
    if let Some(holder) = int(item, "character_id") {
        if !present.contains(&holder) {
            return None;
        }
        return state
            .people
            .get(&holder)
            .copied()
            .flatten()
            .filter(|p| p.room == room);
    }
    if int(item, "location_id") != Some(room) {
        return None;
    }
    Some(Position {
        room,
        x: int(item, "x")?,
        y: int(item, "y")?,
    })
}
