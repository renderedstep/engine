//! Versioned, deterministic wall-only perception. This module never samples
//! positions, reads prose, calls a model, or changes combat eligibility.
//! Coordinates name cells; sight uses their centres and exact rational rays.

use crate::boxes::{Axis, Spot, EAST, NORTH, SOUTH, WEST};
use crate::region::{Boundary, Region};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, Zero};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

mod doctor;
pub use doctor::findings;
pub mod state;
pub mod view;

pub const PROFILE: &str = "walls_v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heading {
    North,
    East,
    South,
    West,
}

impl Heading {
    pub fn turn(self, quarters: i32) -> Self {
        let index = match self {
            Self::North => 0,
            Self::East => 1,
            Self::South => 2,
            Self::West => 3,
        };
        [Self::North, Self::East, Self::South, Self::West]
            [(index + quarters.rem_euclid(4)) as usize % 4]
    }

    fn forward(self) -> [i64; 2] {
        match self {
            Self::North => [0, -1],
            Self::East => [1, 0],
            Self::South => [0, 1],
            Self::West => [-1, 0],
        }
    }
}

/// An explicit persisted stance, not an inferred placement. Unknown heading
/// or position is represented by no stance, never an arbitrary default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stance {
    pub room: i64,
    pub x: i64,
    pub y: i64,
    pub heading: Heading,
}

