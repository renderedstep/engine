//! A town laid out and written, with no model: its streets and square as
//! rooms of it, the doorways between them, its ways in moved onto its
//! first rooms, each building it anchors moved onto the street it was
//! drawn, and a lot on every frontage left (`crate::town`). It is written
//! once, for the world: as the world is loaded (`Engine::lay_out_towns`),
//! or failing that on the turn somebody first walks into the town
//! (`told::realize`). Either way the same town is drawn.

use super::doorway;
pub(crate) use super::doorway::Rows;
use crate::engine::Error;
use crate::interior::{Place, WALKING};
use crate::plan::box_of;
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::store::{PLOTS as TOWN_PLOTS, TOWNS};
use crate::text::natural_key;
use crate::town;
use serde_json::Value;

/// One town as it was laid out, by row id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaidTown {
    pub location: i64,
    pub name: String,
    /// Its streets and square, first to last; the first is where its ways
    /// in arrive.
    pub streets: Vec<i64>,
    /// Each way into the town, and the street it now arrives on; none when
    /// no street had a doorway for it, and the doorway was left where it was.
    pub ways_in: Vec<(i64, Option<i64>)>,
    /// Each building the town anchors, and the street it now fronts; none
    /// when no street had a doorway for it, and the building was left where
    /// it was.
    pub anchors: Vec<(i64, Option<i64>)>,
    /// The lots dealt onto the frontages left.
    pub lots: Vec<i64>,
    /// The rooms of a building laid out before its town had a plan whose
    /// box moved when the building was turned to its plot's frontage.
    pub moved: Vec<i64>,
}

/// The town row of a place, if it is a town.
pub(crate) fn town_of(records: &Records, location: i64) -> Option<&Row> {
    records.first(TOWNS, |town| int(town, "location_id") == Some(location))
}

/// Whether a town's streets are written: any room of it with a box.
pub(crate) fn laid_out(records: &Records, location: i64) -> bool {
    records
        .first("locations", |room| {
            int(room, "parent_location_id") == Some(location) && box_of(room).is_some()
        })
        .is_some()
}

