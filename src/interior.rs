//! How a building's inside is divided into rooms and doorways: the layout
//! decision of `Location::Interior`, returned as values instead of written.
//!
//! Every draw comes from one generator, in the Ruby order: the footprint (when
//! the place has none), the storey count, the basements, every storey's boxes,
//! each room's conditions as it is created, the stairs, then the extra doors.
//! Each room's sort is dealt from the building's, with no draw at all.

use crate::boxes::{Box, Spot, EAST, NORTH, SOUTH, WEST};
use crate::danger::{self, Hazard};
use crate::kind;
use crate::parameters::Parameters;
use crate::random::Random;
use crate::roll::{self, Seed};

pub const MINIMUM_SIDE: i64 = 3;
pub const STOREYS: (i64, i64) = (1, 3);
pub const ROOMS_PER_STOREY: (i64, i64) = (2, 6);
pub const BASEMENTS: (i64, i64) = (0, 0);
pub const FOOTPRINT_SIDES: (i64, i64) = (9, 18);
pub const STAIRWELLS: (i64, i64) = (1, 2);
pub const DOOR_DIE: i64 = 6;
pub const EXTRA_DOOR_SHARE: i64 = 2;
pub const PACES_PER_MINUTE: i64 = 100;
/// `Location::ExitsSchema::MAX_EXITS`; the entry keeps one doorway spare
/// for the way in.
pub const MAX_EXITS: usize = 4;
pub const WALKING: &str = "walking";
pub const STAIRS: &str = "taking stairs";
/// `LocationConnection::DISTANCES`: a name and the most minutes it covers.
pub const DISTANCES: [(&str, i64); 5] = [
    ("adjacent", 1),
    ("a short walk", 5),
    ("across the district", 20),
    ("a long journey", 120),
    ("days away", 2880),
];

/// The place being laid out and the story around it.
#[derive(Clone, Debug)]
pub struct Place<'a> {
    pub story_id: i64,
    pub id: i64,
    pub name: &'a str,
    /// The story's clock in seconds, which seeds each new room's danger.
    pub clock: i64,
    /// How many locations the story holds before the first room is made,
    /// the place itself included.
    pub existing_locations: i64,
    /// `[width, depth]`, or `None` to roll one.
    pub footprint: Option<(i64, i64)>,
    /// What sort of building this is (`Location::Kind::BUILDINGS`), which
    /// decides the sort each room is dealt, or `None` to deal none.
    pub kind: Option<&'a str>,
    /// How cluttered the place is, which every room of it is too.
    pub density: Option<&'a str>,
}

/// One room as it would be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub name: String,
    pub bounds: Box,
    pub floor_shape: Option<crate::region::FloorShape>,
    pub danger: &'static str,
    pub hazard: Option<Hazard>,
    /// The sort of room it was dealt (`Location::Kind.deal`).
    pub kind: Option<&'static str>,
    pub density: Option<String>,
}

impl Room {
    /// The stub's measured description, before the room writer is called.
    pub fn teaser(&self, place: &str) -> String {
        if let Some(shape) = &self.floor_shape {
            let region = crate::region::Region::new(self.bounds, Some(shape.clone()))
                .expect("validated layout floor");
            if let Some((article, name)) = region.shape_words() {
                return format!(
                    "A room inside {place}, with {article} {name} floor occupying {} square paces on storey {}.",
                    region.area(), self.bounds.z
                );
            }
        }
        format!(
            "A room inside {place}, {} by {} paces on storey {}.",
            self.bounds.width, self.bounds.depth, self.bounds.z
        )
    }
}

/// One doorway row, by room index, in the order the rows would be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub distance: &'static str,
    pub travel_method: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub footprint: (i64, i64),
    /// In creation order; index 0 is the entry.
    pub rooms: Vec<Room>,
    pub edges: Vec<Edge>,
}

/// What a room is called until it is realized.
pub fn placeholder_name(place_name: &str, number: usize) -> String {
    format!("{place_name} room {number}")
}

