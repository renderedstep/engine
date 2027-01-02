//! `Location::Plan`: what the engine knows about the shape of one room, said
//! in sentences. Every one of them is a record read out: the room's own box,
//! the wall each doorway is in, the storey, and the place it stands in.
//!
//! A street or the square of a town (`town`) is said out of doors: its
//! size, the town it is part of, which way each other street of the town
//! lies from it, and which side of it each building it leads into fronts
//! it on. It is told of no wall, door, stair or storey.

use crate::boxes::{Box, WALLS};
use crate::records::{id, int, string, text, Records, Row};
use crate::region::{Boundary, Region};
use serde_json::{json, Value};

/// How a way out is described when it is neither a door nor a stair.
pub const WAY_OUT: &str = "a way out";

/// `Location::Box.of`: the box a row places, or none unless all five columns
/// are there.
pub fn box_of(location: &Row) -> Option<Box> {
    let column = |name: &str| int(location, name);
    Some(Box {
        x: column("x")?,
        y: column("y")?,
        z: column("z")?,
        width: column("width")?,
        depth: column("depth")?,
    })
}

/// The storey a room is on within the place around it: none for a room
/// that stands on its own, whose box is its own plane (`layout`), so that a
/// storey is never compared between two planes.
pub fn storey(location: &Row) -> Option<i64> {
    int(location, "parent_location_id")?;
    int(location, "z")
}

/// `Location#interior?`: whether a place has an extent.
pub fn interior(location: &Row) -> bool {
    int(location, "width").is_some() && int(location, "depth").is_some()
}

/// One way out of the room.
struct Way<'a> {
    to: &'a Row,
    wall: Option<&'static str>,
    storey: Option<i64>,
    bearing: Option<String>,
    from_storey: i64,
    /// In a town, the building a way out leads into, and the side of the
    /// street it fronts it on.
    fronts: Option<(&'a Row, &'static str)>,
    segment: Option<Boundary>,
    landings: Option<Vec<crate::boxes::Spot>>,
    /// The cell a connection records its stair or ladder lands in
    /// (`location_connections.landing_x` and `landing_y`), when it is a cell
    /// of the ground the two rooms share. Only between unshaped rooms.
    landing: Option<crate::boxes::Spot>,
}

impl Way<'_> {
    fn door(&self) -> bool {
        self.wall.is_some()
    }

    fn stair(&self) -> bool {
        self.storey.is_some()
    }

    fn up(&self) -> bool {
        self.storey.is_some_and(|storey| storey > self.from_storey)
    }
}

pub struct Plan<'a> {
    records: &'a Records,
    room: &'a Row,
    place: &'a Row,
    r#box: Box,
    region: Option<Region>,
    ways_out: Vec<Way<'a>>,
    /// For a street or square of a town (`town`), its sort: its shape is
    /// said out of doors, with no wall, door, stair or storey.
    outdoors: Option<&'a str>,
}

