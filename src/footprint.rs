//! How much floor a thing or a person takes up, where it stands as a whole,
//! what the game's doctor reports about one that does not fit, and the
//! spots a room laid out before footprints never gave its own things.
//!
//! A FOOTPRINT is a width (west to east) and a depth (north to south) in
//! paces. A person takes one pace by one. A thing takes what its world file
//! set on it (`items.footprint_width`, `items.footprint_depth`, both or
//! neither), or else what `data/item/kits.yml`'s closed `footprints` table
//! gives its piece, read off its kit row (`kind/piece`) or, for a thing a
//! world file wrote by hand, its name; anything else takes one pace by one.
//! A footprint is never rotated.
//!
//! WHERE IT STANDS. A placed row's `x` and `y` are the north-west cell of
//! its footprint, so a one-by-one thing stands exactly where its spot says,
//! as it always has. The rectangle it covers is [`Rect`].
//!
//! WHAT STANDS IN A ROOM, for placing one more there ([`taken`]): the
//! world's own things lying loose on its floor (no game's copy, nothing held
//! and nothing on or in a piece) and every person standing in it but the
//! protagonist, whose spot is never kept, each where its row says; and the
//! cells kept clear of every placement ([`kept_clear`]), which are not
//! standing on anything and which `spot::fit` gives up last.
//!
//! WHAT IS KEPT CLEAR. A door and a recorded landing are where somebody
//! walks, so nothing is set down on one while a spot clear of them fits. A
//! landing is the cell a way out's `landing_x`, `landing_y` record, when it is
//! floor of this room. A door is a cell of this room beside the doorway of a
//! way out: in a room that stands alone the cell
//! of its way's door ([`crate::layout::doors_of`], the recorded one where the
//! row keeps it), and between two rooms of one
//! place on one storey every cell of the doorway's run along the shared wall
//! ([`Region::door`]), since nothing records where along a run the opening
//! is. A thing that has no place clear of them and of everything that stands
//! is placed on them rather than on another thing.
//!
//! A WALL PIECE. A thing whose piece `data/item/kits.yml` lists in
//! `wall_pieces` ([`against_a_wall`]) is drawn by `spot::fit_on_a_wall` against
//! any wall of its room, and where no wall cell is clear the ordinary roll
//! stands.
//!
//! THE BACKFILL ([`backfill`]) gives a spot to every world thing loose on a
//! laid-out room's floor and every person in it that has none, by
//! footprint, things first and then people, each in id order and each clear
//! of everything placed before it, as `Placement` would have placed it in
//! the world ([`crate::spot::fit`]). A game's own copy of such a thing that
//! has no spot either takes the spot its world row now has, since a copy
//! stands where the thing it copies stands until the game moves it. Nothing
//! that already has a spot is moved. No die is thrown but placement's own,
//! and no model is asked.
//!
//! THE DOCTOR ([`findings`]) reports, as warnings with a manual remedy, a
//! footprint that reaches past its room's floor, among the world's own rows
//! and among each game's own copies, and two of the world's own footprints
//! that overlap. Overlap is the world's alone because placement by footprint
//! is the world's: a game sets a thing down where the single-cell roll puts
//! it (`Placement.in_a_game`), and a stamp dropped on a book lies on it.
//! No model is told a footprint or a rectangle.

use crate::boxes::Spot;
use crate::noticed::Finding;
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::region::Region;

/// The doctor's code for a footprint that reaches past its room's floor.
pub const OUT_OF_BOUNDS: &str = "footprint_out_of_bounds";

/// The doctor's code for a window that stands off every outside wall of its room.
pub const WINDOW_OFF_AN_OUTSIDE_WALL: &str = "window_off_an_outside_wall";

/// The doctor's code for two footprints that overlap.
pub const OVERLAP: &str = "footprints_overlap";

/// A width and a depth in paces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footprint {
    pub width: i64,
    pub depth: i64,
}

/// One pace by one: a person, and anything the table does not name.
pub const ONE: Footprint = Footprint { width: 1, depth: 1 };

/// What a person takes up.
pub const PERSON: Footprint = ONE;

/// The floor a footprint covers, standing at a spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub depth: i64,
}

