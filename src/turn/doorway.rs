//! Doorways written and moved on the database and the records together,
//! with or without a game being played: a building's ways in moved onto
//! its doorstep rooms as it is laid out (`told::realize`), and a town's ways
//! in and anchors moved onto its streets (`town`), whether that happens on
//! the turn somebody first walks in or as the world is loaded.

use crate::arrival::travel_minutes;
use crate::engine::Error;
use crate::model::Failure;
use crate::records::{id, int, Records, Row};
use crate::store::Store;
use serde_json::Value;

/// `LocationConnection::DISTANCES`' words.
pub(crate) const DISTANCES: [&str; 5] = [
    "adjacent",
    "a short walk",
    "across the district",
    "a long journey",
    "days away",
];

/// The database and the records it was read into, written together: what a
/// turn's own `insert` and `update` do, on whatever holds both.
pub(crate) struct Rows<'a> {
    pub(crate) store: &'a Store,
    pub(crate) records: &'a mut Records,
}

impl Rows<'_> {
    pub(crate) fn insert(&mut self, table: &str, values: Vec<(&str, Value)>) -> Result<Row, Error> {
        let row = self.store.insert(table, &values)?;
        self.records.push(table, row.clone());
        Ok(row)
    }

    pub(crate) fn update(
        &mut self,
        table: &str,
        id: i64,
        values: Vec<(&str, Value)>,
    ) -> Result<(), Error> {
        let written = self.store.update(table, id, &values)?;
        for (column, value) in written {
            self.records.set(table, id, &column, value);
        }
        Ok(())
    }

    pub(crate) fn delete(&mut self, table: &str, id: i64) -> Result<(), Error> {
        self.store.delete(table, id)?;
        self.records.remove(table, id);
        Ok(())
    }

    /// How many doorways lead out of `location`.
    pub(crate) fn exits_from(&self, location: i64) -> usize {
        self.records
            .select("location_connections", |edge| {
                int(edge, "location_id") == Some(location)
            })
            .len()
    }
}