impl Stance {
    pub fn cell(self) -> Spot {
        Spot {
            x: self.x,
            y: self.y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bearing {
    /// -1 behind, 0 alongside, 1 ahead.
    pub forward: i8,
    /// -1 left, 0 aligned, 1 right.
    pub right: i8,
}

impl Bearing {
    pub fn words(self) -> &'static str {
        match (self.forward, self.right) {
            (1, -1) => "ahead and to your left",
            (1, 0) => "ahead of you",
            (1, 1) => "ahead and to your right",
            (0, -1) => "to your left",
            (0, 0) => "where you stand",
            (0, 1) => "to your right",
            (-1, -1) => "behind you and to your left",
            (-1, 0) => "behind you",
            (-1, 1) => "behind you and to your right",
            _ => unreachable!("bearing components are signs"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Visible,
    OutOfView,
    Unknown,
}

/// A v1 portal is one pace wide, centred on the selected shared wall.
/// Doubled integer endpoints preserve half-pace endpoints without rounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    pub wall: Boundary,
}

impl Opening {
    pub fn between(here: &Region, there: &Region) -> Option<Self> {
        here.door(there).map(|wall| Self { wall })
    }

    pub fn endpoints(self) -> [[i128; 2]; 2] {
        let s = self.wall.segment;
        let middle = i128::from(s.from) + i128::from(s.to);
        let line = 2 * i128::from(s.line);
        match s.axis {
            Axis::X => [[line, middle - 1], [line, middle + 1]],
            Axis::Y => [[middle - 1, line], [middle + 1, line]],
        }
    }

    /// The adjacent destination-side cell, facing inward. In the even-length
    /// case the two cells tie; the northern/western one is selected in v1.
    pub fn entry(self, room: i64) -> Stance {
        let s = self.wall.segment;
        let along = ((i128::from(s.from) + i128::from(s.to) - 1).div_euclid(2)) as i64;
        let (x, y, heading) = match self.wall.outward {
            NORTH => (along, s.line, Heading::South),
            EAST => (s.line - 1, along, Heading::West),
            SOUTH => (along, s.line - 1, Heading::North),
            WEST => (s.line, along, Heading::East),
            _ => unreachable!("orthogonal outward normal"),
        };
        Stance {
            room,
            x,
            y,
            heading,
        }
    }
}

/// The opening of a way out of a room that stands on its own: one pace
/// wide, on the outer edge of the wall cell its door opens at
/// (`layout::doors_of`). None for a way with no door cell, and for a room
/// with a parent, whose openings are the walls it shares.
pub fn lone_opening(
    records: &crate::records::Records,
    room: &crate::records::Row,
    way: i64,
) -> Option<Opening> {
    use crate::boxes::{Axis, SharedWall, EAST, SOUTH, WEST};
    use crate::records::int;
    if !crate::layout::stands_alone(room) || state::indoor_floor(records, room).is_none() {
        return None;
    }
    let door = crate::layout::doors_of(records, int(room, "story_id")?, room)
        .into_iter()
        .find(|(found, _)| *found == way)?
        .1?;
    let (axis, line, from, outward) = match door.wall {
        SOUTH => (Axis::Y, door.cell.y + 1, door.cell.x, SOUTH),
        EAST => (Axis::X, door.cell.x + 1, door.cell.y, EAST),
        WEST => (Axis::X, door.cell.x, door.cell.y, WEST),
        _ => (Axis::Y, door.cell.y, door.cell.x, NORTH),
    };
    Some(Opening {
        wall: Boundary {
            segment: SharedWall {
                axis,
                line,
                from,
                to: from + 1,
            },
            outward,
        },
    })
}

/// Map/audit output for an opted-in game, never a narrator input. Local
/// doubled endpoints preserve the exact aperture without changing legacy Plan
/// JSON. The entry stance uses the same world-cell coordinates as game state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Portal {
    pub version: u8,
    pub connection: i64,
    pub destination: i64,
    pub opening_local_doubled: [[i128; 2]; 2],
    pub entry: Stance,
}

pub fn portals(records: &crate::records::Records, room: &crate::records::Row) -> Vec<Portal> {
    use crate::records::{id, int};
    let Some(floor) = state::indoor_floor(records, room) else {
        return vec![];
    };
    let parent = int(room, "parent_location_id");
    records
        .select("location_connections", |edge| {
            int(edge, "location_id") == Some(id(room))
        })
        .into_iter()
        .filter_map(|edge| {
            let destination = int(edge, "connected_location_id")?;
            let other = records.find("locations", destination)?;
            let opening = match parent {
                Some(parent) => {
                    if int(other, "parent_location_id") != Some(parent) {
                        return None;
                    }
                    Opening::between(&floor, &state::indoor_floor(records, other)?)?
                }
                None => lone_opening(records, room, id(edge))?,
            };
            let bounds = floor.bounds();
            Some(Portal {
                version: 1,
                connection: id(edge),
                destination,
                opening_local_doubled: opening.endpoints().map(|p| {
                    [
                        p[0] - 2 * i128::from(bounds.x),
                        p[1] - 2 * i128::from(bounds.y),
                    ]
                }),
                entry: opening.entry(id(room)),
            })
        })
        .collect()
}

type Q = BigRational;
type Point = [Q; 2];

fn q(n: i128) -> Q {
    Q::from_integer(BigInt::from(n))
}
fn point(p: [i128; 2]) -> Point {
    [q(p[0]), q(p[1])]
}
fn centre(p: Spot) -> Point {
    point([2 * i128::from(p.x) + 1, 2 * i128::from(p.y) + 1])
}
fn subtract(a: &Point, b: &Point) -> Point {
    [&a[0] - &b[0], &a[1] - &b[1]]
}
fn cross(a: &Point, b: &Point) -> Q {
    &a[0] * &b[1] - &a[1] * &b[0]
}
fn sign(n: &Q) -> i8 {
    if n.is_zero() {
        0
    } else if n.is_positive() {
        1
    } else {
        -1
    }
}
fn relation(stance: Stance, target: &Point) -> Bearing {
    let delta = subtract(target, &centre(stance.cell()));
    let [fx, fy] = stance.heading.forward();
    Bearing {
        forward: sign(&(&delta[0] * q(fx.into()) + &delta[1] * q(fy.into()))),
        right: sign(&(-&delta[0] * q(fy.into()) + &delta[1] * q(fx.into()))),
    }
}

pub fn bearing(stance: Stance, target: Spot) -> Bearing {
    relation(stance, &centre(target))
}

fn edges(region: &Region) -> Vec<[Point; 2]> {
    region
        .boundary()
        .into_iter()
        .map(|wall| {
            wall.endpoints()
                .map(|p| point([2 * i128::from(p[0]), 2 * i128::from(p[1])]))
        })
        .collect()
}

/// Both endpoints are inside the region (or the target is on a portal).
/// Any contact with a boundary before reaching the target blocks the ray,
/// including a reflex-corner graze. No epsilon or floating point is used.
fn clear(a: &Point, b: &Point, edges: &[[Point; 2]], portal: bool) -> bool {
    let ray = subtract(b, a);
    if ray.iter().all(Zero::is_zero) {
        return true;
    }
    let zero = q(0);
    let one = q(1);
    for [c, d] in edges {
        let side = subtract(d, c);
        let offset = subtract(c, a);
        let denominator = cross(&ray, &side);
        if denominator.is_zero() {
            if !cross(&offset, &ray).is_zero() {
                continue;
            }
            let axis = usize::from(ray[0].is_zero());
            let t = &offset[axis] / &ray[axis];
            let u = (&d[axis] - &a[axis]) / &ray[axis];
            let (lo, hi) = if t <= u { (t, u) } else { (u, t) };
            if hi >= zero && (lo < one || (!portal && lo == one)) {
                return false;
            }
        } else {
            let t = cross(&offset, &side) / &denominator;
            let u = cross(&offset, &ray) / &denominator;
            if t >= zero && (t < one || (!portal && t == one)) && u >= zero && u <= one {
                return false;
            }
        }
    }
    true
}

pub fn sight(region: &Region, from: Spot, to: Spot) -> bool {
    region.contains(from)
        && region.contains(to)
        && clear(&centre(from), &centre(to), &edges(region), false)
}

pub fn cell_view(region: &Region, stance: Option<Stance>, target: Option<Spot>) -> Visibility {
    let (Some(stance), Some(target)) = (stance, target) else {
        return Visibility::Unknown;
    };
    if !region.contains(stance.cell()) || !region.contains(target) {
        return Visibility::Unknown;
    }
    if bearing(stance, target).forward >= 0 && sight(region, stance.cell(), target) {
        Visibility::Visible
    } else {
        Visibility::OutOfView
    }
}

/// Test a positive-width visible part of the opening, not just its midpoint
/// or endpoints. Visibility can change only at a ray through a floor vertex
/// or at the forward half-plane boundary. Partition on those exact points.
pub fn opening_view(region: &Region, stance: Option<Stance>, opening: Opening) -> Visibility {
    let Some(stance) = stance.filter(|s| region.contains(s.cell())) else {
        return Visibility::Unknown;
    };
    if !region.boundary().contains(&opening.wall) {
        // A shared segment may be a strict subset of a boundary.
        let s = opening.wall.segment;
        if !region.boundary().iter().any(|b| {
            b.outward == opening.wall.outward
                && b.segment.axis == s.axis
                && b.segment.line == s.line
                && b.segment.from <= s.from
                && b.segment.to >= s.to
        }) {
            return Visibility::Unknown;
        }
    }
    let [a, b] = opening.endpoints().map(point);
    let origin = centre(stance.cell());
    let along = subtract(&b, &a);
    let offset = subtract(&a, &origin);
    let edges = edges(region);
    let mut cuts = vec![q(0), q(1)];
    let mut rays: Vec<Point> = edges
        .iter()
        .flat_map(|e| e.iter())
        .map(|v| subtract(v, &origin))
        .collect();
    let [fx, fy] = stance.heading.forward();
    rays.push([q(-i128::from(fy)), q(i128::from(fx))]);
    for ray in rays {
        let den = cross(&ray, &along);
        if den.is_zero() {
            continue;
        }
        let t = cross(&offset, &ray) / den;
        if t > q(0) && t < q(1) {
            cuts.push(t);
        }
    }
    cuts.sort();
    cuts.dedup();
    for pair in cuts.windows(2) {
        let t = (&pair[0] + &pair[1]) / q(2);
        let target = [&a[0] + &along[0] * &t, &a[1] + &along[1] * &t];
        if relation(stance, &target).forward >= 0 && clear(&origin, &target, &edges, true) {
            return Visibility::Visible;
        }
    }
    Visibility::OutOfView
}

pub fn opening_bearing(stance: Stance, opening: Opening) -> Bearing {
    let [a, b] = opening.endpoints().map(point);
    relation(stance, &[(&a[0] + &b[0]) / q(2), (&a[1] + &b[1]) / q(2)])
}

/// Shortest Manhattan route through occupied cells, with deterministic
/// north/west tie-breaking. Coordinate compression bounds memory by the
/// polygon complexity, not by the number of paces in the room. Returned
/// waypoints are axis-aligned; every intervening cell is on the floor.
pub fn route(region: &Region, from: Spot, to: Spot) -> Option<Vec<Spot>> {
    if !region.contains(from) || !region.contains(to) {
        return None;
    }
    let bounds = region.bounds();
    let mut xs = vec![from.x, to.x];
    let mut ys = vec![from.y, to.y];
    for edge in region.boundary() {
        for [x, y] in edge.endpoints() {
            for n in [Some(x), x.checked_sub(1)].into_iter().flatten() {
                if n >= bounds.x && n < bounds.x + bounds.width {
                    xs.push(n);
                }
            }
            for n in [Some(y), y.checked_sub(1)].into_iter().flatten() {
                if n >= bounds.y && n < bounds.y + bounds.depth {
                    ys.push(n);
                }
            }
        }
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let index =
        |p: Spot| ys.binary_search(&p.y).unwrap() * xs.len() + xs.binary_search(&p.x).unwrap();
    let cell = |i: usize| Spot {
        x: xs[i % xs.len()],
        y: ys[i / xs.len()],
    };
    let start = index(from);
    let end = index(to);
    let mut distance = vec![i128::MAX; xs.len() * ys.len()];
    let mut previous = vec![None; distance.len()];
    let occupied: Vec<bool> = (0..distance.len())
        .map(|i| region.contains(cell(i)))
        .collect();
    let mut queue = BinaryHeap::new();
    distance[start] = 0;
    queue.push(Reverse((0, start)));
    while let Some(Reverse((cost, i))) = queue.pop() {
        if cost != distance[i] {
            continue;
        }
        if i == end {
            let mut path = vec![cell(i)];
            let mut cursor = i;
            while let Some(parent) = previous[cursor] {
                path.push(cell(parent));
                cursor = parent;
            }
            path.reverse();
            return Some(path);
        }
        let (x, y) = (i % xs.len(), i / xs.len());
        let neighbors = [
            y.checked_sub(1).map(|y| y * xs.len() + x),
            x.checked_sub(1).map(|x| y * xs.len() + x),
            (x + 1 < xs.len()).then_some(i + 1),
            (y + 1 < ys.len()).then_some(i + xs.len()),
        ];
        for j in neighbors.into_iter().flatten() {
            // Every boundary coordinate and its preceding cell is included;
            // adjacent compressed occupied nodes cannot straddle empty floor.
            if !occupied[j] {
                continue;
            }
            let a = cell(i);
            let b = cell(j);
            let step = (i128::from(a.x) - i128::from(b.x)).abs()
                + (i128::from(a.y) - i128::from(b.y)).abs();
            let next = cost + step;
            if next < distance[j] {
                distance[j] = next;
                previous[j] = Some(i);
                queue.push(Reverse((next, j)));
            }
        }
    }
    None
}
