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
//! Every town is laid out by one reader from a plan (`TownPlan`): strips
//! with boxes and kinds, and plots along them. A town with no designed
//! plan is first given the plan its count draws (the grid above), so a
//! drawn town and a designed one are laid out the same way.
//!
//! A STRIP A DESIGNER NAMED IS ONE ROOM UNDER THAT NAME. The reader cuts
//! only a strip nobody named into stretches (`LONGEST_STRETCH`), each
//! under a placeholder the room writer replaces; a named strip is the
//! designer's room, whole, and a name is one room, so it is never cut.
//! Where the name is a room the world already holds standing on its own,
//! that room is the strip (`turn::town`): it is moved into the town's
//! plane with its words kept, rather than a second room made beside it.
//!
//! A LOT ON A NAMED STRIP IS NAMED BY ITS STREET. A designer who cuts one
//! street into several named strips gives each the street it is a stretch
//! of (`Strip::street`); a named strip with none is its own street. Its
//! lots are counted along the whole street, in the order the plan lists
//! its plots ("the third house on Low Row"), so no two lots of one street
//! share a name. A lot of a strip with neither a name nor a street, and
//! every lot of a town with no designed plan, is named by the town's count
//! of its kind, as before.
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

use crate::boxes::{Box, Spot, EAST, NORTH, SOUTH, WALLS, WEST};
use crate::danger;
use crate::data;
use crate::facts::indefinite_article;
use crate::floor;
use crate::interior::{Builder, Layout, Place, MAX_EXITS, MINIMUM_SIDE, WALKING};
use crate::parameters::Parameters;
use crate::plan::{box_of, interior};
use crate::realization::placeholder_name;
use crate::records::{id, int, string, text, Records, Row};
use crate::roll::{self, Seed};
use crate::store::{FLOORS, PLOTS, TOWNS, TOWN_STRIPS};
use crate::text::natural_key;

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
    /// Each plot of the plan, in order, as it was laid out.
    pub plots: Vec<Placed>,
    /// For each room of `layout`, the index of the strip of the plan it
    /// was laid out from.
    pub strips: Vec<usize>,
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
/// stand on its streets, from the plan its count draws (`grid_plan`).
/// `place.footprint` is kept when each side holds the grid at the smallest
/// side a room may have, and is `footprint` otherwise; `place.kind` is
/// never read.
pub fn lay_out(place: &Place, town: &Town, ways_in: usize, anchors: usize) -> Laid {
    let mut builder = Builder::new(place);
    let plan = grid_plan(place, town, &mut builder);
    read(builder, place, &plan, ways_in, anchors)
}

/// Lays a town out from a designed plan, with `ways_in` ways into it and
/// `anchors` buildings to stand on its streets: the same reader a town
/// drawn from its count is laid out by. `place.footprint` and
/// `place.kind` are never read; the plan's footprint is the town's.
pub fn lay_out_plan(place: &Place, plan: &TownPlan, ways_in: usize, anchors: usize) -> Laid {
    read(Builder::new(place), place, plan, ways_in, anchors)
}

/// The plan a town with no designed plan is laid out from: its room count
/// cut from one near-square grid (`floor::grid`) of `STREET_SIDE` paces a
/// cell, the strips in the serpentine so each shares a wall with the one
/// before, the first a square when the town has one; no plots, no strip
/// cut into stretches, `MAX_EXITS` doorways a room, and the doorways past
/// the serpentine rolled. The grid's draws are the first of the town's.
fn grid_plan(place: &Place, town: &Town, builder: &mut Builder) -> TownPlan {
    let count = room_count(town);
    let (columns, rows) = floor::grid(count);
    let (width, depth) = place
        .footprint
        .filter(|(width, depth)| *width >= columns * MINIMUM_SIDE && *depth >= rows * MINIMUM_SIDE)
        .unwrap_or_else(|| footprint(count));
    let mut boxes = builder.grid(width, depth, 0, columns, rows);
    boxes.truncate(count);
    let strips = boxes
        .into_iter()
        .enumerate()
        .map(|(index, bounds)| Strip {
            bounds,
            kind: if index == 0 && town.square {
                SQUARE
            } else {
                STREET
            },
            name: None,
            street: None,
        })
        .collect();
    TownPlan {
        footprint: (width, depth),
        strips,
        plots: Vec::new(),
        door_cap: MAX_EXITS,
        longest_stretch: None,
        drawn: true,
    }
}

/// A street, a square or any open ground of a town (`location/kind.yml`),
/// as a rectangle in the town's own plane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strip {
    pub bounds: Box,
    pub kind: &'static str,
    /// The name its designer gave it, which its one room is laid out under;
    /// none for a strip the reader cuts into stretches the room writer names.
    pub name: Option<String>,
    /// The street it is a stretch of, when its designer cut one street into
    /// several named strips ("Low Row" for "Low Row, by the fields"): the
    /// name the lots along it are counted on. None to count them on `name`.
    pub street: Option<String>,
}

impl Strip {
    /// The street the lots fronting this strip are named on: the street its
    /// designer gave it, or else its own name; none for a strip with
    /// neither, whose lots are named by the town's count of their kind.
    pub fn lot_street(&self) -> Option<&str> {
        self.street.as_deref().or(self.name.as_deref())
    }
}

/// A building's ground along a strip: the rectangle it stands on, the side
/// of the strip it stands on (the side it fronts the street on), and the
/// cell of its frontage wall its door opens from, all in the town's plane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plot {
    /// The index of the strip it fronts, in `TownPlan::strips`.
    pub strip: usize,
    /// The side of the strip it stands on (`boxes::WALLS`).
    pub side: &'static str,
    pub bounds: Box,
    /// The cell inside the plot, on its frontage wall, its door opens from.
    pub door: Spot,
    /// The anchor that stands on it, by its index among the anchors given;
    /// none for a lot.
    pub anchor: Option<usize>,
    /// The building a lot on it is dealt (`location/kind.yml`'s
    /// `buildings`); none to deal one from `location/town.yml` by weight.
    pub kind: Option<&'static str>,
}