impl Rect {
    pub fn at(spot: Spot, footprint: Footprint) -> Self {
        Rect {
            x: spot.x,
            y: spot.y,
            width: footprint.width,
            depth: footprint.depth,
        }
    }

    pub fn spot(&self) -> Spot {
        Spot {
            x: self.x,
            y: self.y,
        }
    }

    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.depth
            && other.y < self.y + self.depth
    }

    /// Every cell it covers, north to south and west to east within a row.
    pub fn cells(&self) -> impl Iterator<Item = Spot> + '_ {
        (self.y..self.y + self.depth)
            .flat_map(move |y| (self.x..self.x + self.width).map(move |x| Spot { x, y }))
    }

    /// Whether a cell it covers stands against one of `walls`.
    pub fn against_any(&self, walls: &[crate::region::Boundary]) -> bool {
        self.cells()
            .any(|cell| walls.iter().any(|wall| Region::against(wall, cell)))
    }

    /// Whether every cell it covers is floor of the room.
    pub fn inside(&self, room: &Region) -> bool {
        self.cells().all(|cell| room.contains(cell))
    }
}

/// What `data/item/kits.yml`'s table gives a piece of this name.
pub fn of_name(name: &str) -> Footprint {
    crate::data::kits()
        .footprints
        .iter()
        .find(|(piece, _)| piece == name)
        .map_or(ONE, |(_, (width, depth))| Footprint {
            width: *width,
            depth: *depth,
        })
}

/// What a thing takes up: its own footprint where its world file set one,
/// else its kit piece's, else its name's, else one pace by one.
pub fn of_item(item: &Row) -> Footprint {
    if let (Some(width), Some(depth)) = (int(item, "footprint_width"), int(item, "footprint_depth"))
    {
        if width >= 1 && depth >= 1 {
            return Footprint { width, depth };
        }
    }
    of_name(piece_of(item))
}

/// The piece a thing is: its kit row's (`kind/piece`), else its name.
fn piece_of(item: &Row) -> &str {
    text(item, "kit_key")
        .and_then(|key| match key.split('/').collect::<Vec<_>>()[..] {
            [_, piece] => Some(piece),
            _ => None,
        })
        .unwrap_or_else(|| string(item, "name"))
}

/// Whether a thing is a window: a piece or a name `data/item/kits.yml`
/// lists as one.
pub fn is_a_window(item: &Row) -> bool {
    let piece = piece_of(item);
    crate::data::kits().windows.iter().any(|name| name == piece)
}

/// Whether a thing stands against a wall of its room: its piece is one of
/// `data/item/kits.yml`'s `wall_pieces`. A person never does.
pub fn against_a_wall(item: &Row) -> bool {
    let piece = piece_of(item);
    crate::data::kits()
        .wall_pieces
        .iter()
        .any(|name| name == piece)
}

/// Whether a thing is drawn against an outside wall when it is placed: a
/// window, or a piece the kits stand on one.
pub fn stands_on_an_outside_wall(item: &Row) -> bool {
    let piece = piece_of(item);
    is_a_window(item)
        || crate::data::kits()
            .on_an_outside_wall
            .iter()
            .any(|name| name == piece)
}

/// The rooms that stand beside `room` in the place around it: the others
/// with its parent, on its storey. A room that stands on its own has none.
pub fn siblings_of(records: &Records, room: &Row) -> Vec<Region> {
    let (Some(parent), Some(storey)) = (int(room, "parent_location_id"), int(room, "z")) else {
        return Vec::new();
    };
    records
        .select("locations", |other| {
            int(other, "parent_location_id") == Some(parent)
                && int(other, "z") == Some(storey)
                && id(other) != id(room)
        })
        .into_iter()
        .filter_map(|other| Region::of(other).ok().flatten())
        .collect()
}

