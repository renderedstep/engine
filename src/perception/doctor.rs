//! Manual-only diagnostics. Missing placement is never repaired from prose.
use super::state::{indoor_floor, State};
use crate::noticed::Finding;
use crate::records::{id, int, Records};

pub fn findings(records: &Records, story: i64) -> Vec<Finding> {
    let mut found = Vec::new();
    for game in records.select("playthroughs", |r| int(r, "story_id") == Some(story)) {
        let mut add = |code, severity, message| {
            found.push(Finding {
                code,
                severity,
                message,
                remedy: "manual",
                subject: ("playthroughs", id(game)),
            })
        };
        let state = match State::read(game) {
            Ok(None) => continue,
            Err(why) => {
                add("invalid_perception_state", "error", why);
                continue;
            }
            Ok(Some(state)) => state,
        };
        match state.player {
            None => add(
                "unknown_player_stance",
                "warning",
                "Player position or facing is not recorded; relative view is unavailable.".into(),
            ),
            Some(s) => {
                if Some(s.room) != int(game, "current_location_id") {
                    // During an interrupted crossing this is legitimate only
                    // while its entry effect blocks later commands.
                    let pending = records
                        .select("playthrough_commands", |r| {
                            int(r, "playthrough_id") == Some(id(game))
                        })
                        .iter()
                        .any(|r| {
                            crate::command::blocks_later(r)
                                && r.get("journal")
                                    .and_then(|j| j.get("steps"))
                                    .and_then(|s| s.get("perception_entry"))
                                    .is_some()
                        });
                    if !pending {
                        add(
                            "stance_room_mismatch",
                            "error",
                            "Recorded stance names a different room from the game.".into(),
                        );
                    }
                }
                if !records
                    .find("locations", s.room)
                    .and_then(|r| indoor_floor(records, r))
                    .is_some_and(|r| r.contains(s.cell()))
                {
                    add(
                        "invalid_player_cell",
                        "error",
                        "Player cell is not on a recorded indoor floor.".into(),
                    );
                }
            }
        }
        for (person, position) in state.people {
            match position {
                None => add(
                    "unknown_person_cell",
                    "warning",
                    format!("Person {person} has no recorded cell."),
                ),
                Some(p) => {
                    if !records
                        .find("locations", p.room)
                        .and_then(|r| indoor_floor(records, r))
                        .is_some_and(|r| r.contains(p.cell()))
                    {
                        add(
                            "invalid_person_cell",
                            "error",
                            format!("Person {person} has a cell outside its recorded floor."),
                        );
                    }
                }
            }
        }
    }
    found
}