/// What a town is laid out from: its strips and its plots, and the rules
/// the reader lays them out under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TownPlan {
    /// The town's `[width, depth]`.
    pub footprint: (i64, i64),
    /// In order; the first is where its ways in arrive, and each strip
    /// that shares a wall with the one before is joined to it first.
    pub strips: Vec<Strip>,
    pub plots: Vec<Plot>,
    /// The most doorways a room of the town is given: `MAX_EXITS` for a
    /// drawn plan, `DESIGNED_MAX_EXITS` for a designed one.
    pub door_cap: usize,
    /// The longest a stretch of a strip nobody named may run before the
    /// strip is cut; none to keep every strip whole. A named strip is never
    /// cut.
    pub longest_stretch: Option<i64>,
    /// Whether the plan was drawn from a count rather than designed: the
    /// doorways past the first join of each strip are rolled rather than
    /// every shared wall opened, and every doorway left spare is dealt a
    /// lot rather than only the plots.
    pub drawn: bool,
}

/// The longest a stretch of a designed strip runs, in paces: a strip
/// nobody named longer than this is cut into stretches end to end, each a
/// room. A named strip is one room however long it runs.
pub const LONGEST_STRETCH: i64 = 40;

/// The most doorways a stretch of a designed town is given: the doors its
/// plots open onto it as well as its ways to the stretches around it.
pub const DESIGNED_MAX_EXITS: usize = 12;

/// A plot as it was laid out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The index of the stretch it fronts, in `layout.rooms`; none when
    /// that stretch had no doorway to spare, and nothing stands on it.
    pub room: Option<usize>,
    /// The side of the stretch it fronts it on: the plot's, never rolled.
    pub side: &'static str,
    /// Its position and footprint in the town's plane.
    pub bounds: Box,
    /// The wall of the building that fronts the street: the one facing it.
    pub wall: &'static str,
    /// The door cell, in the building's own plane.
    pub door: Spot,
    /// The lot dealt onto it, by index in `Laid::lots`.
    pub lot: Option<usize>,
}

/// The wall facing `side`.
pub fn facing(side: &str) -> &'static str {
    match side {
        NORTH => SOUTH,
        SOUTH => NORTH,
        EAST => WEST,
        _ => EAST,
    }
}

/// A strip cut into stretches end to end along its longer side, none past
/// `longest`, the paces left over handed to the first ones.
fn stretches(bounds: Box, longest: Option<i64>) -> Vec<Box> {
    let along_x = bounds.width >= bounds.depth;
    let length = if along_x { bounds.width } else { bounds.depth };
    let parts = longest.map_or(1, |most| (length + most - 1).div_euclid(most.max(1)).max(1));
    let (base, extra) = (length.div_euclid(parts), length.rem_euclid(parts));
    let mut at = 0;
    (0..parts)
        .map(|part| {
            let size = base + i64::from(part < extra);
            let cut = if along_x {
                Box {
                    x: bounds.x + at,
                    width: size,
                    ..bounds
                }
            } else {
                Box {
                    y: bounds.y + at,
                    depth: size,
                    ..bounds
                }
            };
            at += size;
            cut
        })
        .collect()
}