impl<'a> Plan<'a> {
    /// `Location::Plan.for`: a placed room with a parent, or none.
    pub fn of(records: &'a Records, room: &'a Row) -> Option<Plan<'a>> {
        let r#box = box_of(room)?;
        let region = crate::region::shaped(room).then(|| {
            Region::of(room)
                .expect("validated floor shape")
                .expect("placed room")
        });
        let place = records.find("locations", int(room, "parent_location_id")?)?;
        let outdoors = crate::town::is_town(records, id(place))
            .then(|| text(room, "kind").unwrap_or(crate::town::STREET));
        let here = id(room);
        let mut ways_out: Vec<Way<'a>> = records
            .select("location_connections", |edge| {
                int(edge, "location_id") == Some(here)
            })
            .iter()
            .map(|edge| {
                let other = records
                    .find(
                        "locations",
                        int(edge, "connected_location_id").expect("a far end"),
                    )
                    .expect("the far end's row");
                let mut way = way_for(room, &r#box, other);
                way.landing = recorded_landing(edge, room, &r#box, other);
                if let (Some(landing), true) = (way.landing, way.stair()) {
                    way.bearing = r#box.bearing_of(&Box {
                        x: landing.x,
                        y: landing.y,
                        z: r#box.z,
                        width: 1,
                        depth: 1,
                    });
                }
                way
            })
            .collect();
        if outdoors.is_some() {
            front(records, room, &mut ways_out);
        }
        ways_out.sort_by(|a, b| {
            let key = |way: &Way| {
                (
                    way.wall
                        .or(way.fronts.map(|(_, side)| side))
                        .and_then(|wall| WALLS.iter().position(|w| *w == wall))
                        .unwrap_or(WALLS.len()),
                    if way.stair() { 0 } else { 1 },
                    string(way.to, "name").to_string(),
                )
            };
            key(a).cmp(&key(b))
        });
        Some(Plan {
            records,
            room,
            place,
            r#box,
            region,
            ways_out,
            outdoors,
        })
    }

    /// The sort of a street or square of a town (`town`), whose plan is
    /// said out of doors; none for any other room.
    pub fn outdoors(&self) -> Option<&'a str> {
        self.outdoors
    }

    pub fn sentences(&self) -> Vec<String> {
        if let Some(kind) = self.outdoors {
            return vec![
                self.outdoor_size_sentence(kind),
                self.town_sentence(),
                self.outdoor_ways_out_sentence(kind),
            ];
        }
        let mut sentences = match self
            .region
            .as_ref()
            .and_then(|r| r.shape_words().map(|words| (r, words)))
        {
            Some((region, (article, name))) => {
                let vertices = region
                    .shape()
                    .expect("polygon")
                    .vertices
                    .iter()
                    .map(|&vertex| point(vertex))
                    .collect::<Vec<_>>()
                    .join(", ");
                vec![
                    format!("This room has {article} {name} floor, occupying {} square paces within an enclosing rectangle {} paces east to west and {} paces north to south.", region.area(), self.r#box.width, self.r#box.depth),
                    format!("Its floor boundary, in paces from that rectangle's north-west corner (x east, y south), runs through {vertices} and back to the first point."),
                    "The rest of the enclosing rectangle is not part of this room.".into(),
                ]
            }
            None => vec![self.size_sentence()],
        };
        sentences.extend([self.storey_sentence(), self.ways_out_sentence(true)]);
        sentences
    }

    pub fn to_prompt(&self) -> String {
        self.sentences().join(" ")
    }

    /// Per-turn narration gets a shape name, not the writer's survey. Every
    /// rectangular/null and outdoor path retains its existing exact bytes.
    pub fn narrator_sentences(&self) -> Vec<String> {
        let words = self.region.as_ref().and_then(Region::shape_words);
        if self.outdoors.is_some() || words.is_none() {
            return self.sentences();
        }
        let (article, name) = words.expect("shaped room");
        vec![
            format!("This is {article} {name} room."),
            format!(
                "It is on storey {} of {}; storey 0 is the ground floor.",
                self.r#box.z,
                string(self.place, "name")
            ),
            self.ways_out_sentence(false),
        ]
    }

    pub fn to_narrator_prompt(&self) -> String {
        self.narrator_sentences().join(" ")
    }

    pub fn to_json(&self) -> Value {
        let doors: Vec<Value> = self
            .ways_out
            .iter()
            .filter(|way| way.door())
            .map(|way| {
                let mut door = json!({ "wall": way.wall, "to": string(way.to, "name") });
                if let Some(segment) = way.segment {
                    let [from, to] = segment.local_endpoints(self.r#box);
                    door["segment"] = json!({"from": from, "to": to});
                }
                door
            })
            .collect();
        let stairs: Vec<Value> = self
            .ways_out
            .iter()
            .filter(|way| way.stair())
            .map(|way| {
                let mut stair = json!({
                    "to": string(way.to, "name"),
                    "up": way.up(),
                    "storey": way.storey,
                    "bearing": way.bearing,
                });
                if let Some(landing) = way.landing {
                    stair["landing"] = json!([landing.x, landing.y]);
                }
                if let Some(landings) = &way.landings {
                    stair["overlap_anchors"] = json!(landings
                        .iter()
                        .map(|p| [p.x - self.r#box.x, p.y - self.r#box.y])
                        .collect::<Vec<_>>());
                }
                stair
            })
            .collect();
        let others: Vec<&str> = self.others().map(|way| string(way.to, "name")).collect();
        let mut plan = json!({
            "room": string(self.room, "name"),
            "place": string(self.place, "name"),
            "storey": self.r#box.z,
            "place_width": int(self.place, "width"),
            "place_depth": int(self.place, "depth"),
            "width": self.r#box.width,
            "depth": self.r#box.depth,
            "doors": doors,
            "stairs": stairs,
            "other_ways_out": others,
        });
        if let Some(region) = &self.region {
            let anchor = region.anchor();
            plan["floor_shape"] = region.to_json();
            plan["area"] = json!(region.area());
            plan["label_anchor"] = json!([anchor.x - self.r#box.x, anchor.y - self.r#box.y]);
        }
        if self.region.is_some()
            || self
                .ways_out
                .iter()
                .any(|w| w.segment.is_some() || w.landings.is_some())
        {
            plan["coordinate_frame"] = json!({"origin":"north-west corner of enclosing rectangle", "x":"east", "y":"south", "unit":"paces"});
        }
        plan
    }

    fn others(&self) -> impl Iterator<Item = &Way<'a>> {
        self.ways_out
            .iter()
            .filter(|way| !way.door() && !way.stair())
    }

    fn size_sentence(&self) -> String {
        let [wide, deep] = self.r#box.metres();
        format!(
            "This room is {} by {} paces -- about {wide} by {deep} metres.",
            self.r#box.width, self.r#box.depth
        )
    }

    fn storey_sentence(&self) -> String {
        let footprint = if interior(self.place) {
            format!(
                ", which is {} by {} paces across",
                int(self.place, "width").unwrap(),
                int(self.place, "depth").unwrap()
            )
        } else {
            String::new()
        };
        format!(
            "It is on storey {} of {}{footprint}; storey 0 is the ground floor.",
            self.r#box.z,
            string(self.place, "name")
        )
    }

    fn ways_out_sentence(&self, detailed: bool) -> String {
        if self.ways_out.is_empty() {
            return "Nothing leads out of this room yet.".into();
        }
        let clauses: Vec<String> = self
            .ways_out
            .iter()
            .map(|way| self.clause_for(way, detailed))
            .collect();
        let closed = if self.others().next().is_some() {
            ""
        } else {
            ", and no other wall of it holds a door"
        };
        format!(
            "Its ways out: {}. Those are every way out of this room{closed}.",
            clauses.join("; ")
        )
    }

    /// A town's street or square: its size, with no storey.
    fn outdoor_size_sentence(&self, kind: &str) -> String {
        let [wide, deep] = self.r#box.metres();
        format!(
            "This {kind} is {} by {} paces -- about {wide} by {deep} metres.",
            self.r#box.width, self.r#box.depth
        )
    }

    /// The town a street or square is part of, and how far it runs.
    fn town_sentence(&self) -> String {
        let footprint = match (int(self.place, "width"), int(self.place, "depth")) {
            (Some(width), Some(depth)) => format!(", which is {width} by {depth} paces across"),
            _ => String::new(),
        };
        let street = crate::town::street_sentence(self.records, self.room)
            .map(|sentence| format!(" {sentence}"))
            .unwrap_or_default();
        format!(
            "It is part of {}{footprint}.{street}",
            string(self.place, "name")
        )
    }

    /// A town's street or square: which way each other street lies, which
    /// side each building fronts it on, and nothing of walls or doors. A
    /// street nobody has named, and a lot, are told by their kind.
    fn outdoor_ways_out_sentence(&self, kind: &str) -> String {
        let records = self.records;
        if self.ways_out.is_empty() {
            return format!("Nothing leads out of this {kind} yet.");
        }
        let clauses: Vec<String> = self
            .ways_out
            .iter()
            .map(|way| match (way.wall, way.fronts) {
                (Some(wall), _) => match crate::town::unnamed_street(records, way.to) {
                    Some(sort) => format!("{} to the {wall}", crate::town::by_kind(sort)),
                    None => format!("to the {wall}, {}", string(way.to, "name")),
                },
                (None, Some((building, side))) => format!(
                    "{}, which fronts it on the {side} side",
                    crate::town::lot_kind(records, building).map_or_else(
                        || string(building, "name").to_string(),
                        crate::town::by_kind
                    )
                ),
                (None, None) => self.clause_for(way, false),
            })
            .collect();
        format!(
            "Its ways out: {}. Those are every way out of this {kind}.",
            clauses.join("; ")
        )
    }

    fn clause_for(&self, way: &Way, detailed: bool) -> String {
        let to = string(way.to, "name");
        if let Some(wall) = way.wall {
            if detailed && self.region.as_ref().and_then(Region::shape_words).is_some() {
                if let Some(segment) = way.segment {
                    let [start, end] = segment.local_endpoints(self.r#box);
                    return format!(
                        "a door in the {wall}-facing wall segment from {} to {}, to {to}",
                        point(start),
                        point(end)
                    );
                }
            }
            return format!("a door in the {wall} wall, to {to}");
        }
        if let Some(storey) = way.storey {
            let bearing = way
                .bearing
                .as_ref()
                .map(|bearing| format!(", in the {bearing} of this room"))
                .unwrap_or_default();
            let landing = way
                .landing
                .map(|spot| format!(", landing at {},{}", spot.x, spot.y))
                .unwrap_or_default();
            let direction = if way.up() { "up" } else { "down" };
            return format!("a stair {direction} to {to}, on storey {storey}{landing}{bearing}");
        }
        let outside = if int(way.to, "parent_location_id") == Some(id(self.place)) {
            String::new()
        } else {
            format!(", which is outside {}", string(self.place, "name"))
        };
        format!("{WAY_OUT} to {to}{outside}")
    }
}

/// Marks each way out of a town's street that leads into a building
/// (`town::building_of`) with the building and the side of the street it
/// fronts it on: its plot's side when its town's plan gives it one, never
/// rolled; otherwise drawn from the sides no other street opens onto
/// (`town::frontage_side`).
fn front<'a>(records: &'a Records, room: &Row, ways: &mut [Way<'a>]) {
    let story = int(room, "story_id").unwrap_or_default();
    let open: Vec<&'static str> = WALLS
        .iter()
        .copied()
        .filter(|wall| !ways.iter().any(|way| way.wall == Some(*wall)))
        .collect();
    for way in ways.iter_mut().filter(|way| way.wall.is_none()) {
        way.fronts = crate::town::building_of(records, id(way.to))
            .and_then(|building| records.find("locations", building))
            .map(|building| {
                let side = crate::town::plot_of(records, id(building))
                    .and_then(crate::town::plot_side)
                    .unwrap_or_else(|| crate::town::frontage_side(story, id(building), &open));
                (building, side)
            });
    }
}

fn point([x, y]: [i64; 2]) -> String {
    format!("({x}, {y})")
}

fn way_for<'a>(room: &Row, r#box: &Box, other: &'a Row) -> Way<'a> {
    let plain = |wall, storey, bearing| Way {
        to: other,
        wall,
        storey,
        bearing,
        from_storey: r#box.z,
        fronts: None,
        segment: None,
        landings: None,
        landing: None,
    };
    let far = match box_of(other) {
        Some(far) if int(other, "parent_location_id") == int(room, "parent_location_id") => far,
        _ => return plain(None, None, None),
    };
    if crate::region::shaped(room) || crate::region::shaped(other) {
        let here = Region::of(room)
            .expect("validated floor shape")
            .expect("placed room");
        let there = Region::of(other)
            .expect("validated floor shape")
            .expect("placed room");
        if far.z == r#box.z {
            let segment = here.door(&there);
            let mut way = plain(segment.map(|s| s.outward), None, None);
            way.segment = segment;
            return way;
        }
        let landings = here.landing_anchors(&there);
        if landings.is_empty() {
            return plain(None, None, None);
        }
        let ground = here.shared_ground(&there);
        let bearings: Vec<_> = ground.iter().map(|part| r#box.bearing_of(part)).collect();
        // No stored landing exists. Only name a bearing when the occupied
        // overlap consistently places it there; a label anchor is not proof
        // that stairs lie in one corner of an otherwise overlapping floor.
        let bearing = if landings.len() == 1
            && ground.iter().map(|b| b.width * b.depth).sum::<i64>() < here.area()
            && bearings.iter().all(|bearing| bearing == &bearings[0])
        {
            bearings[0].clone()
        } else {
            None
        };
        let mut way = plain(None, Some(far.z), bearing);
        way.landings = Some(landings);
        return way;
    }
    if far.z == r#box.z {
        return plain(r#box.wall_towards(&far), None, None);
    }
    let bearing = r#box
        .shared_ground(&far)
        .and_then(|ground| r#box.bearing_of(&ground));
    plain(None, Some(far.z), bearing)
}

/// The landing a connection records, read only where it is true
/// (`Location::Plan#way_for`): both cells set, the far room a sibling on
/// another storey, both rooms unshaped, and the cell in the ground the two
/// rooms share. A landing anywhere else is a fault the game's doctor reports,
/// and is not told.
fn recorded_landing(
    edge: &Row,
    room: &Row,
    r#box: &Box,
    other: &Row,
) -> Option<crate::boxes::Spot> {
    let landing = crate::boxes::Spot {
        x: int(edge, "landing_x")?,
        y: int(edge, "landing_y")?,
    };
    let far = box_of(other)?;
    let sibling = int(other, "parent_location_id") == int(room, "parent_location_id");
    if !sibling || far.z == r#box.z || crate::region::shaped(room) || crate::region::shaped(other) {
        return None;
    }
    r#box
        .shared_ground(&far)?
        .contains(landing)
        .then_some(landing)
}