/// [`crate::spot::fit`] for one row of a room: a window or a sill is drawn
/// against a wall no sibling shares ([`crate::spot::fit_against`]), a wall
/// piece against any wall of the room ([`crate::spot::fit_on_a_wall`]), and
/// anything else as it always was. `kept` is [`kept_clear`].
#[allow(clippy::too_many_arguments)]
pub fn fit_row(
    story: i64,
    region: &Region,
    siblings: &[Region],
    record: crate::spot::Record,
    item: Option<&Row>,
    footprint: Footprint,
    taken: &[Rect],
    kept: &[Rect],
) -> Spot {
    match item {
        Some(item) if stands_on_an_outside_wall(item) => crate::spot::fit_against(
            story,
            region,
            record,
            None,
            footprint,
            taken,
            kept,
            &region.outside_walls(siblings),
        ),
        Some(item) if against_a_wall(item) => crate::spot::fit_on_a_wall(
            story,
            region,
            record,
            None,
            footprint,
            taken,
            kept,
            &region.boundary(),
        ),
        _ => crate::spot::fit(story, region, record, None, footprint, taken, kept),
    }
}

/// Where a row stands, as the floor it covers; `None` for a row with no
/// spot.
pub fn standing(table: &str, row: &Row) -> Option<Rect> {
    let spot = Spot {
        x: int(row, "x")?,
        y: int(row, "y")?,
    };
    let footprint = if table == "items" {
        of_item(row)
    } else {
        PERSON
    };
    Some(Rect::at(spot, footprint))
}

fn loose_in_the_world(item: &Row, room: i64) -> bool {
    int(item, "location_id") == Some(room)
        && int(item, "playthrough_id").is_none()
        && int(item, "character_id").is_none()
        && int(item, "within_id").is_none()
}

fn standing_person(person: &Row, room: i64) -> bool {
    int(person, "location_id") == Some(room) && !flag(person, "is_protagonist")
}

/// The cells of `room`, whose floor is `region`, that a door or a recorded
/// landing uses, each one pace by one.
pub fn kept_clear(records: &Records, story: i64, room: i64, region: &Region) -> Vec<Rect> {
    use crate::boxes::{Axis, EAST, SOUTH};
    let cell = |at: Spot| Rect::at(at, ONE);
    let alone = records
        .find("locations", room)
        .is_some_and(|row| int(row, "parent_location_id").is_none());
    let mut cells = Vec::new();
    if alone {
        if let Some(row) = records.find("locations", room) {
            cells.extend(
                crate::layout::doors_of(records, story, row)
                    .into_iter()
                    .filter_map(|(_, door)| door)
                    .map(|door| cell(door.cell)),
            );
        }
    }
    for way in records.select("location_connections", |edge| {
        int(edge, "location_id") == Some(room)
    }) {
        if let (Some(x), Some(y)) = (int(way, "landing_x"), int(way, "landing_y")) {
            if region.contains(Spot { x, y }) {
                cells.push(cell(Spot { x, y }));
            }
        }
        if alone {
            continue;
        }
        let Some(far) = int(way, "connected_location_id")
            .and_then(|far| records.find("locations", far))
            .filter(|far| {
                int(far, "parent_location_id")
                    == records
                        .find("locations", room)
                        .and_then(|row| int(row, "parent_location_id"))
            })
            .and_then(|far| Region::of(far).ok().flatten())
        else {
            continue;
        };
        let Some(door) = region.door(&far) else {
            continue;
        };
        let run = door.segment;
        for along in run.from..run.to {
            cells.push(cell(match run.axis {
                Axis::X => Spot {
                    x: run.line - i64::from(door.outward == EAST),
                    y: along,
                },
                Axis::Y => Spot {
                    x: along,
                    y: run.line - i64::from(door.outward == SOUTH),
                },
            }));
        }
    }
    cells.retain(|rect| region.contains(rect.spot()));
    cells
}

/// Everything the world stands in a room, but `except`, where each stands.
pub fn taken(records: &Records, room: i64, except: Option<crate::spot::Record>) -> Vec<Rect> {
    use crate::spot::Record;
    let items = records
        .select("items", |item| {
            loose_in_the_world(item, room) && except != Some(Record::Item(id(item)))
        })
        .into_iter()
        .filter_map(|item| standing("items", item));
    let people = records
        .select("characters", |person| {
            standing_person(person, room) && except != Some(Record::Character(id(person)))
        })
        .into_iter()
        .filter_map(|person| standing("characters", person));
    items.chain(people).collect()
}

