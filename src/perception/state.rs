//! Serializable per-game perception state. No migration/backfill or implicit
//! repair is performed here. A host copies this state on snapshot/fork and
//! keeps each action's before/after value with its transactional journal step.

use super::{route, Heading, Opening, Stance, PROFILE};
use crate::boxes::Spot;
use crate::records::{id, int, text, Records, Row};
use crate::region::Region;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub room: i64,
    pub x: i64,
    pub y: i64,
}
impl Position {
    pub fn cell(self) -> Spot {
        Spot {
            x: self.x,
            y: self.y,
        }
    }
}
impl From<Stance> for Position {
    fn from(s: Stance) -> Self {
        Self {
            room: s.room,
            x: s.x,
            y: s.y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Person,
    Item,
    Door,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalMemory {
    pub destination: i64,
    pub vertical: bool,
    pub line: i64,
    pub from: i64,
    pub to: i64,
}

impl PortalMemory {
    pub fn of(opening: Opening, destination: i64) -> Self {
        let s = opening.wall.segment;
        Self {
            destination,
            vertical: s.axis == crate::boxes::Axis::X,
            line: s.line,
            from: s.from,
            to: s.to,
        }
    }
    pub fn opening(self) -> Opening {
        Opening {
            wall: crate::region::Boundary {
                segment: crate::boxes::SharedWall {
                    axis: if self.vertical {
                        crate::boxes::Axis::X
                    } else {
                        crate::boxes::Axis::Y
                    },
                    line: self.line,
                    from: self.from,
                    to: self.to,
                },
                // Bearings use the segment only, never this synthetic normal.
                outward: crate::boxes::NORTH,
            },
        }
    }
}

/// A remembered observation is a snapshot, not a pointer from which a
/// narrator may read current hidden state. Keys are (kind, id), with the
/// most recent witnessed room and position, not the current world location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub kind: Kind,
    pub id: i64,
    pub name: String,
    pub room: i64,
    pub position: Option<Position>,
    #[serde(default)]
    pub portal: Option<PortalMemory>,
}

/// Visual event receipts are stamped when the event occurs. Later movement
/// cannot turn an unwitnessed act into an observed act retroactively.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub table: String,
    pub id: i64,
    pub observed: bool,
    /// Sanitized event-time projection, not a reread of live hidden rows.
    #[serde(default)]
    pub fact: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub version: u8,
    pub player: Option<Stance>,
    /// `None` is an explicitly unknown placement after an unplaced move.
    /// It must not fall through to a stale world character's cell.
    pub people: BTreeMap<i64, Option<Position>>,
    pub observations: Vec<Observation>,
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub before: Option<Stance>,
    pub after: Option<Stance>,
    /// Axis-aligned route waypoints. Entry/turn have no within-room route.
    pub route: Vec<[i64; 2]>,
}

impl State {
    pub fn empty() -> Self {
        Self {
            version: 1,
            player: None,
            people: BTreeMap::new(),
            observations: vec![],
            events: vec![],
        }
    }

    /// Only the new-game creation path calls this. World character spots are
    /// copied once, including explicit unknowns; subsequent moves are actions.
    pub fn for_new_game(
        records: &Records,
        story: &Row,
        room: Option<i64>,
    ) -> Result<Option<Self>, String> {
        match text(story, "perception_profile") {
            None => return Ok(None),
            Some(PROFILE) => (),
            Some(_) => return Err("unsupported perception profile".into()),
        }
        let mut state = Self::empty();
        if let Some(raw) = story.get("starting_stance").filter(|v| !v.is_null()) {
            let stance: Stance = serde_json::from_value(raw.clone())
                .map_err(|e| format!("invalid starting stance: {e}"))?;
            if Some(stance.room) != room || !valid_position(records, stance.into()) {
                return Err("starting stance is not on the opening room's floor".into());
            }
            state.player = Some(stance);
        }
        for person in records.select("characters", |p| {
            int(p, "story_id") == Some(id(story)) && !crate::records::flag(p, "is_protagonist")
        }) {
            let position = (|| {
                Some(Position {
                    room: int(person, "location_id")?,
                    x: int(person, "x")?,
                    y: int(person, "y")?,
                })
            })()
            .filter(|p| valid_position(records, *p));
            state.people.insert(id(person), position);
        }
        Ok(Some(state))
    }

    /// Absent profile is legacy, even if the world has since opted in. Never
    /// construct a stance on read or use a world's new-game starting stance.
    pub fn read(game: &Row) -> Result<Option<Self>, String> {
        match text(game, "perception_profile") {
            None => Ok(None),
            Some(PROFILE) => {
                let raw = game
                    .get("perception_state")
                    .filter(|v| !v.is_null())
                    .ok_or("enabled game is missing perception state")?;
                let state: Self = serde_json::from_value(raw.clone())
                    .map_err(|e| format!("invalid perception state: {e}"))?;
                if state.version != 1 {
                    return Err("unsupported perception state version".into());
                }
                Ok(Some(state))
            }
            Some(_) => Err("unsupported perception profile".into()),
        }
    }

