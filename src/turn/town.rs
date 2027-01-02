//! A town laid out and written: its streets and square as rooms of it, the
//! doorways between them, its ways in moved onto its first rooms, each
//! building it anchors moved onto the street it was drawn, and a lot on
//! every frontage left (`crate::town`). It is written once, for the world:
//! as the world is loaded (`Engine::lay_out_towns`, or
//! `Engine::lay_out_towns_naming`), or failing that on the turn somebody
//! first walks into the town (`told::realize`). Either way the same town is
//! drawn. The one model call is the map creator's (`crate::map_creator`),
//! which decides a town with no plan before it is drawn, where a namer is
//! given; the town is then drawn from its picks (`crate::town_map`), and
//! with no namer or no answer in the one shape (`crate::town_generator`).
//!
//! A ROOM THE WORLD HOLDS CAN BE A STRIP OF ITS TOWN'S PLAN. A designed
//! strip named for a room of the story standing on its own -- no parent,
//! not a building, a floor or a town (`adoptable`) -- is laid out as that
//! room rather than beside it: the row is given the town as its parent and
//! the strip's box in the town's plane, and the sort of ground the strip is
//! when the row has none, and keeps its name, its words and its danger. Its
//! doorway to the town place, if it had one, is dropped, since it is now
//! one of the town's rooms and joined to the strips around it. Its box is a
//! new one in a new frame, so whatever the world placed in it is placed
//! again inside it here, from the same seed `Location::Placement` rolls --
//! on the post-pull step and on the turn alike, so a town walked into
//! before the step ran leaves nothing outside its room either -- and it is
//! said apart (`LaidTown::adopted`), so the step can place again a game's
//! own copy its new box no longer holds. A named strip that names no such room
//! is a new street under that name, or under its placeholder when the
//! story already holds a place of that name.

use super::doorway;
pub(crate) use super::doorway::Rows;
use crate::engine::Error;
use crate::interior::{Place, WALKING};
use crate::plan::box_of;
use crate::records::{flag, id, int, string, text, Records, Row};
use crate::store::{FLOORS, PLOTS as TOWN_PLOTS, TOWNS, TOWN_STRIPS};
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
    /// Each room the world held that a named strip moved into the town, the
    /// world's things and people in it already placed again.
    pub adopted: Vec<i64>,
}

/// The town row of a place, if it is a town.
pub(crate) fn town_of(records: &Records, location: i64) -> Option<&Row> {
    records.first(TOWNS, |town| int(town, "location_id") == Some(location))
}

/// The room of `story` a strip named `name` of the town at `town` is laid
/// out as: a location of that name standing on its own -- no parent, and
/// neither a building, a floor nor a town -- or none.
pub(crate) fn adoptable(records: &Records, story: i64, town: i64, name: &str) -> Option<i64> {
    let key = natural_key(name);
    records
        .first("locations", |row| {
            let here = id(row);
            here != town
                && int(row, "story_id") == Some(story)
                && natural_key(string(row, "name")) == key
                && int(row, "parent_location_id").is_none()
                && town_of(records, here).is_none()
                && records
                    .first(FLOORS, |floor| int(floor, "location_id") == Some(here))
                    .is_none()
                && !town::is_building(records, row)
        })
        .map(id)
}

/// Whether a town's streets are written: any room of it with a box.
pub(crate) fn laid_out(records: &Records, location: i64) -> bool {
    records
        .first("locations", |room| {
            int(room, "parent_location_id") == Some(location) && box_of(room).is_some()
        })
        .is_some()
}

/// What asks the map creator (`map_creator`): handed the rows and its
/// request, it answers what the model answered, or none to draw the town in
/// the one shape.
pub(crate) type Namer<'n> = &'n mut dyn FnMut(&mut Rows, &Value) -> Option<Value>;