/// The one reader: lays a plan out. Each strip is cut into stretches, each
/// a room, in order, and a named strip is one room under its name; each
/// room is joined to the one before when they share
/// a wall, then the other shared walls are rolled or opened as the plan
/// says, then any room left stranded is joined. The ways in take the first
/// rooms with a doorway to spare; each anchor stands on its plot's
/// stretch, or on a street drawn from those with one to spare; each plot
/// no anchor takes is dealt a lot; and a drawn plan deals a lot on every
/// doorway still spare.
fn read(
    mut builder: Builder,
    place: &Place,
    plan: &TownPlan,
    ways_in: usize,
    anchors: usize,
) -> Laid {
    let quiet = Parameters::default();
    let cap = plan.door_cap;
    builder.cap = cap;
    let mut strip_of = Vec::new();
    let mut rooms = Vec::new();
    for (index, strip) in plan.strips.iter().enumerate() {
        let longest = strip
            .name
            .is_none()
            .then_some(plan.longest_stretch)
            .flatten();
        for bounds in stretches(strip.bounds, longest) {
            let room = builder.create_room(place, bounds, Some(&quiet));
            if let Some(name) = &strip.name {
                builder.rooms[room].name.clone_from(name);
            }
            rooms.push(room);
            strip_of.push(index);
        }
    }
    for pair in rooms.windows(2) {
        let (one, other) = (pair[0], pair[1]);
        if builder.rooms[one]
            .bounds
            .shares_a_wall(&builder.rooms[other].bounds)
        {
            builder.connect(one, other, WALKING);
        }
    }
    if plan.drawn {
        builder.open_extra_doors(&rooms);
    } else {
        for (i, &one) in rooms.iter().enumerate() {
            for &other in &rooms[i + 1..] {
                if builder.rooms[one]
                    .bounds
                    .shares_a_wall(&builder.rooms[other].bounds)
                {
                    builder.connect(one, other, WALKING);
                }
            }
        }
    }
    builder.close_connectivity();
    for (room, strip) in builder.rooms.iter_mut().zip(&strip_of) {
        room.kind = Some(plan.strips[*strip].kind);
    }
    let count = rooms.len();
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
                .find(|room| used[*room] < cap)
                .map(|room| take(room, &mut used))
        })
        .collect();
    // Each plot fronts the stretch of its strip nearest its door.
    let fronted: Vec<Option<usize>> = plan
        .plots
        .iter()
        .map(|plot| {
            let door = Box {
                x: plot.door.x,
                y: plot.door.y,
                z: 0,
                width: 1,
                depth: 1,
            };
            (0..count)
                .filter(|room| strip_of[*room] == plot.strip)
                .min_by_key(|room| builder.rooms[*room].bounds.paces_to(&door))
        })
        .collect();
    let mut stood: Vec<Option<usize>> = vec![None; plan.plots.len()];
    let mut frontages: Vec<Option<usize>> = vec![None; anchors];
    for (index, plot) in plan.plots.iter().enumerate() {
        if let (Some(anchor), Some(room)) = (plot.anchor.filter(|a| *a < anchors), fronted[index]) {
            if frontages[anchor].is_none() && used[room] < cap {
                frontages[anchor] = Some(take(room, &mut used));
                stood[index] = Some(room);
            }
        }
    }
    let plotted: Vec<usize> = plan.plots.iter().filter_map(|plot| plot.anchor).collect();
    for (anchor, frontage) in frontages.iter_mut().enumerate() {
        if plotted.contains(&anchor) {
            continue;
        }
        let open: Vec<usize> = (0..count).filter(|room| used[*room] < cap).collect();
        *frontage = (!open.is_empty())
            .then(|| take(open[roll::one_of(open.len(), &mut builder.rng)], &mut used));
    }
    let table = &data::location_town().lots;
    let weights: Vec<i64> = table.iter().map(|(_, weight)| *weight).collect();
    let inside = Parameters {
        inside: Some(LOT_INSIDE.to_string()),
        ..Parameters::default()
    };
    let deal = |kind: Option<&'static str>, rng: &mut crate::random::Random| {
        kind.unwrap_or_else(|| {
            table[roll::weighted_one_of(table.len(), &weights, rng)]
                .0
                .as_str()
        })
    };
    let mut lots = Vec::new();
    let mut placed = Vec::new();
    for (index, plot) in plan.plots.iter().enumerate() {
        let room = stood[index].or_else(|| {
            fronted[index]
                .filter(|room| plot.anchor.is_none() && used[*room] < cap)
                .map(|room| take(room, &mut used))
        });
        let lot = (plot.anchor.is_none() && room.is_some()).then(|| {
            let kind = deal(plot.kind, &mut builder.rng);
            let danger = danger::in_a_place(&quiet, 0, &mut builder.rng);
            lots.push(Lot {
                room: room.expect("a lot stands on a stretch"),
                kind,
                footprint: (plot.bounds.width, plot.bounds.depth),
                danger,
            });
            lots.len() - 1
        });
        let wall = facing(plot.side);
        placed.push(Placed {
            room,
            side: plot.side,
            bounds: plot.bounds,
            wall,
            door: Spot {
                x: plot.door.x - plot.bounds.x,
                y: plot.door.y - plot.bounds.y,
            },
            lot,
        });
    }
    if plan.drawn {
        for (room, used) in used.iter().enumerate() {
            for _ in *used..cap {
                let kind = deal(None, &mut builder.rng);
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
    }
    Laid {
        layout: Layout {
            footprint: plan.footprint,
            rooms: builder.rooms,
            edges: builder.edges,
        },
        ways_in,
        frontages,
        lots,
        plots: placed,
        strips: strip_of,
    }
}

/// Whether a place is a town (`towns` row).
pub fn is_town(records: &Records, location: i64) -> bool {
    records
        .first(TOWNS, |town| int(town, "location_id") == Some(location))
        .is_some()
}

/// The plot a building stands on, by the building's row id, when its
/// town's designed plan gives it one (`plots.building_id`).
pub fn plot_of(records: &Records, building: i64) -> Option<&Row> {
    records.first(PLOTS, |plot| int(plot, "building_id") == Some(building))
}

/// The side a plot stands on as one of `boxes::WALLS`; none for a word that
/// is not one, which nothing then reads.
pub fn plot_side(plot: &Row) -> Option<&'static str> {
    let side = text(plot, "side")?;
    WALLS.iter().copied().find(|wall| *wall == side)
}

/// Where a building stands on its plot: the wall of it that fronts the
/// street (`facing` the plot's side) and the door cell in the building's
/// own plane; none for a building with no plot.
pub fn frontage_of(records: &Records, building: i64) -> Option<(&'static str, Spot)> {
    let plot = plot_of(records, building)?;
    let side = plot_side(plot)?;
    let at = |column: &str| int(plot, column).unwrap_or_default();
    Some((
        facing(side),
        Spot {
            x: at("door_x") - at("x"),
            y: at("door_y") - at("y"),
        },
    ))
}

/// A town's designed plan, read from its `town_strips` and `plots` rows in
/// position order, for the town row `town` and its place's `footprint`;
/// none when the town has no strip, and is laid out from its count. A plot
/// on a strip the plan does not hold, or on a side that is not a wall, is
/// left out (`rake game:doctor` names it). With no `footprint` the town is
/// as large as its strips and plots reach from its origin. `anchors` are the buildings the
/// town anchors, in the order `lay_out_plan` is given them: a plot whose
/// building is one of them is that anchor's. Beside the plan, the id of
/// each plot's row, in the plan's order.
pub fn designed_plan(
    records: &Records,
    town: &Row,
    footprint: Option<(i64, i64)>,
    anchors: &[i64],
) -> Option<(TownPlan, Vec<i64>)> {
    let town_id = Some(id(town));
    let mut strips: Vec<&Row> =
        records.select(TOWN_STRIPS, |strip| int(strip, "town_id") == town_id);
    if strips.is_empty() {
        return None;
    }
    strips.sort_by_key(|strip| int(strip, "position"));
    let bounds = |row: &Row| Box {
        x: int(row, "x").unwrap_or_default(),
        y: int(row, "y").unwrap_or_default(),
        z: 0,
        width: int(row, "width").unwrap_or_default(),
        depth: int(row, "depth").unwrap_or_default(),
    };
    let kinds = crate::kind::kinds();
    let strip_kind = |row: &Row| -> &'static str {
        let word = string(row, "kind");
        kinds
            .iter()
            .find(|kind| kind.as_str() == word)
            .map_or(STREET, String::as_str)
    };
    let mut plots: Vec<&Row> = records.select(PLOTS, |plot| int(plot, "town_id") == town_id);
    plots.sort_by_key(|plot| int(plot, "position"));
    let buildings = crate::kind::buildings();
    // A plot naming a building the town does not anchor is left out rather
    // than dealt a lot: its ground is that building's, wherever it stands.
    let (plots, ids): (Vec<Plot>, Vec<i64>) = plots
        .into_iter()
        .filter_map(|plot| {
            let strip = strips
                .iter()
                .position(|strip| int(strip, "position") == int(plot, "strip"))?;
            let anchor = match int(plot, "building_id") {
                Some(building) => Some(anchors.iter().position(|anchor| *anchor == building)?),
                None => None,
            };
            let placed = Plot {
                strip,
                side: plot_side(plot)?,
                bounds: bounds(plot),
                door: Spot {
                    x: int(plot, "door_x").unwrap_or_default(),
                    y: int(plot, "door_y").unwrap_or_default(),
                },
                anchor,
                kind: text(plot, "kind")
                    .and_then(|kind| buildings.iter().copied().find(|word| *word == kind)),
            };
            Some((placed, id(plot)))
        })
        .unzip();
    let extent = strips
        .iter()
        .map(|strip| bounds(strip))
        .chain(plots.iter().map(|plot| plot.bounds))
        .fold((0, 0), |(width, depth), strip| {
            (
                width.max(strip.x + strip.width),
                depth.max(strip.y + strip.depth),
            )
        });
    let plan = TownPlan {
        footprint: footprint.unwrap_or(extent),
        strips: strips
            .iter()
            .map(|row| Strip {
                bounds: bounds(row),
                kind: strip_kind(row),
                name: strip_name(row),
                street: strip_street(row),
            })
            .collect(),
        plots,
        door_cap: DESIGNED_MAX_EXITS,
        longest_stretch: Some(LONGEST_STRETCH),
        drawn: false,
    };
    Some((plan, ids))
}

