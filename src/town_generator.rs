//! The plan a town with no designed plan is laid out from, drawn by the
//! engine from the town's count, its size and its own seed: strips of real
//! widths, the plots along them, a square and yards, in the shape a
//! designed plan takes (`town::TownPlan`), so the one reader lays out a
//! drawn town and a designed one alike (`town::lay_out_plan`).
//!
//! THE SHAPE. One high street runs east and west through the town's first
//! strip, its hub: the square when the town has one, else a street. The
//! high street is a chain of strips (each a street of the count) reaching
//! out from the hub, east then west in turn, and at the far end of each a
//! side street (or, one time in `YARD_ONE_IN`, a yard) leaves it to the
//! north, then another to the south. So every strip shares a wall with the
//! one it leaves, and every street of the count is reachable from the hub.
//!
//! REAL SIZES. Each strip's width is drawn from `data/location/size.yml`'s
//! band for its sort: a street's `width`, the square's and a yard's whole
//! box. A street's length is its band's `depth`, the same table's stretch
//! of ground you can act in, lengthened only where the plots along it need
//! the room: a street of the high street runs on until its side streets'
//! plots cannot meet, and a side street runs out past the plots of the
//! street it leaves before its own begin.
//!
//! THE PLOTS. Every side of a strip that faces open ground is lined with
//! plots, a pace or none apart, from the end nearest the hub outward: the
//! square's north and south sides, each high-street strip's north and south
//! sides up to its side streets, both sides of each side street past the
//! high street's plots, and a yard's far side. The buildings the world
//! stands on the town (its anchors) take the first plots of the hub and the
//! high street that hold their footprint, each plot that footprint; every
//! other plot is a lot, sized from the band of a building of "a few rooms"
//! and given a kind from `data/location/town.yml` by weight. A strip is
//! given no more plots than its doorways allow (`town::DESIGNED_MAX_EXITS`,
//! less its joins to other strips and, for the hub, the ways in), so every
//! plot drawn is stood on; and a doorway is kept for each anchor too wide
//! for any run, which the reader then stands on a street as it stands any
//! building with no plot. No two plots overlap, and none overlaps a strip.
//!
//! THE NAMES. Each strip is named from a closed list by its sort and the
//! side of the town it lies on (`town::direction`): "the east lane", "the
//! north yard", "the square". A street is its own street (`Strip::street`),
//! so its lots are counted on it and a stretch is told where it runs; the
//! square and a yard are not. A name the story already holds is passed
//! over. No model places or names any of it. This is the shape every town
//! with no plan is drawn in where the map creator (`map_creator`) is not
//! asked or gives no answer; where it answers, the town is drawn from its
//! picks instead (`town_map`).
//!
//! DRAWN ONCE AND KEPT. The plan is drawn as the town is laid out and
//! written beside it as the town's `town_strips` and `plots` rows
//! (`turn::town`), so the town is a planned town from then on, read and
//! drawn as one; it is never drawn again (VISION principle 7).
//!
//! Every draw comes from the town's own generator (`Roll::INTERIOR`, on the
//! town's row), before the reader's, in this order: the high street's
//! width; the hub's size; for each strip of the high street in turn, whether
//! each of its side strips is a yard and that strip's size, then its own
//! length; for each run of plots in turn, each lot's gap, footprint and
//! kind; then each strip's name. The same town in the same story is drawn
//! the same every time.

use crate::boxes::{Box, Spot, EAST, NORTH, SOUTH, WEST};
use crate::data::{self, Sides};
use crate::layout::sides;
use crate::parameters::INSIDE;
use crate::random::Random;
use crate::roll;
use crate::town::{
    direction, ordinal, room_count, Plot, Strip, Town, TownPlan, DESIGNED_MAX_EXITS,
    LONGEST_STRETCH, LOT_INSIDE, SQUARE, STREET,
};

/// The sort a yard of a drawn town is (`location/kind.yml`).
pub const YARD: &str = "courtyard";

