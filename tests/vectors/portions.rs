//! One test per portion: how to read its inputs, call this crate, and write
//! its answers in the shape the vectors record.

use crate::check;
use renderedstep_engine::boxes::{Box, Spot};
use renderedstep_engine::footprint::Rect;
use renderedstep_engine::parameters::{self, Parameters};
use renderedstep_engine::random::Random;
use renderedstep_engine::{danger, kit, population, roll, spot, stat_block};
use serde_json::{json, Value};

pub const NAMES: &[&str] = &[
    "roll",
    "stat_block",
    "spot",
    "placement",
    "population",
    "kits",
    "danger",
    "parameters",
    "box",
    "interior",
    "shuffle_connections",
    "world_mechanic",
    "deadline",
    "cast",
    "grammar",
    "grammar_corpus",
    "slash_menu",
    "classifier_intent",
    "cascade",
    "refusal",
    "classifier_request",
    "ledger",
    "kept_requests",
    "dialogue_requests",
    "memory",
    "moment",
    "plan",
    "request_identity",
    "volition_request",
    "speech_choices",
    "physics",
    "breakage",
    "range",
    "carry",
    "material",
    "wear",
    "divide",
    "reach",
    "layout",
];

fn int(value: &Value) -> i64 {
    value
        .as_i64()
        .unwrap_or_else(|| panic!("an integer, not {value}"))
}

