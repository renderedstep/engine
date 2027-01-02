//! Where in a room one thing stands (`Location::Spot` and `Location::Placement`).

use crate::boxes::{Box, Spot};
use crate::random::Random;
use crate::roll::{self, Seed};

/// `Spot.inside`: a cell of the box, x drawn before y.
pub fn inside(room: &Box, rng: &mut Random) -> Spot {
    let x = room.x + roll::one_of(room.width as usize, rng) as i64;
    let y = room.y + roll::one_of(room.depth as usize, rng) as i64;
    Spot { x, y }
}

/// Which table a placed record comes from; each has its own kind of roll,
/// because their ids collide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    Item(i64),
    Character(i64),
}

/// The playthrough a placement belongs to, and its story time in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game {
    pub playthrough_id: i64,
    pub story_now: i64,
}

/// `Placement.in_the_world` (no game) or `Placement.in_a_game`. A room with
/// no box places nothing.
pub fn place(
    story_id: i64,
    room: Option<&Box>,
    record: Record,
    game: Option<Game>,
) -> Option<Spot> {
    let room = room?;
    Some(inside(room, &mut generator(story_id, record, game)))
}

/// Placement on occupied floor; the null-shape branch uses exactly the old
/// two draws. Invalid shaped records are rejected, never read as rectangles.
pub fn on_floor(
    story_id: i64,
    room: &crate::records::Row,
    record: Record,
    game: Option<Game>,
) -> Option<Spot> {
    if room
        .get("floor_shape")
        .is_none_or(serde_json::Value::is_null)
    {
        return place(story_id, crate::plan::box_of(room).as_ref(), record, game);
    }
    let region = crate::region::Region::of(room).expect("validated floor shape")?;
    Some(region.sample(&mut generator(story_id, record, game)))
}

/// How many spots [`fit`] draws before it looks for room cell by cell.
pub const FIT_DRAWS: usize = 16;

/// `Placement` by footprint: where the north-west cell of `footprint` goes
/// in `room`, clear of everything in `taken`, on the same generator as
/// [`place`] and [`on_floor`].
///
/// Each draw is a spot whose whole footprint lies on the floor: in a plain
/// room x then y among the spots that leave the footprint inside the walls,
/// in a shaped one a cell of the floor sampled as [`on_floor`] samples it,
/// kept only when the rest of the footprint is floor too. The first draw
/// clear of `taken` is the answer, so a thing of one pace by one in a room
/// where nothing stands lands exactly where [`place`] puts it. After
/// [`FIT_DRAWS`] draws with none clear, the first spot, north to south and
/// west to east, where the footprint is clear and on the floor; with none
/// anywhere, the first draw that was on the floor, or the room's first
/// cell, overlapping, for the doctor to report. A footprint wider or deeper
/// than a plain room is cut to the room.
pub fn fit(
    story_id: i64,
    room: &crate::region::Region,
    record: Record,
    game: Option<Game>,
    footprint: crate::footprint::Footprint,
    taken: &[crate::footprint::Rect],
) -> Spot {
    fit_against(story_id, room, record, game, footprint, taken, &[])
}