/// One side strip in this many is drawn a yard rather than a street.
pub const YARD_ONE_IN: usize = 4;

/// The most paces left between two plots side by side, drawn from nought.
pub const PLOT_GAP: i64 = 1;

/// The words a street of a drawn town is named with, after its side.
const STREET_SORTS: [&str; 6] = ["street", "lane", "row", "way", "alley", "walk"];

/// The words a yard of a drawn town is named with, after its side.
const YARD_SORTS: [&str; 2] = ["yard", "court"];

/// The names the square of a drawn town is given, in order.
const SQUARE_NAMES: [&str; 3] = ["the square", "the town square", "the open square"];

/// What a strip is in the drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// The first strip, where the ways in arrive.
    Hub,
    /// A strip of the high street, reaching east from the hub or west.
    High { east: bool },
    /// A side strip leaving the high street's strip at `of`, north or
    /// south.
    Side { of: usize, north: bool },
}

/// A run of ground along one side of a strip that plots stand on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Run {
    pub(crate) strip: usize,
    /// The side of the strip the plots stand on.
    pub(crate) side: &'static str,
    /// The first and last-but-one pace along the strip the run covers.
    pub(crate) from: i64,
    pub(crate) to: i64,
    /// The line of the strip's side: where each plot's frontage wall stands.
    pub(crate) line: i64,
    /// Whether the plots are laid from `to` back towards `from`: from the
    /// end nearest the hub.
    pub(crate) backwards: bool,
}

impl Run {
    /// Whether the run goes along the x axis: a north or south side.
    pub(crate) fn along_x(&self) -> bool {
        self.side == NORTH || self.side == SOUTH
    }

    pub(crate) fn length(&self) -> i64 {
        self.to - self.from
    }

    /// The plot `frontage` paces along and `depth` deep, `at` paces from
    /// the run's first end, and its door cell: the middle of its frontage
    /// wall, the western or northern of two.
    pub(crate) fn plot(&self, at: i64, frontage: i64, depth: i64) -> (Box, Spot) {
        let start = if self.backwards {
            self.to - at - frontage
        } else {
            self.from + at
        };
        let bounds = match self.side {
            NORTH => Box {
                x: start,
                y: self.line - depth,
                z: 0,
                width: frontage,
                depth,
            },
            SOUTH => Box {
                x: start,
                y: self.line,
                z: 0,
                width: frontage,
                depth,
            },
            WEST => Box {
                x: self.line - depth,
                y: start,
                z: 0,
                width: depth,
                depth: frontage,
            },
            _ => Box {
                x: self.line,
                y: start,
                z: 0,
                width: depth,
                depth: frontage,
            },
        };
        let door = match self.side {
            NORTH => Spot {
                x: bounds.x + (bounds.width - 1) / 2,
                y: bounds.y + bounds.depth - 1,
            },
            SOUTH => Spot {
                x: bounds.x + (bounds.width - 1) / 2,
                y: bounds.y,
            },
            WEST => Spot {
                x: bounds.x + bounds.width - 1,
                y: bounds.y + (bounds.depth - 1) / 2,
            },
            _ => Spot {
                x: bounds.x,
                y: bounds.y + (bounds.depth - 1) / 2,
            },
        };
        (bounds, door)
    }
}

/// A whole number from a band, both ends included.
pub(crate) fn from_band((low, high): (i64, i64), rng: &mut Random) -> i64 {
    low + roll::one_of((high - low + 1) as usize, rng) as i64
}

/// The band a lot's side is sized from: a building of "a few rooms".
fn lot_band() -> (i64, i64) {
    INSIDE
        .iter()
        .find(|(band, _)| *band == LOT_INSIDE)
        .and_then(|(_, sides)| *sides)
        .expect("a lot's band has a footprint")
}