/// `Interior.lay_out!`, without the writing. `below` is a count of storeys
/// under ground and wins over the parameters; `parameters` are the picks a
/// building was given, if any.
///
/// # Panics
/// When `below` is negative, which Ruby refuses too.
pub fn lay_out(place: &Place, below: Option<i64>, parameters: Option<&Parameters>) -> Layout {
    assert!(below.is_none_or(|b| b >= 0), "below is a count of storeys");
    let mut builder = Builder::new(place);
    let rng = &mut builder.rng;
    let (width, depth) = place.footprint.unwrap_or_else(|| {
        let width = from_range(FOOTPRINT_SIDES, rng);
        (width, from_range(FOOTPRINT_SIDES, rng))
    });
    let above = match parameters {
        Some(p) => p.above(),
        None => from_range(STOREYS, rng),
    };
    let basements = match (below, parameters) {
        (Some(b), _) => b,
        (None, Some(p)) => p.below(),
        (None, None) if BASEMENTS.0 == BASEMENTS.1 => BASEMENTS.0,
        (None, None) => from_range(BASEMENTS, rng),
    };
    let plans: Vec<Vec<Box>> = (0..above)
        .chain(-basements..0)
        .map(|z| builder.storey_boxes(width, depth, z))
        .collect();

    let mut storeys: Vec<Vec<usize>> = Vec::new();
    for boxes in plans {
        let storey = boxes
            .into_iter()
            .map(|bounds| builder.create_room(place, bounds, parameters))
            .collect();
        storeys.push(storey);
    }
    for storey in &storeys {
        for pair in storey.windows(2) {
            builder.connect(pair[0], pair[1], WALKING);
        }
    }
    let mut by_height = storeys.clone();
    by_height.sort_by_key(|storey| builder.rooms[storey[0]].bounds.z);
    for pair in by_height.windows(2) {
        builder.raise_stairs(&pair[0], &pair[1]);
    }
    for storey in &storeys {
        builder.open_extra_doors(storey);
    }
    builder.close_connectivity();
    let storeys: Vec<i64> = builder.rooms.iter().map(|room| room.bounds.z).collect();
    for (room, dealt) in builder
        .rooms
        .iter_mut()
        .zip(kind::deal(place.kind, &storeys))
    {
        room.kind = dealt;
    }
    Layout {
        footprint: (width, depth),
        rooms: builder.rooms,
        edges: builder.edges,
    }
}

/// `Roll.one_of(range.to_a)`.
fn from_range((low, high): (i64, i64), rng: &mut Random) -> i64 {
    low + roll::one_of((high - low + 1) as usize, rng) as i64
}

/// The rooms and doorways of one place as they are drawn, out of the
/// place's own generator (`Roll::INTERIOR`). A floor (`floor`) is drawn
/// with the same pieces.
pub(crate) struct Builder {
    pub(crate) rng: Random,
    pub(crate) rooms: Vec<Room>,
    pub(crate) edges: Vec<Edge>,
    /// The room a floor's way down lands on, which keeps a doorway spare as
    /// the entry does.
    pub(crate) way_down: Option<usize>,
    /// The most doorways a room is given: `MAX_EXITS`, or the cap a town's
    /// plan sets (`town::TownPlan::door_cap`).
    pub(crate) cap: usize,
}

impl Builder {
    pub(crate) fn new(place: &Place) -> Builder {
        Builder {
            rng: Seed {
                story: place.story_id.into(),
                sequence: place.id.into(),
                kind: roll::INTERIOR,
                ..Seed::default()
            }
            .generator(),
            rooms: Vec::new(),
            edges: Vec::new(),
            way_down: None,
            cap: MAX_EXITS,
        }
    }

    fn storey_boxes(&mut self, width: i64, depth: i64, z: i64) -> Vec<Box> {
        let most_columns = (width / MINIMUM_SIDE).min(ROOMS_PER_STOREY.1).max(1);
        let columns = from_range((1, most_columns), &mut self.rng);
        let most_rows = (depth / MINIMUM_SIDE)
            .min(ROOMS_PER_STOREY.1 / columns)
            .max(1);
        let fewest_rows = ((ROOMS_PER_STOREY.0 + columns - 1) / columns)
            .max(1)
            .min(most_rows);
        let rows = from_range((fewest_rows, most_rows), &mut self.rng);
        self.grid(width, depth, z, columns, rows)
    }

    /// `columns` by `rows` boxes over the footprint, in the serpentine.
    pub(crate) fn grid(
        &mut self,
        width: i64,
        depth: i64,
        z: i64,
        columns: i64,
        rows: i64,
    ) -> Vec<Box> {
        let widths = self.share(width, columns);
        let depths = self.share(depth, rows);
        let lefts = offsets(&widths);
        let tops = offsets(&depths);
        self.serpentine(columns as usize, rows as usize)
            .into_iter()
            .map(|(column, row)| Box {
                x: lefts[column],
                y: tops[row],
                z,
                width: widths[column],
                depth: depths[row],
            })
            .collect()
    }

    /// Splits `length` into `parts`, each at least the minimum side where the
    /// length allows, the remainder handed out a pace at a time.
    fn share(&mut self, length: i64, parts: i64) -> Vec<i64> {
        let smallest = MINIMUM_SIDE.min(length.div_euclid(parts));
        let mut sizes = vec![smallest; parts as usize];
        for _ in 0..(length - smallest * parts) {
            sizes[roll::one_of(parts as usize, &mut self.rng)] += 1;
        }
        sizes
    }