/// Lays out the town at `location` and writes it, or does nothing for a
/// place that is not a town or a town already laid out.
pub(crate) fn lay_out(rows: &mut Rows, location: i64) -> Result<Option<LaidTown>, Error> {
    let Some(town_row) = town_of(rows.records, location).cloned() else {
        return Ok(None);
    };
    if laid_out(rows.records, location) {
        return Ok(None);
    }
    let row = rows
        .records
        .find("locations", location)
        .cloned()
        .ok_or_else(|| Error::Database(format!("locations {location} is not there")))?;
    let story = int(&row, "story_id").unwrap_or_default();
    let name = string(&row, "name").to_string();
    let mut anchors: Vec<(i64, i64, String, String)> = Vec::new();
    let mut ways_in: Vec<(i64, String, String)> = Vec::new();
    for (neighbour, distance, method) in doorway::ways_of(rows.records, location) {
        match town::building_of(rows.records, neighbour) {
            Some(building) => anchors.push((building, neighbour, distance, method)),
            None => ways_in.push((neighbour, distance, method)),
        }
    }
    let mut children: Vec<i64> = rows
        .records
        .select("locations", |child| {
            int(child, "parent_location_id") == Some(location)
        })
        .into_iter()
        .map(id)
        .filter(|child| town::building_of(rows.records, *child) == Some(*child))
        .filter(|child| !anchors.iter().any(|(building, ..)| building == child))
        .collect();
    children.sort_unstable();
    for child in children {
        anchors.push((child, child, String::new(), String::new()));
    }
    anchors.sort_by_key(|(building, ..)| *building);
    ways_in.sort_by_key(|(neighbour, ..)| *neighbour);
    let place = Place {
        story_id: story,
        id: location,
        name: &name,
        clock: 0,
        existing_locations: 0,
        footprint: int(&row, "width").zip(int(&row, "depth")),
        kind: None,
        density: text(&row, "density"),
    };
    let anchor_ids: Vec<i64> = anchors.iter().map(|(building, ..)| *building).collect();
    let designed = town::designed_plan(rows.records, &town_row, place.footprint, &anchor_ids);
    let laid = match &designed {
        Some((plan, _)) => town::lay_out_plan(&place, plan, ways_in.len(), anchors.len()),
        None => {
            let plan = town::Town {
                streets: int(&town_row, "streets").unwrap_or_default(),
                square: flag(&town_row, "square"),
            };
            town::lay_out(&place, &plan, ways_in.len(), anchors.len())
        }
    };
    rows.update(
        "locations",
        location,
        vec![
            ("width", Value::from(laid.layout.footprint.0)),
            ("depth", Value::from(laid.layout.footprint.1)),
        ],
    )?;
    let mut streets = Vec::new();
    for room in &laid.layout.rooms {
        let bounds = room.bounds;
        let kind = room.kind.unwrap_or(town::STREET);
        let values = vec![
            ("story_id", Value::from(story)),
            ("name", Value::from(room.name.as_str())),
            (
                "teaser",
                Value::from(town::street_teaser(kind, &name, &bounds)),
            ),
            ("detail_level", Value::from("stub")),
            ("danger", Value::from(room.danger)),
            ("parent_location_id", Value::from(location)),
            ("x", Value::from(bounds.x)),
            ("y", Value::from(bounds.y)),
            ("z", Value::from(bounds.z)),
            ("width", Value::from(bounds.width)),
            ("depth", Value::from(bounds.depth)),
            ("kind", Value::from(kind)),
            (
                "density",
                room.density.as_deref().map_or(Value::Null, Value::from),
            ),
        ];
        streets.push(id(&rows.insert("locations", values)?));
    }
    for edge in &laid.layout.edges {
        doorway::connect_carrying(
            rows,
            streets[edge.from],
            streets[edge.to],
            edge.distance,
            edge.travel_method,
            Vec::new(),
        )?;
    }
    let mut arrived = Vec::new();
    for ((neighbour, distance, method), landed) in ways_in.iter().zip(&laid.ways_in) {
        let street = landed.map(|room| streets[room]);
        if let Some(street) = street {
            doorway::move_doorway(rows, location, *neighbour, (distance, method), |_| {
                Some(street)
            })?;
        }
        arrived.push((*neighbour, street));
    }
    let mut fronted = Vec::new();
    for ((building, neighbour, distance, method), drawn) in anchors.iter().zip(&laid.frontages) {
        let street = drawn.map(|room| streets[room]);
        if let Some(street) = street {
            if distance.is_empty() {
                let entry = way_in(rows.records, *building);
                for (from, to) in [(street, entry), (entry, street)] {
                    doorway::connect_carrying(rows, from, to, "adjacent", WALKING, Vec::new())?;
                }
            } else {
                doorway::move_doorway(rows, location, *neighbour, (distance, method), |_| {
                    Some(street)
                })?;
            }
        }
        fronted.push((*building, street));
    }
    let mut lots = Vec::new();
    // Each lot is named once every lot is dealt, when the town's count of
    // its kind is known: "the {kind}" for the only one, "the first {kind}"
    // on for several, the next along when the name is refused; past the
    // table, the town's own count, as lots were named before.
    let alone = |kind: &str| laid.lots.iter().filter(|lot| lot.kind == kind).count() == 1;
    let mut ordinal: Vec<(&str, usize)> = Vec::new();
    let mut dealt: Vec<(&str, usize)> = Vec::new();
    for lot in &laid.lots {
        let next = match ordinal.iter_mut().find(|(kind, _)| *kind == lot.kind) {
            Some((_, next)) => next,
            None => {
                ordinal.push((lot.kind, 0));
                &mut ordinal.last_mut().expect("just pushed").1
            }
        };
        let first_time = *next == 0 && alone(lot.kind);
        let tabled = town::lot_names(lot.kind, first_time, *next)
            .into_iter()
            .enumerate()
            .find(|(_, candidate)| {
                !crate::realization::name_refused(rows.records, &row, None, candidate)
            });
        let offset = usize::from(first_time);
        let tabled = tabled.map(|(at, candidate)| {
            if at >= offset {
                *next += at - offset + 1;
            }
            candidate
        });
        let lot_name = match tabled {
            Some(candidate) => candidate,
            None => loop {
                let count = match dealt.iter_mut().find(|(kind, _)| *kind == lot.kind) {
                    Some((_, count)) => {
                        *count += 1;
                        *count
                    }
                    None => {
                        dealt.push((lot.kind, 1));
                        1
                    }
                };
                let candidate = town::lot_name(&name, lot.kind, count);
                let key = natural_key(&candidate);
                let taken = rows
                    .records
                    .first("locations", |other| {
                        int(other, "story_id") == Some(story)
                            && natural_key(string(other, "name")) == key
                    })
                    .is_some();
                if !taken {
                    break candidate;
                }
            },
        };
        let values = vec![
            ("story_id", Value::from(story)),
            ("name", Value::from(lot_name)),
            ("teaser", Value::from(town::lot_teaser(lot.kind, &name))),
            ("detail_level", Value::from("stub")),
            ("danger", Value::from(lot.danger)),
            ("parent_location_id", Value::from(location)),
            ("width", Value::from(lot.footprint.0)),
            ("depth", Value::from(lot.footprint.1)),
            ("kind", Value::from(lot.kind)),
        ];
        let built = id(&rows.insert("locations", values)?);
        let street = streets[lot.room];
        for (from, to) in [(street, built), (built, street)] {
            doorway::connect_carrying(rows, from, to, "adjacent", WALKING, Vec::new())?;
        }
        lots.push(built);
    }
    let mut moved = Vec::new();
    if let Some((_, plot_rows)) = &designed {
        for (plot, placed) in plot_rows.iter().zip(&laid.plots) {
            let mut values = vec![(
                "street_id",
                placed
                    .room
                    .map_or(Value::Null, |room| Value::from(streets[room])),
            )];
            if let Some(lot) = placed.lot {
                values.push(("building_id", Value::from(lots[lot])));
            }
            rows.update(TOWN_PLOTS, *plot, values)?;
        }
        for (building, street) in &fronted {
            if street.is_some() {
                moved.extend(face_laid_out(rows, *building)?);
            }
        }
    }
    Ok(Some(LaidTown {
        location,
        name,
        streets,
        ways_in: arrived,
        anchors: fronted,
        lots,
        moved,
    }))
}