fn opt_str(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn box_of(value: &Value) -> Box {
    Box {
        x: int(&value["x"]),
        y: int(&value["y"]),
        z: int(&value["z"]),
        width: int(&value["width"]),
        depth: int(&value["depth"]),
    }
}

fn box_json(b: &Box) -> Value {
    json!({ "x": b.x, "y": b.y, "z": b.z, "width": b.width, "depth": b.depth })
}

/// A table as `[key, value]` pairs, the way the vectors write one.
fn pairs<K: Into<Value> + Copy, V>(table: &[(K, V)], value: impl Fn(&V) -> Value) -> Value {
    Value::Array(
        table
            .iter()
            .map(|(k, v)| json!([(*k).into(), value(v)]))
            .collect(),
    )
}

fn picks_of(value: &Value) -> Parameters {
    Parameters {
        inside: opt_str(&value["inside"]),
        storeys_above: opt_str(&value["storeys_above"]),
        storeys_below: opt_str(&value["storeys_below"]),
        danger: opt_str(&value["danger"]),
        gradient: opt_str(&value["gradient"]),
        hazard: opt_str(&value["hazard"]),
    }
}

#[test]
fn roll() {
    let constants = json!({
        "multipliers": [["story", 1_000_003], ["playthrough", 100_003], ["at", 10_007],
                        ["sequence", 1_009], ["kind", 100_000_007]],
        "kinds": [["THROW", 1], ["INTERIOR", 2], ["ITEM_POSITION", 3], ["CHARACTER_POSITION", 4],
                  ["FOOTPRINT", 5], ["POPULATION", 6], ["VOLITION", 7], ["CAST", 8]],
    });
    assert_eq!(
        [
            roll::STORY,
            roll::PLAYTHROUGH,
            roll::AT,
            roll::SEQUENCE,
            roll::KIND
        ],
        [1_000_003, 100_003, 10_007, 1_009, 100_000_007]
    );
    assert_eq!(
        [
            roll::THROW,
            roll::INTERIOR,
            roll::ITEM_POSITION,
            roll::CHARACTER_POSITION,
            roll::FOOTPRINT,
            roll::POPULATION,
            roll::VOLITION,
            roll::CAST
        ],
        [1, 2, 3, 4, 5, 6, 7, 8]
    );
    check("roll", constants, |input| {
        if let Some(ops) = input.get("ops") {
            let seed: i128 = input["seed"]
                .as_str()
                .expect("a seed string")
                .parse()
                .expect("a seed");
            let mut rng = Random::new(seed);
            return ops
                .as_array()
                .expect("ops")
                .iter()
                .map(|op| draw(op, &mut rng))
                .collect();
        }
        let part = |key: &str| input.get(key).map_or(0, |v| i128::from(int(v)));
        let seed = roll::Seed {
            story: part("story"),
            playthrough: part("playthrough"),
            at: part("at"),
            sequence: part("sequence"),
            kind: part("kind"),
        };
        json!(seed.value().to_string())
    });
}

fn draw(op: &Value, rng: &mut Random) -> Value {
    let size = || int(&op["size"]) as usize;
    match op["op"].as_str().expect("an op") {
        "die" => json!(roll::die(int(&op["sides"]), rng)),
        "pool" => json!(roll::pool(int(&op["count"]), int(&op["sides"]), rng)),
        "one_of" => json!(roll::one_of(size(), rng)),
        "weighted" => {
            let weights: Vec<i64> = op["weights"]
                .as_array()
                .expect("weights")
                .iter()
                .map(int)
                .collect();
            json!(roll::weighted_one_of(weights.len(), &weights, rng))
        }
        "range" => json!(rng.range(int(&op["min"]), int(&op["max"]))),
        "shuffle" => {
            let mut items: Vec<usize> = (0..size()).collect();
            rng.shuffle(&mut items);
            json!(items)
        }
        other => panic!("unknown op {other}"),
    }
}

#[test]
fn stat_block() {
    let constants = json!({
        "hit_dice": stat_block::HIT_DICE,
        "abilities": stat_block::ABILITIES,
        "starting_level": stat_block::STARTING_LEVEL,
        "protagonist_level": stat_block::PROTAGONIST_LEVEL,
        "protagonist_hit_die": stat_block::PROTAGONIST_HIT_DIE,
        "ability_dice": stat_block::ABILITY_DICE,
        "ability_sides": stat_block::ABILITY_SIDES,
    });
    check("stat_block", constants, |input| {
        let (story, at, sequence) = (
            int(&input["story"]),
            int(&input["at"]),
            int(&input["sequence"]),
        );
        let block = if input["protagonist"] == true {
            stat_block::for_a_protagonist(story, at, sequence)
        } else {
            stat_block::roll(story, at, sequence)
        };
        json!({ "level": block.level, "hit_die": block.hit_die, "strength": block.strength,
                "dexterity": block.dexterity, "will": block.will })
    });
}

#[test]
fn spot() {
    check("spot", json!({}), |input| {
        let room = box_of(&input["box"]);
        let mut rng = Random::new(int(&input["seed"]).into());
        (0..int(&input["draws"]))
            .map(|_| {
                let at = spot::inside(&room, &mut rng);
                json!([at.x, at.y])
            })
            .collect()
    });
}

#[test]
fn placement() {
    let constants = json!({ "kinds": [["Item", roll::ITEM_POSITION as i64], ["Character", roll::CHARACTER_POSITION as i64]] });
    check("placement", constants, |input| {
        let room = &input["room"];
        let placed = room["x"].is_i64().then(|| box_of(room));
        let id = int(&input["record"]["id"]);
        let record = match input["record"]["kind"].as_str() {
            Some("Item") => spot::Record::Item(id),
            Some("Character") => spot::Record::Character(id),
            other => panic!("unknown record kind {other:?}"),
        };
        let game = input["game"].as_object().map(|game| spot::Game {
            playthrough_id: int(&game["playthrough_id"]),
            story_now: int(&game["story_now"]),
        });
        match spot::place(int(&room["story_id"]), placed.as_ref(), record, game) {
            Some(at) => json!({ "x": at.x, "y": at.y }),
            None => json!({ "x": null, "y": null }),
        }
    });
}

#[test]
fn population() {
    let constants = json!({
        "bands": pairs(&population::BANDS, |counts| json!(counts)),
        "rolled": population::ROLLED,
        "leading_article": population::LEADING_ARTICLE,
    });
    check("population", constants, |input| {
        let name = input["name"].as_str().expect("a name");
        // A case that names no story is the title "", whose checksum is the
        // seed the roll had before it took the story in.
        let title = input["story_title"].as_str().unwrap_or("");
        let (label, count) = population::for_room(title, name, input["population"].as_str());
        json!({
            "natural_key": renderedstep_engine::text::natural_key(name),
            "key": population::key_for(name),
            "label": label,
            "count": count,
        })
    });
}

#[test]
fn kits() {
    let tables = renderedstep_engine::data::kits();
    let constants = json!({
        "kit_die": tables.kit_die,
        "visible": tables.visible,
        "roll_kind": roll::KIT as i64,
    });
    check("kits", constants, |input| {
        let name = input["name"].as_str().expect("a name");
        let things = kit::roll(name, input["kind"].as_str(), input["density"].as_str());
        let listed: Vec<Value> = things
            .iter()
            .map(|thing| {
                let within = thing.within.map(|index| things[index].name.as_str());
                json!({
                    "name": thing.name,
                    "tier": thing.tier,
                    "holds": thing.holds,
                    "bulk": thing.bulk,
                    "within": thing.within,
                    "how": thing.how,
                    "kit_key": thing.kit_key,
                    "use_kind": thing.use_kind(),
                    "combustible": thing.combustible(),
                    "readable": thing.readable(),
                    "description": kit::description(thing, within),
                })
            })
            .collect();
        json!({
            "key": renderedstep_engine::text::crc32(renderedstep_engine::text::natural_key(name).as_bytes()),
            "things": listed,
        })
    });
}

#[test]
fn danger() {
    let constants = json!({
        "sequence_base": danger::SEQUENCE_BASE,
        "rolled": danger::ROLLED,
        "dangers": pairs(&danger::DANGERS, |share| json!(share)),
        "danger_die": danger::DANGER_DIE,
        "hazard_dice": danger::HAZARD_DICE,
    });
    check("danger", constants, |input| match input["kind"].as_str() {
        Some("new_room") => json!(danger::for_a_new_room(
            int(&input["story_id"]),
            int(&input["clock"]),
            int(&input["rooms"])
        )),
        Some("monstrous") => {
            let mut rng =
                danger::generator_for(int(&input["story_id"]), int(&input["location_id"]));
            let room_danger = input["danger"].as_str().expect("a danger");
            (0..int(&input["throws"]))
                .map(|_| json!(danger::monstrous(room_danger, &mut rng)))
                .collect()
        }
        Some("in_a_place") => {
            let parameters = picks_of(&input["picks"]);
            let mut rng = Random::new(int(&input["seed"]).into());
            input["storeys"]
                .as_array()
                .expect("storeys")
                .iter()
                .map(|storey| {
                    let storey = int(storey);
                    let room_danger = danger::in_a_place(&parameters, storey, &mut rng);
                    let hazard = danger::hazard_in_a_place(&parameters, storey, &mut rng);
                    json!({
                        "danger": room_danger,
                        "hazard": hazard.map(|h| h.hazard),
                        "hazard_die": hazard.map(|h| h.hazard_die),
                    })
                })
                .collect()
        }
        other => panic!("unknown danger case {other:?}"),
    });
}

#[test]
fn parameters() {
    let constants = json!({
        "inside": pairs(&parameters::INSIDE, |band| match band {
            Some((low, high)) => json!([low, high]),
            None => Value::Null,
        }),
        "rooms_a_band_promises": pairs(&parameters::ROOMS_A_BAND_PROMISES, |n| json!(n)),
        "storeys_above": pairs(&parameters::STOREYS_ABOVE, |n| json!(n)),
        "storeys_below": pairs(&parameters::STOREYS_BELOW, |n| json!(n)),
        "danger": pairs(&parameters::DANGER, |faces| json!(faces)),
        "ladder": parameters::LADDER,
        "gradient": pairs(&parameters::GRADIENT, |n| json!(n)),
        "hazards": parameters::HAZARDS,
        "hazard_die": parameters::HAZARD_DIE,
        "hazard_share": parameters::HAZARD_SHARE,
    });
    check("parameters", constants, |input| {
        let p = picks_of(&input["picks"]);
        match input["kind"].as_str() {
            Some("resolve") => {
                let storeys = -3..=3;
                json!({
                    "inside": p.inside(), "inside?": p.has_inside(),
                    "storeys_above": p.storeys_above(), "storeys_below": p.storeys_below(),
                    "above": p.above(), "below": p.below(),
                    "danger": p.danger(), "gradient": p.gradient(),
                    "hazard": p.hazard(), "hazard?": p.has_hazard(),
                    "danger_for": storeys.clone().map(|s| json!([s, p.danger_for(s)])).collect::<Vec<_>>(),
                    "hazard_share_for": storeys.map(|s| json!([s, p.hazard_share_for(s)])).collect::<Vec<_>>(),
                })
            }
            Some("footprint") => {
                let mut rng = Random::new(int(&input["seed"]).into());
                match p.footprint(&mut rng) {
                    Some((width, depth)) => json!([width, depth]),
                    None => Value::Null,
                }
            }
            other => panic!("unknown parameters case {other:?}"),
        }
    });
}

#[test]
fn boxes() {
    use renderedstep_engine::boxes;
    let constants = json!({
        "metres_per_pace": boxes::METRES_PER_PACE,
        "minimum_doorway": boxes::MINIMUM_DOORWAY,
        "walls": boxes::WALLS,
        "bearing_share": boxes::BEARING_SHARE,
    });
    check("box", constants, |input| {
        let (a, b) = (box_of(&input["a"]), box_of(&input["b"]));
        let footprint = &input["footprint"];
        let at = Spot {
            x: int(&input["spot"][0]),
            y: int(&input["spot"][1]),
        };
        json!({
            "overlaps": a.overlaps(&b),
            "shares_ground": a.shares_ground(&b),
            "shares_a_wall": a.shares_a_wall(&b),
            "shared_wall": a.shared_wall(&b).map(|w| json!([w.axis.name(), w.line, w.from, w.to])),
            "wall_towards": a.wall_towards(&b),
            "shared_ground": a.shared_ground(&b).map(|g| box_json(&g)),
            "bearing_of": a.bearing_of(&b),
            "metres": a.metres(),
            "inside_footprint": a.inside_footprint(int(&footprint[0]), int(&footprint[1])),
            "contains": a.contains(at),
            "paces_to": a.paces_to(&b),
            "to_s": a.to_string(),
        })
    });
}

#[test]
fn world_mechanic() {
    use renderedstep_engine::world_mechanic::{cadence, CADENCES};
    let constants = json!({
        "cadences": pairs(&CADENCES, |c| json!([["period", c.period], ["at", c.at]])),
    });
    check("world_mechanic", constants, |input| {
        let cadence =
            cadence(input["cadence"].as_str().expect("a cadence")).expect("a known cadence");
        let from = input["last_run_at"]
            .as_i64()
            .unwrap_or_else(|| int(&input["start_time"]));
        json!({
            "next_boundary_after": cadence.next_boundary_after(from),
            "pending": cadence.pending_boundaries(from, int(&input["now"])),
        })
    });
}

fn id_pairs(value: &Value) -> Vec<(i64, i64)> {
    value
        .as_array()
        .expect("pairs")
        .iter()
        .map(|pair| (int(&pair[0]), int(&pair[1])))
        .collect()
}

#[test]
fn deadline() {
    use renderedstep_engine::deadline::{self, Room, GRACE_ROOMS, MAX_EXITS};
    let constants = json!({ "max_exits": MAX_EXITS, "grace_rooms": GRACE_ROOMS });
    check("deadline", constants, |input| {
        let rooms: Vec<Room> = input["rooms"]
            .as_array()
            .expect("rooms")
            .iter()
            .map(|room| Room {
                id: int(&room["id"]),
                realized: room["realized"] == true,
                z: room["z"].as_i64(),
                // A place is written with its one room inside, so it is laid out.
                laid_out: room["place"] == true,
                place: room["place"] == true,
            })
            .collect();
        let connections = id_pairs(&input["connections"]);
        let hops: Vec<Value> = deadline::hops(&rooms, &connections)
            .into_iter()
            .map(|(id, hops)| json!([id, hops]))
            .collect();
        json!({ "hops": hops, "anchor": deadline::anchor(&rooms, &connections) })
    });
}

#[test]
fn shuffle_connections() {
    use renderedstep_engine::shuffle_connections::{Graph, ATTEMPTS, SEED_STORY_MULTIPLIER};
    let constants =
        json!({ "attempts": ATTEMPTS, "seed_story_multiplier": SEED_STORY_MULTIPLIER as i64 });
    check("shuffle_connections", constants, |input| {
        let graph = Graph {
            story_id: int(&input["story_id"]),
            locations: input["locations"]
                .as_array()
                .expect("locations")
                .iter()
                .map(|l| (int(&l[0]), l[1] == true))
                .collect(),
            connections: id_pairs(&input["connections"]),
        };
        let edges = graph.anchor_edges();
        let arrangements: Vec<Value> = input["ats"]
            .as_array()
            .expect("ats")
            .iter()
            .map(|at| json!(graph.choose_arrangement(&edges, int(at))))
            .collect();
        json!({
            "anchor_edges": edges.iter().map(|e| json!([e.0, e.1])).collect::<Vec<_>>(),
            "arrangements": arrangements,
        })
    });
}

/// The story every interior case is laid out in starts at this second.
const INTERIOR_STORY_START: i64 = 1_767_225_600;

#[test]
fn interior() {
    use renderedstep_engine::interior::{self, Place};
    let range = |(low, high): (i64, i64)| json!([low, high]);
    let constants = json!({
        "minimum_side": interior::MINIMUM_SIDE,
        "storeys": range(interior::STOREYS),
        "rooms_per_storey": range(interior::ROOMS_PER_STOREY),
        "basements": range(interior::BASEMENTS),
        "footprint_sides": range(interior::FOOTPRINT_SIDES),
        "stairwells": range(interior::STAIRWELLS),
        "door_die": interior::DOOR_DIE,
        "extra_door_share": interior::EXTRA_DOOR_SHARE,
        "paces_per_minute": interior::PACES_PER_MINUTE,
        "max_exits": interior::MAX_EXITS,
        "distances": pairs(&interior::DISTANCES, |n| json!(n)),
    });
    check("interior", constants, |input| {
        let footprint = input["footprint"]
            .as_array()
            .map(|f| (int(&f[0]), int(&f[1])));
        let place = Place {
            story_id: int(&input["story_id"]),
            id: int(&input["place_id"]),
            name: input["place_name"].as_str().expect("a place name"),
            clock: INTERIOR_STORY_START,
            existing_locations: 1,
            footprint,
            kind: input["kind"].as_str(),
            density: input["density"].as_str(),
        };
        let picks = input["picks"]
            .is_object()
            .then(|| picks_of(&input["picks"]));
        let layout = interior::lay_out(&place, input["below"].as_i64(), picks.as_ref());
        json!({
            "footprint": [layout.footprint.0, layout.footprint.1],
            "rooms": layout.rooms.iter().map(|room| json!({
                "name": room.name,
                "x": room.bounds.x, "y": room.bounds.y, "z": room.bounds.z,
                "width": room.bounds.width, "depth": room.bounds.depth,
                "danger": room.danger,
                "hazard": room.hazard.map(|h| h.hazard),
                "hazard_die": room.hazard.map(|h| h.hazard_die),
                "kind": room.kind,
                "density": room.density,
            })).collect::<Vec<_>>(),
            "edges": layout.edges.iter().map(|e| json!([e.from, e.to, e.distance, e.travel_method])).collect::<Vec<_>>(),
        })
    });
}

#[test]
fn cast() {
    use renderedstep_engine::cast::{self, Race};
    let constants = json!({
        "sexes": cast::SEXES,
        "npc_ages": [cast::NPC_AGES.0, cast::NPC_AGES.1],
        "generated_ages": [cast::GENERATED_AGES.0, cast::GENERATED_AGES.1],
        "attractiveness": cast::ATTRACTIVENESS,
        "birth_places": cast::BIRTH_PLACES,
        "raised_by": cast::RAISED_BY,
        "max_per_room": cast::MAX_PER_ROOM,
    });
    check("cast", constants, |input| {
        let races: Vec<Race> = input["races"]
            .as_array()
            .expect("races")
            .iter()
            .map(|r| Race {
                name: r[0].as_str().expect("a race name"),
                monstrous: r[1] == true,
            })
            .collect();
        if let Some(sequence) = input.get("sequence") {
            let person = cast::generated(int(&input["story_id"]), int(sequence), &races);
            return json!({
                "race": person.race, "age": person.age, "sex": person.sex,
                "attractiveness": person.attractiveness, "born_in": person.born_in,
                "raised_by": person.raised_by,
            });
        }
        let room = cast::Room {
            story_id: int(&input["story_id"]),
            story_title: input["story_title"].as_str().unwrap_or(""),
            location_id: int(&input["location_id"]),
            name: input["name"].as_str().expect("a room name"),
            danger: input["danger"].as_str().expect("a danger"),
            population: input["population"].as_str(),
            present: 0,
            in_story: 0,
            story_limit: cast::MAX_PER_STORY,
        };
        cast::slots(&room, &races)
            .iter()
            .map(|slot| json!({ "race": slot.race, "age": slot.age, "sex": slot.sex }))
            .collect()
    });
}

#[test]
fn physics() {
    use renderedstep_engine::physics;
    let (fall_die, fall_save) = physics::fall_die();
    let constants = json!({
        "gravity": physics::gravities(),
        "fall_die": fall_die,
        "fall_save": fall_save,
        "kind": roll::FALL as i64,
    });
    check("physics", constants, |input| {
        let z = |key: &str| input[key].as_i64();
        let storeys = physics::storeys(z("from_z"), z("to_z"));
        let dice = storeys.and_then(|storeys| physics::dice(storeys, input["gravity"].as_str()));
        let Some(dice) = dice else {
            return json!({ "storeys": storeys, "dice": null });
        };
        let who = input["abilities"].as_object().cloned().unwrap_or_default();
        let seed = &input["seed"];
        let mut rng = roll::Seed {
            story: int(&seed["story"]).into(),
            playthrough: int(&seed["playthrough"]).into(),
            at: int(&seed["at"]).into(),
            sequence: int(&seed["sequence"]).into(),
            kind: roll::FALL,
        }
        .generator();
        let fall = physics::fall(dice, &who, &mut rng);
        json!({
            "storeys": storeys,
            "dice": dice,
            "save": fall.save.as_ref().map(|save| json!({
                "die": save.die,
                "target": save.target(),
                "passed": save.passed(),
            })),
            "rolled": fall.rolled,
            "damage": fall.damage,
            "words": physics::words(storeys, fall.saved(), fall.damage),
        })
    });
}

#[test]
fn breakage() {
    use renderedstep_engine::physics::{self, Landing};
    let constants = json!({
        "fragility": physics::fragilities(),
        "height_step": physics::height_steps(),
        "surface": physics::surfaces(),
        "break_die": physics::break_die(),
        "kind": roll::BREAK as i64,
    });
    check("breakage", constants, |input| {
        let landing = match input["landing"].as_str() {
            Some("dropped") => Landing::Dropped,
            Some("thrown") => Landing::Thrown,
            Some("fell") => Landing::Fell,
            other => panic!("a landing, not {other:?}"),
        };
        let share = physics::share(
            input["fragility"].as_str(),
            landing,
            input["surface"].as_str(),
        );
        let Some(share) = share else {
            return json!({ "share": null });
        };
        let seed = &input["seed"];
        let mut rng = roll::Seed {
            story: int(&seed["story"]).into(),
            playthrough: int(&seed["playthrough"]).into(),
            at: int(&seed["at"]).into(),
            sequence: int(&seed["sequence"]).into(),
            kind: roll::BREAK,
        }
        .generator();
        let rolled = physics::break_roll(share, &mut rng);
        json!({ "share": share, "die": rolled.die, "broke": rolled.broke })
    });
}

#[test]
fn range() {
    use renderedstep_engine::physics;
    let (per_strength, cap) = physics::throw_reach();
    let constants = json!({
        "throw_range": physics::throw_ranges(),
        "throw_reach_per_strength": per_strength,
        "throw_reach_cap": cap,
        "gravity": physics::gravities(),
    });
    check("range", constants, |input| {
        let spot = |value: &Value| Spot {
            x: int(&value["x"]),
            y: int(&value["y"]),
        };
        let Some(range) = physics::range(
            input["bulk"].as_str(),
            int(&input["strength"]),
            input["gravity"].as_str(),
        ) else {
            return json!({ "range": null });
        };
        let measured = (!input["room"].is_null()).then(|| {
            let room = box_of(&input["room"]);
            let from = spot(&input["from"]);
            let at = &input["at"];
            if !at["person"].is_null() {
                Some((spot(&at["person"]), 0))
            } else if !at["way_out"].is_null() {
                physics::by_the_way_out(&room, &box_of(&at["way_out"]), from)
                    .map(|beside| (beside, 1))
            } else {
                None
            }
            .map(|(to, through)| (from, to, physics::paces(from, to) + through))
        });
        let Some((from, to, distance)) = measured.flatten() else {
            return json!({ "range": range, "distance": null });
        };
        let reach = physics::Reach {
            range,
            distance: Some(distance),
        };
        json!({
            "range": range,
            "distance": distance,
            "short": reach.short(),
            "landed": reach.short().then(|| {
                let landed = spot::along(from, to, range);
                json!({ "x": landed.x, "y": landed.y })
            }),
        })
    });
}

#[test]
fn carry() {
    use renderedstep_engine::carry::{self, Body, Held, Place, Refused};
    let table = carry::table();
    let constants = json!({
        "hands": table.hands,
        "hands_for": table.hands_for,
        "weight": table.weight,
        "load_divisor": table.load_divisor,
        "size": table.size,
        "storage": table
            .storage
            .iter()
            .map(|(place, storage)| json!([place, {"fits": storage.fits, "room": storage.room}]))
            .collect::<Vec<_>>(),
    });
    let place = |value: &Value| match value.as_u64() {
        Some(index) => Place::Stowed(index as usize),
        None => Place::Hands,
    };
    check("carry", constants, |input| {
        let body = Body {
            strength: int(&input["strength"]),
            storage: input["storage"]
                .as_array()
                .expect("storage")
                .iter()
                .map(|place| place.as_str().expect("a storage word").to_string())
                .collect(),
        };
        let held: Vec<Held> = input["held"]
            .as_array()
            .expect("held")
            .iter()
            .map(|thing| Held {
                bulk: thing["bulk"].as_str().expect("a bulk"),
                place: place(&thing["stowed"]),
            })
            .collect();
        match carry::fits(input["bulk"].as_str().expect("a bulk"), &held, &body) {
            Ok(Place::Hands) => json!({ "fits": true, "stowed": null }),
            Ok(Place::Stowed(index)) => json!({ "fits": true, "stowed": index }),
            Err(refused) => {
                let mut answer = json!({ "fits": false, "reason": refused.reason() });
                match refused {
                    Refused::Immovable => {}
                    Refused::Heavy { weight, bears } => {
                        answer["weight"] = json!(weight);
                        answer["bears"] = json!(bears);
                    }
                    Refused::Load {
                        carried,
                        weight,
                        bears,
                    } => {
                        answer["carried"] = json!(carried);
                        answer["weight"] = json!(weight);
                        answer["bears"] = json!(bears);
                    }
                    Refused::Hands { free, needs } => {
                        answer["free"] = json!(free);
                        answer["needs"] = json!(needs);
                    }
                }
                answer
            }
        }
    });
}

#[test]
fn material() {
    use renderedstep_engine::material;
    use renderedstep_engine::records::Records;
    let constants = json!({
        "materials": renderedstep_engine::data::kits()
            .materials
            .iter()
            .map(|(name, rule)| json!({
                "material": name,
                "combustible": rule.combustible,
                "fragility": rule.fragility,
                "names": rule.names,
            }))
            .collect::<Vec<Value>>(),
    });
    check("material", constants, |input| {
        if let Some(name) = input["name"].as_str() {
            return json!({ "material": material::of(name) });
        }
        if let Some(story) = input["story"].as_i64() {
            let records = Records::from_json(&input["records"]);
            let findings: Vec<Value> = material::findings(&records, story)
                .into_iter()
                .map(|found| {
                    json!({
                        "code": found.code,
                        "severity": found.severity,
                        "message": found.message,
                        "remedy": found.remedy,
                        "subject": [found.subject.0, found.subject.1],
                    })
                })
                .collect();
            return json!({ "findings": findings });
        }
        let row = input.as_object().expect("a row").clone();
        json!({ "against": material::against(&row) })
    });
}

#[test]
fn divide() {
    use renderedstep_engine::divide;
    use renderedstep_engine::room::Thing;
    let act = |act: Option<&renderedstep_engine::data::Divide>| {
        act.map(|act| {
            json!({
                "leaves": act.leaves,
                "check": act.check.as_ref().map(|(ability, penalty)| json!([ability, penalty])),
            })
        })
    };
    let constants = json!({
        "kinds": divide::KINDS,
        "disposition": divide::DIVIDED,
        "acts": renderedstep_engine::data::kits()
            .materials
            .iter()
            .map(|(name, rule)| json!({
                "material": name,
                "tear": act(rule.tear.as_ref()),
                "smash": act(rule.smash.as_ref()),
            }))
            .collect::<Vec<Value>>(),
    });
    check("divide", constants, |input| {
        let kind = input["kind"].as_str().expect("a kind");
        if let Some(row) = input["row"].as_object() {
            let pieces = divide::pieces(row, kind).map(|columns| {
                columns
                    .into_iter()
                    .map(|(column, value)| (column.to_string(), value))
                    .collect::<serde_json::Map<String, Value>>()
            });
            return json!({ "pieces": pieces });
        }
        let thing = &input["thing"];
        let thing = Thing {
            material: opt_str(&thing["material"]),
            fixture: thing["fixture"].as_bool().unwrap_or(false),
            bound: thing["bound"].as_bool().unwrap_or(false),
            ..Thing::new(1, thing["name"].as_str().expect("a name"), true)
        };
        let abilities: Vec<(String, i64)> = input["abilities"]
            .as_object()
            .map(|scores| {
                scores
                    .iter()
                    .map(|(ability, score)| (ability.clone(), int(score)))
                    .collect()
            })
            .unwrap_or_default();
        json!({
            "offered": divide::offered(kind, &thing, &abilities),
            "possible": divide::possible(kind, &thing, &abilities),
        })
    });
}

#[test]
fn wear() {
    use renderedstep_engine::{data, records::Records, wear};
    let table = |rows: &[(String, String)]| {
        let rows: Vec<(&str, &String)> = rows.iter().map(|(k, v)| (k.as_str(), v)).collect();
        pairs(&rows, |value| json!(value))
    };
    let constants = json!({
        "places": wear::places(),
        "under": table(&data::wear().under),
        "kit_wear": table(&data::kits().wear),
    });
    check("wear", constants, |input| {
        let records = Records::from_json(&input["records"]);
        let found: Vec<Value> = wear::findings(&records, int(&input["story"]))
            .into_iter()
            .map(|finding| {
                json!({
                    "code": finding.code,
                    "severity": finding.severity,
                    "remedy": finding.remedy,
                    "subject": [finding.subject.0, finding.subject.1],
                    "message": finding.message,
                })
            })
            .collect();
        Value::Array(found)
    });
}

#[test]
fn reach() {
    use renderedstep_engine::{reach, records::Records};
    let constants = json!({ "step_back_paces": reach::STEP_BACK_PACES });
    check("reach", constants, |input| {
        let spot = |value: &Value| Spot {
            x: int(&value["x"]),
            y: int(&value["y"]),
        };
        let spots = |value: &Value| -> Vec<Spot> {
            value.as_array().expect("spots").iter().map(spot).collect()
        };
        let spot_json = |at: Spot| json!({ "x": at.x, "y": at.y });
        match input["ask"].as_str().expect("an ask") {
            "within" => json!(reach::within_reach(
                spot(&input["from"]),
                spot(&input["to"])
            )),
            "nearest_free" => json!(reach::nearest_free(
                &box_of(&input["room"]),
                spot(&input["target"]),
                spot(&input["from"]),
                &spots(&input["taken"]),
            )
            .map(spot_json)),
            "step_back" => match reach::step_back(
                &box_of(&input["room"]),
                spot(&input["from"]),
                spot(&input["away"]),
            ) {
                Ok(at) => json!({ "at": spot_json(at) }),
                Err(reach::Refused::NoRoomBehind) => json!({ "refused": "no_room_behind" }),
            },
            "nearest_within_reach" => json!(reach::nearest_within_reach(
                spot(&input["from"]),
                &spots(&input["people"]),
            )),
            "findings" => {
                let records = Records::from_json(&input["records"]);
                let found: Vec<Value> = reach::findings(&records, int(&input["story"]))
                    .into_iter()
                    .map(|finding| {
                        json!({
                            "code": finding.code,
                            "severity": finding.severity,
                            "remedy": finding.remedy,
                            "subject": [finding.subject.0, finding.subject.1],
                            "message": finding.message,
                        })
                    })
                    .collect();
                Value::Array(found)
            }
            ask => panic!("no ask {ask}"),
        }
    });
}

#[test]
fn layout() {
    use renderedstep_engine::boxes::WALLS;
    use renderedstep_engine::data::{self, Sides};
    use renderedstep_engine::{layout, records::Records};
    let sides_json = |sides: Sides| {
        json!({
            "width": [sides.width.0, sides.width.1],
            "depth": [sides.depth.0, sides.depth.1],
        })
    };
    let table = data::location_size();
    let constants = json!({
        "default": sides_json(table.default),
        "kinds": pairs(&table.kinds.iter().map(|(kind, sides)| (kind.as_str(), *sides)).collect::<Vec<_>>(), |sides| sides_json(*sides)),
        "sides": WALLS,
    });
    check("layout", constants, |input| {
        let spot_json = |at: Spot| json!({ "x": at.x, "y": at.y });
        match input["ask"].as_str().expect("an ask") {
            "sides" => sides_json(layout::sides(input["kind"].as_str())),
            "size" => {
                let (width, depth) = layout::size(
                    int(&input["story"]),
                    int(&input["room"]),
                    input["kind"].as_str(),
                );
                json!({ "width": width, "depth": depth })
            }
            "side" => json!(layout::side(int(&input["story"]), int(&input["way"]))),
            "beside" => spot_json(layout::beside(
                &box_of(&input["room"]),
                input["side"].as_str().expect("a side"),
            )),
            "by_the_way_out" => spot_json(layout::by_the_way_out(
                int(&input["story"]),
                &box_of(&input["room"]),
                int(&input["way"]),
            )),
            "doors" => {
                fn kept(way: &Value) -> Option<(&str, Spot)> {
                    Some((
                        way["wall"].as_str()?,
                        Spot {
                            x: int(&way["x"]),
                            y: int(&way["y"]),
                        },
                    ))
                }
                let ways: Vec<(i64, Option<(&str, Spot)>)> = input["ways"]
                    .as_array()
                    .expect("ways")
                    .iter()
                    .map(|way| (int(&way["way"]), kept(way)))
                    .collect();
                let taken: Vec<Rect> = input["taken"]
                    .as_array()
                    .expect("taken")
                    .iter()
                    .map(|rect| Rect {
                        x: int(&rect["x"]),
                        y: int(&rect["y"]),
                        width: int(&rect["width"]),
                        depth: int(&rect["depth"]),
                    })
                    .collect();
                layout::doors(int(&input["story"]), &box_of(&input["room"]), &ways, &taken)
                    .into_iter()
                    .map(|(way, door)| match door {
                        Some(door) => json!({
                            "way": way,
                            "wall": door.wall,
                            "cell": spot_json(door.cell),
                        }),
                        None => json!({ "way": way, "wall": null, "cell": null }),
                    })
                    .collect()
            }
            "lay_out" => {
                let records = Records::from_json(&input["records"]);
                let placed = |spots: &[(i64, Spot)]| -> Value {
                    spots
                        .iter()
                        .map(|(id, at)| json!([id, spot_json(*at)]))
                        .collect()
                };
                layout::lay_out(&records, int(&input["story"]))
                    .into_iter()
                    .map(|room| {
                        json!({
                            "location": room.location,
                            "name": room.name,
                            "box": box_json(&room.r#box),
                            "items": placed(&room.items),
                            "people": placed(&room.people),
                        })
                    })
                    .collect()
            }
            ask => panic!("no ask {ask}"),
        }
    });
}