/// The name a strip's row gives it (`town_strips.name`); none when it is
/// blank or the database's table has no such column.
pub fn strip_name(row: &Row) -> Option<String> {
    present(row, "name")
}

/// The street a strip's row says it is a stretch of
/// (`town_strips.street`); none when it is blank or the database's table
/// has no such column.
pub fn strip_street(row: &Row) -> Option<String> {
    present(row, "street")
}

/// A text column of `row`, trimmed; none when it is blank or absent.
fn present(row: &Row, column: &str) -> Option<String> {
    text(row, column)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Whether a location is a building: a place (a footprint and no box) that
/// is neither a floor nor a town.
pub(crate) fn is_building(records: &Records, row: &Row) -> bool {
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

/// What a lot past [`lot_names`]' table is called: the town, its building
/// and how many of that building the town has been dealt so far, counting
/// this one. Every lot was named so before the table. No model names a lot.
pub fn lot_name(town: &str, kind: &str, number: usize) -> String {
    format!("{town} {kind} {number}")
}

/// The ordinal words a closed name is counted in, "first" to
/// "twenty-fifth": enough for every street on one side of a town of
/// `MOST_STREETS`.
const ORDINALS: [&str; 25] = [
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
    "twentieth",
    "twenty-first",
    "twenty-second",
    "twenty-third",
    "twenty-fourth",
    "twenty-fifth",
];

/// How far a lot's name counts: "the first {kind}" to "the twelfth {kind}".
const LOT_ORDINALS: usize = 12;

/// The names a lot of `kind` may be given, in the order they are tried: "the
/// {kind}" first when the town is dealt one lot of that kind, then "the
/// first {kind}" to "the twelfth {kind}" from the `from`th (counting from
/// zero). No model names a lot.
pub fn lot_names(kind: &str, alone: bool, from: usize) -> Vec<String> {
    let only = alone.then(|| format!("the {kind}"));
    only.into_iter()
        .chain(
            ORDINALS[..LOT_ORDINALS]
                .iter()
                .skip(from)
                .map(|ordinal| format!("the {ordinal} {kind}")),
        )
        .collect()
}

/// How far a lot's name counts along one street: "the first {kind} on
/// {street}" to "the ninety-ninth". A drawn street is one of several rooms
/// cut along it, each with `DESIGNED_MAX_EXITS` doorways, so a long row of
/// cottages passes the town's own table of twelve.
const STREET_ORDINALS: usize = 99;

/// The ordinal word for `number`, "first" to "ninety-ninth"; none for
/// nought or past `STREET_ORDINALS`.
pub fn ordinal(number: usize) -> Option<String> {
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    match number {
        1..=25 => Some(ORDINALS[number - 1].to_string()),
        26..=STREET_ORDINALS => {
            let tens = TENS[number / 10 - 2];
            Some(match number % 10 {
                0 => format!("{}ieth", &tens[..tens.len() - 1]),
                unit => format!("{tens}-{}", ORDINALS[unit - 1]),
            })
        }
        _ => None,
    }
}

/// The names a lot of `kind` fronting the street `street` of a designed
/// plan may be given, in the order they are tried: "the {kind} on
/// {street}" first when the street has one lot of that kind, then "the
/// first {kind} on {street}" to "the ninety-ninth" from the `from`th
/// (counting from zero). The count is the street's, across every strip
/// that is a stretch of it, so a lot is told apart from every other on its
/// street by its name alone. No model names a lot.
pub fn street_lot_names(kind: &str, street: &str, alone: bool, from: usize) -> Vec<String> {
    let only = alone.then(|| format!("the {kind} on {street}"));
    only.into_iter()
        .chain(
            (from + 1..=STREET_ORDINALS)
                .filter_map(ordinal)
                .map(|ordinal| format!("the {ordinal} {kind} on {street}")),
        )
        .collect()
}

/// Whether `name` is one the town `town` deals a lot of `kind` under: one of
/// [`lot_names`], one of [`street_lot_names`] on any street, or the shape
/// lots were dealt under before them ([`lot_name`]).
fn dealt_name(town: &str, kind: &str, name: &str) -> bool {
    let key = natural_key(name);
    if lot_names(kind, true, 0)
        .iter()
        .any(|dealt| natural_key(dealt) == key)
    {
        return true;
    }
    let on_a_street = |words: String| {
        key.strip_prefix(&format!("{} ", natural_key(&words)))
            .is_some_and(|street| !street.trim().is_empty())
    };
    if on_a_street(format!("the {kind} on"))
        || (1..=STREET_ORDINALS)
            .filter_map(ordinal)
            .any(|ordinal| on_a_street(format!("the {ordinal} {kind} on")))
    {
        return true;
    }
    let prefix = format!("{} ", natural_key(&format!("{town} {kind}")));
    key.strip_prefix(&prefix)
        .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
}

/// The building a lot is, when `row` is one: a building of a town, of a
/// kind its lots are dealt, with the teaser a lot is dealt
/// ([`lot_teaser`]) and still under the name it was dealt. A building the
/// world seeds is never one, whatever it is called.
pub fn lot_kind<'r>(records: &Records, row: &'r Row) -> Option<&'r str> {
    let kind = text(row, "kind")?;
    let town = records.find("locations", int(row, "parent_location_id")?)?;
    let dealt = data::location_town()
        .lots
        .iter()
        .any(|(building, _)| building == kind);
    let town_name = string(town, "name");
    (dealt
        && is_town(records, id(town))
        && box_of(row).is_none()
        && string(row, "teaser") == lot_teaser(kind, town_name)
        && dealt_name(town_name, kind, string(row, "name")))
    .then_some(kind)
}