/// What the backfill would write in one room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backfilled {
    pub location: i64,
    pub name: String,
    /// World things, then people, each with the spot it is given.
    pub items: Vec<(i64, Spot)>,
    pub people: Vec<(i64, Spot)>,
    /// Games' own copies, each with its world row's spot.
    pub copies: Vec<(i64, Spot)>,
}

/// Every laid-out room of `story` with a world thing or person and no spot
/// for it, in id order, and the spots the backfill gives them; a room with
/// nothing to place is left out, so asking again after it is written finds
/// nothing.
pub fn backfill(records: &Records, story: i64) -> Vec<Backfilled> {
    let unplaced = |row: &Row| int(row, "x").is_none() || int(row, "y").is_none();
    records
        .select("locations", |row| int(row, "story_id") == Some(story))
        .into_iter()
        .filter_map(|room| {
            let here = id(room);
            let region = Region::of(room).ok().flatten()?;
            let mut placed = taken(records, here, None);
            let siblings = siblings_of(records, room);
            let kept = kept_clear(records, story, here, &region);
            let mut place =
                |record: crate::spot::Record, item: Option<&Row>, footprint: Footprint| {
                    let at = fit_row(
                        story, &region, &siblings, record, item, footprint, &placed, &kept,
                    );
                    placed.push(Rect::at(at, footprint));
                    at
                };
            let mut items = Vec::new();
            for item in records.select("items", |item| {
                loose_in_the_world(item, here) && unplaced(item)
            }) {
                let at = place(
                    crate::spot::Record::Item(id(item)),
                    Some(item),
                    of_item(item),
                );
                items.push((id(item), at));
            }
            let mut people = Vec::new();
            for person in records.select("characters", |person| {
                standing_person(person, here) && unplaced(person)
            }) {
                let at = place(crate::spot::Record::Character(id(person)), None, PERSON);
                people.push((id(person), at));
            }
            let world_spot = |template: i64| {
                items
                    .iter()
                    .find(|(item, _)| *item == template)
                    .map(|(_, at)| *at)
                    .or_else(|| {
                        let row = records.find("items", template)?;
                        if !loose_in_the_world(row, here) {
                            return None;
                        }
                        Some(Spot {
                            x: int(row, "x")?,
                            y: int(row, "y")?,
                        })
                    })
            };
            let copies: Vec<(i64, Spot)> = records
                .select("items", |item| {
                    int(item, "location_id") == Some(here)
                        && int(item, "playthrough_id").is_some()
                        && int(item, "character_id").is_none()
                        && int(item, "within_id").is_none()
                        && unplaced(item)
                })
                .into_iter()
                .filter_map(|copy| Some((id(copy), world_spot(int(copy, "template_id")?)?)))
                .collect();
            (!items.is_empty() || !people.is_empty() || !copies.is_empty()).then(|| Backfilled {
                location: here,
                name: string(room, "name").to_string(),
                items,
                people,
                copies,
            })
        })
        .collect()
}

