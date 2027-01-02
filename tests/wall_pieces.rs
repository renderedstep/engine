//! Wall pieces and kept-clear cells (`spot::fit`, `footprint::kept_clear`).
//!
//! The rules, each a bounded check over every room from 1 by 1 to 12 by 12
//! and every piece `data/item/kits.yml` marks in `wall_pieces`:
//!
//! 1. A marked piece touches a wall of its room whenever a spot against a
//!    wall that is clear of everything else fits.
//! 2. Nothing is set down on a cell kept clear (a door cell or a recorded
//!    landing) while any spot clear of it fits.
//! 3. Where a piece stands does not depend on what else stands in the room,
//!    as long as its own first draw stays clear.
//!
//! Each expected answer is worked out here from the room's own numbers, never
//! read from the code under test.

use renderedstep_engine::boxes::{Box, Spot};
use renderedstep_engine::data;
use renderedstep_engine::footprint::{self, Footprint, Rect, ONE};
use renderedstep_engine::layout;
use renderedstep_engine::records::{Records, Row};
use renderedstep_engine::region::{FloorShape, Region};
use renderedstep_engine::spot::{self, Record};
use serde_json::json;

const LARGEST: i64 = 12;

fn room(width: i64, depth: i64) -> (Box, Region) {
    let bounds = Box {
        x: 2,
        y: 3,
        z: 0,
        width,
        depth,
    };
    (bounds, Region::new(bounds, None).unwrap())
}

/// A rectangle of a plain room touches a wall when an edge of it lies on an
/// edge of the room.
fn on_a_wall(bounds: &Box, rect: &Rect) -> bool {
    rect.x == bounds.x
        || rect.y == bounds.y
        || rect.x + rect.width == bounds.x + bounds.width
        || rect.y + rect.depth == bounds.y + bounds.depth
}

fn clamped(bounds: &Box, of: Footprint) -> Footprint {
    Footprint {
        width: of.width.min(bounds.width),
        depth: of.depth.min(bounds.depth),
    }
}

fn spots(bounds: &Box, of: Footprint) -> Vec<Rect> {
    let mut all = Vec::new();
    for y in bounds.y..=bounds.y + bounds.depth - of.depth {
        for x in bounds.x..=bounds.x + bounds.width - of.width {
            all.push(Rect::at(Spot { x, y }, of));
        }
    }
    all
}