/// The sort of a street or the square of a town that nobody has named yet:
/// it still has the placeholder its town was laid out with.
pub fn unnamed_street<'r>(records: &Records, row: &'r Row) -> Option<&'r str> {
    box_of(row)?;
    let town = records.find("locations", int(row, "parent_location_id")?)?;
    (is_town(records, id(town)) && placeholder_name(town, string(row, "name")))
        .then(|| text(row, "kind").unwrap_or(STREET))
}

/// "a" or "an" and the word: how a lot, or a street nobody has named, is
/// introduced to a model.
pub fn by_kind(kind: &str) -> String {
    format!("{} {kind}", indefinite_article(kind))
}

/// How a way out of `here` to `to` is named to a model that narrates
/// `here`: a lot by its kind ("a workshop"); a street nobody has named by
/// its kind and the side of `here` it opens off ("a street to the south");
/// anything else by its name.
pub fn way_out_name(records: &Records, here: &Row, to: &Row) -> String {
    if let Some(kind) = lot_kind(records, to) {
        return by_kind(kind);
    }
    let wall = box_of(here)
        .zip(box_of(to))
        .filter(|_| int(here, "parent_location_id") == int(to, "parent_location_id"))
        .and_then(|(here, there)| here.wall_towards(&there));
    match (unnamed_street(records, to), wall) {
        (Some(kind), Some(wall)) => format!("{} to the {wall}", by_kind(kind)),
        _ => string(to, "name").to_string(),
    }
}

/// The side of its town a street or square lies on: its centre against the
/// town's, the larger offset deciding, north or south on a tie.
pub fn direction(street: &Box, town: (i64, i64)) -> &'static str {
    let across = 2 * street.x + street.width - town.0;
    let down = 2 * street.y + street.depth - town.1;
    if down.abs() >= across.abs() {
        if down < 0 {
            NORTH
        } else {
            SOUTH
        }
    } else if across > 0 {
        EAST
    } else {
        WEST
    }
}

