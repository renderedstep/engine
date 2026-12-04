//! A town: a place its world gives a `towns` row, laid out by the engine as
//! a whole before a word of it is written. Its streets and its square are
//! rooms with boxes in the town's own plane, cut from one near-square grid
//! and joined along the serpentine, so every street is reachable from the
//! first and none passes `MAX_EXITS` doorways; every building the world
//! seeds in the town (an anchor) is stood on a street (a frontage: a
//! doorway from the street to the building, which opens onto the building's
//! entry room once the building is laid out); and every frontage no anchor
//! and no way in takes is dealt a lot: a building stub of a kind drawn from
//! `data/location/town.yml`, laid out when somebody first walks in, as any
//! building is.
//!
//! A street of a laid-out town is a room with a box and a parent, so it is
//! never asked for its ways out (`turn::told::realize`): the town is closed
//! before any of it is written.
//!
//! Every draw comes from the town's own generator (`Roll::INTERIOR`, on the
//! town's row), in this order: the grid's column widths, row depths and
//! serpentine, each room's danger as it is created (the quiet band, as a
//! building whose picks are all left out), the extra doors, the street each
//! anchor fronts, then each lot's kind, footprint and danger, room by room. The same
//! town in the same story is laid out the same every time. Nothing a model
//! answers is read.

use crate::boxes::{Box, WALLS};
use crate::danger;
use crate::data;
use crate::facts::indefinite_article;
use crate::floor;
use crate::interior::{Builder, Layout, Place, MAX_EXITS, MINIMUM_SIDE, WALKING};
use crate::parameters::Parameters;
use crate::plan::{box_of, interior};
use crate::records::{id, int, Records, Row};
use crate::roll::{self, Seed};
use crate::store::{FLOORS, TOWNS};

/// The paces a side of a town's street or square is given on average when
/// the town's footprint is sized from its room count.
pub const STREET_SIDE: i64 = 20;

/// The most streets a town is laid out with.
pub const MOST_STREETS: i64 = 100;

/// The sort a street of a town is (`location/kind.yml`).
pub const STREET: &str = "street";

/// The sort a town's square is.
pub const SQUARE: &str = "square";

/// The size of building a lot is dealt: the band a stub an exits call says
/// has "a few rooms" is given its footprint from (`Parameters::footprint`).
pub const LOT_INSIDE: &str = "a few rooms";

/// What a town's row says about its layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Town {
    /// How many streets the town is drawn with (`towns.streets`).
    pub streets: i64,
    /// Whether one of its rooms is a square (`towns.square`): the first,
    /// where its ways in arrive.
    pub square: bool,
}

/// A building stub dealt onto a frontage no anchor took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lot {
    /// The index of the street it fronts, in `layout.rooms`.
    pub room: usize,
    /// The building it is (`location/kind.yml`'s `buildings`).
    pub kind: &'static str,
    /// Its `[width, depth]`.
    pub footprint: (i64, i64),
    /// Its danger, from the quiet band a street's is.
    pub danger: &'static str,
}

/// A town's streets and doorways, and what stands on each of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    /// The streets and the square, and the doorways between them. Index 0 is
    /// the first: the square when the town has one.
    pub layout: Layout,
    /// For each way into the town, in the order given, the room it arrives
    /// on: the first with a doorway to spare, in serpentine order; none when
    /// every room is full.
    pub ways_in: Vec<Option<usize>>,
    /// For each anchor, in the order given, the street it fronts, drawn from
    /// every room with a doorway to spare after the ways in; none when every
    /// room is full.
    pub frontages: Vec<Option<usize>>,
    /// The lots, room by room: one on every doorway still to spare.
    pub lots: Vec<Lot>,
}

/// How many rooms a town is drawn with: its streets, at most
/// `MOST_STREETS`, and its square; at least one.
pub fn room_count(town: &Town) -> usize {
    let streets = town.streets.clamp(0, MOST_STREETS) as usize;
    (streets + usize::from(town.square)).max(1)
}

/// The footprint `[width, depth]` a town of `rooms` rooms is sized at:
/// `STREET_SIDE` paces a side for every column and row of its grid.
pub fn footprint(rooms: usize) -> (i64, i64) {
    let (columns, rows) = floor::grid(rooms);
    (columns * STREET_SIDE, rows * STREET_SIDE)
}