/// `#connect!` with the columns a moved doorway carries (`carried`): one
/// directed doorway, refused whole when its labels are not words the engine
/// has (`UnusableExitLabel`); the doorway written, or none when it was
/// already there.
pub(crate) fn connect_carrying(
    rows: &mut Rows,
    from: i64,
    to: i64,
    distance: &str,
    method: &str,
    carried: Vec<(&'static str, Value)>,
) -> Result<Option<i64>, Error> {
    let exists = rows
        .records
        .first("location_connections", |edge| {
            int(edge, "location_id") == Some(from) && int(edge, "connected_location_id") == Some(to)
        })
        .is_some();
    if exists {
        return Ok(None);
    }
    if !DISTANCES.contains(&distance) || travel_minutes(distance, method).is_none() {
        return Err(Error::Model(Failure::Rejected(format!(
            "an exit labelled {distance:?} by {method:?} is not one the engine can walk"
        ))));
    }
    let mut values = vec![
        ("location_id", Value::from(from)),
        ("connected_location_id", Value::from(to)),
        ("distance", Value::from(distance)),
        ("travel_method", Value::from(method)),
    ];
    let time = super::travel_time(&values);
    values.push(("time_to_travel", time));
    values.extend(carried);
    let written = id(&rows.insert("location_connections", values)?);
    record_doors(rows, from, Some(written))?;
    Ok(Some(written))
}

/// Writes the door of the way `only` out of `room`, or of every way out of
/// it that keeps none, when `room` stands on its own, has its box and the
/// database has the door columns (`layout::DOOR_COLUMNS`). A way written
/// before that, in a stored world, keeps no cell and has its door worked
/// out on every read; recording the doors of the ways being written is what
/// keeps those where they were drawn.
pub(crate) fn record_doors(rows: &mut Rows, room: i64, only: Option<i64>) -> Result<(), Error> {
    use crate::layout;
    if !layout::DOOR_COLUMNS
        .iter()
        .all(|column| rows.store.has_column("location_connections", column))
    {
        return Ok(());
    }
    let Some(row) = rows.records.find("locations", room) else {
        return Ok(());
    };
    if !layout::stands_alone(row)
        || crate::plan::box_of(row).is_none()
        || crate::town::is_town(rows.records, room)
    {
        return Ok(());
    }
    let story = int(row, "story_id").unwrap_or_default();
    for door in layout::unrecorded(rows.records, story, row)
        .into_iter()
        .filter(|door| only.is_none_or(|way| door.way == way))
    {
        rows.update(
            "location_connections",
            door.way,
            vec![
                ("door_wall", Value::from(door.wall)),
                ("door_x", Value::from(door.cell.x)),
                ("door_y", Value::from(door.cell.y)),
            ],
        )?;
    }
    Ok(())
}

/// Every place a doorway of `location` leads to or comes from, once each,
/// in the order its rows were written, with the first row's distance and
/// travel method.
pub(crate) fn ways_of(records: &Records, location: i64) -> Vec<(i64, String, String)> {
    let mut ways: Vec<(i64, String, String)> = Vec::new();
    for edge in records.select("location_connections", |edge| {
        int(edge, "location_id") == Some(location)
            || int(edge, "connected_location_id") == Some(location)
    }) {
        let far = if int(edge, "location_id") == Some(location) {
            int(edge, "connected_location_id")
        } else {
            int(edge, "location_id")
        };
        let Some(far) = far else { continue };
        if !ways.iter().any(|(known, _, _)| *known == far) {
            ways.push((
                far,
                crate::records::string(edge, "distance").to_string(),
                crate::records::string(edge, "travel_method").to_string(),
            ));
        }
    }
    ways
}

/// Moves the doorway between `location` and `neighbour`, both ways, onto
/// the room `onto` picks once the old rows are gone, keeping what each side
/// carried: its barrier and key, its hazard, and every game's passage
/// opened through it and toll paid crossing it. With no room picked, the
/// doorway is dropped.
pub(crate) fn move_doorway(
    rows: &mut Rows,
    location: i64,
    neighbour: i64,
    (distance, method): (&str, &str),
    onto: impl FnOnce(&Rows) -> Option<i64>,
) -> Result<(), Error> {
    let sides = [(location, neighbour), (neighbour, location)]
        .map(|(from, to)| doorway_side(rows.records, from, to, (to, from)));
    for toll in sides.iter().flat_map(|side| &side.tolls) {
        rows.update(
            "playthrough_tolls",
            *toll,
            vec![("location_connection_id", Value::Null)],
        )?;
    }
    let doomed: Vec<i64> = rows
        .records
        .select("location_connections", |edge| {
            let (from, to) = (int(edge, "location_id"), int(edge, "connected_location_id"));
            (from == Some(location) && to == Some(neighbour))
                || (from == Some(neighbour) && to == Some(location))
        })
        .iter()
        .map(|edge| id(edge))
        .collect();
    for edge in doomed {
        for passage in rows
            .records
            .select("playthrough_passages", |passage| {
                int(passage, "location_connection_id") == Some(edge)
            })
            .into_iter()
            .map(id)
            .collect::<Vec<_>>()
        {
            rows.records.remove("playthrough_passages", passage);
        }
        rows.delete("location_connections", edge)?;
    }
    let Some(room) = onto(rows) else {
        return Ok(());
    };
    let [outward, inward] = sides;
    for ((from, to, left), side) in [
        ((room, neighbour, location), outward),
        ((neighbour, room, neighbour), inward),
    ] {
        let mut values = side.values;
        if from == left {
            values.extend(side.door);
        }
        let Some(written) = connect_carrying(rows, from, to, distance, method, values)? else {
            continue;
        };
        for mut opening in side.passages {
            opening.push(("location_connection_id", Value::from(written)));
            rows.insert("playthrough_passages", opening)?;
        }
        for toll in side.tolls {
            rows.update(
                "playthrough_tolls",
                toll,
                vec![("location_connection_id", Value::from(written))],
            )?;
        }
    }
    Ok(())
}

/// One side of a doorway about to be moved, `from` to `to`: its barrier,
/// its key, its hazard, and the passages and tolls of every game that went
/// through it. A side that was never written is made from the way back
/// (`back`), with no hazard and nothing gone through it.
fn doorway_side(records: &Records, from: i64, to: i64, back: (i64, i64)) -> Side {
    let row = |(from, to): (i64, i64)| {
        records
            .first("location_connections", |edge| {
                int(edge, "location_id") == Some(from)
                    && int(edge, "connected_location_id") == Some(to)
            })
            .cloned()
    };
    let own = row((from, to));
    let Some(source) = own.clone().or_else(|| row(back)) else {
        return Side::default();
    };
    let mut columns = vec!["barrier", "key_template_id"];
    if own.is_some() {
        columns.extend(["hazard", "hazard_die"]);
    }
    let values = columns
        .into_iter()
        .map(|column| (column, source.get(column).cloned().unwrap_or(Value::Null)))
        .collect();
    let Some(own) = own else {
        return Side {
            values,
            ..Side::default()
        };
    };
    let door = crate::layout::DOOR_COLUMNS
        .iter()
        .filter(|column| own.contains_key(**column))
        .map(|column| (*column, own.get(*column).cloned().unwrap_or(Value::Null)))
        .collect();
    let through = |table: &str| {
        records.select(table, |row| {
            int(row, "location_connection_id") == Some(id(&own))
        })
    };
    Side {
        values,
        door,
        passages: through("playthrough_passages")
            .into_iter()
            .map(|passage| {
                super::PASSAGE_COLUMNS
                    .iter()
                    .map(|column| {
                        (
                            *column,
                            passage.get(*column).cloned().unwrap_or(Value::Null),
                        )
                    })
                    .collect()
            })
            .collect(),
        tolls: through("playthrough_tolls").into_iter().map(id).collect(),
    }
}

/// One side of a doorway as it is moved onto a room.
#[derive(Default)]
struct Side {
    values: Vec<(&'static str, Value)>,
    passages: Vec<Vec<(&'static str, Value)>>,
    tolls: Vec<i64>,
    /// The door the way kept in the room it leaves, when the database has
    /// the columns; it stays with the way only while the way leaves that
    /// same room.
    door: Vec<(&'static str, Value)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::Spot;
    use crate::interior::WALKING;
    use crate::records::text;

    const DOOR_COLUMNS: &str = r#"ALTER TABLE "location_connections" ADD "door_wall" varchar;
ALTER TABLE "location_connections" ADD "door_x" integer;
ALTER TABLE "location_connections" ADD "door_y" integer;"#;

    /// The salt assizes' world with the door columns added and three rooms
    /// standing on their own written into its story, no way joining them.
    fn world() -> (Store, Records, [i64; 3]) {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let world = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("parity/worlds/the-salt-assizes.sql"),
        )
        .unwrap();
        conn.execute_batch(&world).unwrap();
        conn.execute_batch(DOOR_COLUMNS).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES ('29990101000000')",
            [],
        )
        .unwrap();
        let store = Store::from_connection(conn).unwrap();
        let records = store.load().unwrap();
        let story = id(records.table("stories").first().unwrap());
        let mut records = records;
        let mut rows = Rows {
            store: &store,
            records: &mut records,
        };
        let rooms: Vec<i64> = ["The Green", "The Lane", "The Quay"]
            .into_iter()
            .map(|name| {
                id(&rows
                    .insert(
                        "locations",
                        vec![
                            ("story_id", Value::from(story)),
                            ("name", Value::from(name)),
                            ("x", Value::from(0)),
                            ("y", Value::from(0)),
                            ("z", Value::from(0)),
                            ("width", Value::from(8)),
                            ("depth", Value::from(6)),
                        ],
                    )
                    .unwrap())
            })
            .collect();
        (store, records, [rooms[0], rooms[1], rooms[2]])
    }

    fn door_of(
        records: &Records,
        from: i64,
        to: i64,
    ) -> (Option<String>, Option<i64>, Option<i64>) {
        let edge = records
            .first("location_connections", |edge| {
                int(edge, "location_id") == Some(from)
                    && int(edge, "connected_location_id") == Some(to)
            })
            .expect("a way");
        (
            text(edge, "door_wall").map(str::to_string),
            int(edge, "door_x"),
            int(edge, "door_y"),
        )
    }

    #[test]
    fn a_way_written_from_a_lone_room_records_its_own_door_and_leaves_the_stored_ways_alone() {
        let (store, mut records, [first, other, stored]) = world();
        let mut rows = Rows {
            store: &store,
            records: &mut records,
        };
        // A way stored before the door columns were used.
        rows.insert(
            "location_connections",
            vec![
                ("location_id", Value::from(first)),
                ("connected_location_id", Value::from(stored)),
                ("distance", Value::from("adjacent")),
                ("travel_method", Value::from("walking")),
                ("time_to_travel", Value::from("about a minute")),
            ],
        )
        .unwrap();
        connect_carrying(&mut rows, first, other, "adjacent", WALKING, Vec::new()).unwrap();
        let room = crate::plan::box_of(rows.records.find("locations", first).unwrap()).unwrap();
        let (wall, x, y) = door_of(rows.records, first, other);
        let cell = Spot {
            x: x.expect("a recorded x"),
            y: y.expect("a recorded y"),
        };
        assert!(crate::layout::wall_cells(&room, &wall.expect("a recorded wall")).contains(&cell));
        for edge in rows.records.table("location_connections") {
            if int(edge, "location_id") != Some(first)
                || int(edge, "connected_location_id") == Some(other)
            {
                continue;
            }
            assert_eq!(text(edge, "door_wall"), None, "a stored way keeps no cell");
        }
    }

    #[test]
    fn a_doorway_moved_onto_another_room_keeps_the_door_of_the_side_that_stays_in_its_room() {
        let (store, mut records, [first, other, onto]) = world();
        let mut rows = Rows {
            store: &store,
            records: &mut records,
        };
        for (from, to) in [(first, other), (other, first)] {
            connect_carrying(&mut rows, from, to, "adjacent", WALKING, Vec::new()).unwrap();
        }
        let stays = door_of(rows.records, other, first);
        assert!(stays.0.is_some());
        move_doorway(&mut rows, first, other, ("adjacent", WALKING), |_| {
            Some(onto)
        })
        .unwrap();
        assert_eq!(door_of(rows.records, other, onto), stays);
        let (wall, x, y) = door_of(rows.records, onto, other);
        assert!(
            wall.is_some() && x.is_some() && y.is_some(),
            "the new side records its own"
        );
    }
}
