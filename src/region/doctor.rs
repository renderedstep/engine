//! Manual-only findings. Reading these never repairs saved geometry.
use super::{shaped, Region};
use crate::boxes::{Box, Spot};
use crate::noticed::Finding;
use crate::records::{id, int, Records};

pub fn findings(records: &Records, story: i64) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut add = |code, message, subject| {
        found.push(Finding {
            code,
            severity: "error",
            message,
            remedy: "manual",
            subject,
        })
    };
    let rows = records.select("locations", |r| int(r, "story_id") == Some(story));
    let mut valid = Vec::new();
    for room in &rows {
        match Region::of(room) {
            Ok(Some(region)) => valid.push((*room, region)),
            Err(why) if shaped(room) => add("invalid_floor_shape", why, ("locations", id(room))),
            _ => (),
        }
    }
    for (i, (room, region)) in valid.iter().enumerate() {
        if shaped(room) {
            if !region.has_clearance(crate::interior::MINIMUM_SIDE) {
                add(
                    "narrow_floor_shape",
                    "Floor has a neck or strip narrower than three paces.".into(),
                    ("locations", id(room)),
                );
            }
            if let Some(parent) =
                int(room, "parent_location_id").and_then(|p| records.find("locations", p))
            {
                if let Some((width, depth)) = int(parent, "width").zip(int(parent, "depth")) {
                    let shape = parent
                        .get("floor_shape")
                        .filter(|v| !v.is_null())
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    if let Ok(footprint) = Region::new(
                        Box {
                            x: 0,
                            y: 0,
                            z: region.bounds().z,
                            width,
                            depth,
                        },
                        shape,
                    ) {
                        if !region.inside(&footprint) {
                            add(
                                "floor_outside_parent",
                                "Occupied floor extends outside the parent's footprint.".into(),
                                ("locations", id(room)),
                            );
                        }
                    }
                }
            } else {
                add(
                    "shape_without_parent",
                    "Shaped rooms need a parent coordinate plane.".into(),
                    ("locations", id(room)),
                );
            }
        }
        for (other, far) in &valid[i + 1..] {
            if (shaped(room) || shaped(other))
                && int(room, "parent_location_id").is_some()
                && int(room, "parent_location_id") == int(other, "parent_location_id")
                && region.overlaps(far)
            {
                add(
                    "occupied_floor_overlap",
                    format!("Occupied floor overlaps location {}.", id(other)),
                    ("locations", id(room)),
                );
            }
        }
        if !shaped(room) {
            continue;
        }
        for table in ["items", "characters"] {
            for record in records.select(table, |r| {
                int(r, "location_id") == Some(id(room))
                    && (table != "items" || int(r, "character_id").is_none())
            }) {
                if let Some((x, y)) = int(record, "x").zip(int(record, "y")) {
                    if !region.contains(Spot { x, y }) {
                        add(
                            "outside_occupied_floor",
                            "Position is outside the room's occupied floor.".into(),
                            (table, id(record)),
                        );
                    }
                } else if int(record, "x").is_some() || int(record, "y").is_some() {
                    add(
                        "partial_floor_position",
                        "Position has only one coordinate.".into(),
                        (table, id(record)),
                    );
                }
            }
        }
    }
    for edge in records.table("location_connections") {
        let a = valid
            .iter()
            .find(|(r, _)| Some(id(r)) == int(edge, "location_id"));
        let b = valid
            .iter()
            .find(|(r, _)| Some(id(r)) == int(edge, "connected_location_id"));
        let (Some((ar, a)), Some((br, b))) = (a, b) else {
            continue;
        };
        if !(shaped(ar) || shaped(br))
            || int(ar, "parent_location_id").is_none()
            || int(ar, "parent_location_id") != int(br, "parent_location_id")
        {
            continue;
        }
        if a.bounds().z == b.bounds().z {
            if a.door(b).is_none() {
                add(
                    "door_without_shared_floor_wall",
                    "No shared boundary segment is at least one doorway long.".into(),
                    ("location_connections", id(edge)),
                );
            }
        } else if !a.shares_ground(b) {
            add(
                "stairs_without_occupied_overlap",
                "Stairs have no occupied floor overlap.".into(),
                ("location_connections", id(edge)),
            );
        }
    }
    // Within each shaped place, directed exits must reach every room from
    // its first room. Outside ways are intentionally not coordinate edges.
    let mut parents: Vec<i64> = valid
        .iter()
        .filter(|(r, _)| shaped(r))
        .filter_map(|(r, _)| int(r, "parent_location_id"))
        .collect();
    parents.sort_unstable();
    parents.dedup();
    for parent in parents {
        let rooms: Vec<i64> = valid
            .iter()
            .filter(|(r, _)| int(r, "parent_location_id") == Some(parent))
            .map(|(r, _)| id(r))
            .collect();
        let mut reached = vec![rooms[0]];
        let mut i = 0;
        while i < reached.len() {
            for edge in records.select("location_connections", |e| {
                int(e, "location_id") == Some(reached[i])
            }) {
                if let Some(to) = int(edge, "connected_location_id")
                    .filter(|to| rooms.contains(to) && !reached.contains(to))
                {
                    reached.push(to);
                }
            }
            i += 1;
        }
        for room in rooms.into_iter().filter(|r| !reached.contains(r)) {
            add(
                "unreachable_shaped_room",
                "Room cannot be reached from the place's entry through its exits.".into(),
                ("locations", room),
            );
        }
    }
    found
}