/// What the game's doctor reports about footprints in `story`'s laid-out
/// rooms: each one that reaches past its room's floor, among the world's own
/// rows and each game's own copies, and each pair of the world's own that
/// overlaps.
pub fn findings(records: &Records, story: i64) -> Vec<Finding> {
    let mut found = Vec::new();
    for room in records.select("locations", |row| int(row, "story_id") == Some(story)) {
        let Some(region) = Region::of(room).ok().flatten() else {
            continue;
        };
        let here = id(room);
        let room_name = string(room, "name");
        let mut layers: Vec<Layer> = vec![(None, Vec::new())];
        for item in records.select("items", |item| {
            int(item, "location_id") == Some(here)
                && int(item, "character_id").is_none()
                && int(item, "within_id").is_none()
        }) {
            let game = int(item, "playthrough_id");
            match layers.iter_mut().find(|(layer, _)| *layer == game) {
                Some((_, rows)) => rows.push(("items", item)),
                None => layers.push((game, vec![("items", item)])),
            }
        }
        for person in records.select("characters", |person| standing_person(person, here)) {
            layers[0].1.push(("characters", person));
        }
        let outside = region.outside_walls(&siblings_of(records, room));
        for (table, row) in &layers[0].1 {
            if *table == "items" && is_a_window(row) {
                let Some(rect) = standing("items", row) else {
                    continue;
                };
                if !rect.against_any(&outside) {
                    found.push(Finding {
                        code: WINDOW_OFF_AN_OUTSIDE_WALL,
                        severity: "warning",
                        message: format!(
                            "{} stands at ({}, {}), off every outside wall of {:?}",
                            named("items", row),
                            rect.x,
                            rect.y,
                            room_name
                        ),
                        remedy: "manual",
                        subject: ("items", id(row)),
                    });
                }
            }
        }
        for (game, rows) in &layers {
            let standing: Vec<(&'static str, &Row, Rect)> = rows
                .iter()
                .filter_map(|(table, row)| Some((*table, *row, standing(table, row)?)))
                .collect();
            for (index, (table, row, rect)) in standing.iter().enumerate() {
                if !rect.inside(&region) {
                    found.push(Finding {
                        code: OUT_OF_BOUNDS,
                        severity: "warning",
                        message: format!(
                            "{} stands {} by {} paces at ({}, {}), past the floor of {:?}",
                            named(table, row),
                            rect.width,
                            rect.depth,
                            rect.x,
                            rect.y,
                            room_name
                        ),
                        remedy: "manual",
                        subject: (table, id(row)),
                    });
                }
                if game.is_some() {
                    continue;
                }
                for (other_table, other, other_rect) in &standing[..index] {
                    if rect.overlaps(other_rect) {
                        found.push(Finding {
                            code: OVERLAP,
                            severity: "warning",
                            message: format!(
                                "{} and {} stand on the same floor in {:?}",
                                named(other_table, other),
                                named(table, row),
                                room_name
                            ),
                            remedy: "manual",
                            subject: (table, id(row)),
                        });
                    }
                }
            }
        }
    }
    found
}

/// The rows standing on one layer of a room: the world's (`None`) or one
/// game's own copies, each with its table.
type Layer<'a> = (Option<i64>, Vec<(&'static str, &'a Row)>);

fn named(table: &str, row: &Row) -> String {
    let name = if table == "items" {
        string(row, "name")
    } else {
        string(row, "fullname")
    };
    format!("{name:?} ({table} #{})", id(row))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_names_only_pieces_and_a_table_is_two_paces_by_one() {
        assert_eq!(of_name("table"), Footprint { width: 2, depth: 1 });
        assert_eq!(of_name("stove"), ONE);
        assert_eq!(of_name("no such piece"), ONE);
    }

    #[test]
    fn two_rectangles_overlap_only_when_they_share_a_cell() {
        let table = Rect {
            x: 0,
            y: 0,
            width: 2,
            depth: 1,
        };
        assert!(table.overlaps(&Rect {
            x: 1,
            y: 0,
            width: 1,
            depth: 1
        }));
        assert!(!table.overlaps(&Rect {
            x: 2,
            y: 0,
            width: 1,
            depth: 1
        }));
        assert!(!table.overlaps(&Rect {
            x: 0,
            y: 1,
            width: 1,
            depth: 1
        }));
        assert_eq!(table.cells().count(), 2);
    }

    #[test]
    fn a_world_file_footprint_wins_over_the_table_and_a_kit_row_reads_its_piece() {
        let row = |pairs: &[(&str, serde_json::Value)]| -> Row {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect()
        };
        let by_hand = row(&[("name", "box bed".into())]);
        assert_eq!(of_item(&by_hand), ONE);
        let set = row(&[
            ("name", "box bed".into()),
            ("footprint_width", 2.into()),
            ("footprint_depth", 1.into()),
        ]);
        assert_eq!(of_item(&set), Footprint { width: 2, depth: 1 });
        let kit = row(&[
            ("name", "oak table".into()),
            ("kit_key", "kitchen/table".into()),
        ]);
        assert_eq!(of_item(&kit), Footprint { width: 2, depth: 1 });
        let on_it = row(&[
            ("name", "cup".into()),
            ("kit_key", "kitchen/table/cup".into()),
        ]);
        assert_eq!(of_item(&on_it), ONE);
    }
}