/// The names a street or square nobody managed to name may be given, in
/// the order they are tried: a closed list, by its sort and, for a street,
/// the side of the town it lies on (`direction`).
pub fn fallback_names(kind: &str, side: &str) -> Vec<String> {
    if kind == SQUARE {
        return ["the square", "the town square", "the open square"]
            .map(str::to_string)
            .to_vec();
    }
    ["street", "lane", "row", "way", "alley", "walk"]
        .iter()
        .map(|sort| format!("the {side} {sort}"))
        .chain(
            ORDINALS[1..]
                .iter()
                .map(|ordinal| format!("the {ordinal} {side} street")),
        )
        .collect()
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

/// Where a stretch of a designed street lies on its street, and how that
/// street runs, said to a model that narrates the stretch: "It is the west
/// end of Shrine Lane, which runs west from the square to the shrine
/// yard." Every word is read from the town's `town_strips` rows: the strip
/// whose box is the room's, the strips that name the same `street`, and
/// the strips that share a wall with that street's two ends. None for a
/// room that is no strip of a designed plan, or a strip that names no
/// street.
pub fn street_sentence(records: &Records, room: &Row) -> Option<String> {
    let here = box_of(room)?;
    let place = int(room, "parent_location_id")?;
    let town = records.first(TOWNS, |town| int(town, "location_id") == Some(place))?;
    let mut strips: Vec<(&Row, Box)> = records
        .select(TOWN_STRIPS, |strip| int(strip, "town_id") == Some(id(town)))
        .into_iter()
        .map(|row| {
            let at = |column: &str| int(row, column).unwrap_or_default();
            (
                row,
                Box {
                    x: at("x"),
                    y: at("y"),
                    z: here.z,
                    width: at("width"),
                    depth: at("depth"),
                },
            )
        })
        .collect();
    strips.sort_by_key(|(row, _)| int(row, "position"));
    let (strip, _) = strips.iter().find(|(_, bounds)| *bounds == here)?;
    let street = strip_street(strip)?;
    let on_street = |row: &Row| strip_street(row).as_deref() == Some(street.as_str());
    let mut stretches: Vec<&(&Row, Box)> =
        strips.iter().filter(|(row, _)| on_street(row)).collect();
    let (west, north, east, south) = stretches.iter().fold(
        (i64::MAX, i64::MAX, i64::MIN, i64::MIN),
        |(w, n, e, s), (_, b)| {
            (
                w.min(b.x),
                n.min(b.y),
                e.max(b.x + b.width),
                s.max(b.y + b.depth),
            )
        },
    );
    let across = east - west >= south - north;
    let (low, high) = if across { (WEST, EAST) } else { (NORTH, SOUTH) };
    stretches.sort_by_key(|(_, b)| if across { b.x } else { b.y });
    let count = stretches.len();
    let index = stretches
        .iter()
        .position(|(_, bounds)| *bounds == here)
        .expect("the room's own strip");
    let place_on = match (index, count) {
        (_, 1) => format!("all of {street}"),
        (0, _) => format!("the {low} end of {street}"),
        (i, n) if i + 1 == n => format!("the {high} end of {street}"),
        (_, 3) => format!("the middle of {street}"),
        (i, _) => format!(
            "the {} stretch from the {low} along {street}",
            ordinal(i + 1).expect("a street of under a hundred stretches")
        ),
    };
    // What meets the street at one end: each other strip sharing a wall
    // with its end stretch on that side, by the street it is a stretch of
    // or else its own name, with the earliest position it is met at.
    let joined = |end: &(&Row, Box), side: &str| -> Vec<(i64, String)> {
        let mut met: Vec<(i64, String)> = Vec::new();
        for (row, bounds) in &strips {
            if on_street(row) || end.1.wall_towards(bounds) != Some(side) {
                continue;
            }
            let name = strip_street(row)
                .or_else(|| strip_name(row))
                .unwrap_or_else(|| by_kind(string(row, "kind")));
            let position = int(row, "position").unwrap_or_default();
            if !met.iter().any(|(_, known)| *known == name) {
                met.push((position, name));
            }
        }
        met
    };
    let low_end = joined(stretches[0], low);
    let high_end = joined(stretches[count - 1], high);
    let names = |met: &[(i64, String)]| {
        met.iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join(" and ")
    };
    let first = |met: &[(i64, String)]| met.iter().map(|(position, _)| *position).min();
    // The street runs from the end met nearest the town's way in.
    let runs = match (first(&low_end), first(&high_end)) {
        (None, None) => format!("{low} to {high}"),
        (Some(_), None) => format!("{high} from {}", names(&low_end)),
        (None, Some(_)) => format!("{low} from {}", names(&high_end)),
        (Some(a), Some(b)) if b < a => {
            format!("{low} from {} to {}", names(&high_end), names(&low_end))
        }
        _ => format!("{high} from {} to {}", names(&low_end), names(&high_end)),
    };
    Some(format!("It is {place_on}, which runs {runs}."))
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
        assert_eq!(by_kind("inn"), "an inn");
        assert_eq!(by_kind("workshop"), "a workshop");
    }

    /// A lot is "the {kind}" when it is the only one, then "the first
    /// {kind}" to "the twelfth {kind}"; the shape lots were dealt under
    /// before is still read as a lot's.
    #[test]
    fn a_lot_is_named_from_the_closed_table() {
        let alone = lot_names("shop", true, 0);
        assert_eq!(
            alone[..3],
            ["the shop", "the first shop", "the second shop"]
        );
        assert_eq!(alone.len(), 13);
        assert_eq!(alone.last().unwrap(), "the twelfth shop");
        let several = lot_names("house", false, 2);
        assert_eq!(several[0], "the third house");
        assert_eq!(several.len(), 10);
        assert!(dealt_name("Thornwick", "house", "The third house"));
        assert!(dealt_name("Thornwick", "house", "Thornwick house 14"));
        assert!(!dealt_name("Thornwick", "house", "the long house"));
        assert!(!dealt_name("Thornwick", "house", "the first shop"));
    }

    /// The ordinal words run "first" to "ninety-ninth" and stop there, and
    /// agree with the closed table where it runs.
    #[test]
    fn ordinals_run_to_the_ninety_ninth() {
        for (at, word) in ORDINALS.iter().enumerate() {
            assert_eq!(ordinal(at + 1).as_deref(), Some(*word));
        }
        assert_eq!(ordinal(26).as_deref(), Some("twenty-sixth"));
        assert_eq!(ordinal(30).as_deref(), Some("thirtieth"));
        assert_eq!(ordinal(42).as_deref(), Some("forty-second"));
        assert_eq!(ordinal(50).as_deref(), Some("fiftieth"));
        assert_eq!(ordinal(99).as_deref(), Some("ninety-ninth"));
        assert_eq!(ordinal(0), None);
        assert_eq!(ordinal(100), None);
    }

    /// A lot of a designed plan is named on its street: "the {kind} on
    /// {street}" when it is the only one, then "the first {kind} on
    /// {street}" on; every such name, on any street, is still read as a
    /// lot's, and the shape the town's own table deals is not mistaken for
    /// another kind's.
    #[test]
    fn a_lot_is_named_on_its_street() {
        let alone = street_lot_names("shop", "the square", true, 0);
        assert_eq!(
            alone[..3],
            [
                "the shop on the square",
                "the first shop on the square",
                "the second shop on the square"
            ]
        );
        assert_eq!(alone.len(), 1 + STREET_ORDINALS);
        assert_eq!(alone.last().unwrap(), "the ninety-ninth shop on the square");
        let several = street_lot_names("house", "Low Row", false, 32);
        assert_eq!(several[0], "the thirty-third house on Low Row");
        assert!(dealt_name(
            "Pitmouth",
            "house",
            "the thirty-third house on Low Row"
        ));
        assert!(dealt_name("Pitmouth", "shop", "The shop on the square"));
        assert!(!dealt_name(
            "Pitmouth",
            "shop",
            "the first house on Low Row"
        ));
        assert!(!dealt_name("Pitmouth", "house", "the house on"));
        assert!(!dealt_name(
            "Pitmouth",
            "house",
            "the hundredth house on Low Row"
        ));
    }

    /// A street's closed names run by its side of the town, six sorts then
    /// "the second {side} street" to "the twenty-fifth"; the square's are
    /// three. None has a digit, and each is "the" and 2 to 4 words.
    #[test]
    fn a_street_nobody_named_has_a_closed_list_by_its_side() {
        let names = fallback_names(STREET, "north");
        assert_eq!(
            names[..8],
            [
                "the north street",
                "the north lane",
                "the north row",
                "the north way",
                "the north alley",
                "the north walk",
                "the second north street",
                "the third north street"
            ]
        );
        assert_eq!(names.last().unwrap(), "the twenty-fifth north street");
        assert_eq!(names.len(), 6 + 24);
        assert_eq!(
            fallback_names(SQUARE, "east"),
            ["the square", "the town square", "the open square"]
        );
        for name in names.iter().chain(&fallback_names(SQUARE, "west")) {
            let words = name.split(' ').count();
            assert!(
                name.starts_with("the ") && (2..=4).contains(&words),
                "{name}"
            );
            assert!(!name.contains(|c: char| c.is_ascii_digit()), "{name}");
        }
    }

    /// The larger offset of a street's centre from the town's decides its
    /// side, and north or south wins a tie.
    #[test]
    fn a_street_lies_on_the_side_its_centre_is_furthest_towards() {
        let street = |x, y| Box {
            x,
            y,
            z: 0,
            width: 10,
            depth: 10,
        };
        assert_eq!(direction(&street(15, 0), (40, 40)), NORTH);
        assert_eq!(direction(&street(15, 30), (40, 40)), SOUTH);
        assert_eq!(direction(&street(30, 15), (40, 40)), EAST);
        assert_eq!(direction(&street(0, 15), (40, 40)), WEST);
        assert_eq!(direction(&street(30, 30), (40, 40)), SOUTH);
        assert_eq!(direction(&street(0, 0), (40, 40)), NORTH);
    }

    fn strip(x: i64, y: i64, width: i64, depth: i64, kind: &'static str) -> Strip {
        Strip {
            bounds: Box {
                x,
                y,
                z: 0,
                width,
                depth,
            },
            kind,
            name: None,
            street: None,
        }
    }

    /// A row of plots `width` paces wide on the north side of a street
    /// running along y 10, from x `from`, one for each kind given.
    fn row(street: usize, from: i64, width: i64, kinds: &[Option<&'static str>]) -> Vec<Plot> {
        kinds
            .iter()
            .enumerate()
            .map(|(at, kind)| {
                let x = from + at as i64 * width;
                Plot {
                    strip: street,
                    side: NORTH,
                    bounds: Box {
                        x,
                        y: 2,
                        z: 0,
                        width,
                        depth: 8,
                    },
                    door: Spot {
                        x: x + width / 2,
                        y: 9,
                    },
                    anchor: None,
                    kind: *kind,
                }
            })
            .collect()
    }

    /// A designed plan: a square to the west, a row 100 paces long east of
    /// it, and a lane south off the row's east end.
    fn designed(plots: Vec<Plot>) -> TownPlan {
        TownPlan {
            footprint: (130, 56),
            strips: vec![
                strip(0, 0, 30, 30, SQUARE),
                strip(30, 10, 100, 6, STREET),
                strip(124, 16, 6, 40, STREET),
            ],
            plots,
            door_cap: DESIGNED_MAX_EXITS,
            longest_stretch: Some(LONGEST_STRETCH),
            drawn: false,
        }
    }

    /// A strip longer than `LONGEST_STRETCH` is cut end to end into
    /// stretches none longer, each a room of the strip's kind, and every
    /// two rooms that share a wall are joined both ways at the distance
    /// their centres are apart.
    #[test]
    fn a_long_strip_is_cut_into_stretches_joined_by_their_shared_walls() {
        let laid = lay_out_plan(&place(5), &designed(Vec::new()), 0, 0);
        let rooms = &laid.layout.rooms;
        let bounds: Vec<(i64, i64, i64, i64)> = rooms
            .iter()
            .map(|room| {
                (
                    room.bounds.x,
                    room.bounds.y,
                    room.bounds.width,
                    room.bounds.depth,
                )
            })
            .collect();
        assert_eq!(
            bounds,
            vec![
                (0, 0, 30, 30),
                (30, 10, 34, 6),
                (64, 10, 33, 6),
                (97, 10, 33, 6),
                (124, 16, 6, 40),
            ]
        );
        let kinds: Vec<_> = rooms.iter().map(|room| room.kind).collect();
        assert_eq!(
            kinds,
            vec![
                Some(SQUARE),
                Some(STREET),
                Some(STREET),
                Some(STREET),
                Some(STREET)
            ]
        );
        let mut joined: Vec<(usize, usize)> = laid
            .layout
            .edges
            .iter()
            .map(|edge| (edge.from, edge.to))
            .filter(|(from, to)| from < to)
            .collect();
        joined.sort_unstable();
        assert_eq!(joined, vec![(0, 1), (1, 2), (2, 3), (3, 4)]);
        for edge in &laid.layout.edges {
            let (from, to) = (&rooms[edge.from].bounds, &rooms[edge.to].bounds);
            assert!(from.shares_a_wall(to));
            assert_eq!(
                edge.distance,
                crate::interior::distance_for(from.paces_to(to))
            );
            assert!(laid
                .layout
                .edges
                .iter()
                .any(|back| back.from == edge.to && back.to == edge.from));
        }
        assert!(
            laid.lots.is_empty(),
            "a designed plan with no plots deals no lots"
        );
    }

    /// A strip its designer named is one room under that name, however long
    /// it runs, and joined as any other; a strip nobody named beside it is
    /// still cut, under placeholders.
    #[test]
    fn a_named_strip_is_one_room_under_its_name() {
        let mut plan = designed(Vec::new());
        plan.strips[0].name = Some("the square".to_string());
        plan.strips[1].name = Some("the long row".to_string());
        let laid = lay_out_plan(&place(5), &plan, 0, 0);
        let rooms: Vec<(&str, i64)> = laid
            .layout
            .rooms
            .iter()
            .map(|room| (room.name.as_str(), room.bounds.width))
            .collect();
        assert_eq!(
            rooms,
            vec![
                ("the square", 30),
                ("the long row", 100),
                ("Thornwick room 3", 6)
            ]
        );
        let mut joined: Vec<(usize, usize)> = laid
            .layout
            .edges
            .iter()
            .map(|edge| (edge.from, edge.to))
            .filter(|(from, to)| from < to)
            .collect();
        joined.sort_unstable();
        assert_eq!(joined, vec![(0, 1), (1, 2)]);
    }

    /// A designed stretch holds more than `MAX_EXITS` doorways, up to
    /// `DESIGNED_MAX_EXITS`, and a plot past the cap stands nothing.
    #[test]
    fn a_designed_stretch_holds_doors_to_its_own_cap() {
        let plots = row(1, 30, 3, &[Some("house"); 11]);
        let laid = lay_out_plan(&place(5), &designed(plots), 0, 0);
        let first = 1;
        let doorways = exits(&laid, first) + laid.lots.iter().filter(|l| l.room == first).count();
        assert!(doorways > MAX_EXITS);
        assert_eq!(doorways, DESIGNED_MAX_EXITS);
        assert_eq!(exits(&laid, first), 2, "the square and the next stretch");
        assert_eq!(laid.lots.len(), DESIGNED_MAX_EXITS - 2);
        let stood = laid.plots.iter().filter(|plot| plot.room.is_some()).count();
        assert_eq!(stood, DESIGNED_MAX_EXITS - 2);
        assert!(laid.plots[10..]
            .iter()
            .all(|plot| plot.room.is_none() && plot.lot.is_none()));
    }

    /// A plot gives the side its building fronts the street on, with no
    /// roll, the stretch it fronts (the one nearest its door), its ground
    /// and its door cell in the building's own plane; an anchor on a plot
    /// stands there in every town, and an anchor with none is drawn.
    #[test]
    fn a_plot_gives_its_frontage_and_its_anchor_stands_on_it() {
        let mut plots = row(1, 70, 8, &[None, Some("smithy")]);
        plots[0].anchor = Some(1);
        plots[1].side = SOUTH;
        plots[1].bounds.y = 16;
        plots[1].door.y = 16;
        for id in 1..=8 {
            let laid = lay_out_plan(&place(id), &designed(plots.clone()), 1, 2);
            assert_eq!(laid.ways_in, vec![Some(0)], "the square takes the way in");
            assert_eq!(laid.frontages[1], Some(2), "the anchor stands on its plot");
            assert!(
                laid.frontages[0].is_some(),
                "an anchor with no plot is drawn"
            );
            let anchored = &laid.plots[0];
            assert_eq!(anchored.room, Some(2));
            assert_eq!(anchored.side, NORTH);
            assert_eq!(anchored.wall, SOUTH);
            assert_eq!(anchored.lot, None);
            assert_eq!(anchored.door, Spot { x: 4, y: 7 });
            let lot = &laid.plots[1];
            assert_eq!((lot.room, lot.side, lot.wall), (Some(2), SOUTH, NORTH));
            assert_eq!(lot.bounds, plots[1].bounds);
            assert_eq!(lot.door, Spot { x: 4, y: 0 });
        }
    }

    /// A plot with a kind is dealt a lot of that kind on its own ground; one
    /// with none is dealt a building of `location/town.yml`.
    #[test]
    fn a_kinded_plot_is_dealt_as_its_lot() {
        let plots = row(1, 30, 7, &[Some("smithy"), None, Some("temple")]);
        let laid = lay_out_plan(&place(5), &designed(plots), 0, 0);
        assert_eq!(laid.lots.len(), 3);
        assert_eq!(laid.lots[0].kind, "smithy");
        assert_eq!(laid.lots[2].kind, "temple");
        let table = &data::location_town().lots;
        assert!(table.iter().any(|(kind, _)| kind == laid.lots[1].kind));
        for (index, lot) in laid.lots.iter().enumerate() {
            assert_eq!(lot.footprint, (7, 8));
            assert_eq!(lot.room, 1);
            assert_eq!(laid.plots[index].lot, Some(index));
        }
    }

    /// A building's inside, turned to its frontage, puts its entry against
    /// the wall that faces the street at the end nearer the door, keeps
    /// every doorway and its distance, and opens the way in on the door
    /// cell when the entry's stretch of wall holds it.
    #[test]
    fn the_entry_stands_on_the_frontage_wall_and_the_way_in_on_the_door() {
        for id in 1..=40 {
            let building = Place {
                footprint: Some((14, 12)),
                ..place(id)
            };
            let drawn = crate::interior::lay_out(&building, Some(0), None);
            for (wall, door) in [
                (NORTH, Spot { x: 1, y: 0 }),
                (SOUTH, Spot { x: 12, y: 11 }),
                (EAST, Spot { x: 13, y: 10 }),
                (WEST, Spot { x: 0, y: 2 }),
            ] {
                let mut layout = drawn.clone();
                let opened = crate::interior::face(&mut layout, wall, door);
                let entry = layout.rooms[0].bounds;
                let touches = match wall {
                    NORTH => entry.y == 0,
                    SOUTH => entry.y + entry.depth == 12,
                    EAST => entry.x + entry.width == 14,
                    _ => entry.x == 0,
                };
                assert!(touches, "town {id}: the entry stands on the {wall} wall");
                assert!(
                    entry.contains(opened),
                    "town {id}: the way in is the entry's"
                );
                let on_wall = match wall {
                    NORTH => opened.y == 0,
                    SOUTH => opened.y == 11,
                    EAST => opened.x == 13,
                    _ => opened.x == 0,
                };
                assert!(on_wall, "town {id}: the way in is on the {wall} wall");
                if entry.contains(door) {
                    assert_eq!(opened, door);
                }
                assert_eq!(layout.edges, drawn.edges);
                for edge in &layout.edges {
                    let (from, to) = (
                        &layout.rooms[edge.from].bounds,
                        &layout.rooms[edge.to].bounds,
                    );
                    assert!(from.shares_a_wall(to) || from.shares_ground(to));
                    assert_eq!(
                        edge.distance,
                        crate::interior::distance_for(from.paces_to(to))
                    );
                }
            }
        }
    }
}