/// A building laid out before its town had a plan, turned to the frontage
/// its plot gives it (`interior::face_boxes`) as one laid out after is:
/// its rooms mirrored in its own plane, the entry against the frontage
/// wall. Returns the rooms whose box moved, so whoever placed things and
/// people in them can place them again (the game's post-pull step). A
/// building with no plot, not laid out, or with a room of a drawn floor
/// shape (which a mirror of its box alone would leave behind) is left as
/// it is.
fn face_laid_out(rows: &mut Rows, building: i64) -> Result<Vec<i64>, Error> {
    let Some((wall, door)) = town::frontage_of(rows.records, building) else {
        return Ok(Vec::new());
    };
    let Some(row) = rows.records.find("locations", building) else {
        return Ok(Vec::new());
    };
    let Some(footprint) = int(row, "width").zip(int(row, "depth")) else {
        return Ok(Vec::new());
    };
    let mut rooms: Vec<&Row> = rows.records.select("locations", |room| {
        int(room, "parent_location_id") == Some(building) && box_of(room).is_some()
    });
    if rooms.is_empty()
        || rooms
            .iter()
            .any(|room| !room.get("floor_shape").is_none_or(Value::is_null))
    {
        return Ok(Vec::new());
    }
    rooms.sort_by_key(|room| id(room));
    let ids: Vec<i64> = rooms.iter().map(|room| id(room)).collect();
    let before: Vec<_> = rooms.iter().filter_map(|room| box_of(room)).collect();
    let mut after = before.clone();
    crate::interior::face_boxes(&mut after, footprint, wall, door);
    let mut moved = Vec::new();
    for ((room, was), now) in ids.into_iter().zip(before).zip(after) {
        if was != now {
            rows.update(
                "locations",
                room,
                vec![("x", Value::from(now.x)), ("y", Value::from(now.y))],
            )?;
            moved.push(room);
        }
    }
    Ok(moved)
}

/// Every town of `story` with no streets yet, laid out and written, in id
/// order.
pub(crate) fn lay_out_all(rows: &mut Rows, story: i64) -> Result<Vec<LaidTown>, Error> {
    let mut towns: Vec<i64> = rows
        .records
        .table(TOWNS)
        .iter()
        .filter_map(|town| int(town, "location_id"))
        .filter(|location| {
            rows.records
                .find("locations", *location)
                .is_some_and(|row| int(row, "story_id") == Some(story))
        })
        .collect();
    towns.sort_unstable();
    let mut laid = Vec::new();
    for location in towns {
        laid.extend(lay_out(rows, location)?);
    }
    Ok(laid)
}

/// `Location::Interior.way_in` of a building: its first room once it is
/// laid out, and itself before.
fn way_in(records: &Records, building: i64) -> i64 {
    records
        .first("locations", |room| {
            int(room, "parent_location_id") == Some(building) && box_of(room).is_some()
        })
        .map_or(building, id)
}