/// Lays a town out, with `ways_in` ways into it and `anchors` buildings to
/// stand on its streets. `place.footprint` is kept when each side holds the
/// grid at the smallest side a room may have, and is `footprint`
/// otherwise; `place.kind` is never read.
pub fn lay_out(place: &Place, town: &Town, ways_in: usize, anchors: usize) -> Laid {
    let count = room_count(town);
    let (columns, rows) = floor::grid(count);
    let (width, depth) = place
        .footprint
        .filter(|(width, depth)| *width >= columns * MINIMUM_SIDE && *depth >= rows * MINIMUM_SIDE)
        .unwrap_or_else(|| footprint(count));
    let quiet = Parameters::default();
    let mut builder = Builder::new(place);
    let mut boxes = builder.grid(width, depth, 0, columns, rows);
    boxes.truncate(count);
    let rooms: Vec<usize> = boxes
        .into_iter()
        .map(|bounds| builder.create_room(place, bounds, Some(&quiet)))
        .collect();
    for pair in rooms.windows(2) {
        builder.connect(pair[0], pair[1], WALKING);
    }
    builder.open_extra_doors(&rooms);
    builder.close_connectivity();
    for (index, room) in builder.rooms.iter_mut().enumerate() {
        room.kind = Some(if index == 0 && town.square {
            SQUARE
        } else {
            STREET
        });
    }
    let mut used: Vec<usize> = (0..count)
        .map(|room| {
            builder
                .edges
                .iter()
                .filter(|edge| edge.from == room)
                .count()
        })
        .collect();
    let take = |room: usize, used: &mut Vec<usize>| {
        used[room] += 1;
        room
    };
    let ways_in = (0..ways_in)
        .map(|_| {
            (0..count)
                .find(|room| used[*room] < MAX_EXITS)
                .map(|room| take(room, &mut used))
        })
        .collect();
    let frontages = (0..anchors)
        .map(|_| {
            let open: Vec<usize> = (0..count).filter(|room| used[*room] < MAX_EXITS).collect();
            (!open.is_empty())
                .then(|| take(open[roll::one_of(open.len(), &mut builder.rng)], &mut used))
        })
        .collect();
    let table = &data::location_town().lots;
    let weights: Vec<i64> = table.iter().map(|(_, weight)| *weight).collect();
    let inside = Parameters {
        inside: Some(LOT_INSIDE.to_string()),
        ..Parameters::default()
    };
    let mut lots = Vec::new();
    for (room, used) in used.iter().enumerate() {
        for _ in *used..MAX_EXITS {
            let kind = table[roll::weighted_one_of(table.len(), &weights, &mut builder.rng)]
                .0
                .as_str();
            let footprint = inside
                .footprint(&mut builder.rng)
                .expect("a lot's band has a footprint");
            let danger = danger::in_a_place(&quiet, 0, &mut builder.rng);
            lots.push(Lot {
                room,
                kind,
                footprint,
                danger,
            });
        }
    }
    Laid {
        layout: Layout {
            footprint: (width, depth),
            rooms: builder.rooms,
            edges: builder.edges,
        },
        ways_in,
        frontages,
        lots,
    }
}

/// Whether a place is a town (`towns` row).
pub fn is_town(records: &Records, location: i64) -> bool {
    records
        .first(TOWNS, |town| int(town, "location_id") == Some(location))
        .is_some()
}

/// Whether a location is a building: a place (a footprint and no box) that
/// is neither a floor nor a town.
fn is_building(records: &Records, row: &Row) -> bool {
    let here = Some(id(row));
    interior(row)
        && box_of(row).is_none()
        && records
            .first(FLOORS, |floor| int(floor, "location_id") == here)
            .is_none()
        && !is_town(records, id(row))
}

/// The building `location` is or is a room of, if any: what stands on a
/// town's street when a doorway from the street leads to it, before and
/// after the building is laid out.
pub fn building_of(records: &Records, location: i64) -> Option<i64> {
    let row = records.find("locations", location)?;
    if is_building(records, row) {
        return Some(id(row));
    }
    box_of(row)?;
    let parent = records.find("locations", int(row, "parent_location_id")?)?;
    is_building(records, parent).then(|| id(parent))
}

