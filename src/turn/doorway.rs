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
    record_doors(rows, from)?;
    Ok(Some(written))
}

/// Writes the door of every way out of `room` that keeps none, when `room`
/// stands on its own, has its box and the database has the door columns
/// (`layout::DOOR_COLUMNS`); a database without them keeps its doors worked
/// out on every read. Rolling them the moment the room has a box and a way
/// out is what keeps a door where it was drawn.
pub(crate) fn record_doors(rows: &mut Rows, room: i64) -> Result<(), Error> {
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
    for door in layout::unrecorded(rows.records, story, row) {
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
    for ((from, to), side) in [((room, neighbour), outward), ((neighbour, room), inward)] {
        let Some(written) = connect_carrying(rows, from, to, distance, method, side.values)? else {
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
    let through = |table: &str| {
        records.select(table, |row| {
            int(row, "location_connection_id") == Some(id(&own))
        })
    };
    Side {
        values,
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
}
