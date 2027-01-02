//! Where each way out of a room that stands on its own opens (`layout::doors`),
//! from TA-101's approved plan, part lone-doors: every door cell lies on its
//! room's wall, no two ways out of a room share a cell, and a door is drawn
//! clear of what stands in the room, or the way keeps none.
//!
//! The rule is checked over every room from 2 by 2 to 6 by 6 paces, and over
//! no way out to five of them, against the empty floor, each one cell
//! standing in turn, and each wall standing whole.

use renderedstep_engine::boxes::{Box, Spot, EAST, NORTH, SOUTH, WALLS, WEST};
use renderedstep_engine::footprint::{Footprint, Rect};
use renderedstep_engine::layout::{self, Door};
use std::collections::BTreeSet;

const STORY: i64 = 1_000_000_001;
const FIRST_WAY: i64 = 1_000_000_101;

fn room(width: i64, depth: i64) -> Box {
    Box {
        x: 0,
        y: 0,
        z: 0,
        width,
        depth,
    }
}

/// Whether `cell` is a cell of the room that is on its `wall`, written out
/// from the room's four edges rather than from the rule's own helper.
fn on_wall(room: &Box, wall: &str, cell: Spot) -> bool {
    let (right, bottom) = (room.x + room.width - 1, room.y + room.depth - 1);
    let within = (room.x..=right).contains(&cell.x) && (room.y..=bottom).contains(&cell.y);
    within
        && match wall {
            NORTH => cell.y == room.y,
            SOUTH => cell.y == bottom,
            WEST => cell.x == room.x,
            EAST => cell.x == right,
            other => panic!("no wall {other}"),
        }
}

fn one_pace(cell: Spot) -> Rect {
    Rect::at(cell, Footprint { width: 1, depth: 1 })
}

fn unkept(ways: i64) -> Vec<(i64, Option<(&'static str, Spot)>)> {
    (0..ways).map(|n| (FIRST_WAY + n, None)).collect()
}

/// The cells a door may take: on some wall, and no corner unless the wall is
/// two paces long or less. Written from the rule in the words of
/// `layout`'s header, so the test and `wall_cells` are two statements of it.
fn eligible(room: &Box) -> BTreeSet<(i64, i64)> {
    let mut cells = BTreeSet::new();
    for wall in WALLS {
        let length = if wall == NORTH || wall == SOUTH {
            room.width
        } else {
            room.depth
        };
        for along in 0..length {
            if length > 2 && (along == 0 || along == length - 1) {
                continue;
            }
            let cell = match wall {
                NORTH => (room.x + along, room.y),
                SOUTH => (room.x + along, room.y + room.depth - 1),
                WEST => (room.x, room.y + along),
                _ => (room.x + room.width - 1, room.y + along),
            };
            cells.insert(cell);
        }
    }
    cells
}

/// Every floor the check stands things on: bare, each perimeter cell alone,
/// each wall whole, and every cell but one of the wall cells.
fn floors(room: &Box) -> Vec<Vec<Rect>> {
    let mut floors = vec![vec![]];
    let eligible = eligible(room);
    for &(x, y) in &eligible {
        floors.push(vec![one_pace(Spot { x, y })]);
    }
    for wall in WALLS {
        floors.push(
            layout::wall_cells(room, wall)
                .into_iter()
                .map(one_pace)
                .collect(),
        );
    }
    for &(left, top) in &eligible {
        floors.push(
            eligible
                .iter()
                .filter(|cell| **cell != (left, top))
                .map(|&(x, y)| one_pace(Spot { x, y }))
                .collect(),
        );
    }
    floors
}

#[test]
fn every_door_lies_on_its_rooms_wall_and_no_two_share_a_cell() {
    let mut cases = 0;
    for width in 2..=6 {
        for depth in 2..=6 {
            let room = room(width, depth);
            for taken in floors(&room) {
                for ways in 0..=5 {
                    let doors = layout::doors(STORY, &room, &unkept(ways), &taken);
                    assert_eq!(doors.len() as i64, ways);
                    let mut cells = BTreeSet::new();
                    for (way, door) in &doors {
                        let Some(Door { wall, cell, .. }) = door else {
                            continue;
                        };
                        let at = format!("{width}x{depth}, way {way}, {} standing", taken.len());
                        assert!(on_wall(&room, wall, *cell), "{at}: off its wall");
                        assert!(
                            taken.iter().all(|rect| !one_pace(*cell).overlaps(rect)),
                            "{at}: on something standing"
                        );
                        assert!(cells.insert((cell.x, cell.y)), "{at}: a cell shared");
                    }
                    let free = eligible(&room)
                        .into_iter()
                        .filter(|&(x, y)| {
                            taken
                                .iter()
                                .all(|rect| !one_pace(Spot { x, y }).overlaps(rect))
                        })
                        .count();
                    assert_eq!(
                        cells.len(),
                        free.min(ways as usize),
                        "{width}x{depth}, {} standing: a way was left with no cell while one was free",
                        taken.len()
                    );
                    cases += 1;
                }
            }
        }
    }
    assert!(cases > 1_000, "{cases} cases");
}

#[test]
fn a_way_keeps_the_cell_its_row_records_when_it_is_on_the_wall() {
    let room = room(8, 6);
    let kept = Spot { x: 3, y: 5 };
    let ways = [(FIRST_WAY, Some((SOUTH, kept))), (FIRST_WAY + 1, None)];
    let doors = layout::doors(STORY, &room, &ways, &[]);
    assert_eq!(
        doors[0].1,
        Some(Door {
            way: FIRST_WAY,
            wall: SOUTH,
            cell: kept
        })
    );
    let other = doors[1].1.expect("a door");
    assert_ne!(other.cell, kept, "a second way never takes a kept cell");
}

#[test]
fn a_cell_a_row_records_off_its_wall_or_under_another_door_is_not_kept() {
    let room = room(8, 6);
    let inside = Spot { x: 3, y: 3 };
    let wrong_wall = Spot { x: 3, y: 5 };
    let shared = Spot { x: 0, y: 2 };
    let ways = [
        (FIRST_WAY, Some((NORTH, inside))),
        (FIRST_WAY + 1, Some((NORTH, wrong_wall))),
        (FIRST_WAY + 2, Some((WEST, shared))),
        (FIRST_WAY + 3, Some((WEST, shared))),
    ];
    let doors = layout::doors(STORY, &room, &ways, &[]);
    let cells: Vec<Spot> = doors
        .iter()
        .map(|(_, door)| door.expect("a door").cell)
        .collect();
    assert_ne!(cells[0], inside);
    assert_ne!(cells[1], wrong_wall);
    assert_eq!(cells[2], shared);
    assert_ne!(cells[3], shared);
    assert_eq!(
        cells
            .iter()
            .map(|c| (c.x, c.y))
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
}

#[test]
fn the_same_way_is_given_the_same_door_and_another_story_can_give_another() {
    let room = room(12, 10);
    let ways = unkept(3);
    let again = layout::doors(STORY, &room, &ways, &[]);
    assert_eq!(again, layout::doors(STORY, &room, &ways, &[]));
    let elsewhere = (0..20)
        .map(|story| layout::doors(STORY + story, &room, &ways, &[]))
        .collect::<Vec<_>>();
    assert!(elsewhere.iter().any(|doors| *doors != again));
}