/// Which side of a town's street the building `building` (its own row)
/// fronts it on: one of `open`, the sides of the street no other street of
/// the town opens onto, or any of the four when there is none, drawn on
/// the building's row (`Roll::FRONTAGE_SIDE`), so the street is told the
/// same side however often it is read, before and after the building is
/// laid out.
pub fn frontage_side(story: i64, building: i64, open: &[&'static str]) -> &'static str {
    let sides: &[&'static str] = if open.is_empty() { &WALLS } else { open };
    let mut rng = Seed {
        story: story.into(),
        sequence: building.into(),
        kind: roll::FRONTAGE_SIDE,
        ..Seed::default()
    }
    .generator();
    sides[roll::one_of(sides.len(), &mut rng)]
}

/// What a lot is called: the town, its building and how many of that
/// building the town has been dealt so far, counting this one. No model
/// names a lot.
pub fn lot_name(town: &str, kind: &str, number: usize) -> String {
    format!("{town} {kind} {number}")
}

/// "A" or "An", by the word's first letter.
fn capital_article(word: &str) -> &'static str {
    match indefinite_article(word) {
        "an" => "An",
        _ => "A",
    }
}

/// A street's or the square's teaser until it is written: its sort, the
/// town and its size. The room writer reads it.
pub fn street_teaser(kind: &str, town: &str, bounds: &Box) -> String {
    format!(
        "{} {kind} in {town}, {} by {} paces.",
        capital_article(kind),
        bounds.width,
        bounds.depth
    )
}

/// A lot's teaser: its building and the town. The room writer reads it.
pub fn lot_teaser(kind: &str, town: &str) -> String {
    format!("{} {kind} in {town}.", capital_article(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn exits(laid: &Laid, room: usize) -> usize {
        laid.layout
            .edges
            .iter()
            .filter(|edge| edge.from == room)
            .count()
    }

    fn reachable(layout: &Layout) -> Vec<usize> {
        let mut seen = vec![0];
        let mut next = 0;
        while next < seen.len() {
            let room = seen[next];
            next += 1;
            for edge in layout.edges.iter().filter(|edge| edge.from == room) {
                if !seen.contains(&edge.to) {
                    seen.push(edge.to);
                }
            }
        }
        seen.sort_unstable();
        seen
    }

    /// Every count of streets from none to sixty, with and without a
    /// square, with up to two ways in and up to eight anchors, over many
    /// towns: exactly the count, every room reachable from the first, every
    /// doorway both ways along a shared wall, every room at four doorways
    /// in all once its ways in, frontages and lots are counted and never
    /// past them, and each anchor on a room that had one to spare.
    #[test]
    fn a_town_is_laid_out_to_its_count_and_holds_every_rule() {
        for streets in 0..=60 {
            for square in [false, true] {
                for id in 1..=6 {
                    for (ways_in, anchors) in [(0, 0), (1, 3), (2, 8)] {
                        let town = Town { streets, square };
                        let laid = lay_out(&place(id * 1009), &town, ways_in, anchors);
                        let what = format!("{streets} streets, square {square}, town {id}");
                        let layout = &laid.layout;
                        let count = layout.rooms.len();
                        assert_eq!(count, room_count(&town), "{what}");
                        assert_eq!(reachable(layout), (0..count).collect::<Vec<_>>(), "{what}");
                        for edge in &layout.edges {
                            assert!(
                                layout
                                    .edges
                                    .iter()
                                    .any(|back| back.from == edge.to && back.to == edge.from),
                                "{what}"
                            );
                            assert!(layout.rooms[edge.from]
                                .bounds
                                .shares_a_wall(&layout.rooms[edge.to].bounds));
                        }
                        assert_eq!(laid.ways_in.len(), ways_in, "{what}");
                        assert_eq!(laid.frontages.len(), anchors, "{what}");
                        for room in 0..count {
                            let landed = laid.ways_in.iter().flatten().filter(|r| **r == room);
                            let fronting = laid.frontages.iter().flatten().filter(|r| **r == room);
                            let lots = laid.lots.iter().filter(|lot| lot.room == room);
                            let doorways = exits(&laid, room)
                                + landed.count()
                                + fronting.count()
                                + lots.count();
                            assert_eq!(doorways, MAX_EXITS, "{what}: room {room}");
                        }
                        assert!(laid.ways_in.iter().all(Option::is_some), "{what}");
                        for (index, room) in layout.rooms.iter().enumerate() {
                            assert_eq!(room.bounds.z, 0, "{what}");
                            assert!(room.bounds.width >= MINIMUM_SIDE, "{what}");
                            assert!(room.bounds.depth >= MINIMUM_SIDE, "{what}");
                            let sort = if index == 0 && square { SQUARE } else { STREET };
                            assert_eq!(room.kind, Some(sort), "{what}");
                            assert_eq!(room.hazard, None, "{what}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_same_town_is_laid_out_the_same_every_time() {
        let town = Town {
            streets: 9,
            square: true,
        };
        assert_eq!(
            lay_out(&place(42), &town, 1, 4),
            lay_out(&place(42), &town, 1, 4)
        );
        assert_ne!(
            lay_out(&place(42), &town, 1, 4),
            lay_out(&place(43), &town, 1, 4),
            "another town rolls another town"
        );
    }

    /// Ways in take the first room with a doorway to spare, so a town with
    /// a square is walked into at its square; anchors are drawn before the
    /// lots, and an anchor no room has a doorway for fronts nothing.
    #[test]
    fn ways_in_arrive_first_and_anchors_are_stood_before_the_lots() {
        let town = Town {
            streets: 1,
            square: true,
        };
        let laid = lay_out(&place(5), &town, 1, 2);
        assert_eq!(laid.ways_in, vec![Some(0)]);
        assert!(laid.frontages.iter().all(Option::is_some));
        // Two rooms with one doorway between them leave six; one way in and
        // two anchors take three, and three lots the rest.
        assert_eq!(laid.lots.len(), 3);
        let crowded = lay_out(&place(5), &town, 1, 9);
        assert_eq!(crowded.frontages.iter().flatten().count(), 5);
        assert_eq!(
            crowded
                .frontages
                .iter()
                .filter(|room| room.is_none())
                .count(),
            4
        );
        assert!(crowded.lots.is_empty());
    }

    #[test]
    fn every_lot_is_a_building_of_the_table_in_the_band_of_a_few_rooms() {
        let table: Vec<&str> = data::location_town()
            .lots
            .iter()
            .map(|(kind, _)| kind.as_str())
            .collect();
        let laid = lay_out(
            &place(11),
            &Town {
                streets: 40,
                square: true,
            },
            1,
            0,
        );
        assert!(laid.lots.len() > 40);
        for lot in &laid.lots {
            assert!(table.contains(&lot.kind), "{}", lot.kind);
            assert!((6..=9).contains(&lot.footprint.0));
            assert!((6..=9).contains(&lot.footprint.1));
        }
        assert!(laid.lots.iter().any(|lot| lot.kind == "house"));
    }

    #[test]
    fn the_footprint_holds_the_grid_and_a_kept_one_is_kept() {
        assert_eq!(footprint(4), (40, 40));
        assert_eq!(footprint(5), (60, 40));
        let town = Town {
            streets: 3,
            square: true,
        };
        let mut kept = place(5);
        kept.footprint = Some((50, 30));
        assert_eq!(lay_out(&kept, &town, 0, 0).layout.footprint, (50, 30));
        kept.footprint = Some((4, 4));
        assert_eq!(
            lay_out(&kept, &town, 0, 0).layout.footprint,
            (40, 40),
            "a footprint too small for the grid is sized from the count"
        );
        assert_eq!(room_count(&Town::default()), 1);
        assert_eq!(
            room_count(&Town {
                streets: 500,
                square: true
            }),
            101
        );
    }

    #[test]
    fn a_frontage_side_is_one_of_the_open_sides_and_the_same_on_every_read() {
        for building in 1..60 {
            let side = frontage_side(3, building, &["east", "south"]);
            assert!(["east", "south"].contains(&side));
            assert_eq!(side, frontage_side(3, building, &["east", "south"]));
            assert!(WALLS.contains(&frontage_side(3, building, &[])));
        }
    }

    #[test]
    fn the_words_a_writer_reads_for_a_street_and_a_lot() {
        let bounds = Box {
            x: 0,
            y: 0,
            z: 0,
            width: 22,
            depth: 19,
        };
        assert_eq!(
            street_teaser("street", "Thornwick", &bounds),
            "A street in Thornwick, 22 by 19 paces."
        );
        assert_eq!(lot_teaser("inn", "Thornwick"), "An inn in Thornwick.");
        assert_eq!(lot_name("Thornwick", "house", 2), "Thornwick house 2");
    }
}