/// [`fit`] for a piece that stands against an outside wall (a window, a
/// sill): with `walls` non-empty, the spot is one cell drawn among the
/// places whose footprint is on the floor and has a cell against one of
/// `walls`, north to south and west to east, so a single draw picks it. A
/// draw that lands on `taken` falls to the first such place that is clear,
/// and with none clear the draw stands, overlapping, for the doctor. A room
/// with no such place, or no walls given, is placed as [`fit`] always has.
pub fn fit_against(
    story_id: i64,
    room: &crate::region::Region,
    record: Record,
    game: Option<Game>,
    footprint: crate::footprint::Footprint,
    taken: &[crate::footprint::Rect],
    walls: &[crate::region::Boundary],
) -> Spot {
    use crate::footprint::Rect;
    if !walls.is_empty() {
        let bounds = room.bounds();
        let cells = Rect {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            depth: bounds.depth,
        };
        let candidates: Vec<Spot> = cells
            .cells()
            .filter(|&at| {
                let rect = Rect::at(at, footprint);
                rect.inside(room) && rect.against_any(walls)
            })
            .collect();
        if !candidates.is_empty() {
            let mut rng = generator(story_id, record, game);
            let drawn = candidates[roll::one_of(candidates.len(), &mut rng)];
            let clear = |at: Spot| {
                let rect = Rect::at(at, footprint);
                !taken.iter().any(|other| rect.overlaps(other))
            };
            return if clear(drawn) {
                drawn
            } else {
                candidates
                    .iter()
                    .copied()
                    .find(|&at| clear(at))
                    .unwrap_or(drawn)
            };
        }
    }
    let bounds = room.bounds();
    let plain = room.shape_words().is_none();
    let footprint = if plain {
        crate::footprint::Footprint {
            width: footprint.width.clamp(1, bounds.width.max(1)),
            depth: footprint.depth.clamp(1, bounds.depth.max(1)),
        }
    } else {
        footprint
    };
    let clear = |at: Spot| {
        let rect = Rect::at(at, footprint);
        !taken.iter().any(|other| rect.overlaps(other))
    };
    let mut rng = generator(story_id, record, game);
    let mut first: Option<Spot> = None;
    for _ in 0..FIT_DRAWS {
        let at = if plain {
            let x = bounds.x
                + roll::one_of((bounds.width - footprint.width + 1) as usize, &mut rng) as i64;
            let y = bounds.y
                + roll::one_of((bounds.depth - footprint.depth + 1) as usize, &mut rng) as i64;
            Spot { x, y }
        } else {
            room.sample(&mut rng)
        };
        if !Rect::at(at, footprint).inside(room) {
            continue;
        }
        first.get_or_insert(at);
        if clear(at) {
            return at;
        }
    }
    let cells = Rect {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        depth: bounds.depth,
    };
    let scanned = cells
        .cells()
        .find(|&at| Rect::at(at, footprint).inside(room) && clear(at));
    scanned.or(first).unwrap_or(Spot {
        x: bounds.x,
        y: bounds.y,
    })
}

fn generator(story_id: i64, record: Record, game: Option<Game>) -> Random {
    let (kind, id) = match record {
        Record::Item(id) => (roll::ITEM_POSITION, id),
        Record::Character(id) => (roll::CHARACTER_POSITION, id),
    };
    let game = game.unwrap_or(Game {
        playthrough_id: 0,
        story_now: 0,
    });
    Seed {
        story: story_id.into(),
        playthrough: game.playthrough_id.into(),
        at: game.story_now.into(),
        sequence: id.into(),
        kind,
    }
    .generator()
}

/// `Placement.along`: where a thing thrown from `from` at `to` comes down
/// when it carries only `paces`, along the line between them, rounded
/// towards where it was thrown from. The one spot that is computed rather
/// than rolled. A throw that carries as far as `to` lands there.
pub fn along(from: Spot, to: Spot, paces: i64) -> Spot {
    let distance = crate::physics::paces(from, to);
    if paces >= distance {
        return to;
    }
    let step = |start: i64, end: i64| start + (end - start) * paces.max(0) / distance;
    Spot {
        x: step(from.x, to.x),
        y: step(from.y, to.y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_throw_lands_its_paces_along_the_line_and_a_long_one_where_it_was_aimed() {
        let from = Spot { x: 1, y: 1 };
        let to = Spot { x: 7, y: 3 };
        assert_eq!(along(from, to, 4), Spot { x: 4, y: 2 });
        assert_eq!(along(from, to, 3), Spot { x: 3, y: 1 });
        assert_eq!(along(from, to, 8), to);
        assert_eq!(along(from, to, 20), to);
        assert_eq!(along(to, from, 4), Spot { x: 4, y: 2 });
        assert_eq!(along(from, from, 3), from);
    }
}