/// The strips a town of `count` strips is drawn with, in order: the hub,
/// then each strip of the high street followed by its side strips, north
/// first, east of the hub before west.
fn roles(count: usize) -> Vec<Role> {
    let mut roles = vec![Role::Hub];
    let mut nth = 0;
    while roles.len() < count {
        let at = roles.len();
        roles.push(Role::High { east: nth % 2 == 0 });
        nth += 1;
        for north in [true, false] {
            if roles.len() < count {
                roles.push(Role::Side { of: at, north });
            }
        }
    }
    roles
}

/// Draws the plan of a town of `town`'s count with `ways_in` ways into it
/// and the anchors whose footprints are `anchors`, in order, on `rng` (the
/// town's own generator). `footprint` is kept, and the plan centred in it,
/// when it holds everything drawn; otherwise the town is as large as its
/// strips and plots reach. `taken` says whether the story already holds a
/// place of a name, which no strip is given.
pub fn draw(
    town: &Town,
    footprint: Option<(i64, i64)>,
    ways_in: usize,
    anchors: &[(i64, i64)],
    taken: &dyn Fn(&str) -> bool,
    rng: &mut Random,
) -> TownPlan {
    let roles = roles(room_count(town));
    let street: Sides = sides(Some(STREET));
    let lot = lot_band();
    // The deepest any plot along the high street reaches: a side street's
    // plots begin past it, so the two never meet.
    let deepest = anchors
        .iter()
        .map(|(_, depth)| *depth)
        .chain([lot.1])
        .max()
        .unwrap_or(lot.1);
    let widest = anchors.iter().map(|(width, _)| *width).max().unwrap_or(0);
    let high_width = from_band(street.width, rng);
    let hub_kind = if town.square { SQUARE } else { STREET };
    let hub = if town.square {
        let square = sides(Some(SQUARE));
        let width = from_band(square.width, rng).max(widest);
        let depth = from_band(square.depth, rng).max(high_width);
        Box {
            x: 0,
            y: -((depth - high_width) / 2),
            z: 0,
            width,
            depth,
        }
    } else {
        Box {
            x: 0,
            y: 0,
            z: 0,
            width: from_band(street.depth, rng).max(widest),
            depth: high_width,
        }
    };
    let mut boxes: Vec<Box> = vec![hub];
    let mut kinds: Vec<&'static str> = vec![hub_kind];
    let (mut east_end, mut west_end) = (hub.x + hub.width, hub.x);
    let mut index = 1;
    while index < roles.len() {
        let Role::High { east } = roles[index] else {
            unreachable!("each side strip follows its strip of the high street")
        };
        let sides_of: Vec<(bool, bool, i64, i64)> = roles[index + 1..]
            .iter()
            .take_while(|role| matches!(role, Role::Side { of, .. } if *of == index))
            .map(|role| {
                let Role::Side { north, .. } = *role else {
                    unreachable!()
                };
                let yard = roll::one_of(YARD_ONE_IN, rng) == 0;
                let (width, length) = if yard {
                    let court = sides(Some(YARD));
                    (from_band(court.width, rng), from_band(court.depth, rng))
                } else {
                    (
                        from_band(street.width, rng),
                        from_band(street.depth, rng) + deepest,
                    )
                };
                (north, yard, width, length)
            })
            .collect();
        let widest_side = sides_of.iter().map(|(_, _, width, _)| *width).max();
        let length =
            from_band(street.depth, rng).max(widest_side.unwrap_or(0) + 2 * lot.1 + PLOT_GAP);
        let x = if east {
            east_end += length;
            east_end - length
        } else {
            west_end -= length;
            west_end
        };
        boxes.push(Box {
            x,
            y: 0,
            z: 0,
            width: length,
            depth: high_width,
        });
        kinds.push(STREET);
        for (north, yard, width, side_length) in &sides_of {
            let x = if east { x + length - width } else { x };
            let y = if *north { -side_length } else { high_width };
            boxes.push(Box {
                x,
                y,
                z: 0,
                width: *width,
                depth: *side_length,
            });
            kinds.push(if *yard { YARD } else { STREET });
        }
        index += 1 + sides_of.len();
    }
    // The runs of ground plots stand on, strip by strip.
    let mut runs: Vec<Run> = Vec::new();
    for (index, (role, bounds)) in roles.iter().zip(&boxes).enumerate() {
        match *role {
            Role::Hub => {
                for (side, line) in [(NORTH, bounds.y), (SOUTH, bounds.y + bounds.depth)] {
                    runs.push(Run {
                        strip: index,
                        side,
                        from: bounds.x,
                        to: bounds.x + bounds.width,
                        line,
                        backwards: false,
                    });
                }
            }
            Role::High { east } => {
                for (side, line, north) in [
                    (NORTH, bounds.y, true),
                    (SOUTH, bounds.y + bounds.depth, false),
                ] {
                    let leaving = roles
                        .iter()
                        .zip(&boxes)
                        .find(|(other, _)| **other == Role::Side { of: index, north })
                        .map_or(0, |(_, side)| side.width);
                    let (from, to) = if east {
                        (bounds.x, bounds.x + bounds.width - leaving)
                    } else {
                        (bounds.x + leaving, bounds.x + bounds.width)
                    };
                    runs.push(Run {
                        strip: index,
                        side,
                        from,
                        to,
                        line,
                        backwards: !east,
                    });
                }
            }
            Role::Side { north, .. } => {
                if kinds[index] == YARD {
                    let (side, line) = if north {
                        (NORTH, bounds.y)
                    } else {
                        (SOUTH, bounds.y + bounds.depth)
                    };
                    runs.push(Run {
                        strip: index,
                        side,
                        from: bounds.x,
                        to: bounds.x + bounds.width,
                        line,
                        backwards: false,
                    });
                    continue;
                }
                let (from, to) = if north {
                    (bounds.y, bounds.y + bounds.depth - deepest)
                } else {
                    (bounds.y + deepest, bounds.y + bounds.depth)
                };
                for (side, line) in [(WEST, bounds.x), (EAST, bounds.x + bounds.width)] {
                    runs.push(Run {
                        strip: index,
                        side,
                        from,
                        to,
                        line,
                        backwards: north,
                    });
                }
            }
        }
    }
    // Each strip's doorways to spare for plots: the cap, less its joins to
    // the strips it shares a wall with and, for the hub, the ways in.
    let mut spare: Vec<usize> = (0..boxes.len())
        .map(|index| {
            let joins = (0..boxes.len())
                .filter(|other| *other != index && boxes[index].shares_a_wall(&boxes[*other]))
                .count();
            let arriving = if index == 0 { ways_in.max(1) } else { 0 };
            DESIGNED_MAX_EXITS.saturating_sub(joins + arriving)
        })
        .collect();
    // Each anchor takes the first run of the hub or the high street with
    // the room and a doorway for it.
    let mut used: Vec<i64> = vec![0; runs.len()];
    let mut stood: Vec<Vec<usize>> = vec![Vec::new(); runs.len()];
    for (anchor, (width, _)) in anchors.iter().enumerate() {
        let found = runs.iter().enumerate().position(|(at, run)| {
            run.along_x()
                && !matches!(roles[run.strip], Role::Side { .. })
                && spare[run.strip] > 0
                && used[at] + width <= run.length()
        });
        if let Some(at) = found {
            used[at] += width;
            spare[runs[at].strip] -= 1;
            stood[at].push(anchor);
        }
    }
    // An anchor no run held is drawn a street by the reader, so a doorway
    // is kept for it, from the strip with the most to spare.
    let unplotted = anchors.len() - stood.iter().map(Vec::len).sum::<usize>();
    for _ in 0..unplotted {
        let most = (0..spare.len()).max_by_key(|strip| (spare[*strip], std::cmp::Reverse(*strip)));
        if let Some(strip) = most.filter(|strip| spare[*strip] > 0) {
            spare[strip] -= 1;
        }
    }
    let table = &data::location_town().lots;
    let weights: Vec<i64> = table.iter().map(|(_, weight)| *weight).collect();
    let mut plots: Vec<Plot> = Vec::new();
    for (at, run) in runs.iter().enumerate() {
        let mut along = 0;
        for anchor in &stood[at] {
            let (width, depth) = anchors[*anchor];
            let (bounds, door) = run.plot(along, width, depth);
            plots.push(Plot {
                strip: run.strip,
                side: run.side,
                bounds,
                door,
                anchor: Some(*anchor),
                kind: None,
            });
            along += width;
        }
        while spare[run.strip] > 0 {
            let gap = if along == 0 {
                0
            } else {
                roll::one_of(PLOT_GAP as usize + 1, rng) as i64
            };
            let width = from_band(lot, rng);
            let depth = from_band(lot, rng);
            let kind = table[roll::weighted_one_of(table.len(), &weights, rng)]
                .0
                .as_str();
            let (frontage, deep) = if run.along_x() {
                (width, depth)
            } else {
                (depth, width)
            };
            let left = run.length() - along - gap;
            if left < lot.0 {
                break;
            }
            let frontage = frontage.min(left);
            let (bounds, door) = run.plot(along + gap, frontage, deep);
            plots.push(Plot {
                strip: run.strip,
                side: run.side,
                bounds,
                door,
                anchor: None,
                kind: Some(kind),
            });
            along += gap + frontage;
            spare[run.strip] -= 1;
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
    for bounds in &mut boxes {
        bounds.x += dx;
        bounds.y += dy;
    }
    for plot in &mut plots {
        plot.bounds.x += dx;
        plot.bounds.y += dy;
        plot.door.x += dx;
        plot.door.y += dy;
    }
    let mut given: Vec<String> = Vec::new();
    let strips = boxes
        .iter()
        .zip(&kinds)
        .map(|(bounds, kind)| {
            let candidates = names(kind, direction(bounds, footprint));
            let free = |name: &String| {
                !taken(name)
                    && !given.iter().any(|other| {
                        crate::text::natural_key(other) == crate::text::natural_key(name)
                    })
            };
            let name = pick(&candidates, &free, rng);
            if let Some(name) = &name {
                given.push(name.clone());
            }
            Strip {
                bounds: *bounds,
                kind,
                street: name.clone().filter(|_| *kind == STREET),
                name,
            }
        })
        .collect();
    TownPlan {
        footprint,
        strips,
        plots,
        door_cap: DESIGNED_MAX_EXITS,
        longest_stretch: Some(LONGEST_STRETCH),
        quarters: Vec::new(),
        lot_names: Vec::new(),
    }
}

/// The names a strip of `kind` lying on `side` of its town may be given,
/// in tiers: the square's own list; or each sort of street or yard after
/// the side ("the east lane"), then each again after "second" and on
/// ("the second east lane").
pub(crate) fn names(kind: &str, side: &str) -> Vec<Vec<String>> {
    if kind == SQUARE {
        return SQUARE_NAMES
            .iter()
            .map(|name| vec![(*name).to_string()])
            .collect();
    }
    let sorts: &[&str] = if kind == YARD {
        &YARD_SORTS
    } else {
        &STREET_SORTS
    };
    (1..=99)
        .filter_map(ordinal)
        .enumerate()
        .map(|(at, ordinal)| {
            sorts
                .iter()
                .map(|sort| {
                    if at == 0 {
                        format!("the {side} {sort}")
                    } else {
                        format!("the {ordinal} {side} {sort}")
                    }
                })
                .collect()
        })
        .collect()
}

/// One of the free names of the first tier that has any, drawn; none when
/// every name is taken, and the strip is laid out under its placeholder.
pub(crate) fn pick(
    tiers: &[Vec<String>],
    free: &dyn Fn(&String) -> bool,
    rng: &mut Random,
) -> Option<String> {
    tiers.iter().find_map(|tier| {
        let open: Vec<&String> = tier.iter().filter(|name| free(name)).collect();
        (!open.is_empty()).then(|| open[roll::one_of(open.len(), rng)].clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interior::Place;
    use crate::town::{lay_out, Laid};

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

    fn within(band: (i64, i64), value: i64) -> bool {
        (band.0..=band.1).contains(&value)
    }

    /// Every count of streets from none to forty, with and without a
    /// square, with up to three ways in and up to eight anchors of sizes a
    /// world gives, over many towns: one room a strip and exactly the
    /// count; every room reachable from the first along shared walls; no
    /// room past the cap once its ways in, frontages and lots are counted;
    /// every strip's width from its band; every plot inside the town,
    /// touching its strip with its door on the shared edge, and clear of
    /// every other plot and every strip; every plot stood on; and every
    /// anchor on a plot of its own footprint where one held it.
    #[test]
    fn a_drawn_town_holds_every_rule_of_a_plan() {
        let street = sides(Some(STREET));
        let square = sides(Some(SQUARE));
        let yard = sides(Some(YARD));
        let anchor_sizes = [
            (12, 10),
            (10, 9),
            (8, 8),
            (6, 5),
            (18, 18),
            (9, 12),
            (7, 7),
            (6, 6),
        ];
        let mut yards = 0;
        for streets in 0..=40 {
            for with_square in [false, true] {
                for id in 1..=3 {
                    for (ways_in, anchors) in [(0, 0), (1, 3), (3, 8)] {
                        let town = Town {
                            streets,
                            square: with_square,
                        };
                        let what = format!("{streets} streets, square {with_square}, town {id}, {ways_in} in, {anchors} anchors");
                        let (plan, laid) = lay_out(
                            &place(id * 1009),
                            &town,
                            ways_in,
                            &anchor_sizes[..anchors],
                            &nothing_taken,
                            None,
                        );
                        let count = room_count(&town);
                        assert_eq!(plan.strips.len(), count, "{what}");
                        assert_eq!(laid.layout.rooms.len(), count, "{what}");
                        assert_eq!(reachable(&laid), (0..count).collect::<Vec<_>>(), "{what}");
                        for edge in &laid.layout.edges {
                            let rooms = &laid.layout.rooms;
                            assert!(rooms[edge.from]
                                .bounds
                                .shares_a_wall(&rooms[edge.to].bounds));
                        }
                        let (width, depth) = plan.footprint;
                        for (index, strip) in plan.strips.iter().enumerate() {
                            let bounds = strip.bounds;
                            assert!(
                                bounds.inside_footprint(width, depth),
                                "{what}: strip {index}"
                            );
                            let expected = if index == 0 && with_square {
                                SQUARE
                            } else if index == 0 {
                                STREET
                            } else {
                                strip.kind
                            };
                            assert_eq!(strip.kind, expected, "{what}");
                            match strip.kind {
                                SQUARE => assert!(
                                    within(square.width, bounds.width)
                                        && within(square.depth, bounds.depth),
                                    "{what}"
                                ),
                                YARD => {
                                    yards += 1;
                                    assert!(
                                        within(yard.width, bounds.width)
                                            && within(yard.depth, bounds.depth),
                                        "{what}"
                                    );
                                }
                                _ => {
                                    let across = bounds.width.min(bounds.depth);
                                    assert!(
                                        within(street.width, across),
                                        "{what}: strip {index} {bounds:?}"
                                    );
                                }
                            }
                            assert!(strip.name.is_some(), "{what}");
                            assert_eq!(strip.street.is_some(), strip.kind == STREET, "{what}");
                            for other in &plan.strips[index + 1..] {
                                assert!(!bounds.overlaps(&other.bounds), "{what}");
                                assert_ne!(strip.name, other.name, "{what}");
                            }
                        }
                        for (index, plot) in plan.plots.iter().enumerate() {
                            let bounds = plot.bounds;
                            let strip = plan.strips[plot.strip].bounds;
                            assert!(
                                bounds.inside_footprint(width, depth),
                                "{what}: plot {index}"
                            );
                            assert_eq!(
                                strip.wall_towards(&bounds),
                                Some(plot.side),
                                "{what}: plot {index}"
                            );
                            let door = Box {
                                x: plot.door.x,
                                y: plot.door.y,
                                z: 0,
                                width: 1,
                                depth: 1,
                            };
                            assert!(bounds.shares_ground(&door), "{what}: plot {index}");
                            assert_eq!(
                                strip.wall_towards(&door),
                                Some(plot.side),
                                "{what}: plot {index} door"
                            );
                            for other in &plan.plots[index + 1..] {
                                assert!(
                                    !bounds.overlaps(&other.bounds),
                                    "{what}: plot {index} {bounds:?} {:?}",
                                    other.bounds
                                );
                            }
                            for other in &plan.strips {
                                assert!(!bounds.overlaps(&other.bounds), "{what}: plot {index}");
                            }
                            match plot.anchor {
                                Some(anchor) => assert_eq!(
                                    (bounds.width, bounds.depth),
                                    anchor_sizes[anchor],
                                    "{what}"
                                ),
                                None => {
                                    assert!(plot.kind.is_some(), "{what}");
                                    assert!(
                                        within(lot_band(), bounds.width)
                                            && within(lot_band(), bounds.depth),
                                        "{what}"
                                    );
                                }
                            }
                            assert!(
                                laid.plots[index].room.is_some(),
                                "{what}: plot {index} stood on nothing"
                            );
                        }
                        for room in 0..count {
                            let doorways = laid
                                .layout
                                .edges
                                .iter()
                                .filter(|edge| edge.from == room)
                                .count()
                                + laid
                                    .ways_in
                                    .iter()
                                    .flatten()
                                    .filter(|r| **r == room)
                                    .count()
                                + laid
                                    .frontages
                                    .iter()
                                    .flatten()
                                    .filter(|r| **r == room)
                                    .count()
                                + laid.lots.iter().filter(|lot| lot.room == room).count();
                            assert!(doorways <= DESIGNED_MAX_EXITS, "{what}: room {room}");
                        }
                        assert!(laid.ways_in.iter().all(Option::is_some), "{what}");
                        assert!(laid.frontages.iter().all(Option::is_some), "{what}");
                        // Every anchor but the widest gets a plot of its own.
                        let plotted = plan
                            .plots
                            .iter()
                            .filter(|plot| plot.anchor.is_some())
                            .count();
                        if anchors <= 3 {
                            assert_eq!(plotted, anchors, "{what}");
                        }
                    }
                }
            }
        }
        assert!(yards > 0, "some side strips are yards");
    }

    #[test]
    fn the_same_town_is_drawn_the_same_every_time_and_another_otherwise() {
        let town = Town {
            streets: 9,
            square: true,
        };
        let draw = |id| lay_out(&place(id), &town, 1, &[(12, 10)], &nothing_taken, None);
        assert_eq!(draw(42), draw(42));
        assert_ne!(draw(42).0, draw(43).0, "another town draws another plan");
    }

    /// The hub is the square, the first strip, where the ways in arrive;
    /// the high street leaves it east and west, and each of its strips has
    /// its side strips north and south at its far end.
    #[test]
    fn the_high_street_runs_through_the_square_and_its_side_streets_leave_it() {
        let town = Town {
            streets: 6,
            square: true,
        };
        let (plan, laid) = lay_out(&place(5), &town, 1, &[], &nothing_taken, None);
        assert_eq!(laid.ways_in, vec![Some(0)]);
        let boxes: Vec<Box> = plan.strips.iter().map(|strip| strip.bounds).collect();
        assert_eq!(plan.strips[0].kind, SQUARE);
        assert_eq!(boxes[0].wall_towards(&boxes[1]), Some(EAST));
        assert_eq!(boxes[1].wall_towards(&boxes[2]), Some(NORTH));
        assert_eq!(boxes[1].wall_towards(&boxes[3]), Some(SOUTH));
        assert_eq!(boxes[0].wall_towards(&boxes[4]), Some(WEST));
        assert_eq!(boxes[4].wall_towards(&boxes[5]), Some(NORTH));
        assert_eq!(boxes[4].wall_towards(&boxes[6]), Some(SOUTH));
        assert!(
            plan.plots.len() > 2 * town.streets as usize,
            "a real town's worth of plots"
        );
    }

    /// A strip is named from the closed list by its sort and the side of
    /// the town it lies on, never a name the story holds; a street is its
    /// own street, the square and a yard are not.
    #[test]
    fn a_strip_is_named_by_its_side_and_never_by_a_name_the_story_holds() {
        let town = Town {
            streets: 12,
            square: true,
        };
        let taken = |name: &str| name == "the square";
        let (plan, _) = lay_out(&place(8), &town, 0, &[], &taken, None);
        assert!(
            matches!(
                plan.strips[0].name.as_deref(),
                Some("the town square" | "the open square")
            ),
            "the square's first free name"
        );
        for strip in &plan.strips[1..] {
            let name = strip.name.as_deref().expect("named");
            let side = direction(&strip.bounds, plan.footprint);
            assert!(
                name.starts_with("the ") && name.contains(side),
                "{name} lies {side}"
            );
            let sorts: &[&str] = if strip.kind == YARD {
                &YARD_SORTS
            } else {
                &STREET_SORTS
            };
            assert!(sorts.iter().any(|sort| name.ends_with(sort)), "{name}");
        }
        let every_name_taken = |_: &str| true;
        let (plan, _) = lay_out(&place(8), &town, 0, &[], &every_name_taken, None);
        assert!(
            plan.strips.iter().all(|strip| strip.name.is_none()),
            "left to its placeholder"
        );
    }

    /// An anchor wider than any run of plots is given no plot, and a
    /// doorway is kept for it, so the reader still stands it on a street.
    #[test]
    fn an_anchor_no_plot_holds_still_fronts_a_street() {
        for streets in [0, 1, 3, 8] {
            let town = Town {
                streets,
                square: true,
            };
            // The square is stretched to the widest, so two stand on its
            // two sides and the other two fit no run of the high street.
            let wide = [(90, 9), (90, 9), (90, 9), (90, 9), (8, 8)];
            let (plan, laid) = lay_out(&place(3), &town, 2, &wide, &nothing_taken, None);
            let plotted: Vec<usize> = plan.plots.iter().filter_map(|plot| plot.anchor).collect();
            assert_eq!(&plotted[..2], [0, 1], "{streets} streets");
            assert!(
                !plotted.contains(&2) && !plotted.contains(&3),
                "{streets} streets"
            );
            assert!(
                laid.frontages.iter().all(Option::is_some),
                "{streets} streets"
            );
            assert!(
                laid.ways_in.iter().all(Option::is_some),
                "{streets} streets"
            );
        }
    }

    /// A footprint the place already has is kept when it holds the drawing,
    /// which is centred in it; a smaller one is outgrown.
    #[test]
    fn a_kept_footprint_holds_the_drawing_centred_or_is_outgrown() {
        let town = Town {
            streets: 3,
            square: true,
        };
        let (drawn, _) = lay_out(&place(5), &town, 0, &[], &nothing_taken, None);
        let mut kept = place(5);
        kept.footprint = Some((drawn.footprint.0 + 40, drawn.footprint.1 + 20));
        let (wide, _) = lay_out(&kept, &town, 0, &[], &nothing_taken, None);
        assert_eq!(wide.footprint, kept.footprint.unwrap());
        assert_eq!(wide.strips[0].bounds.x, drawn.strips[0].bounds.x + 20);
        assert_eq!(wide.strips[0].bounds.y, drawn.strips[0].bounds.y + 10);
        kept.footprint = Some((4, 4));
        assert_eq!(
            lay_out(&kept, &town, 0, &[], &nothing_taken, None)
                .0
                .footprint,
            drawn.footprint
        );
    }
}
