//! The plan of a town the map creator decided (`map_creator::Picks`),
//! drawn by the engine: the model picks words from the closed lists of
//! `data/location/town.yml` and sets no number, and every count, length,
//! width and plot here is rolled on the town's own generator.
//!
//! THE PICKS. A size (the band its spines' lengths are rolled in and the
//! band its lots are sized from: the world's own street count stands), a
//! pattern (the skeleton), quarters (a trade, whose table its lots are
//! dealt from, and a part of the town), landmarks (a strip at the end of a
//! street in its part, a large building on the hub or a spine there, or
//! both), and names. A size, pattern, trade or part the answer left off its
//! list is rolled here, in that order, before anything is drawn.
//!
//! THE SKELETON. The hub is the first strip, where the ways in arrive: the
//! square when the world gives the town one, else a stretch of the main
//! street. Spines leave the hub's sides by the pattern:
//!
//! - around a square: two to four spines, east, west, south, north, each
//!   its own street;
//! - along a road: one spine east;
//! - at a crossroads: an east-west street and a north-south street, each
//!   two arms;
//! - along a river: one spine east, a quay along its south side;
//! - in terraced rows: one lane south, rows leaving it east at one length,
//!   a back lane joining their far ends.
//!
//! The world's other streets leave the spines at rolled slots, `spacing`
//! apart so the plots of two side streets never meet, alternating sides; a
//! side street that would cross another strip is cut short, or moved to
//! the next slot. Every street is cut into stretches no longer than
//! `town::LONGEST_STRETCH`, each a strip carrying the street's name.
//!
//! THE PLOTS. Every side of every strip that faces open ground is lined
//! with plots from its first end, as many as its doorways allow, none over
//! a strip or another plot: landmark buildings first, then the world's
//! anchors on the hub and the spines, then lots dealt from the table of the
//! strip's quarter, or `lots` where no quarter covers it.
//!
//! THE NAMES, last: the square and the main street as picked, every other
//! street the next name of its quarter's list, then any quarter's, then the
//! closed list; a landmark strip or building its own; and each stretch of a
//! street cut in several by its place on it, as Pitmouth's are: "the top of
//! X" nearest the hub, "the foot of X" furthest, "X, by Y" between where Y
//! joins it, else "X". Every name a model gave passes the engine's check
//! (`admit`) or is not used.

use crate::boxes::{Box, Spot, EAST, NORTH, SOUTH, WEST};
use crate::data::{self, Band};
use crate::layout::sides;
use crate::map_creator::Picks;
use crate::parameters::INSIDE;
use crate::random::Random;
use crate::roll;
use crate::text::natural_key;
use crate::town::{
    direction, Plot, Strip, Town, TownPlan, DESIGNED_MAX_EXITS, LONGEST_STRETCH, MOST_STREETS,
    SQUARE, STREET,
};
use crate::town_generator::{from_band, names, pick, Run, PLOT_GAP};

/// The band a landmark building's side is sized from.
const LANDMARK_INSIDE: &str = "a warren of rooms";

/// The shortest a side street is cut to before it is moved to another slot.
const SHORTEST_SIDE: i64 = 16;

/// The most slots along a spine a side street is tried at past its own.
const SLOTS_TRIED: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    East,
    West,
    South,
    North,
}

impl Dir {
    fn horizontal(self) -> bool {
        matches!(self, Dir::East | Dir::West)
    }

    fn word(self) -> &'static str {
        match self {
            Dir::East => EAST,
            Dir::West => WEST,
            Dir::South => SOUTH,
            Dir::North => NORTH,
        }
    }

    /// The two ways across it.
    fn across(self) -> [Dir; 2] {
        if self.horizontal() {
            [Dir::North, Dir::South]
        } else {
            [Dir::East, Dir::West]
        }
    }
}

/// A box `length` long along `dir` and `width` across, leaving `parent`'s
/// side towards `dir`, `at` paces along that side from its western or
/// northern end.
fn leave(parent: &Box, dir: Dir, at: i64, width: i64, length: i64) -> Box {
    match dir {
        Dir::East => Box {
            x: parent.x + parent.width,
            y: parent.y + at,
            z: 0,
            width: length,
            depth: width,
        },
        Dir::West => Box {
            x: parent.x - length,
            y: parent.y + at,
            z: 0,
            width: length,
            depth: width,
        },
        Dir::South => Box {
            x: parent.x + at,
            y: parent.y + parent.depth,
            z: 0,
            width,
            depth: length,
        },
        Dir::North => Box {
            x: parent.x + at,
            y: parent.y - length,
            z: 0,
            width,
            depth: length,
        },
    }
}

/// The paces of `bounds` along `dir`.
fn length_of(bounds: &Box, dir: Dir) -> i64 {
    if dir.horizontal() {
        bounds.width
    } else {
        bounds.depth
    }
}

/// `bounds` cut short to `length` along `dir`, keeping the end it leaves
/// from.
fn shortened(bounds: &Box, dir: Dir, length: i64) -> Box {
    let mut cut = *bounds;
    match dir {
        Dir::East => cut.width = length,
        Dir::West => {
            cut.x += cut.width - length;
            cut.width = length;
        }
        Dir::South => cut.depth = length,
        Dir::North => {
            cut.y += cut.depth - length;
            cut.depth = length;
        }
    }
    cut
}

/// `bounds` made `length` long along `dir`, keeping the end it leaves
/// from.
fn lengthened(bounds: &Box, dir: Dir, length: i64) -> Box {
    let mut long = *bounds;
    match dir {
        Dir::East => long.width = length,
        Dir::West => {
            long.x -= length - long.width;
            long.width = length;
        }
        Dir::South => long.depth = length,
        Dir::North => {
            long.y -= length - long.depth;
            long.depth = length;
        }
    }
    long
}