    /// Cells in a snake, row by row or column by column, so neighbours in
    /// the list share a wall.
    fn serpentine(&mut self, columns: usize, rows: usize) -> Vec<(usize, usize)> {
        let by_rows = roll::one_of(2, &mut self.rng) == 0;
        let ordered = |count: usize, line: usize| -> Vec<usize> {
            if line.is_multiple_of(2) {
                (0..count).collect()
            } else {
                (0..count).rev().collect()
            }
        };
        if by_rows {
            (0..rows)
                .flat_map(|row| ordered(columns, row).into_iter().map(move |c| (c, row)))
                .collect()
        } else {
            (0..columns)
                .flat_map(|column| ordered(rows, column).into_iter().map(move |r| (column, r)))
                .collect()
        }
    }

    pub(crate) fn create_room(
        &mut self,
        place: &Place,
        bounds: Box,
        parameters: Option<&Parameters>,
    ) -> usize {
        let number = self.rooms.len() + 1;
        let mut room_danger = danger::for_a_new_room(
            place.story_id,
            place.clock,
            place.existing_locations + self.rooms.len() as i64,
        );
        let mut hazard = None;
        if let Some(p) = parameters {
            room_danger = danger::in_a_place(p, bounds.z, &mut self.rng);
            hazard = danger::hazard_in_a_place(p, bounds.z, &mut self.rng);
        }
        self.rooms.push(Room {
            name: placeholder_name(place.name, number),
            bounds,
            floor_shape: None,
            danger: room_danger,
            hazard,
            kind: None,
            density: place.density.map(str::to_string),
        });
        number - 1
    }

    fn raise_stairs(&mut self, below: &[usize], above: &[usize]) {
        for _ in 0..from_range(STAIRWELLS, &mut self.rng) {
            let candidates: Vec<(usize, usize)> = below
                .iter()
                .flat_map(|&one| above.iter().map(move |&other| (one, other)))
                .filter(|&(one, other)| {
                    self.rooms[one]
                        .bounds
                        .shares_ground(&self.rooms[other].bounds)
                        && !self.connected(one, other)
                        && self.room_to_spare(one)
                        && self.room_to_spare(other)
                })
                .collect();
            if candidates.is_empty() {
                break;
            }
            let (one, other) = candidates[roll::one_of(candidates.len(), &mut self.rng)];
            self.connect(one, other, STAIRS);
        }
    }

    pub(crate) fn open_extra_doors(&mut self, storey: &[usize]) {
        for (i, &one) in storey.iter().enumerate() {
            for &other in &storey[i + 1..] {
                if !self.rooms[one]
                    .bounds
                    .shares_a_wall(&self.rooms[other].bounds)
                {
                    continue;
                }
                if roll::die(DOOR_DIE, &mut self.rng) <= EXTRA_DOOR_SHARE {
                    self.connect(one, other, WALKING);
                }
            }
        }
    }

    /// Joins any room the doorways so far leave stranded, nearest first.
    pub(crate) fn close_connectivity(&mut self) {
        if self.rooms.is_empty() {
            return;
        }
        loop {
            let reached = self.reachable_from(0);
            let stranded: Vec<usize> = (0..self.rooms.len())
                .filter(|r| !reached.contains(r))
                .collect();
            if stranded.is_empty() {
                break;
            }
            let Some((one, other)) = self.joinable(&reached, &stranded) else {
                break;
            };
            let method = if self.rooms[one].bounds.z == self.rooms[other].bounds.z {
                WALKING
            } else {
                STAIRS
            };
            if !self.connect(one, other, method) {
                break;
            }
        }
    }

    fn reachable_from(&self, entry: usize) -> Vec<usize> {
        let mut seen = vec![entry];
        let mut next = 0;
        while next < seen.len() {
            let room = seen[next];
            next += 1;
            for edge in self.edges.iter().filter(|e| e.from == room) {
                if !seen.contains(&edge.to) {
                    seen.push(edge.to);
                }
            }
        }
        seen
    }

    fn joinable(&self, reached: &[usize], stranded: &[usize]) -> Option<(usize, usize)> {
        reached
            .iter()
            .flat_map(|&one| stranded.iter().map(move |&other| (one, other)))
            .find(|&(one, other)| {
                let (a, b) = (&self.rooms[one].bounds, &self.rooms[other].bounds);
                !self.connected(one, other)
                    && self.room_to_spare(one)
                    && self.room_to_spare(other)
                    && (a.shares_a_wall(b) || ((a.z - b.z).abs() == 1 && a.shares_ground(b)))
            })
    }