/// Lays out the town at `location` and writes it, or does nothing for a
/// place that is not a town or a town already laid out. A town with no
/// designed plan is drawn one, which `namer`, where there is one, names
/// before any room of it is written; a designed plan is never named.
pub(crate) fn lay_out(
    rows: &mut Rows,
    location: i64,
    mut namer: Option<Namer>,
) -> Result<Option<LaidTown>, Error> {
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
    let mut designed = town::designed_plan(rows.records, &town_row, place.footprint, &anchor_ids);
    // Each named strip's room the world already holds, by strip; and the
    // ways in that are one of them, whose doorway to the town is dropped.
    let adopted: Vec<Option<i64>> = designed.as_ref().map_or_else(Vec::new, |(plan, _)| {
        plan.strips
            .iter()
            .map(|strip| {
                strip
                    .name
                    .as_deref()
                    .and_then(|named| adoptable(rows.records, story, location, named))
            })
            .collect()
    });
    let (taken_in, kept_in): (Vec<_>, Vec<_>) = ways_in
        .into_iter()
        .partition(|(neighbour, ..)| adopted.contains(&Some(*neighbour)));
    let ways_in = kept_in;
    let laid = match &designed {
        Some((plan, _)) => town::lay_out_plan(&place, plan, ways_in.len(), anchors.len()),
        None => {
            let count = town::Town {
                streets: int(&town_row, "streets").unwrap_or_default(),
                square: flag(&town_row, "square"),
            };
            let footprints: Vec<(i64, i64)> = anchor_ids
                .iter()
                .map(|building| {
                    rows.records
                        .find("locations", *building)
                        .and_then(|row| int(row, "width").zip(int(row, "depth")))
                        .unwrap_or(UNSIZED_ANCHOR)
                })
                .collect();
            let held: Vec<String> = rows
                .records
                .select("locations", |other| int(other, "story_id") == Some(story))
                .into_iter()
                .map(|other| natural_key(string(other, "name")))
                .collect();
            let taken = |candidate: &str| held.contains(&natural_key(candidate));
            let anchor_names: Vec<String> = anchor_ids
                .iter()
                .map(|building| {
                    rows.records
                        .find("locations", *building)
                        .map_or(String::new(), |row| string(row, "name").to_string())
                })
                .collect();
            let way_names: Vec<String> = ways_in
                .iter()
                .map(|(neighbour, ..)| {
                    rows.records
                        .find("locations", *neighbour)
                        .map_or(String::new(), |row| string(row, "name").to_string())
                })
                .collect();
            let anchor_kinds: Vec<String> = anchor_ids
                .iter()
                .filter_map(|building| rows.records.find("locations", *building))
                .filter_map(|row| text(row, "kind").map(str::to_string))
                .collect();
            // The map creator decides the town before it is drawn; an
            // answer that is no object, or none, draws the one shape.
            let picks = namer.as_mut().and_then(|namer| {
                let request = crate::map_creator::request(
                    rows.records,
                    &row,
                    &count,
                    &anchor_names,
                    &way_names,
                );
                namer(rows, &request)
                    .filter(Value::is_object)
                    .map(|answer| crate::map_creator::Picks::read(&answer))
            });
            let (plan, laid) = {
                let records = &*rows.records;
                let admit = |name: &str| crate::map_creator::admissible(records, &row, name);
                let picked = picks.as_ref().map(|picks| town::Picked {
                    picks,
                    anchor_kinds: &anchor_kinds,
                    admit: &admit,
                });
                town::lay_out(&place, &count, ways_in.len(), &footprints, &taken, picked)
            };
            let ids = keep_plan(rows, id(&town_row), &plan, &anchor_ids)?;
            designed = Some((plan, ids));
            laid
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
    let mut moved = Vec::new();
    let mut adopted_rooms = Vec::new();
    for (index, room) in laid.layout.rooms.iter().enumerate() {
        let bounds = room.bounds;
        let kind = room.kind.unwrap_or(town::STREET);
        if let Some(held) = adopted.get(laid.strips[index]).copied().flatten() {
            let mut values = vec![
                ("parent_location_id", Value::from(location)),
                ("x", Value::from(bounds.x)),
                ("y", Value::from(bounds.y)),
                ("z", Value::from(bounds.z)),
                ("width", Value::from(bounds.width)),
                ("depth", Value::from(bounds.depth)),
            ];
            let unsorted = rows
                .records
                .find("locations", held)
                .is_some_and(|row| text(row, "kind").is_none());
            if unsorted {
                values.push(("kind", Value::from(kind)));
            }
            rows.update("locations", held, values)?;
            streets.push(held);
            adopted_rooms.push((held, bounds));
            continue;
        }
        let key = natural_key(&room.name);
        let taken = rows
            .records
            .first("locations", |other| {
                int(other, "story_id") == Some(story) && natural_key(string(other, "name")) == key
            })
            .is_some();
        let room_name = if taken {
            crate::interior::placeholder_name(&name, index + 1)
        } else {
            room.name.clone()
        };
        let values = vec![
            ("story_id", Value::from(story)),
            ("name", Value::from(room_name.as_str())),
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
    for (neighbour, distance, method) in &taken_in {
        doorway::move_doorway(rows, location, *neighbour, (distance, method), |_| None)?;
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
    // Each lot is named once every lot is dealt, when the count of its kind
    // is known: on a strip of a designed plan with a street or a name, the
    // street's count ("the third house on Low Row", in the order the plan
    // lists its plots); anywhere else, the town's. "The {kind}" for the
    // only one, "the first {kind}" on for several, the next along when the
    // name is refused; past the table, the town's own number, as lots were
    // named before.
    let street_of = |lot: &town::Lot| {
        designed
            .as_ref()
            .and_then(|(plan, _)| plan.strips.get(laid.strips[lot.room]))
            .and_then(town::Strip::lot_street)
    };
    let alone = |lot: &town::Lot| {
        let street = street_of(lot);
        laid.lots
            .iter()
            .filter(|other| other.kind == lot.kind && street_of(other) == street)
            .count()
            == 1
    };
    let mut ordinal: Vec<((Option<&str>, &str), usize)> = Vec::new();
    let mut dealt: Vec<(&str, usize)> = Vec::new();
    for (index, lot) in laid.lots.iter().enumerate() {
        // A landmark building the map creator named keeps its own name.
        let own = designed.as_ref().and_then(|(plan, _)| {
            let plot = laid
                .plots
                .iter()
                .position(|placed| placed.lot == Some(index))?;
            plan.lot_names.get(plot).cloned().flatten()
        });
        let own =
            own.filter(|name| !crate::realization::name_refused(rows.records, &row, None, name));
        if let Some(own) = own {
            lots.push(write_lot(
                rows,
                story,
                location,
                &name,
                lot,
                &own,
                streets[lot.room],
            )?);
            continue;
        }
        let street = street_of(lot);
        let counted = (street, lot.kind);
        let next = match ordinal.iter_mut().find(|(key, _)| *key == counted) {
            Some((_, next)) => next,
            None => {
                ordinal.push((counted, 0));
                &mut ordinal.last_mut().expect("just pushed").1
            }
        };
        let first_time = *next == 0 && alone(lot);
        let names = match street {
            Some(street) => town::street_lot_names(lot.kind, street, first_time, *next),
            None => town::lot_names(lot.kind, first_time, *next),
        };
        let tabled = names.into_iter().enumerate().find(|(_, candidate)| {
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
        lots.push(write_lot(
            rows,
            story,
            location,
            &name,
            lot,
            &lot_name,
            streets[lot.room],
        )?);
    }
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
    // LAST, because a thing is kept off a door cell and a window is drawn on a
    // wall no sibling shares, and both are read off the doorways and rooms the
    // steps above write.
    for (held, bounds) in &adopted_rooms {
        place_again(rows, story, *held, *bounds)?;
    }
    Ok(Some(LaidTown {
        location,
        name,
        streets,
        ways_in: arrived,
        anchors: fronted,
        lots,
        moved,
        adopted: adopted_rooms.into_iter().map(|(held, _)| held).collect(),
    }))
}

/// A lot written as a building stub of the town at `location` (called
/// `town_name`) under `lot_name`, joined both ways to the street it fronts.
fn write_lot(
    rows: &mut Rows,
    story: i64,
    location: i64,
    town_name: &str,
    lot: &town::Lot,
    lot_name: &str,
    street: i64,
) -> Result<i64, Error> {
    let values = vec![
        ("story_id", Value::from(story)),
        ("name", Value::from(lot_name)),
        ("teaser", Value::from(town::lot_teaser(lot.kind, town_name))),
        ("detail_level", Value::from("stub")),
        ("danger", Value::from(lot.danger)),
        ("parent_location_id", Value::from(location)),
        ("width", Value::from(lot.footprint.0)),
        ("depth", Value::from(lot.footprint.1)),
        ("kind", Value::from(lot.kind)),
    ];
    let built = id(&rows.insert("locations", values)?);
    for (from, to) in [(street, built), (built, street)] {
        doorway::connect_carrying(rows, from, to, "adjacent", WALKING, Vec::new())?;
    }
    Ok(built)
}

/// The footprint a town's plan is drawn for an anchor whose row gives none:
/// the smallest a lot is.
const UNSIZED_ANCHOR: (i64, i64) = (6, 6);

/// A plan drawn for a town (`town_generator`) written as the town's own
/// `town_strips` and `plots` rows, as a designed plan's are, so it is
/// drawn once and kept: each strip at its index, each plot at its index on
/// its strip's, an anchor's plot naming its building. The ids of the plot
/// rows, in the plan's order; none written, and none answered, where the
/// database has no such tables.
fn keep_plan(
    rows: &mut Rows,
    town: i64,
    plan: &town::TownPlan,
    anchors: &[i64],
) -> Result<Vec<i64>, Error> {
    if !rows.store.has_column(TOWN_STRIPS, "id") || !rows.store.has_column(TOWN_PLOTS, "id") {
        return Ok(Vec::new());
    }
    let named = rows.store.has_column(TOWN_STRIPS, "name");
    let streets = rows.store.has_column(TOWN_STRIPS, "street");
    let quartered = rows.store.has_column(TOWN_STRIPS, "quarter");
    for (position, strip) in plan.strips.iter().enumerate() {
        let bounds = strip.bounds;
        let mut values = vec![
            ("town_id", Value::from(town)),
            ("position", Value::from(position)),
            ("kind", Value::from(strip.kind)),
            ("x", Value::from(bounds.x)),
            ("y", Value::from(bounds.y)),
            ("width", Value::from(bounds.width)),
            ("depth", Value::from(bounds.depth)),
        ];
        if named {
            values.push((
                "name",
                strip.name.as_deref().map_or(Value::Null, Value::from),
            ));
        }
        if streets {
            values.push((
                "street",
                strip.street.as_deref().map_or(Value::Null, Value::from),
            ));
        }
        if quartered {
            values.push((
                "quarter",
                plan.quarters
                    .get(position)
                    .and_then(Option::as_deref)
                    .map_or(Value::Null, Value::from),
            ));
        }
        rows.insert(TOWN_STRIPS, values)?;
    }
    let mut ids = Vec::new();
    for (position, plot) in plan.plots.iter().enumerate() {
        let bounds = plot.bounds;
        let values = vec![
            ("town_id", Value::from(town)),
            ("position", Value::from(position)),
            ("strip", Value::from(plot.strip)),
            ("side", Value::from(plot.side)),
            ("x", Value::from(bounds.x)),
            ("y", Value::from(bounds.y)),
            ("width", Value::from(bounds.width)),
            ("depth", Value::from(bounds.depth)),
            ("door_x", Value::from(plot.door.x)),
            ("door_y", Value::from(plot.door.y)),
            ("kind", plot.kind.map_or(Value::Null, Value::from)),
            (
                "building_id",
                plot.anchor
                    .and_then(|anchor| anchors.get(anchor).copied())
                    .map_or(Value::Null, Value::from),
            ),
        ];
        ids.push(id(&rows.insert(TOWN_PLOTS, values)?));
    }
    Ok(ids)
}

/// Every thing and person the world placed in `room` -- a held room a named
/// strip just moved into `bounds` -- placed again where the world rolls it
/// there (`Location::Placement.in_the_world`). A game's own copy is the
/// post-pull step's, which keeps it where it stands when the box still holds
/// it; nothing else stands in a room nobody has walked into as a street.
/// Called once every doorway and room of the town is written, because a
/// thing keeps off a door cell and a window off a wall a sibling shares.
fn place_again(
    rows: &mut Rows,
    story: i64,
    room: i64,
    bounds: crate::boxes::Box,
) -> Result<(), Error> {
    let placed = |row: &Row| {
        int(row, "location_id") == Some(room) && int(row, "x").is_some() && int(row, "y").is_some()
    };
    let mut items: Vec<i64> = rows
        .records
        .select("items", |item| {
            placed(item) && int(item, "playthrough_id").is_none()
        })
        .into_iter()
        .map(id)
        .collect();
    let mut people: Vec<i64> = rows
        .records
        .select("characters", placed)
        .into_iter()
        .map(id)
        .collect();
    items.sort_unstable();
    people.sort_unstable();
    let spots = items
        .into_iter()
        .map(|item| ("items", crate::spot::Record::Item(item), item))
        .chain(
            people
                .into_iter()
                .map(|person| ("characters", crate::spot::Record::Character(person), person)),
        );
    let region = crate::region::Region::new(bounds, None).expect("a box is a region");
    let kept = crate::footprint::kept_clear(rows.records, story, room, &region);
    let siblings = rows
        .records
        .find("locations", room)
        .map(|row| crate::footprint::siblings_of(rows.records, row))
        .unwrap_or_default();
    let mut taken: Vec<crate::footprint::Rect> = Vec::new();
    for (table, record, row) in spots {
        let item = match record {
            crate::spot::Record::Item(_) => rows.records.find("items", row),
            crate::spot::Record::Character(_) => None,
        };
        let footprint = match record {
            crate::spot::Record::Item(_) => {
                item.map_or(crate::footprint::ONE, crate::footprint::of_item)
            }
            crate::spot::Record::Character(_) => crate::footprint::PERSON,
        };
        let at = crate::footprint::fit_row(
            story, &region, &siblings, record, item, footprint, &taken, &kept,
        );
        taken.push(crate::footprint::Rect::at(at, footprint));
        rows.update(
            table,
            row,
            vec![("x", Value::from(at.x)), ("y", Value::from(at.y))],
        )?;
    }
    Ok(())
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
/// order, each drawn town named by `namer` where there is one.
pub(crate) fn lay_out_all(
    rows: &mut Rows,
    story: i64,
    mut namer: Option<Namer>,
) -> Result<Vec<LaidTown>, Error> {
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
        let namer: Option<Namer> = match namer.as_mut() {
            Some(namer) => Some(&mut **namer),
            None => None,
        };
        laid.extend(lay_out(rows, location, namer)?);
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