#[test]
fn a_marked_piece_touches_a_wall_whenever_one_that_is_clear_fits() {
    let marked = &data::kits().wall_pieces;
    assert!(!marked.is_empty());
    for width in 1..=LARGEST {
        for depth in 1..=LARGEST {
            let (bounds, region) = room(width, depth);
            for piece in marked {
                let of = clamped(&bounds, footprint::of_name(piece));
                let all = spots(&bounds, of);
                // Empty, and with each single cell of the room taken in turn.
                let mut cases: Vec<Vec<Rect>> = vec![Vec::new()];
                for y in bounds.y..bounds.y + depth {
                    for x in bounds.x..bounds.x + width {
                        cases.push(vec![Rect::at(Spot { x, y }, ONE)]);
                    }
                }
                for (taken, as_a_door) in cases
                    .into_iter()
                    .flat_map(|cells| [(cells.clone(), false), (cells, true)])
                {
                    let (things, doors): (&[Rect], &[Rect]) = if as_a_door {
                        (&[], &taken)
                    } else {
                        (&taken, &[])
                    };
                    for row in 1..=3 {
                        let at = spot::fit_on_a_wall(
                            1,
                            &region,
                            Record::Item(row),
                            None,
                            of,
                            things,
                            doors,
                            &region.boundary(),
                        );
                        let rect = Rect::at(at, of);
                        let clear = |r: &Rect| !taken.iter().any(|t| r.overlaps(t));
                        let clear_wall_spot = all.iter().any(|r| on_a_wall(&bounds, r) && clear(r));
                        if clear_wall_spot {
                            assert!(
                                on_a_wall(&bounds, &rect) && clear(&rect),
                                "{piece} in {width} by {depth} with {taken:?}: {rect:?} is off the walls or taken"
                            );
                        }
                        if all.iter().any(clear) {
                            assert!(
                                clear(&rect),
                                "{piece} in {width} by {depth} with {taken:?}: {rect:?} lands on a kept-clear cell"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn nothing_lands_on_a_kept_cell_while_a_clear_spot_fits() {
    // Every way a fixture is placed -- the ordinary roll, the draw against
    // outside walls and the draw against any wall -- over every room from
    // 1 by 1 to 12 by 12, a footprint of one pace and two larger ones, and
    // each single cell of the room kept clear in turn.
    let feet = [
        ONE,
        footprint::of_name("table"),
        footprint::of_name("long table"),
    ];
    for width in 1..=LARGEST {
        for depth in 1..=LARGEST {
            let (bounds, region) = room(width, depth);
            let walls = region.boundary();
            for foot in feet {
                let of = clamped(&bounds, foot);
                let all = spots(&bounds, of);
                for y in bounds.y..bounds.y + depth {
                    for x in bounds.x..bounds.x + width {
                        let kept = [Rect::at(Spot { x, y }, ONE)];
                        if !all.iter().any(|r| !r.overlaps(&kept[0])) {
                            continue;
                        }
                        for row in 1..=3 {
                            let record = Record::Item(row);
                            let placed = [
                                ("fit", spot::fit(1, &region, record, None, foot, &[], &kept)),
                                (
                                    "fit_against",
                                    spot::fit_against(
                                        1,
                                        &region,
                                        record,
                                        None,
                                        foot,
                                        &[],
                                        &kept,
                                        &walls,
                                    ),
                                ),
                                (
                                    "fit_on_a_wall",
                                    spot::fit_on_a_wall(
                                        1,
                                        &region,
                                        record,
                                        None,
                                        foot,
                                        &[],
                                        &kept,
                                        &walls,
                                    ),
                                ),
                            ];
                            for (how, at) in placed {
                                assert!(
                                    !Rect::at(at, of).overlaps(&kept[0]),
                                    "{how} of {of:?} in {width} by {depth}: {at:?} lands on the kept cell {:?}",
                                    kept[0]
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_marked_piece_in_an_l_shaped_room_never_stands_on_its_one_inner_cell() {
    // The L is the 4 by 2 bar and the 2 by 2 arm below it; (1, 1) is the one
    // cell of it with floor on all four sides.
    let bounds = Box {
        x: 0,
        y: 0,
        z: 0,
        width: 4,
        depth: 4,
    };
    let shape = FloorShape::polygon(vec![[0, 0], [4, 0], [4, 2], [2, 2], [2, 4], [0, 4]]);
    let region = Region::new(bounds, Some(shape)).unwrap();
    for row in 1..=200 {
        let at = spot::fit_on_a_wall(
            7,
            &region,
            Record::Item(row),
            None,
            ONE,
            &[],
            &[],
            &region.boundary(),
        );
        assert!(region.contains(at), "{at:?} is off the floor");
        assert_ne!(at, Spot { x: 1, y: 1 }, "item {row} stands mid-floor");
    }
}

#[test]
fn a_piece_not_marked_is_rolled_as_it_always_was() {
    let (bounds, region) = room(9, 7);
    for row in 1..=60 {
        let plain = spot::fit(3, &region, Record::Item(row), None, ONE, &[], &[]);
        assert_eq!(
            Some(plain),
            spot::place(3, Some(&bounds), Record::Item(row), None)
        );
    }
}

#[test]
fn a_door_run_a_lone_room_way_out_and_a_recorded_landing_are_kept_clear() {
    let records = Records::from_json(&json!({
        "locations": [
            {"id": 1, "story_id": 1, "parent_location_id": 10, "x": 0, "y": 0, "z": 0, "width": 4, "depth": 4},
            {"id": 2, "story_id": 1, "parent_location_id": 10, "x": 4, "y": 1, "z": 0, "width": 3, "depth": 2},
            {"id": 3, "story_id": 1, "parent_location_id": 10, "x": 0, "y": 0, "z": 1, "width": 4, "depth": 4},
            {"id": 4, "story_id": 1, "parent_location_id": null, "x": 0, "y": 0, "z": 0, "width": 5, "depth": 5}
        ],
        "location_connections": [
            {"id": 5, "location_id": 1, "connected_location_id": 2},
            {"id": 6, "location_id": 1, "connected_location_id": 3, "landing_x": 2, "landing_y": 3},
            {"id": 7, "location_id": 4, "connected_location_id": 1}
        ]
    }));
    let cells = |room: i64, bounds: Box| -> Vec<Spot> {
        let region = Region::new(bounds, None).unwrap();
        let mut found: Vec<Spot> = footprint::kept_clear(&records, 1, room, &region)
            .iter()
            .map(Rect::spot)
            .collect();
        found.sort_by_key(|s| (s.y, s.x));
        found
    };
    // Room 2 shares the line x = 4 with room 1 from y = 1 to 3: the door is
    // somewhere along those two cells, on room 1's east side.
    let first = Box {
        x: 0,
        y: 0,
        z: 0,
        width: 4,
        depth: 4,
    };
    assert_eq!(
        cells(1, first),
        vec![
            Spot { x: 3, y: 1 },
            Spot { x: 3, y: 2 },
            Spot { x: 2, y: 3 }
        ]
    );
    let alone = Box {
        x: 0,
        y: 0,
        z: 0,
        width: 5,
        depth: 5,
    };
    assert_eq!(
        cells(4, alone),
        vec![layout::beside(&alone, layout::side(1, 7))]
    );
    // What stands is a separate list, so a door cell can be given up last.
    assert!(footprint::taken(&records, 1, None).is_empty());
}

#[test]
fn a_door_cell_is_given_up_before_two_things_overlap() {
    let bounds = Box {
        x: 0,
        y: 0,
        z: 0,
        width: 2,
        depth: 1,
    };
    let region = Region::new(bounds, None).unwrap();
    let thing = [Rect::at(Spot { x: 0, y: 0 }, ONE)];
    let door = [Rect::at(Spot { x: 1, y: 0 }, ONE)];
    for row in 1..=10 {
        let at = spot::fit(1, &region, Record::Item(row), None, ONE, &thing, &door);
        assert_eq!(at, Spot { x: 1, y: 0 });
    }
}

fn thing(id: i64, name: &str) -> Row {
    json!({"id": id, "name": name, "location_id": 1, "playthrough_id": null,
           "character_id": null, "within_id": null, "kit_key": null, "x": null, "y": null})
    .as_object()
    .unwrap()
    .clone()
}

#[test]
fn a_wall_piece_stands_where_its_first_draw_says_however_much_else_stands() {
    // A wall piece drawn before and after a neighbour is set down elsewhere
    // stays put: the draw is among every place against a wall, not among
    // those still clear, so a later thing never re-rolls it.
    let (bounds, region) = room(8, 6);
    let walls = region.boundary();
    let hooks = thing(9, "hooks");
    assert!(footprint::against_a_wall(&hooks));
    let of = footprint::of_item(&hooks);
    let bare = spot::fit_on_a_wall(1, &region, Record::Item(9), None, of, &[], &[], &walls);
    for x in bounds.x..bounds.x + bounds.width {
        for y in bounds.y..bounds.y + bounds.depth {
            let other = [Rect::at(Spot { x, y }, ONE)];
            if Rect::at(bare, of).overlaps(&other[0]) {
                continue;
            }
            assert_eq!(
                bare,
                spot::fit_on_a_wall(1, &region, Record::Item(9), None, of, &other, &[], &walls),
                "hooks moved when ({x}, {y}) was taken"
            );
        }
    }
}

#[test]
fn a_window_and_a_sill_keep_off_the_door_cells_of_their_wall() {
    // A room standing alone has every wall outside, so a window may stand
    // on any of them; the cell its way out uses is never one while another
    // wall cell is free.
    let records = Records::from_json(&json!({
        "locations": [{"id": 1, "story_id": 1, "parent_location_id": null,
                       "x": 2, "y": 3, "z": 0, "width": 5, "depth": 4}],
        "location_connections": [{"id": 7, "location_id": 1, "connected_location_id": 1}]
    }));
    let bounds = Box {
        x: 2,
        y: 3,
        z: 0,
        width: 5,
        depth: 4,
    };
    let region = Region::new(bounds, None).unwrap();
    let kept = footprint::kept_clear(&records, 1, 1, &region);
    assert_eq!(kept.len(), 1);
    for name in ["window", "barred window", "windowsill", "hooks"] {
        for row in 1..=200 {
            let item = thing(row, name);
            let at = footprint::fit_row(
                1,
                &region,
                &[],
                Record::Item(row),
                Some(&item),
                ONE,
                &[],
                &kept,
            );
            assert!(
                !Rect::at(at, ONE).overlaps(&kept[0]),
                "{name} #{row} stands on the door cell at {at:?}"
            );
        }
    }
}

#[test]
fn a_row_of_a_wall_piece_is_placed_against_a_wall_and_a_table_is_not_held_to_one() {
    let (bounds, region) = room(9, 7);
    let mut table_off_the_walls = false;
    for row in 1..=200 {
        for name in ["hooks", "notice board", "bookcase", "sign"] {
            let item = thing(row, name);
            let at = footprint::fit_row(
                1,
                &region,
                &[],
                Record::Item(row),
                Some(&item),
                footprint::of_item(&item),
                &[],
                &[],
            );
            assert!(
                on_a_wall(&bounds, &Rect::at(at, footprint::of_item(&item))),
                "{name} #{row} stands mid-floor at {at:?}"
            );
        }
        let table = thing(row, "table");
        let at = footprint::fit_row(
            1,
            &region,
            &[],
            Record::Item(row),
            Some(&table),
            footprint::of_item(&table),
            &[],
            &[],
        );
        table_off_the_walls |= !on_a_wall(&bounds, &Rect::at(at, footprint::of_item(&table)));
    }
    assert!(
        table_off_the_walls,
        "a table should still be rolled anywhere"
    );
}