    pub fn turn(&mut self, quarters: i32) -> Result<Movement, String> {
        let before = self.player;
        let stance = self.player.as_mut().ok_or("no recorded stance to turn")?;
        stance.heading = stance.heading.turn(quarters);
        Ok(Movement {
            before,
            after: self.player,
            route: vec![],
        })
    }

    pub fn walk(
        &mut self,
        room: i64,
        floor: &Region,
        destination: Spot,
    ) -> Result<Movement, String> {
        let before = self.player;
        let stance = before
            .filter(|p| p.room == room)
            .ok_or("no recorded stance in this room")?;
        let path = route(floor, stance.cell(), destination).ok_or("no floor-valid route")?;
        // Walking preserves facing; explicit turn actions change it. The
        // engine never guesses a heading from an item's prose or a model.
        self.player = Some(Stance {
            x: destination.x,
            y: destination.y,
            ..stance
        });
        Ok(Movement {
            before,
            after: self.player,
            route: path.iter().map(|p| [p.x, p.y]).collect(),
        })
    }

    pub fn enter(&mut self, records: &Records, origin: Option<i64>, destination: i64) -> Movement {
        let before = self.player;
        self.player = entry(records, origin, destination);
        Movement {
            before,
            after: self.player,
            route: vec![],
        }
    }

    pub fn move_person(
        &mut self,
        person: i64,
        records: &Records,
        origin: Option<i64>,
        destination: i64,
    ) {
        self.people.insert(
            person,
            entry(records, origin, destination).map(Position::from),
        );
    }

    pub fn remember(&mut self, observation: Observation) {
        if let Some(old) = self
            .observations
            .iter_mut()
            .find(|o| o.kind == observation.kind && o.id == observation.id)
        {
            *old = observation;
        } else {
            self.observations.push(observation);
            self.observations.sort_by_key(|o| (o.kind, o.id));
        }
    }

    pub fn record_event(&mut self, table: &str, id: i64, observed: bool) {
        // A retry may repeat the receipt but cannot change its historical
        // observation by testing a later stance.
        if !self.events.iter().any(|e| e.table == table && e.id == id) {
            self.events.push(Event {
                table: table.into(),
                id,
                observed,
                fact: None,
            });
        }
    }

    pub fn witnessed(&self, table: &str, id: i64) -> bool {
        self.events
            .iter()
            .any(|e| e.table == table && e.id == id && e.observed)
    }
}

pub fn indoor_floor(records: &Records, room: &Row) -> Option<Region> {
    if crate::town::is_town(records, id(room))
        || int(room, "parent_location_id")
            .is_some_and(|parent| crate::town::is_town(records, parent))
    {
        return None;
    }
    Region::of(room).ok().flatten()
}
fn valid_position(records: &Records, p: Position) -> bool {
    records
        .find("locations", p.room)
        .and_then(|r| indoor_floor(records, r))
        .is_some_and(|r| r.contains(p.cell()))
}

pub fn entry(records: &Records, origin: Option<i64>, destination: i64) -> Option<Stance> {
    let from = records.find("locations", origin?)?;
    let to = records.find("locations", destination)?;
    if int(to, "parent_location_id").is_none() {
        // A room that stands on its own is entered at the door of its own
        // way back, whatever room the way came from.
        let back = records.first("location_connections", |edge| {
            int(edge, "location_id") == Some(destination)
                && int(edge, "connected_location_id") == origin
        })?;
        let stance = super::lone_opening(records, to, id(back))?.entry(destination);
        return indoor_floor(records, to)?
            .contains(stance.cell())
            .then_some(stance);
    }
    // Coordinates in unrelated parents are different planes, not adjoining
    // rooms. Stairs and nonphysical openings intentionally have no stance.
    let parent = int(from, "parent_location_id")?;
    if int(to, "parent_location_id") != Some(parent) {
        return None;
    }
    let here = indoor_floor(records, to)?;
    let there = indoor_floor(records, from)?;
    let stance = Opening::between(&here, &there)?.entry(destination);
    here.contains(stance.cell()).then_some(stance)
}

/// Fixed relative-step vocabulary; the model never supplies an orientation.
pub fn step(stance: Stance, direction: &str) -> Option<Spot> {
    let heading = match direction {
        "ahead" => stance.heading,
        "right" => stance.heading.turn(1),
        "back" => stance.heading.turn(2),
        "left" => stance.heading.turn(-1),
        _ => return None,
    };
    let (dx, dy) = match heading {
        Heading::North => (0, -1),
        Heading::East => (1, 0),
        Heading::South => (0, 1),
        Heading::West => (-1, 0),
    };
    Some(Spot {
        x: stance.x.checked_add(dx)?,
        y: stance.y.checked_add(dy)?,
    })
}