/// `bounds` cut into stretches end to end along `dir`, none past
/// `LONGEST_STRETCH`, from the end it leaves from.
fn stretches(bounds: &Box, dir: Dir) -> Vec<Box> {
    let length = length_of(bounds, dir);
    let count = ((length + LONGEST_STRETCH - 1) / LONGEST_STRETCH).max(1);
    let mut out = Vec::new();
    let mut from = 0;
    for nth in 0..count {
        let to = length * (nth + 1) / count;
        let piece = to - from;
        let mut part = *bounds;
        match dir {
            Dir::East => {
                part.x = bounds.x + from;
                part.width = piece;
            }
            Dir::West => {
                part.x = bounds.x + length - to;
                part.width = piece;
            }
            Dir::South => {
                part.y = bounds.y + from;
                part.depth = piece;
            }
            Dir::North => {
                part.y = bounds.y + length - to;
                part.depth = piece;
            }
        }
        out.push(part);
        from = to;
    }
    out
}

/// What a street is in the drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// The main street: the hub's, when the hub is a stretch of it.
    Main,
    Spine,
    Side,
    Back,
}

/// A street of the drawing: its arms, each a box and the way it runs out
/// from where it starts.
#[derive(Clone, Debug)]
struct Street {
    arms: Vec<(Box, Dir)>,
    role: Role,
}

/// A landmark strip: its box, its sort, the landmark of the picks it is,
/// the building on its far side, and which side that is.
#[derive(Clone, Debug)]
struct Extra {
    bounds: Box,
    kind: &'static str,
    landmark: Option<usize>,
    building: Option<&'static str>,
    far: Dir,
}

/// A band of `parameters::INSIDE` by name.
fn inside(band: &str) -> Band {
    INSIDE
        .iter()
        .find(|(name, _)| *name == band)
        .and_then(|(_, sides)| *sides)
        .unwrap_or((6, 9))
}

/// A word of `list`, the picked one when there is one, else one rolled.
fn resolved(picked: Option<&str>, list: &[String], rng: &mut Random) -> usize {
    picked
        .and_then(|word| list.iter().position(|item| item == word))
        .unwrap_or_else(|| roll::one_of(list.len(), rng))
}

/// Whether two boxes share ground.
fn clash(one: &Box, other: &Box) -> bool {
    one.overlaps(other)
}

