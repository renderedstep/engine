//! The dice, and the seed they are thrown from (`Roll` in the Ruby engine).
//!
//! A seed is five integers and plain arithmetic, nothing else, so the same
//! roll comes out the same in any process and any language.

use crate::random::Random;

pub const STORY: i128 = 1_000_003;
pub const PLAYTHROUGH: i128 = 100_003;
pub const AT: i128 = 10_007;
pub const SEQUENCE: i128 = 1_009;
pub const KIND: i128 = 100_000_007;

/// The kinds of roll; 0 is every roll that carves `sequence` up itself.
pub const THROW: i128 = 1;
pub const INTERIOR: i128 = 2;
pub const ITEM_POSITION: i128 = 3;
pub const CHARACTER_POSITION: i128 = 4;
pub const FOOTPRINT: i128 = 5;
pub const POPULATION: i128 = 6;
pub const VOLITION: i128 = 7;
pub const CAST: i128 = 8;
pub const FALL: i128 = 9;
pub const BREAK: i128 = 10;
pub const SPEECH: i128 = 11;
pub const REACTION: i128 = 12;
/// `Roll::KIT`: what stands in a room and what lies about in it, by the
/// room's name.
pub const KIT: i128 = 13;
/// `Roll::CHOICE`: the act the game picks for the protagonist of a game the
/// player narrates.
pub const CHOICE: i128 = 14;
/// `Roll::NOTICE`: how many loose things a game the player narrates notices
/// walking into a room, and which one more it notices on a turn spent there.
pub const NOTICE: i128 = 15;
/// `Roll::CONTENTS`: what lies inside a closed piece, drawn the first time
/// anybody searches it, by the piece's own row.
pub const CONTENTS: i128 = 16;
/// `Roll::SNAP`: the strength check to break a part off a fixed piece, by
/// the part's own row, at story time.
pub const SNAP: i128 = 17;
/// `Roll::TEAR`: the check to tear a thing apart, where its material takes
/// one, by the thing's own row, at story time.
pub const TEAR: i128 = 18;
/// `Roll::SMASH`: the check to smash a thing apart, where its material takes
/// one, by the thing's own row, at story time.
pub const SMASH: i128 = 19;
/// `Roll::ROOM_SIZE`: the width and depth of a room that stands on its own,
/// from its sort's band, by the room's own row.
pub const ROOM_SIZE: i128 = 20;
/// `Roll::WAY_OUT_SIDE`: reserved. It once drew which side of a room that
/// stands on its own a way out leaves by; [`DOOR_CELL`] draws the wall and
/// cell now, and this number is not given to another roll.
pub const WAY_OUT_SIDE: i128 = 21;
/// `Roll::FRONTAGE_SIDE`: which side of a town's street a building fronting
/// it stands on, by the building's own row; worked out on every read and
/// never kept.
pub const FRONTAGE_SIDE: i128 = 22;
/// `Roll::DOOR_CELL`: the wall, and the cell on it, a way out of a room that
/// stands on its own opens at, by the doorway's own row; worked out on every
/// read unless the row keeps them.
pub const DOOR_CELL: i128 = 24;
/// New-place rectilinear tiling, independent of every legacy layout draw.
pub const FLOOR_SHAPE: i128 = 23;

/// The five parts of a seed. Unset parts are 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seed {
    pub story: i128,
    pub playthrough: i128,
    pub at: i128,
    pub sequence: i128,
    pub kind: i128,
}

impl Seed {
    pub fn value(&self) -> i128 {
        self.story * STORY
            + self.playthrough * PLAYTHROUGH
            + self.at * AT
            + self.sequence * SEQUENCE
            + self.kind * KIND
    }

    /// `Roll.generator`: a fresh generator for one roll.
    pub fn generator(&self) -> Random {
        Random::new(self.value())
    }
}

/// One die: 1..=sides.
pub fn die(sides: i64, rng: &mut Random) -> i64 {
    rng.range(1, sides)
}

/// `count` dice added.
///
/// # Panics
/// When `count` is below one, as Ruby raises.
pub fn pool(count: i64, sides: i64, rng: &mut Random) -> i64 {
    assert!(count >= 1, "a pool is at least one die");
    (0..count).map(|_| die(sides, rng)).sum()
}

/// The index of one of `len` equally likely choices.
///
/// # Panics
/// When there is nothing to choose from.
pub fn one_of(len: usize, rng: &mut Random) -> usize {
    assert!(len > 0, "nothing to choose from");
    rng.below(len as u64) as usize
}

/// The index of one of `len` choices weighted by `weights`, from one draw.
/// Weights past `len` are ignored, missing ones count as 0, negatives are
/// clamped to 0, and a total of 0 falls back to an even draw.
pub fn weighted_one_of(len: usize, weights: &[i64], rng: &mut Random) -> usize {
    assert!(len > 0, "nothing to choose from");
    let weights: Vec<i64> = weights.iter().take(len).map(|w| (*w).max(0)).collect();
    let total: i64 = weights.iter().sum();
    if total <= 0 {
        return one_of(len, rng);
    }
    let mut target = rng.range(1, total);
    for index in 0..len {
        target -= weights.get(index).copied().unwrap_or(0);
        if target <= 0 {
            return index;
        }
    }
    len - 1
}
