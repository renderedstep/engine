//! How many people a room holds (`Location::Population`).
//!
//! Alone among the rolls, this one is seeded from names rather than rows:
//! the CRC32 of the story's title and the CRC32 of the room's natural key.
//! A re-loaded world is the same place with new row ids, so a row id would
//! give a room a new crowd on every load (and the realization bench, which
//! stages a fresh copy of a world per case, a new prompt every time). The
//! story's title is what a re-loaded world keeps, and it keeps two worlds
//! with a room of one name apart: every generated town has a "the square",
//! and without the title they would all hold the same crowd. Two games of
//! one world share their rooms' counts, as they share the rooms.
//!
//! An empty title checksums to 0, the seed this roll had before it took the
//! story in, so a case that names no story rolls as it always did.

use crate::random::Random;
use crate::roll::{self, Seed};
use crate::text::{crc32, natural_key};

pub const BANDS: [(&str, &[i64]); 3] = [
    ("nobody", &[0]),
    ("a person or two", &[1, 1, 2]),
    ("a crowd", &[2, 3, 3]),
];
pub const ROLLED: [&str; 4] = ["nobody", "nobody", "a person or two", "a crowd"];
pub const LEADING_ARTICLE: &str = r"\A(?:the|a|an)\s+";

/// `Population.key_for`: the CRC32 of the name's natural key.
pub fn key_for(name: &str) -> u32 {
    crc32(natural_key(name).as_bytes())
}

/// `Population.story_key_for`: the CRC32 of the story's title.
pub fn story_key_for(title: &str) -> u32 {
    crc32(title.as_bytes())
}

pub fn generator_for(story_title: &str, name: &str) -> Random {
    Seed {
        story: story_key_for(story_title).into(),
        sequence: key_for(name).into(),
        kind: roll::POPULATION,
        ..Seed::default()
    }
    .generator()
}

fn band(label: &str) -> Option<&'static [i64]> {
    BANDS
        .iter()
        .find(|(name, _)| *name == label)
        .map(|(_, counts)| *counts)
}

/// `Population.label_for`: the stored word if it is one, otherwise rolled.
pub fn label_for(stored: Option<&str>, rng: &mut Random) -> &'static str {
    if let Some((name, _)) = stored.and_then(|s| BANDS.iter().find(|(name, _)| *name == s)) {
        return name;
    }
    ROLLED[roll::one_of(ROLLED.len(), rng)]
}

/// `Population.draw`: a head count from a label's band.
///
/// # Panics
/// When `label` is not one of the bands.
pub fn draw(label: &str, rng: &mut Random) -> i64 {
    let counts = band(label).expect("a population label");
    counts[roll::one_of(counts.len(), rng)]
}

/// The label and head count for a room, both from one generator.
pub fn for_room(story_title: &str, name: &str, stored: Option<&str>) -> (&'static str, i64) {
    let mut rng = generator_for(story_title, name);
    let label = label_for(stored, &mut rng);
    (label, draw(label, &mut rng))
}

#[cfg(test)]
mod tests {
    use super::{for_room, generator_for};

    #[test]
    fn a_room_of_one_name_rolls_apart_in_two_worlds() {
        let draws = |title: &str| -> Vec<i64> {
            (0..8)
                .map(|_| generator_for(title, "the square").range(0, 1_000_000))
                .collect()
        };
        assert_eq!(draws("Harrowgate"), draws("Harrowgate"));
        assert_ne!(draws("Harrowgate"), draws("Saltmere"));
        assert_ne!(draws("Harrowgate"), draws(""));
    }

    #[test]
    fn a_room_rolls_the_same_in_every_game_of_its_world() {
        assert_eq!(
            for_room("Harrowgate", "The Square", None),
            for_room("Harrowgate", "the square", None)
        );
    }
}