/// Draws the plan of `town` from `picks`, with `ways_in` ways into it and
/// the anchors whose footprints are `anchors` (and whose sorts are
/// `anchor_kinds`), in order, on `rng` (the town's own generator).
/// `footprint` is kept when it holds the drawing. `taken` says whether the
/// story already holds a place of a name; `admit` whether a name a model
/// gave passes the engine's check (`map_creator::admissible`).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    town: &Town,
    footprint: Option<(i64, i64)>,
    ways_in: usize,
    anchors: &[(i64, i64)],
    anchor_kinds: &[String],
    picks: &Picks,
    taken: &dyn Fn(&str) -> bool,
    admit: &dyn Fn(&str) -> bool,
    rng: &mut Random,
) -> TownPlan {
    let table = data::location_town();
    // The picks, each rolled where the answer left it off its list.
    let size_names: Vec<String> = table.sizes.iter().map(|size| size.name.clone()).collect();
    let size = &table.sizes[resolved(picks.size.as_deref(), &size_names, rng)];
    let pattern = table.patterns[resolved(picks.pattern.as_deref(), &table.patterns, rng)].as_str();
    let trade_names: Vec<String> = table
        .trades
        .iter()
        .map(|(trade, _)| trade.clone())
        .collect();
    let quarters: Vec<(usize, &str)> = picks
        .quarters
        .iter()
        .map(|quarter| {
            let trade = resolved(quarter.trade.as_deref(), &trade_names, rng);
            let place = resolved(quarter.r#where.as_deref(), &table.wheres, rng);
            (trade, table.wheres[place].as_str())
        })
        .collect();
    // A landmark the world already stands in the town is dropped.
    let landmarks: Vec<(usize, &data::Landmark, &str)> = picks
        .landmarks
        .iter()
        .enumerate()
        .filter_map(|(at, landmark)| {
            let (_, shape) = table
                .landmarks
                .iter()
                .find(|(kind, _)| *kind == landmark.kind)?;
            let doubled = shape
                .building
                .as_ref()
                .is_some_and(|building| anchor_kinds.contains(building));
            (!doubled).then(|| {
                (
                    at,
                    shape,
                    landmark.r#where.as_deref().unwrap_or("the heart"),
                )
            })
        })
        .collect();

    let street_count = town.streets.clamp(1, MOST_STREETS) as usize;
    let street = sides(Some(STREET));
    let lot = inside(&size.lot);
    let deepest = anchors
        .iter()
        .map(|(_, depth)| *depth)
        .chain([lot.1])
        .max()
        .unwrap_or(lot.1);
    let widest = anchors.iter().map(|(width, _)| *width).max().unwrap_or(0);
    let spacing = street.width.1 + 2 * deepest + 2 * PLOT_GAP + 2;

    // The hub.
    let high_width = from_band(street.width, rng);
    let (hub, hub_kind) = if town.square {
        let square = sides(Some(SQUARE));
        let width = from_band(square.width, rng).max(widest).max(street.width.1);
        let depth = from_band(square.depth, rng).max(street.width.1);
        (
            Box {
                x: 0,
                y: 0,
                z: 0,
                width,
                depth,
            },
            SQUARE,
        )
    } else {
        let width = from_band(street.depth, rng).max(widest).max(street.width.1);
        (
            Box {
                x: 0,
                y: 0,
                z: 0,
                width,
                depth: high_width,
            },
            STREET,
        )
    };

    // The spines, by pattern: each its arms' ways, and the sides its side
    // streets may leave it on.
    let along_a_river = pattern == "along a river";
    let terraced = pattern == "in terraced rows";
    let spine_ways: Vec<Vec<Dir>> = match pattern {
        "along a road" | "along a river" => vec![vec![Dir::East]],
        "at a crossroads" => {
            if street_count >= 2 {
                vec![vec![Dir::East, Dir::West], vec![Dir::South, Dir::North]]
            } else {
                vec![vec![Dir::East, Dir::West]]
            }
        }
        "in terraced rows" => vec![vec![Dir::South]],
        _ => {
            let count = (2 + roll::one_of(3, rng)).min(street_count);
            [Dir::East, Dir::West, Dir::South, Dir::North][..count]
                .iter()
                .map(|way| vec![*way])
                .collect()
        }
    };
    let mut left = street_count.saturating_sub(spine_ways.len());
    // A back lane joins two rows or more, so it is drawn only where it
    // leaves at least two.
    let back_lane = terraced && left >= 3;
    if back_lane {
        left -= 1;
    }
    // Each side street: the spine arm it leaves (by index into `arms`), and
    // its slot and side there.
    let arms: Vec<(usize, Dir)> = spine_ways
        .iter()
        .enumerate()
        .flat_map(|(spine, ways)| ways.iter().map(move |way| (spine, *way)))
        .collect();
    let sides_of = |way: Dir| -> Vec<Dir> {
        if along_a_river {
            vec![Dir::North]
        } else if terraced {
            vec![Dir::East]
        } else {
            way.across().to_vec()
        }
    };
    let mut wanted: Vec<(usize, usize, Dir)> = Vec::new();
    let mut taken_on: Vec<usize> = vec![0; arms.len()];
    for nth in 0..left {
        let arm = nth % arms.len();
        let on = sides_of(arms[arm].1);
        let next = taken_on[arm];
        taken_on[arm] += 1;
        wanted.push((arm, next / on.len(), on[next % on.len()]));
    }
    let slots_on = |arm: usize| -> usize {
        wanted
            .iter()
            .filter(|(at, ..)| *at == arm)
            .map(|(_, slot, _)| slot + 1)
            .max()
            .unwrap_or(0)
    };
    // Each spine arm's box, long enough for its slots and a few more.
    let mut arm_boxes: Vec<Box> = Vec::new();
    for (index, (_, way)) in arms.iter().enumerate() {
        let width = if way.horizontal() {
            high_width.min(hub.depth)
        } else {
            from_band(street.width, rng).min(hub.width)
        };
        let length = from_band(size.spine, rng).max(spacing * (slots_on(index) as i64 + 1));
        let across = if way.horizontal() {
            hub.depth
        } else {
            hub.width
        };
        arm_boxes.push(leave(&hub, *way, (across - width) / 2, width, length));
    }
    let mut placed: Vec<Box> = std::iter::once(hub)
        .chain(arm_boxes.iter().copied())
        .collect();
    let mut sides_drawn: Vec<(Box, Dir)> = Vec::new();
    let row_length = from_band(
        (
            (size.spine.0 / 2).max(SHORTEST_SIDE),
            (size.spine.1 / 2).max(30),
        ),
        rng,
    ) + deepest;
    let mut used_slots: Vec<(usize, usize, Dir)> = Vec::new();
    for (arm, slot, side) in &wanted {
        let width = from_band(street.width, rng);
        let length = if terraced {
            row_length
        } else {
            from_band(
                (
                    (size.spine.0 / 2).max(SHORTEST_SIDE),
                    (size.spine.1 / 2).max(30),
                ),
                rng,
            ) + deepest
        };
        let way = arms[*arm].1;
        let mut drawn = None;
        for try_slot in *slot..*slot + SLOTS_TRIED {
            if used_slots.contains(&(*arm, try_slot, *side)) {
                continue;
            }
            let offset = spacing * (try_slot as i64 + 1);
            // A slot past the spine's end lengthens it, from its far end,
            // where nothing else stands.
            if offset > length_of(&arm_boxes[*arm], way) {
                let longer = lengthened(&arm_boxes[*arm], way, offset);
                let blocked = placed
                    .iter()
                    .enumerate()
                    .any(|(at, other)| at != 1 + *arm && clash(&longer, other));
                if blocked {
                    break;
                }
                arm_boxes[*arm] = longer;
                placed[1 + *arm] = longer;
            }
            let parent = arm_boxes[*arm];
            let along = length_of(&parent, way);
            let at = match way {
                Dir::East | Dir::South => offset - width,
                Dir::West | Dir::North => along - offset,
            };
            let mut bounds = leave(&parent, *side, at, width, length);
            // Cut short of anything it would cross, a lot's depth clear.
            let mut fits = true;
            for _ in 0..4 {
                let Some(obstacle) = placed.iter().find(|other| clash(&bounds, other)) else {
                    break;
                };
                let reach = match side {
                    Dir::East => obstacle.x - bounds.x,
                    Dir::West => bounds.x + bounds.width - (obstacle.x + obstacle.width),
                    Dir::South => obstacle.y - bounds.y,
                    Dir::North => bounds.y + bounds.depth - (obstacle.y + obstacle.depth),
                } - deepest
                    - 1;
                if reach < SHORTEST_SIDE {
                    fits = false;
                    break;
                }
                bounds = shortened(&bounds, *side, reach);
            }
            if fits && !placed.iter().any(|other| clash(&bounds, other)) {
                used_slots.push((*arm, try_slot, *side));
                drawn = Some(bounds);
                break;
            }
        }
        if let Some(bounds) = drawn {
            placed.push(bounds);
            sides_drawn.push((bounds, *side));
        }
    }
    // The back lane of terraced rows: south from the first row's far end
    // to the last's.
    let mut back: Option<Box> = None;
    if back_lane && sides_drawn.len() >= 2 {
        let first = sides_drawn.iter().map(|(row, _)| row.y).min().unwrap_or(0);
        let last = sides_drawn
            .iter()
            .map(|(row, _)| row.y + row.depth)
            .max()
            .unwrap_or(0);
        let end = sides_drawn
            .iter()
            .map(|(row, _)| row.x + row.width)
            .max()
            .unwrap_or(0);
        // Every row reaches the lane.
        for (row, _) in &mut sides_drawn {
            row.width = end - row.x;
        }
        let lane = Box {
            x: end,
            y: first,
            z: 0,
            width: from_band(street.width, rng),
            depth: last - first,
        };
        back = Some(lane);
        placed.push(lane);
    }
    // The streets, in order: the spines (the first the main street), the
    // side streets, the back lane.
    let mut streets: Vec<Street> = Vec::new();
    for (spine, _) in spine_ways.iter().enumerate() {
        let arms_of: Vec<(Box, Dir)> = arms
            .iter()
            .zip(&arm_boxes)
            .filter(|((at, _), _)| *at == spine)
            .map(|((_, way), bounds)| (*bounds, *way))
            .collect();
        streets.push(Street {
            arms: arms_of,
            role: if spine == 0 { Role::Main } else { Role::Spine },
        });
    }
    for (bounds, way) in &sides_drawn {
        streets.push(Street {
            arms: vec![(*bounds, *way)],
            role: Role::Side,
        });
    }
    if let Some(lane) = back {
        streets.push(Street {
            arms: vec![(lane, Dir::South)],
            role: Role::Back,
        });
    }

    // The landmark strips, each at a free end of a street in its part, and
    // the quay of a river town along its spine.
    let mut extras: Vec<Extra> = Vec::new();
    let quay_pick = landmarks
        .iter()
        .find(|(_, shape, _)| shape.strip.as_deref() == Some("shore"))
        .map(|(at, ..)| *at);
    if along_a_river {
        if let Some((spine, _)) = arm_boxes.first().map(|b| (*b, ())) {
            let shore = sides(Some("shore"));
            let depth = from_band(shore.width, rng);
            let bounds = Box {
                x: spine.x,
                y: spine.y + spine.depth,
                z: 0,
                width: spine.width,
                depth,
            };
            if !placed.iter().any(|other| clash(&bounds, other)) {
                placed.push(bounds);
                extras.push(Extra {
                    bounds,
                    kind: "shore",
                    landmark: quay_pick,
                    building: None,
                    far: Dir::South,
                });
            }
        }
    }
    let center = |bounds: &Box| (2 * bounds.x + bounds.width, 2 * bounds.y + bounds.depth);
    let hub_center = center(&hub);
    // The free ends: each arm's far end, and which way it faces.
    let mut ends: Vec<(Box, Dir)> = streets
        .iter()
        .filter(|street| street.role != Role::Back)
        .flat_map(|street| street.arms.iter().copied())
        .collect();
    let mut buildings: Vec<(usize, &'static str, &str)> = Vec::new();
    for (at, shape, place) in &landmarks {
        if along_a_river && Some(*at) == quay_pick {
            continue;
        }
        let Some(kind) = shape.strip.as_deref() else {
            if let Some(building) = shape.building.as_deref() {
                buildings.push((*at, building, place));
            }
            continue;
        };
        let band = sides(Some(kind));
        let width = from_band(band.width, rng);
        let depth = from_band(band.depth, rng);
        let side_of = |bounds: &Box| -> &'static str {
            let (cx, cy) = center(bounds);
            let (dx, dy) = (cx - hub_center.0, cy - hub_center.1);
            if dy.abs() >= dx.abs() {
                if dy < 0 {
                    NORTH
                } else {
                    SOUTH
                }
            } else if dx > 0 {
                EAST
            } else {
                WEST
            }
        };
        let distance = |bounds: &Box| {
            let (cx, cy) = center(bounds);
            (cx - hub_center.0).abs() + (cy - hub_center.1).abs()
        };
        let mut order: Vec<usize> = (0..ends.len()).collect();
        match *place {
            "the heart" => order.sort_by_key(|end| distance(&ends[*end].0)),
            "the edge" => order.sort_by_key(|end| std::cmp::Reverse(distance(&ends[*end].0))),
            side => order.sort_by_key(|end| side_of(&ends[*end].0) != side),
        }
        let found = order.into_iter().find_map(|end| {
            let (street_box, way) = ends[end];
            let (wide, long) = if way.horizontal() {
                (depth, width)
            } else {
                (width, depth)
            };
            let across = if way.horizontal() {
                street_box.depth
            } else {
                street_box.width
            };
            let bounds = leave(&street_box, way, (across - wide) / 2, wide, long);
            let clear = !placed.iter().any(|other| clash(&bounds, other));
            clear.then_some((end, bounds, way))
        });
        if let Some((end, bounds, way)) = found {
            ends.remove(end);
            placed.push(bounds);
            extras.push(Extra {
                bounds,
                kind: data::location_kind()
                    .kinds
                    .iter()
                    .find(|sort| *sort == kind)
                    .map_or(STREET, String::as_str),
                landmark: Some(*at),
                building: shape.building.as_deref(),
                far: way,
            });
        }
    }

    // The strips: the hub, each street's stretches, the landmark strips.
    let mut strips: Vec<(Box, &'static str)> = vec![(hub, hub_kind)];
    let mut street_strips: Vec<Vec<usize>> = Vec::new();
    for (index, street) in streets.iter().enumerate() {
        let mut mine = Vec::new();
        if index == 0 && hub_kind == STREET {
            mine.push(0);
        }
        for (bounds, way) in &street.arms {
            for part in stretches(bounds, *way) {
                mine.push(strips.len());
                strips.push((part, STREET));
            }
        }
        street_strips.push(mine);
    }
    let mut extra_strips: Vec<usize> = Vec::new();
    for extra in &extras {
        extra_strips.push(strips.len());
        strips.push((extra.bounds, extra.kind));
    }
    let strip_of_street = |strip: usize| street_strips.iter().position(|of| of.contains(&strip));

    // Each strip's quarter: the first that covers it.
    let (left_edge, top_edge, right_edge, bottom_edge) = strips.iter().fold(
        (i64::MAX, i64::MAX, i64::MIN, i64::MIN),
        |(l, t, r, b), (bounds, _)| {
            (
                l.min(bounds.x),
                t.min(bounds.y),
                r.max(bounds.x + bounds.width),
                b.max(bounds.y + bounds.depth),
            )
        },
    );
    let extent = (right_edge - left_edge, bottom_edge - top_edge);
    let side_in_town = |bounds: &Box| {
        let mut shifted = *bounds;
        shifted.x -= left_edge;
        shifted.y -= top_edge;
        direction(&shifted, extent)
    };
    let joins: Vec<Vec<usize>> = strips
        .iter()
        .enumerate()
        .map(|(index, (bounds, _))| {
            strips
                .iter()
                .enumerate()
                .filter(|(other, (them, _))| *other != index && bounds.shares_a_wall(them))
                .map(|(other, _)| other)
                .collect()
        })
        .collect();
    let mut hops: Vec<Option<usize>> = vec![None; strips.len()];
    hops[0] = Some(0);
    let mut frontier = vec![0];
    while let Some(here) = frontier.first().copied() {
        frontier.remove(0);
        for next in &joins[here] {
            if hops[*next].is_none() {
                hops[*next] = hops[here].map(|hop| hop + 1);
                frontier.push(*next);
            }
        }
    }
    let furthest = hops.iter().flatten().max().copied().unwrap_or(0);
    let covers = |place: &str, strip: usize| -> bool {
        match place {
            "the heart" => strip == 0 || joins[0].contains(&strip),
            "the edge" => furthest > 0 && hops[strip] == Some(furthest),
            side => side_in_town(&strips[strip].0) == side,
        }
    };
    let quarter_of: Vec<Option<usize>> = (0..strips.len())
        .map(|strip| quarters.iter().position(|(_, place)| covers(place, strip)))
        .collect();
    let place_of = |strip: usize, place: &str| covers(place, strip);

    // Each strip's doorways to spare for plots.
    let mut spare: Vec<usize> = (0..strips.len())
        .map(|index| {
            let arriving = if index == 0 { ways_in.max(1) } else { 0 };
            DESIGNED_MAX_EXITS.saturating_sub(joins[index].len() + arriving)
        })
        .collect();

    // The plots.
    let boxes: Vec<Box> = strips.iter().map(|(bounds, _)| *bounds).collect();
    let mut plots: Vec<Plot> = Vec::new();
    let mut lot_names: Vec<Option<String>> = Vec::new();
    let runs_of = |strip: usize| -> Vec<Run> {
        let bounds = boxes[strip];
        let kind = strips[strip].1;
        let long_x = bounds.width >= bounds.depth;
        let all = [
            (NORTH, bounds.x, bounds.x + bounds.width, bounds.y),
            (
                SOUTH,
                bounds.x,
                bounds.x + bounds.width,
                bounds.y + bounds.depth,
            ),
            (WEST, bounds.y, bounds.y + bounds.depth, bounds.x),
            (
                EAST,
                bounds.y,
                bounds.y + bounds.depth,
                bounds.x + bounds.width,
            ),
        ];
        all.into_iter()
            .filter(|(side, ..)| kind != STREET || (long_x == (*side == NORTH || *side == SOUTH)))
            .map(|(side, from, to, line)| Run {
                strip,
                side,
                from,
                to,
                line,
                backwards: false,
            })
            .collect()
    };
    let free = |bounds: &Box, plots: &[Plot]| {
        !boxes.iter().any(|other| clash(bounds, other))
            && !plots.iter().any(|plot| clash(bounds, &plot.bounds))
    };
    // Where on a run a plot `frontage` wide fits first, from `start`.
    let first_fit = |run: &Run, start: i64, frontage: i64, depth: i64, plots: &[Plot]| {
        (start..=run.length() - frontage).find(|at| {
            let (bounds, _) = run.plot(*at, frontage, depth);
            free(&bounds, plots)
        })
    };
    // Landmark buildings first: on a landmark strip's far side, or on the
    // first hub or spine strip in the landmark's part.
    let big = inside(LANDMARK_INSIDE);
    let main_strips: Vec<usize> = std::iter::once(0)
        .chain(
            streets
                .iter()
                .zip(&street_strips)
                .filter(|(street, _)| matches!(street.role, Role::Main | Role::Spine))
                .flat_map(|(_, of)| of.iter().copied()),
        )
        .collect();
    // Each landmark building: the strips and sides it may stand on, in
    // order, its building, and the landmark of the picks it is, if any.
    type Wanted = (Vec<(usize, &'static str)>, &'static str, Option<usize>);
    let mut landmark_plots: Vec<Wanted> = Vec::new();
    for (extra, strip) in extras.iter().zip(&extra_strips) {
        if let Some(building) = extra.building {
            landmark_plots.push((vec![(*strip, extra.far.word())], building, None));
        }
    }
    for (at, building, place) in &buildings {
        let mut targets: Vec<(usize, &'static str)> = main_strips
            .iter()
            .filter(|strip| place_of(**strip, place))
            .chain(main_strips.iter())
            .flat_map(|strip| [NORTH, SOUTH, EAST, WEST].map(|side| (*strip, side)))
            .collect();
        targets.dedup();
        landmark_plots.push((targets, building, Some(*at)));
    }
    for (targets, building, landmark) in landmark_plots {
        let frontage = from_band(big, rng);
        let depth = from_band(big, rng);
        let spot = targets.iter().find_map(|(strip, side)| {
            if spare[*strip] == 0 {
                return None;
            }
            runs_of(*strip)
                .into_iter()
                .find(|run| run.side == *side)
                .and_then(|run| first_fit(&run, 0, frontage, depth, &plots).map(|at| (run, at)))
        });
        if let Some((run, at)) = spot {
            let (bounds, door) = run.plot(at, frontage, depth);
            spare[run.strip] -= 1;
            plots.push(Plot {
                strip: run.strip,
                side: run.side,
                bounds,
                door,
                anchor: None,
                kind: Some(building),
            });
            lot_names.push(landmark.and_then(|at| picks.landmarks[at].name.clone()));
        }
    }
    // The world's anchors, on the north and south sides of the hub and the
    // spines.
    let mut unplotted = 0;
    for (anchor, (width, depth)) in anchors.iter().enumerate() {
        let everywhere: Vec<usize> = main_strips.iter().copied().chain(0..strips.len()).collect();
        let spot = everywhere.iter().find_map(|strip| {
            if spare[*strip] == 0 {
                return None;
            }
            runs_of(*strip)
                .into_iter()
                .filter(Run::along_x)
                .find_map(|run| first_fit(&run, 0, *width, *depth, &plots).map(|at| (run, at)))
        });
        match spot {
            Some((run, at)) => {
                let (bounds, door) = run.plot(at, *width, *depth);
                spare[run.strip] -= 1;
                plots.push(Plot {
                    strip: run.strip,
                    side: run.side,
                    bounds,
                    door,
                    anchor: Some(anchor),
                    kind: None,
                });
                lot_names.push(None);
            }
            None => unplotted += 1,
        }
    }
    // An anchor no plot held is stood by the reader on any strip with a
    // doorway to spare, so every strip keeps one back for it.
    for _ in 0..unplotted {
        for left in &mut spare {
            *left = left.saturating_sub(1);
        }
    }
    // The lots, strip by strip, side by side, from each run's first end.
    for strip in 0..strips.len() {
        let lots_table: &'static [(String, i64)] = match quarter_of[strip] {
            Some(quarter) => &table.trades[quarters[quarter].0].1,
            None => &table.lots,
        };
        let weights: Vec<i64> = lots_table.iter().map(|(_, weight)| *weight).collect();
        for run in runs_of(strip) {
            let mut at = 0;
            while spare[strip] > 0 && at + lot.0 <= run.length() {
                let width = from_band(lot, rng);
                let depth = from_band(lot, rng);
                let kind = lots_table[roll::weighted_one_of(lots_table.len(), &weights, rng)]
                    .0
                    .as_str();
                let (frontage, deep) = if run.along_x() {
                    (width, depth)
                } else {
                    (depth, width)
                };
                let frontage = frontage.min(run.length() - at);
                let (bounds, door) = run.plot(at, frontage, deep);
                if frontage < lot.0 || !free(&bounds, &plots) {
                    at += 1;
                    continue;
                }
                plots.push(Plot {
                    strip,
                    side: run.side,
                    bounds,
                    door,
                    anchor: None,
                    kind: Some(kind),
                });
                lot_names.push(None);
                spare[strip] -= 1;
                at += frontage + roll::one_of(PLOT_GAP as usize + 1, rng) as i64;
            }
        }
    }

    // The town's footprint: what was drawn, moved to the origin, or the
    // place's own when it holds it, the drawing centred in it.
    let (left, top, right, bottom) = boxes
        .iter()
        .chain(plots.iter().map(|plot| &plot.bounds))
        .fold(
            (i64::MAX, i64::MAX, i64::MIN, i64::MIN),
            |(left, top, right, bottom), bounds| {
                (
                    left.min(bounds.x),
                    top.min(bounds.y),
                    right.max(bounds.x + bounds.width),
                    bottom.max(bounds.y + bounds.depth),
                )
            },
        );
    let drawn = (right - left, bottom - top);
    let footprint = footprint
        .filter(|(width, depth)| *width >= drawn.0 && *depth >= drawn.1)
        .unwrap_or(drawn);
    let (dx, dy) = (
        (footprint.0 - drawn.0) / 2 - left,
        (footprint.1 - drawn.1) / 2 - top,
    );
    let moved = |bounds: &Box| Box {
        x: bounds.x + dx,
        y: bounds.y + dy,
        ..*bounds
    };
    for plot in &mut plots {
        plot.bounds = moved(&plot.bounds);
        plot.door = Spot {
            x: plot.door.x + dx,
            y: plot.door.y + dy,
        };
    }

    // The names.
    let mut given: Vec<String> = Vec::new();
    let usable = |name: &str, given: &mut Vec<String>, model: bool| -> bool {
        let key = natural_key(name);
        let ok = !name.trim().is_empty()
            && (!model || admit(name))
            && !taken(name)
            && !given.contains(&key);
        if ok {
            given.push(key);
        }
        ok
    };
    let mut pools: Vec<Vec<String>> = picks
        .quarters
        .iter()
        .map(|quarter| quarter.streets.clone())
        .collect();
    let mut strip_names: Vec<Option<String>> = vec![None; strips.len()];
    let mut strip_streets: Vec<Option<String>> = vec![None; strips.len()];
    if hub_kind == SQUARE {
        if let Some(name) = picks.square.as_deref() {
            if usable(name, &mut given, true) {
                strip_names[0] = Some(name.to_string());
            }
        }
    }
    let mut street_names: Vec<Option<String>> = vec![None; streets.len()];
    for (index, street) in streets.iter().enumerate() {
        // The quarter most of its stretches lie in, the nearer on a tie: a
        // street leaving the heart is named for where it goes, not for its
        // first stretch.
        let mut counts: Vec<(usize, usize)> = Vec::new();
        for quarter in street_strips[index]
            .iter()
            .filter_map(|strip| quarter_of[*strip])
        {
            match counts.iter_mut().find(|(seen, _)| *seen == quarter) {
                Some((_, count)) => *count += 1,
                None => counts.push((quarter, 1)),
            }
        }
        let most = counts.iter().map(|(_, count)| *count).max().unwrap_or(0);
        let quarter = counts
            .iter()
            .find(|(_, count)| *count == most)
            .map(|(quarter, _)| *quarter);
        let mut found = None;
        if street.role == Role::Main {
            if let Some(name) = picks.main_street.as_deref() {
                if usable(name, &mut given, true) {
                    found = Some(name.to_string());
                }
            }
        }
        let order: Vec<usize> = quarter.into_iter().chain(0..pools.len()).collect();
        for pool in order {
            if found.is_some() {
                break;
            }
            while !pools[pool].is_empty() {
                let name = pools[pool].remove(0);
                if usable(&name, &mut given, true) {
                    found = Some(name);
                    break;
                }
            }
        }
        if found.is_none() {
            let (bounds, _) = street.arms[0];
            let side = side_in_town(&bounds);
            let tiers = names(STREET, side);
            let free = |name: &String| {
                let key = natural_key(name);
                !taken(name) && !given.contains(&key)
            };
            if let Some(name) = pick(&tiers, &free, rng) {
                given.push(natural_key(&name));
                found = Some(name);
            }
        }
        street_names[index] = found;
    }
    // The landmark strips.
    for (extra, strip) in extras.iter().zip(&extra_strips) {
        let mut found = None;
        if let Some(name) = extra
            .landmark
            .and_then(|at| picks.landmarks[at].name.as_deref())
        {
            if usable(name, &mut given, true) {
                found = Some(name.to_string());
            }
        }
        if found.is_none() {
            let word = extra
                .landmark
                .map_or("quay", |at| picks.landmarks[at].kind.as_str());
            let side = side_in_town(&extra.bounds);
            for candidate in [format!("the {word}"), format!("the {side} {word}")] {
                if usable(&candidate, &mut given, false) {
                    found = Some(candidate);
                    break;
                }
            }
        }
        strip_names[*strip] = found;
    }
    // Each stretch of each street, by its place on it.
    for (index, of) in street_strips.iter().enumerate() {
        let Some(name) = street_names[index].clone() else {
            continue;
        };
        let count = of.len();
        for (nth, strip) in of.iter().enumerate() {
            strip_streets[*strip] = Some(name.clone());
            if count == 1 {
                strip_names[*strip] = Some(name.clone());
                continue;
            }
            let mut candidates: Vec<String> = Vec::new();
            if nth == 0 {
                candidates.push(format!("the top of {name}"));
            } else if nth + 1 == count {
                candidates.push(format!("the foot of {name}"));
            }
            for other in &joins[*strip] {
                let theirs = match strip_of_street(*other) {
                    Some(street) if street == index => None,
                    Some(street) => street_names[street].clone(),
                    None => strip_names[*other].clone(),
                };
                if let Some(theirs) = theirs {
                    candidates.push(format!("{name}, by {theirs}"));
                }
            }
            // A street with one stretch between its top and foot has a
            // middle; a longer one counts its stretches from the top, so the
            // names read in order along it.
            if count == 3 {
                candidates.push(format!("the middle of {name}"));
            } else if let Some(word) = crate::town::ordinal(nth + 1) {
                candidates.push(format!("the {word} stretch of {name}"));
            }
            candidates.push(name.clone());
            for ordinal in 2..=count {
                if let Some(word) = crate::town::ordinal(ordinal) {
                    candidates.push(format!("the {word} stretch of {name}"));
                }
            }
            let mut found = None;
            for candidate in candidates {
                let key = natural_key(&candidate);
                if !taken(&candidate) && !given.contains(&key) {
                    given.push(key);
                    found = Some(candidate);
                    break;
                }
            }
            strip_names[*strip] = found;
        }
    }
    // A strip still with no name: the closed list.
    for strip in 0..strips.len() {
        if strip_names[strip].is_some() {
            continue;
        }
        let kind = strips[strip].1;
        let tiers = names(kind, side_in_town(&strips[strip].0));
        let free = |name: &String| {
            let key = natural_key(name);
            !taken(name) && !given.contains(&key)
        };
        if let Some(name) = pick(&tiers, &free, rng) {
            given.push(natural_key(&name));
            if kind == STREET && strip_streets[strip].is_none() {
                strip_streets[strip] = Some(name.clone());
            }
            strip_names[strip] = Some(name);
        }
    }
    // A landmark building's own name, where it passes.
    for name in &mut lot_names {
        if let Some(candidate) = name.clone() {
            if !usable(&candidate, &mut given, true) {
                *name = None;
            }
        }
    }
    let quarter_names: Vec<Option<String>> = picks
        .quarters
        .iter()
        .map(|quarter| quarter.name.clone().filter(|name| admit(name)))
        .collect();

    TownPlan {
        footprint,
        strips: strips
            .iter()
            .enumerate()
            .map(|(index, (bounds, kind))| Strip {
                bounds: moved(bounds),
                kind,
                name: strip_names[index].clone(),
                street: strip_streets[index].clone().filter(|_| *kind == STREET),
            })
            .collect(),
        plots,
        door_cap: DESIGNED_MAX_EXITS,
        longest_stretch: Some(LONGEST_STRETCH),
        quarters: quarter_of
            .iter()
            .map(|quarter| quarter.and_then(|at| quarter_names[at].clone()))
            .collect(),
        lot_names,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interior::Place;
    use crate::map_creator::{PickedLandmark, Quarter};
    use crate::town::{lay_out, Laid, Picked};

    fn place(id: i64) -> Place<'static> {
        Place {
            story_id: 7,
            id,
            name: "Thornwick",
            clock: 0,
            existing_locations: 3,
            footprint: None,
            kind: None,
            density: None,
        }
    }

    fn nothing_taken(_: &str) -> bool {
        false
    }

    fn any_name(name: &str) -> bool {
        !name.contains(',')
    }

    fn reachable(laid: &Laid) -> Vec<usize> {
        let mut seen = vec![0];
        let mut next = 0;
        while next < seen.len() {
            let room = seen[next];
            next += 1;
            for edge in laid.layout.edges.iter().filter(|edge| edge.from == room) {
                if !seen.contains(&edge.to) {
                    seen.push(edge.to);
                }
            }
        }
        seen.sort_unstable();
        seen
    }

    fn picks(size: &str, pattern: &str) -> Picks {
        Picks {
            size: Some(size.into()),
            pattern: Some(pattern.into()),
            quarters: vec![
                Quarter {
                    trade: Some("market".into()),
                    r#where: Some("the heart".into()),
                    name: Some("the Candle Quarter".into()),
                    streets: vec!["Wick Street".into(), "Wax Lane".into()],
                },
                Quarter {
                    trade: Some("crafts".into()),
                    r#where: Some("east".into()),
                    name: Some("the Forge End".into()),
                    streets: vec![
                        "Bellows Row".into(),
                        "Tallow Lane".into(),
                        "Anvil Walk".into(),
                    ],
                },
            ],
            landmarks: vec![
                PickedLandmark {
                    kind: "well".into(),
                    r#where: Some("the heart".into()),
                    name: Some("the Old Well Yard".into()),
                },
                PickedLandmark {
                    kind: "green".into(),
                    r#where: Some("the edge".into()),
                    name: Some("the Thorn Green".into()),
                },
                PickedLandmark {
                    kind: "guildhall".into(),
                    r#where: Some("the heart".into()),
                    name: Some("the Chandlers' Hall".into()),
                },
                PickedLandmark {
                    kind: "quay".into(),
                    r#where: Some("south".into()),
                    name: Some("the Wharf".into()),
                },
            ],
            square: Some("the Candle Square".into()),
            main_street: Some("the High Street".into()),
        }
    }

    /// Every pattern at every size, with and without a square, with up to
    /// twenty streets and up to three anchors, over several towns: no strip
    /// over another, nor any plot over a strip or a plot; every room
    /// reachable from the first along shared walls; no room past the cap;
    /// every plot inside the town, stood on, touching its strip on its
    /// side; every strip named, no two alike, a street its street's; and
    /// every street the world asks for drawn.
    #[test]
    fn a_picked_town_holds_every_rule_of_a_plan() {
        let table = data::location_town();
        let anchor_sizes = [(12, 10), (18, 18), (8, 8)];
        for size in &table.sizes {
            for pattern in &table.patterns {
                for streets in [1, 2, 3, 5, 8, 13, 20] {
                    for with_square in [false, true] {
                        for id in 1..=3 {
                            let anchors = (id as usize) % 4;
                            let town = Town {
                                streets,
                                square: with_square,
                            };
                            let what = format!(
                                "{} {pattern}, {streets} streets, square {with_square}, town {id}",
                                size.name
                            );
                            let picks = picks(&size.name, pattern);
                            let (plan, laid) = lay_out(
                                &place(id * 1009),
                                &town,
                                1,
                                &anchor_sizes[..anchors],
                                &nothing_taken,
                                Some(Picked {
                                    picks: &picks,
                                    anchor_kinds: &[],
                                    admit: &any_name,
                                }),
                            );
                            let count = plan.strips.len();
                            assert_eq!(laid.layout.rooms.len(), count, "{what}");
                            assert_eq!(reachable(&laid), (0..count).collect::<Vec<_>>(), "{what}");
                            for edge in &laid.layout.edges {
                                let rooms = &laid.layout.rooms;
                                assert!(
                                    rooms[edge.from]
                                        .bounds
                                        .shares_a_wall(&rooms[edge.to].bounds),
                                    "{what}: a doorway through no wall"
                                );
                            }
                            for room in 0..count {
                                let doors = laid
                                    .layout
                                    .edges
                                    .iter()
                                    .filter(|edge| edge.from == room)
                                    .count()
                                    + laid.plots.iter().filter(|p| p.room == Some(room)).count()
                                    + laid.ways_in.iter().filter(|w| **w == Some(room)).count();
                                assert!(doors <= DESIGNED_MAX_EXITS, "{what}: room {room}");
                            }
                            let (width, depth) = plan.footprint;
                            let mut streets_drawn: Vec<&str> = Vec::new();
                            for (index, strip) in plan.strips.iter().enumerate() {
                                assert!(
                                    strip.bounds.inside_footprint(width, depth),
                                    "{what}: strip {index}"
                                );
                                assert!(strip.name.is_some(), "{what}: strip {index}");
                                assert_eq!(
                                    strip.street.is_some(),
                                    strip.kind == STREET,
                                    "{what}: strip {index}"
                                );
                                if let Some(street) = strip.street.as_deref() {
                                    if !streets_drawn.contains(&street) {
                                        streets_drawn.push(street);
                                    }
                                }
                                for other in &plan.strips[index + 1..] {
                                    assert!(!strip.bounds.overlaps(&other.bounds), "{what}");
                                    assert_ne!(strip.name, other.name, "{what}");
                                }
                            }
                            assert_eq!(
                                streets_drawn.len() as i64,
                                streets,
                                "{what}: {streets_drawn:?}"
                            );
                            for (index, plot) in plan.plots.iter().enumerate() {
                                let bounds = plot.bounds;
                                assert!(
                                    bounds.inside_footprint(width, depth),
                                    "{what}: plot {index}"
                                );
                                assert_eq!(
                                    plan.strips[plot.strip].bounds.wall_towards(&bounds),
                                    Some(plot.side),
                                    "{what}: plot {index}"
                                );
                                for strip in &plan.strips {
                                    assert!(!bounds.overlaps(&strip.bounds), "{what}");
                                }
                                for other in &plan.plots[index + 1..] {
                                    assert!(!bounds.overlaps(&other.bounds), "{what}");
                                }
                                assert!(laid.plots[index].room.is_some(), "{what}: plot {index}");
                            }
                            assert_eq!(plan.quarters.len(), count);
                            assert_eq!(plan.lot_names.len(), plan.plots.len());
                        }
                    }
                }
            }
        }
    }

    /// The same picks in the same town draw the same plan; the square,
    /// main street and landmarks take their picked names; lots in a
    /// quarter come from its trade; a landmark the world already stands is
    /// dropped.
    #[test]
    fn picks_draw_and_name_the_town() {
        let town = Town {
            streets: 5,
            square: true,
        };
        let picks = picks("small town", "around a square");
        let draw = |kinds: &[String]| {
            lay_out(
                &place(5),
                &town,
                1,
                &[],
                &nothing_taken,
                Some(Picked {
                    picks: &picks,
                    anchor_kinds: kinds,
                    admit: &any_name,
                }),
            )
            .0
        };
        let plan = draw(&[]);
        assert_eq!(plan, draw(&[]));
        assert_eq!(plan.strips[0].name.as_deref(), Some("the Candle Square"));
        assert_eq!(plan.quarters[0].as_deref(), Some("the Candle Quarter"));
        let names: Vec<&str> = plan
            .strips
            .iter()
            .filter_map(|strip| strip.name.as_deref())
            .collect();
        assert!(
            names.iter().any(|name| name.contains("the High Street")),
            "{names:?}"
        );
        assert!(names.contains(&"the Old Well Yard"), "{names:?}");
        assert!(
            plan.lot_names
                .iter()
                .any(|name| name.as_deref() == Some("the Chandlers' Hall")),
            "{:?}",
            plan.lot_names
        );
        let market: Vec<&str> = data::location_town()
            .trades
            .iter()
            .find(|(trade, _)| trade == "market")
            .unwrap()
            .1
            .iter()
            .map(|(kind, _)| kind.as_str())
            .collect();
        for plot in &plan.plots {
            if plot.strip == 0
                && plan.lot_names[plan.plots.iter().position(|p| p == plot).unwrap()].is_none()
            {
                assert!(market.contains(&plot.kind.unwrap()), "{plot:?}");
            }
        }
        let without = draw(&["guildhall".to_string()]);
        assert!(without.lot_names.iter().all(Option::is_none));
    }
}