    pub(crate) fn connect(
        &mut self,
        one: usize,
        other: usize,
        travel_method: &'static str,
    ) -> bool {
        if self.connected(one, other) || !self.room_to_spare(one) || !self.room_to_spare(other) {
            return false;
        }
        let distance = distance_for(self.rooms[one].bounds.paces_to(&self.rooms[other].bounds));
        for (from, to) in [(one, other), (other, one)] {
            self.edges.push(Edge {
                from,
                to,
                distance,
                travel_method,
            });
        }
        true
    }

    fn connected(&self, one: usize, other: usize) -> bool {
        self.edges
            .iter()
            .any(|e| (e.from == one && e.to == other) || (e.from == other && e.to == one))
    }

    fn room_to_spare(&self, room: usize) -> bool {
        let cap = if room == 0 || self.way_down == Some(room) {
            self.cap - 1
        } else {
            self.cap
        };
        self.edges.iter().filter(|e| e.from == room).count() < cap
    }
}

fn offsets(sizes: &[i64]) -> Vec<i64> {
    let mut all = vec![0];
    for size in sizes {
        all.push(all.last().copied().unwrap_or(0) + size);
    }
    all
}

/// Turns a building's laid-out inside so its entry room (index 0) stands
/// against `wall`, the wall of the building that fronts its street, and
/// returns the cell of that wall the way in opens on: `door` (in the
/// building's own plane) when it lies on the entry's stretch of the wall,
/// else the entry's cell along the wall nearest it.
///
/// The inside is mirrored, never redrawn: the entry is laid out in the
/// north-west corner of the ground storey, so a south frontage flips the
/// building north to south and an east one west to east, and the entry is
/// then flipped along the wall to the end nearer the door. A mirror keeps
/// every shared wall, every stair and every distance, and draws nothing.
pub fn face(layout: &mut Layout, wall: &str, door: Spot) -> Spot {
    let mut boxes: Vec<Box> = layout.rooms.iter().map(|room| room.bounds).collect();
    let opened = face_boxes(&mut boxes, layout.footprint, wall, door);
    for (room, bounds) in layout.rooms.iter_mut().zip(boxes) {
        room.bounds = bounds;
    }
    opened
}

/// [`face`] on the rooms' boxes alone, the entry first, in a building of
/// `footprint`: what turns a building laid out before its town had a plan
/// to the frontage its plot gives it (`turn::town`).
///
/// Each flip is read from where the entry stands, so an inside laid out
/// before its frontage was known is turned as one laid out after: the
/// entry is mirrored onto the frontage wall when it stands against the
/// opposite one, and along the wall to the door's half when it stands in
/// the other. A fresh inside's entry stands in the north-west corner, where
/// this is the mirror `face` has always made. An entry against neither
/// wall is not moved across.
pub fn face_boxes(boxes: &mut [Box], footprint: (i64, i64), wall: &str, door: Spot) -> Spot {
    let (width, depth) = footprint;
    let Some(entry) = boxes.first().copied() else {
        return door;
    };
    let (west, east) = (entry.x == 0, entry.x + entry.width == width);
    let (north, south) = (entry.y == 0, entry.y + entry.depth == depth);
    let flip_x = match wall {
        WEST => east && !west,
        EAST => west && !east,
        _ => (2 * entry.x + entry.width > width) != (2 * door.x >= width),
    };
    let flip_y = match wall {
        NORTH => south && !north,
        SOUTH => north && !south,
        _ => (2 * entry.y + entry.depth > depth) != (2 * door.y >= depth),
    };
    for bounds in boxes.iter_mut() {
        if flip_x {
            bounds.x = width - bounds.x - bounds.width;
        }
        if flip_y {
            bounds.y = depth - bounds.y - bounds.depth;
        }
    }
    let Some(entry) = boxes.first().copied() else {
        return door;
    };
    let clamp = |at: i64, start: i64, extent: i64| at.clamp(start, start + extent - 1);
    match wall {
        NORTH => Spot {
            x: clamp(door.x, entry.x, entry.width),
            y: 0,
        },
        SOUTH => Spot {
            x: clamp(door.x, entry.x, entry.width),
            y: depth - 1,
        },
        WEST => Spot {
            x: 0,
            y: clamp(door.y, entry.y, entry.depth),
        },
        _ => Spot {
            x: width - 1,
            y: clamp(door.y, entry.y, entry.depth),
        },
    }
}

/// The first distance whose walk covers the minutes, at
/// `PACES_PER_MINUTE`.
pub fn distance_for(paces: i64) -> &'static str {
    let minutes = ((paces + PACES_PER_MINUTE - 1).div_euclid(PACES_PER_MINUTE)).max(1);
    DISTANCES
        .iter()
        .find(|(_, walk)| *walk >= minutes)
        .map_or(DISTANCES[DISTANCES.len() - 1].0, |(name, _)| name)
}
