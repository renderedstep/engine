//! The engine's data files (`data/`, see its README): the words a model is
//! handed and the tables a rule reads. They are the one copy of those
//! strings, compiled in: nothing here retypes them, and the game reads the
//! same bytes through [`files`] rather than keeping a copy of its own.

use std::sync::OnceLock;
use yaml_rust2::{Yaml, YamlLoader};

const GRAMMAR: &str = include_str!("../data/playthrough/grammar.yml");
const REQUEST: &str = include_str!("../data/playthrough/classifier/request.yml");

/// Every data file, by its path under `data/` without `.yml`, and its
/// text exactly as compiled in: what a host that reads the same words
/// (the game's `EngineData`) reads.
pub fn files() -> [(&'static str, &'static str); 17] {
    [
        ("character/desires", DESIRES),
        ("item/inscriber", INSCRIBER),
        ("item/kits", KITS),
        ("item/wear", WEAR),
        ("location/generator", LOCATION_GENERATOR),
        ("location/kind", LOCATION_KIND),
        ("location/size", LOCATION_SIZE),
        ("location/town", LOCATION_TOWN),
        ("physics", PHYSICS),
        ("playthrough/classifier", CLASSIFIER),
        ("playthrough/classifier/request", REQUEST),
        ("playthrough/grammar", GRAMMAR),
        ("playthrough/volition/speech", SPEECH),
        ("playthrough/volition/weights", WEIGHTS),
        ("scene/ending", ENDING),
        ("scene/generator", SCENE_GENERATOR),
        ("scene/narrator", NARRATOR),
    ]
}

fn load(name: &str, text: &str) -> Yaml {
    YamlLoader::load_from_str(text)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("{name}: no document"))
}

fn string(value: &Yaml, what: &str) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{what} is not a string"))
        .to_string()
}

/// A map's entries in file order, as strings.
fn pairs(value: &Yaml, what: &str) -> Vec<(String, String)> {
    value
        .as_hash()
        .unwrap_or_else(|| panic!("{what} is not a map"))
        .iter()
        .map(|(key, value)| (string(key, what), string(value, what)))
        .collect()
}

/// The fixed grammar's verb table: each word a player may type, and the verb
/// it is read as, in file order.
pub fn verbs() -> &'static [(String, String)] {
    static VERBS: OnceLock<Vec<(String, String)>> = OnceLock::new();
    VERBS.get_or_init(|| pairs(&load("grammar.yml", GRAMMAR)["verbs"], "verbs"))
}

/// One target question's premise and its `nothing` criterion.
#[derive(Clone, Debug)]
pub struct Target {
    pub action: String,
    pub premise: String,
    pub nothing: String,
}

/// The wording of a System One request, as the Ruby engine sends it.
#[derive(Clone, Debug)]
pub struct RequestTexts {
    pub intent_instructions: String,
    pub intent_criteria: Vec<(String, String)>,
    /// Still carrying its `%{nothing}` placeholders.
    pub target_instructions: String,
    pub targets: Vec<Target>,
    pub also_named_instructions: String,
    pub also_named_nothing: String,
    pub named_more_than_one_instructions: String,
    pub named_more_than_one_criteria: Vec<(String, String)>,
    pub target_present_instructions: String,
    pub target_present_criteria: Vec<(String, String)>,
}

pub fn request_texts() -> &'static RequestTexts {
    static TEXTS: OnceLock<RequestTexts> = OnceLock::new();
    TEXTS.get_or_init(|| {
        let doc = load("request.yml", REQUEST);
        let text = |key: &str| string(&doc[key], key);
        let targets = doc["targets"]
            .as_hash()
            .expect("targets is a map")
            .iter()
            .map(|(action, target)| Target {
                action: string(action, "targets"),
                premise: string(&target["premise"], "premise"),
                nothing: string(&target["nothing"], "nothing"),
            })
            .collect();
        RequestTexts {
            intent_instructions: text("intent_instructions"),
            intent_criteria: pairs(&doc["intent_criteria"], "intent_criteria"),
            target_instructions: text("target_instructions"),
            targets,
            also_named_instructions: text("also_named_instructions"),
            also_named_nothing: text("also_named_nothing"),
            named_more_than_one_instructions: text("named_more_than_one_instructions"),
            named_more_than_one_criteria: pairs(
                &doc["named_more_than_one_criteria"],
                "named_more_than_one_criteria",
            ),
            target_present_instructions: text("target_present_instructions"),
            target_present_criteria: pairs(
                &doc["target_present_criteria"],
                "target_present_criteria",
            ),
        }
    })
}

const SCENE_GENERATOR: &str = include_str!("../data/scene/generator.yml");
const LOCATION_GENERATOR: &str = include_str!("../data/location/generator.yml");
const DESIRES: &str = include_str!("../data/character/desires.yml");
const NARRATOR: &str = include_str!("../data/scene/narrator.yml");
const CLASSIFIER: &str = include_str!("../data/playthrough/classifier.yml");
const ENDING: &str = include_str!("../data/scene/ending.yml");
const INSCRIBER: &str = include_str!("../data/item/inscriber.yml");

/// `config/engine/scene/ending.yml`: the instructions the last paragraph of
/// a game is written under (`Scene::Ending::INSTRUCTIONS`).
pub fn ending_instructions() -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "scene/ending.yml", ENDING, "instructions")
}

/// `config/engine/item/inscriber.yml`: the instructions the words on a
/// readable thing are written under (`Item::Inscriber::INSTRUCTIONS`).
pub fn inscriber_instructions() -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "item/inscriber.yml", INSCRIBER, "instructions")
}

/// `config/engine/playthrough/classifier.yml`: the classifier's
/// instructions.
pub fn classifier_instructions() -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(
        &FILE,
        "playthrough/classifier.yml",
        CLASSIFIER,
        "instructions",
    )
}

/// One string of a vendored file, by key.
fn text_of(file: &'static OnceLock<Yaml>, name: &str, source: &str, key: &str) -> &'static str {
    file.get_or_init(|| load(name, source))[key]
        .as_str()
        .unwrap_or_else(|| panic!("{name}: {key} is not a string"))
}

/// `config/engine/scene/generator.yml`: the arrival writer's words.
pub fn scene_generator(key: &str) -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "scene/generator.yml", SCENE_GENERATOR, key)
}

/// `config/engine/location/generator.yml`: the room writer's words.
pub fn location_generator(key: &str) -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "location/generator.yml", LOCATION_GENERATOR, key)
}

/// `config/engine/character/desires.yml`: the desire writer's words.
pub fn desires(key: &str) -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "character/desires.yml", DESIRES, key)
}

/// `config/engine/scene/narrator.yml`: the narrator's instructions.
pub fn narrator_instructions() -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "scene/narrator.yml", NARRATOR, "instructions")
}

/// `config/engine/scene/narrator.yml`'s `reaction`: the whole ask on a turn
/// whose act the game told in its own line, with `%{act}` and `%{recorded}`
/// still in it.
pub fn narrator_reaction() -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    text_of(&FILE, "scene/narrator.yml", NARRATOR, "reaction")
}

/// `config/engine/scene/narrator.yml`'s `called`: `person`, the line for one
/// person the player calls something, with `%{name}`, `%{called}`,
/// `%{Called}` and `%{them}` still in it, and `others`, the line after
/// them all.
pub fn narrator_called(key: &str) -> &'static str {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    file_of(&FILE, "scene/narrator.yml", NARRATOR)["called"][key]
        .as_str()
        .unwrap_or_else(|| panic!("scene/narrator.yml: called.{key} is not a string"))
}

/// `Scene::Narrator::DOING`: what the narrator is told a kind of turn is, for
/// the kinds that have a sentence.
pub fn narrator_doing(intent: &str) -> Option<&'static str> {
    narrator_doings()[intent].as_str()
}

/// `Scene::Narrator::DOING.keys`: the kinds of turn that have a sentence, in
/// file order.
pub fn narrator_doing_intents() -> Vec<&'static str> {
    narrator_doings()
        .as_hash()
        .map(|doing| doing.keys().filter_map(Yaml::as_str).collect())
        .unwrap_or_default()
}

fn narrator_doings() -> &'static Yaml {
    static FILE: OnceLock<Yaml> = OnceLock::new();
    &file_of(&FILE, "scene/narrator.yml", NARRATOR)["doing"]
}

fn file_of(file: &'static OnceLock<Yaml>, name: &str, source: &str) -> &'static Yaml {
    file.get_or_init(|| load(name, source))
}

const WEIGHTS: &str = include_str!("../data/playthrough/volition/weights.yml");

/// `Playthrough::Volition::Weights`: the weight every act starts from, and
/// each pursuit's extra weight per act shape, in file order.
pub struct Weights {
    pub base: i64,
    pub table: Vec<(String, Vec<(String, i64)>)>,
}

pub fn weights() -> &'static Weights {
    static WEIGHTS_TABLE: OnceLock<Weights> = OnceLock::new();
    WEIGHTS_TABLE.get_or_init(|| {
        let file = load("weights.yml", WEIGHTS);
        let base = file["base"].as_i64().expect("a base weight");
        let table = file["table"]
            .as_hash()
            .expect("a table of pursuits")
            .iter()
            .map(|(pursuit, row)| {
                let row = row
                    .as_hash()
                    .expect("a pursuit's weights")
                    .iter()
                    .map(|(shape, weight)| {
                        (
                            string(shape, "a shape"),
                            weight.as_i64().expect("a whole weight"),
                        )
                    })
                    .collect();
                (string(pursuit, "a pursuit"), row)
            })
            .collect();
        Weights { base, table }
    })
}

const SPEECH: &str = include_str!("../data/playthrough/volition/speech.yml");

/// A pair of values, one for an ordinary turn and one for an arrival.
pub struct PerTurn {
    pub turn: i64,
    pub arrival: i64,
}

/// `data/playthrough/volition/speech.yml`: the speech die's shapes, the
/// weight of saying nothing, the cooldown, how many may speak at once, and
/// each pursuit's weight per shape, in file order.
pub struct Speech {
    pub shapes: Vec<String>,
    pub silent: PerTurn,
    pub cooldown_turns: i64,
    pub max_speakers: PerTurn,
    pub table: Vec<(String, Vec<(String, i64)>)>,
}

pub fn speech() -> &'static Speech {
    static SPEECH_TABLE: OnceLock<Speech> = OnceLock::new();
    SPEECH_TABLE.get_or_init(|| {
        let file = load("speech.yml", SPEECH);
        let whole = |value: &Yaml, what: &str| {
            value
                .as_i64()
                .unwrap_or_else(|| panic!("{what} is not a whole number"))
        };
        let per_turn = |value: &Yaml, what: &str| PerTurn {
            turn: whole(&value["turn"], what),
            arrival: whole(&value["arrival"], what),
        };
        let shapes: Vec<String> = file["shapes"]
            .as_vec()
            .expect("a list of shapes")
            .iter()
            .map(|shape| string(shape, "a shape"))
            .collect();
        let table = file["table"]
            .as_hash()
            .expect("a table of pursuits")
            .iter()
            .map(|(pursuit, row)| {
                let row: Vec<(String, i64)> = row
                    .as_hash()
                    .expect("a pursuit's weights")
                    .iter()
                    .map(|(shape, weight)| (string(shape, "a shape"), whole(weight, "a weight")))
                    .collect();
                assert!(
                    row.iter().map(|(shape, _)| shape).eq(shapes.iter()),
                    "a pursuit weighs every shape, in order"
                );
                (string(pursuit, "a pursuit"), row)
            })
            .collect();
        Speech {
            silent: per_turn(&file["silent"], "silent"),
            cooldown_turns: whole(&file["cooldown_turns"], "cooldown_turns"),
            max_speakers: per_turn(&file["max_speakers"], "max_speakers"),
            shapes,
            table,
        }
    })
}

const PHYSICS: &str = include_str!("../data/physics.yml");

/// `data/physics.yml`: the physics and item tables. Each table keeps its
/// file order; a `None` is a row the file leaves empty on purpose (a thing
/// that does not move, a thing that never breaks).
#[derive(Debug)]
pub struct Physics {
    pub bulk: Vec<(String, Option<i64>)>,
    pub thrown_damage: Vec<(String, i64)>,
    pub gravity: Vec<(String, i64)>,
    pub fall_die: i64,
    pub fall_save: String,
    pub throw_range: Vec<(String, i64)>,
    pub throw_reach_per_strength: i64,
    pub throw_reach_cap: i64,
    pub fragility: Vec<(String, Option<i64>)>,
    pub break_die: i64,
    pub height_step: Vec<(String, i64)>,
    pub surface: Vec<(String, i64)>,
    pub carry: Carry,
}

/// `data/physics.yml`'s `carry`: what a body can hold, and where.
#[derive(Debug)]
pub struct Carry {
    pub hands: i64,
    pub hands_for: Vec<(String, i64)>,
    pub weight: Vec<(String, i64)>,
    pub load_divisor: i64,
    pub size: Vec<(String, i64)>,
    pub storage: Vec<(String, Storage)>,
}

/// One storage place: the bulks that fit in it and how much room it has.
#[derive(Debug)]
pub struct Storage {
    pub fits: Vec<String>,
    pub room: i64,
}

/// `carry`'s shape: every key, and nothing else.
const CARRY_KEYS: &[&str] = &[
    "hands",
    "hands_for",
    "weight",
    "load_divisor",
    "size",
    "storage",
];

/// The file's shape: every top-level key, and nothing else.
const PHYSICS_KEYS: &[&str] = &[
    "bulk",
    "thrown_damage",
    "gravity",
    "fall_die",
    "fall_save",
    "throw_range",
    "throw_reach_per_strength",
    "throw_reach_cap",
    "fragility",
    "break_die",
    "height_step",
    "surface",
    "carry",
];

pub fn physics() -> &'static Physics {
    static TABLES: OnceLock<Physics> = OnceLock::new();
    TABLES.get_or_init(|| read_physics(PHYSICS))
}

fn read_physics(source: &str) -> Physics {
    let file = load("physics.yml", source);
    let keys: Vec<String> = file
        .as_hash()
        .expect("physics.yml: a map")
        .keys()
        .map(|key| string(key, "physics.yml"))
        .collect();
    assert_eq!(keys, PHYSICS_KEYS, "physics.yml: its keys, in order");
    let table = |key: &str, empty: bool| -> Vec<(String, Option<i64>)> {
        let rows: Vec<(String, Option<i64>)> = file[key]
            .as_hash()
            .unwrap_or_else(|| panic!("physics.yml: {key} is not a map"))
            .iter()
            .map(|(row, value)| {
                let row = string(row, key);
                let value = match value {
                    Yaml::Integer(value) => Some(*value),
                    Yaml::Null if empty => None,
                    _ => panic!("physics.yml: {key}.{row} is not a whole number"),
                };
                (row, value)
            })
            .collect();
        assert!(!rows.is_empty(), "physics.yml: {key} is empty");
        rows
    };
    let whole = |key: &str| -> Vec<(String, i64)> {
        table(key, false)
            .into_iter()
            .map(|(row, value)| (row, value.expect("a whole number")))
            .collect()
    };
    let number = |key: &str| {
        file[key]
            .as_i64()
            .unwrap_or_else(|| panic!("physics.yml: {key} is not a whole number"))
    };
    let physics = Physics {
        bulk: table("bulk", true),
        thrown_damage: whole("thrown_damage"),
        gravity: whole("gravity"),
        fall_die: number("fall_die"),
        fall_save: string(&file["fall_save"], "fall_save"),
        throw_range: whole("throw_range"),
        throw_reach_per_strength: number("throw_reach_per_strength"),
        throw_reach_cap: number("throw_reach_cap"),
        fragility: table("fragility", true),
        break_die: number("break_die"),
        height_step: whole("height_step"),
        surface: whole("surface"),
        carry: read_carry(&file["carry"]),
    };
    // A thing that moves strikes for a die and flies a range; one that does
    // not has neither.
    let moving: Vec<&str> = physics
        .bulk
        .iter()
        .filter(|(_, penalty)| penalty.is_some())
        .map(|(bulk, _)| bulk.as_str())
        .collect();
    assert_eq!(
        rows(&physics.thrown_damage),
        moving,
        "physics.yml: thrown_damage"
    );
    assert_eq!(
        rows(&physics.throw_range),
        moving,
        "physics.yml: throw_range"
    );
    for die in [physics.fall_die, physics.break_die]
        .into_iter()
        .chain(physics.thrown_damage.iter().map(|(_, die)| *die))
    {
        assert!(die > 0, "physics.yml: a die of {die} sides");
    }
    // A thing that moves can be held; one that does not cannot.
    let carry = &physics.carry;
    for (key, table) in [
        ("hands_for", &carry.hands_for),
        ("weight", &carry.weight),
        ("size", &carry.size),
    ] {
        assert_eq!(rows(table), moving, "physics.yml: carry.{key}");
    }
    for (place, storage) in &carry.storage {
        for bulk in &storage.fits {
            assert!(
                moving.contains(&bulk.as_str()),
                "physics.yml: carry.storage.{place} fits {bulk}, which does not move"
            );
        }
    }
    physics
}

fn read_carry(file: &Yaml) -> Carry {
    let keys: Vec<String> = file
        .as_hash()
        .expect("physics.yml: carry is not a map")
        .keys()
        .map(|key| string(key, "physics.yml: carry"))
        .collect();
    assert_eq!(keys, CARRY_KEYS, "physics.yml: carry's keys, in order");
    let number = |value: &Yaml, what: &str| {
        value
            .as_i64()
            .unwrap_or_else(|| panic!("physics.yml: carry.{what} is not a whole number"))
    };
    let whole = |key: &str| -> Vec<(String, i64)> {
        file[key]
            .as_hash()
            .unwrap_or_else(|| panic!("physics.yml: carry.{key} is not a map"))
            .iter()
            .map(|(row, value)| {
                let row = string(row, key);
                let value = number(value, &format!("{key}.{row}"));
                (row, value)
            })
            .collect()
    };
    let storage = file["storage"]
        .as_hash()
        .expect("physics.yml: carry.storage is not a map")
        .iter()
        .map(|(place, value)| {
            let place = string(place, "carry.storage");
            let fits = value["fits"]
                .as_vec()
                .unwrap_or_else(|| panic!("physics.yml: carry.storage.{place}.fits is not a list"))
                .iter()
                .map(|bulk| string(bulk, "carry.storage"))
                .collect();
            let room = number(&value["room"], &format!("storage.{place}.room"));
            (place, Storage { fits, room })
        })
        .collect();
    let carry = Carry {
        hands: number(&file["hands"], "hands"),
        hands_for: whole("hands_for"),
        weight: whole("weight"),
        load_divisor: number(&file["load_divisor"], "load_divisor"),
        size: whole("size"),
        storage,
    };
    assert!(carry.load_divisor > 0, "physics.yml: carry.load_divisor");
    carry
}

/// A table's rows, without their values.
fn rows(rows: &[(String, i64)]) -> Vec<&str> {
    rows.iter().map(|(row, _)| row.as_str()).collect()
}

const LOCATION_KIND: &str = include_str!("../data/location/kind.yml");

/// `data/location/kind.yml`: what sort of place a room may be, how
/// cluttered, and which rooms a building of each sort has.
pub struct LocationKind {
    pub kinds: Vec<String>,
    pub densities: Vec<String>,
    pub buildings: Vec<(String, Building)>,
}

/// One building's rooms: the one you walk in at, then the bands the rest are
/// dealt from, in the order ground, above, below.
pub struct Building {
    pub entry: String,
    pub bands: [Vec<String>; 3],
}

fn strings(value: &Yaml, what: &str) -> Vec<String> {
    value
        .as_vec()
        .unwrap_or_else(|| panic!("{what} is not a list"))
        .iter()
        .map(|word| string(word, what))
        .collect()
}

pub fn location_kind() -> &'static LocationKind {
    static KIND: OnceLock<LocationKind> = OnceLock::new();
    KIND.get_or_init(|| {
        let file = load("location/kind.yml", LOCATION_KIND);
        let buildings = file["buildings"]
            .as_hash()
            .expect("buildings is a map")
            .iter()
            .map(|(name, plan)| {
                let band = |key: &str| strings(&plan[key], key);
                (
                    string(name, "a building"),
                    Building {
                        entry: string(&plan["entry"], "entry"),
                        bands: [band("ground"), band("above"), band("below")],
                    },
                )
            })
            .collect();
        LocationKind {
            kinds: strings(&file["kinds"], "kinds"),
            densities: strings(&file["densities"], "densities"),
            buildings,
        }
    })
}

const LOCATION_SIZE: &str = include_str!("../data/location/size.yml");

/// One side's band in whole paces, lowest first, both ends included.
pub type Band = (i64, i64);

/// `data/location/size.yml`: how big a room that stands on its own is, by
/// its sort, and for a room with no sort or one the table does not know.
#[derive(Debug)]
pub struct LocationSize {
    pub default: Sides,
    pub kinds: Vec<(String, Sides)>,
}

/// A room's width (west to east) and depth (north to south) bands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub width: Band,
    pub depth: Band,
}

/// The file's shape: every top-level key, and nothing else.
const LOCATION_SIZE_KEYS: &[&str] = &["default", "kinds"];

pub fn location_size() -> &'static LocationSize {
    static TABLES: OnceLock<LocationSize> = OnceLock::new();
    TABLES.get_or_init(|| read_location_size(LOCATION_SIZE))
}

fn read_location_size(source: &str) -> LocationSize {
    let file = load("location/size.yml", source);
    let keys: Vec<String> = entries(&file, "location/size.yml")
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, LOCATION_SIZE_KEYS, "location/size.yml: its keys");
    let sides = |value: &Yaml, what: &str| -> Sides {
        let keys: Vec<String> = entries(value, what)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(keys, ["width", "depth"], "location/size.yml: {what}'s keys");
        let band = |key: &str| -> Band {
            let ends: Vec<i64> = value[key]
                .as_vec()
                .unwrap_or_else(|| panic!("location/size.yml: {what}.{key} is not a list"))
                .iter()
                .map(|end| {
                    end.as_i64().unwrap_or_else(|| {
                        panic!("location/size.yml: {what}.{key} is not whole numbers")
                    })
                })
                .collect();
            let [low, high] = ends[..] else {
                panic!("location/size.yml: {what}.{key} is not two ends");
            };
            assert!(
                1 <= low && low <= high,
                "location/size.yml: {what}.{key} runs from {low} to {high}"
            );
            (low, high)
        };
        Sides {
            width: band("width"),
            depth: band("depth"),
        }
    };
    let kinds: Vec<(String, Sides)> = entries(&file["kinds"], "location/size.yml: kinds")
        .into_iter()
        .map(|(kind, value)| {
            let sides = sides(value, &kind);
            (kind, sides)
        })
        .collect();
    // One band for each sort a room may be, and none for a sort it may not.
    let mut named: Vec<&str> = kinds.iter().map(|(kind, _)| kind.as_str()).collect();
    let mut every: Vec<&str> = location_kind().kinds.iter().map(String::as_str).collect();
    named.sort_unstable();
    every.sort_unstable();
    assert_eq!(
        named, every,
        "location/size.yml: one band for each sort in location/kind.yml"
    );
    LocationSize {
        default: sides(&file["default"], "default"),
        kinds,
    }
}

const LOCATION_TOWN: &str = include_str!("../data/location/town.yml");

/// `data/location/town.yml`: the buildings a town's lots are dealt, each a
/// building of `location/kind.yml` with the weight it is dealt with, in
/// file order.
#[derive(Debug)]
pub struct LocationTown {
    pub lots: Vec<(String, i64)>,
    /// The map creator's closed list of sizes, in file order.
    pub sizes: Vec<TownSize>,
    /// The shapes a town's streets take.
    pub patterns: Vec<String>,
    /// Each trade a quarter lives by, and the lots dealt in it by weight.
    pub trades: Vec<(String, Vec<(String, i64)>)>,
    /// The parts of a town a quarter or a landmark lies in.
    pub wheres: Vec<String>,
    /// What a town is known by, and what the engine draws for it.
    pub landmarks: Vec<(String, Landmark)>,
}

/// One size the map creator may pick: the bands the engine rolls in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TownSize {
    pub name: String,
    /// The street count, where the world gives none.
    pub streets: Band,
    /// A spine's length, in paces.
    pub spine: Band,
    /// The band of `parameters::INSIDE` a lot is sized from.
    pub lot: String,
}

/// What the engine draws for a landmark: a strip of a sort of
/// `location/kind.yml`, a building of it, or a strip with the building on
/// its far side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landmark {
    pub strip: Option<String>,
    pub building: Option<String>,
}

/// The file's shape: every top-level key, and nothing else.
const LOCATION_TOWN_KEYS: &[&str] = &["lots", "sizes", "patterns", "trades", "wheres", "landmarks"];

pub fn location_town() -> &'static LocationTown {
    static TABLES: OnceLock<LocationTown> = OnceLock::new();
    TABLES.get_or_init(|| read_location_town(LOCATION_TOWN))
}

fn read_location_town(source: &str) -> LocationTown {
    let file = load("location/town.yml", source);
    let keys: Vec<String> = entries(&file, "location/town.yml")
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, LOCATION_TOWN_KEYS, "location/town.yml: its keys");
    let buildings: Vec<&str> = location_kind()
        .buildings
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    let weighted = |value: &Yaml, what: &str| -> Vec<(String, i64)> {
        let table: Vec<(String, i64)> = entries(value, what)
            .into_iter()
            .map(|(kind, weight)| {
                assert!(
                    buildings.contains(&kind.as_str()),
                    "{what}: {kind} is not a building of location/kind.yml"
                );
                let weight = weight
                    .as_i64()
                    .unwrap_or_else(|| panic!("{what}: {kind}'s weight is not a number"));
                assert!(weight > 0, "{what}: {kind}'s weight is {weight}");
                (kind, weight)
            })
            .collect();
        assert!(!table.is_empty(), "{what}: no lots");
        table
    };
    let lots = weighted(&file["lots"], "location/town.yml: lots");
    let band = |value: &Yaml, what: &str| -> Band {
        let ends = integers(value, what);
        let [low, high] = ends[..] else {
            panic!("{what} is not two ends");
        };
        assert!(1 <= low && low <= high, "{what} runs from {low} to {high}");
        (low, high)
    };
    let sizes: Vec<TownSize> = entries(&file["sizes"], "location/town.yml: sizes")
        .into_iter()
        .map(|(name, value)| {
            let what = format!("location/town.yml: sizes.{name}");
            let keys: Vec<String> = entries(value, &what).into_iter().map(|(k, _)| k).collect();
            assert_eq!(keys, ["streets", "spine", "lot"], "{what}: its keys");
            let lot = string(&value["lot"], &what);
            assert!(
                crate::parameters::INSIDE
                    .iter()
                    .any(|(band, sides)| *band == lot && sides.is_some()),
                "{what}: {lot} is not a band of rooms with a footprint"
            );
            TownSize {
                streets: band(&value["streets"], &format!("{what}.streets")),
                spine: band(&value["spine"], &format!("{what}.spine")),
                lot,
                name,
            }
        })
        .collect();
    let list = |key: &str| -> Vec<String> {
        let what = format!("location/town.yml: {key}");
        let words: Vec<String> = file[key]
            .as_vec()
            .unwrap_or_else(|| panic!("{what} is not a list"))
            .iter()
            .map(|word| string(word, &what))
            .collect();
        assert!(!words.is_empty(), "{what}: empty");
        words
    };
    let trades: Vec<(String, Vec<(String, i64)>)> =
        entries(&file["trades"], "location/town.yml: trades")
            .into_iter()
            .map(|(trade, value)| {
                let table = weighted(value, &format!("location/town.yml: trades.{trade}"));
                (trade, table)
            })
            .collect();
    let sorts = &location_kind().kinds;
    let landmarks: Vec<(String, Landmark)> =
        entries(&file["landmarks"], "location/town.yml: landmarks")
            .into_iter()
            .map(|(name, value)| {
                let what = format!("location/town.yml: landmarks.{name}");
                for (key, _) in entries(value, &what) {
                    assert!(key == "strip" || key == "building", "{what}: {key}");
                }
                let strip = value["strip"].as_str().map(str::to_string);
                let building = value["building"].as_str().map(str::to_string);
                assert!(
                    strip.is_some() || building.is_some(),
                    "{what}: draws nothing"
                );
                if let Some(strip) = &strip {
                    assert!(sorts.contains(strip), "{what}: {strip} is no sort");
                }
                if let Some(building) = &building {
                    assert!(
                        buildings.contains(&building.as_str()),
                        "{what}: {building} is no building"
                    );
                }
                (name, Landmark { strip, building })
            })
            .collect();
    for (what, count) in [
        ("sizes", sizes.len()),
        ("trades", trades.len()),
        ("landmarks", landmarks.len()),
    ] {
        assert!(count > 0, "location/town.yml: no {what}");
    }
    LocationTown {
        lots,
        sizes,
        patterns: list("patterns"),
        trades,
        wheres: list("wheres"),
        landmarks,
    }
}

const WEAR: &str = include_str!("../data/item/wear.yml");

/// `data/item/wear.yml`: the closed list of places on a body a thing is
/// worn on, head to foot, and which place lies under which.
#[derive(Debug)]
pub struct Wear {
    pub places: Vec<String>,
    /// Each place beneath another, and the place above it, in file order.
    pub under: Vec<(String, String)>,
}

/// The file's shape: every top-level key, and nothing else.
const WEAR_KEYS: &[&str] = &["places", "under"];

pub fn wear() -> &'static Wear {
    static TABLES: OnceLock<Wear> = OnceLock::new();
    TABLES.get_or_init(|| read_wear(WEAR))
}

fn read_wear(source: &str) -> Wear {
    let file = load("item/wear.yml", source);
    let keys: Vec<String> = entries(&file, "item/wear.yml")
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, WEAR_KEYS, "item/wear.yml: its keys");
    let wear = Wear {
        places: strings(&file["places"], "places"),
        under: pairs(&file["under"], "under"),
    };
    for (index, place) in wear.places.iter().enumerate() {
        assert!(
            !wear.places[..index].contains(place),
            "item/wear.yml: {place} is listed twice"
        );
    }
    for (below, above) in &wear.under {
        for place in [below, above] {
            assert!(
                wear.places.contains(place),
                "item/wear.yml: {place} is under or over a place, and is no place"
            );
        }
        assert!(below != above, "item/wear.yml: {below} is under itself");
    }
    wear
}

const KITS: &str = include_str!("../data/item/kits.yml");

/// `data/item/kits.yml`: what stands in a room of each sort, what lies on or
/// in it, and what small stuff lies about, each table in file order.
#[derive(Debug)]
pub struct Kits {
    pub kit_die: i64,
    pub visible: usize,
    pub density: Vec<(String, Vec<i64>)>,
    pub kinds: Vec<(String, Kit)>,
    pub pieces: Vec<(String, String)>,
    pub holding: Vec<(String, String)>,
    /// The pool each closed piece's inside is drawn from, on its first
    /// search (`kit::contents`).
    pub contents: Vec<(String, String)>,
    /// What is attached to each fixed piece that has anything, in file
    /// order (`kit::roll`).
    pub parts: Vec<(String, Vec<(String, Part)>)>,
    /// What each hold takes off strength on the check to break a part off.
    pub hold_penalty: Vec<(String, i64)>,
    pub pools: Vec<(String, Pool)>,
    pub readable: Vec<String>,
    pub use_kinds: Vec<(String, String)>,
    pub combustible: Vec<String>,
    /// What a thing may be made of, the closed list in file order, each
    /// with what a thing of it always is and the names a kit makes of it.
    pub materials: Vec<(String, Material)>,
    /// The place on a body each wearable thing is worn on
    /// (`data/item/wear.yml`).
    pub wear: Vec<(String, String)>,
    /// The floor each piece takes up that is not one pace by one, as
    /// `(width, depth)` in paces, in file order (`footprint`).
    pub footprints: Vec<(String, (i64, i64))>,
    /// The windows: pieces and names that stand on a cell of a room's
    /// outside wall, and that the doctor holds to it (`footprint`).
    pub windows: Vec<String>,
    /// Pieces that stand on an outside wall without being a window.
    pub on_an_outside_wall: Vec<String>,
    /// The fixed pieces that stand against a wall of their room
    /// (`footprint::against_a_wall`).
    pub wall_pieces: Vec<String>,
    /// How far a world's making may have come, the closed list, lowest
    /// first (`universes.technology_level`).
    pub technologies: Vec<String>,
    /// The least technology each name that needs one takes (`kit::fits`).
    pub needs: Vec<(String, String)>,
}

/// One material: whether a thing of it always or never burns (`None` where
/// either may), the fragilities it may have (`None` for any), how it may be
/// broken apart (`None` where it may not), and the names a kit writes with
/// it.
#[derive(Debug)]
pub struct Material {
    pub combustible: Option<bool>,
    pub fragility: Option<Vec<String>>,
    pub tear: Option<Divide>,
    pub smash: Option<Divide>,
    pub names: Vec<String>,
}

/// One way a material breaks apart (`divide`): what it leaves, and the
/// check it takes, an ability and what is taken off it, or none.
#[derive(Debug, PartialEq, Eq)]
pub struct Divide {
    pub leaves: String,
    pub check: Option<(String, i64)>,
}

/// One sort of place: each piece and its share of the die, and the small
/// stuff that may lie about.
#[derive(Debug)]
pub struct Kit {
    pub pieces: Vec<(String, i64)>,
    pub loose: Vec<String>,
}

/// What lies on or in a piece: how many, one of the list drawn, and the names
/// they are drawn from.
#[derive(Debug)]
pub struct Pool {
    pub count: Vec<i64>,
    pub from: Vec<String>,
}

/// One part a fixed piece is born with: how many, one of the list drawn,
/// how hard it holds, and what it is once it comes away.
#[derive(Debug)]
pub struct Part {
    pub count: Vec<i64>,
    pub hold: String,
    pub bulk: String,
    pub fragility: String,
}

/// The file's shape: every top-level key, and nothing else.
const KITS_KEYS: &[&str] = &[
    "kit_die",
    "visible",
    "density",
    "kinds",
    "pieces",
    "holding",
    "contents",
    "parts",
    "hold_penalty",
    "pools",
    "readable",
    "use_kinds",
    "combustible",
    "materials",
    "wear",
    "footprints",
    "windows",
    "on_an_outside_wall",
    "wall_pieces",
    "technologies",
    "needs",
];

/// A material's keys: `names` always, the others where they are settled.
const MATERIAL_KEYS: &[&str] = &["combustible", "fragility", "tear", "smash", "names"];

/// One way of breaking apart: `leaves` always, and at most one ability with
/// what it takes off.
fn read_divide(material: &str, act: &str, spec: &Yaml) -> Option<Divide> {
    if spec.is_badvalue() {
        return None;
    }
    let mut leaves = None;
    let mut check = None;
    for (key, value) in entries(spec, "a way of breaking apart") {
        if key == "leaves" {
            leaves = Some(string(value, "what an act leaves"));
            continue;
        }
        assert!(
            crate::grammar::ABILITIES.contains(&key.as_str()) && check.is_none(),
            "item/kits.yml: {material}'s {act} has a key {key:?}"
        );
        let penalty = value
            .as_i64()
            .filter(|penalty| *penalty >= 0)
            .unwrap_or_else(|| panic!("item/kits.yml: {material}'s {act} takes off {value:?}"));
        check = Some((key, penalty));
    }
    Some(Divide {
        leaves: leaves
            .unwrap_or_else(|| panic!("item/kits.yml: {material}'s {act} leaves nothing")),
        check,
    })
}

pub fn kits() -> &'static Kits {
    static TABLES: OnceLock<Kits> = OnceLock::new();
    TABLES.get_or_init(|| read_kits(KITS))
}

fn integers(value: &Yaml, what: &str) -> Vec<i64> {
    value
        .as_vec()
        .unwrap_or_else(|| panic!("{what} is not a list"))
        .iter()
        .map(|n| {
            n.as_i64()
                .unwrap_or_else(|| panic!("{what} holds a non-integer"))
        })
        .collect()
}

fn entries<'y>(value: &'y Yaml, what: &str) -> Vec<(String, &'y Yaml)> {
    value
        .as_hash()
        .unwrap_or_else(|| panic!("{what} is not a map"))
        .iter()
        .map(|(key, value)| (string(key, what), value))
        .collect()
}

fn read_kits(source: &str) -> Kits {
    let file = load("item/kits.yml", source);
    let keys: Vec<String> = entries(&file, "item/kits.yml")
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, KITS_KEYS, "item/kits.yml: its keys");
    let number = |key: &str| {
        file[key]
            .as_i64()
            .unwrap_or_else(|| panic!("item/kits.yml: {key} is not an integer"))
    };
    let kits = Kits {
        kit_die: number("kit_die"),
        visible: usize::try_from(number("visible")).expect("item/kits.yml: visible"),
        density: entries(&file["density"], "density")
            .into_iter()
            .map(|(word, band)| (word, integers(band, "a density")))
            .collect(),
        kinds: entries(&file["kinds"], "kinds")
            .into_iter()
            .map(|(kind, kit)| {
                let pieces = entries(&kit["pieces"], "a kind's pieces")
                    .into_iter()
                    .map(|(piece, share)| (piece, share.as_i64().expect("a share is an integer")))
                    .collect();
                (
                    kind,
                    Kit {
                        pieces,
                        loose: strings(&kit["loose"], "a kind's loose"),
                    },
                )
            })
            .collect(),
        pieces: pairs(&file["pieces"], "pieces"),
        holding: pairs(&file["holding"], "holding"),
        contents: pairs(&file["contents"], "contents"),
        parts: entries(&file["parts"], "parts")
            .into_iter()
            .map(|(piece, parts)| {
                let parts = entries(parts, "a piece's parts")
                    .into_iter()
                    .map(|(name, part)| {
                        let word = |key: &str| string(&part[key], "a part's word");
                        (
                            name,
                            Part {
                                count: integers(&part["count"], "a part's count"),
                                hold: word("hold"),
                                bulk: word("bulk"),
                                fragility: word("fragility"),
                            },
                        )
                    })
                    .collect();
                (piece, parts)
            })
            .collect(),
        hold_penalty: entries(&file["hold_penalty"], "hold_penalty")
            .into_iter()
            .map(|(hold, penalty)| {
                (
                    hold,
                    penalty.as_i64().expect("a hold's penalty is an integer"),
                )
            })
            .collect(),
        pools: entries(&file["pools"], "pools")
            .into_iter()
            .map(|(name, pool)| {
                (
                    name,
                    Pool {
                        count: integers(&pool["count"], "a pool's count"),
                        from: strings(&pool["from"], "a pool's names"),
                    },
                )
            })
            .collect(),
        readable: strings(&file["readable"], "readable"),
        use_kinds: pairs(&file["use_kinds"], "use_kinds"),
        combustible: strings(&file["combustible"], "combustible"),
        materials: entries(&file["materials"], "materials")
            .into_iter()
            .map(|(material, spec)| {
                for (key, _) in entries(spec, "a material") {
                    assert!(
                        MATERIAL_KEYS.contains(&key.as_str()),
                        "item/kits.yml: {material} has a key {key:?}"
                    );
                }
                let combustible = (!spec["combustible"].is_badvalue()).then(|| {
                    spec["combustible"].as_bool().unwrap_or_else(|| {
                        panic!("item/kits.yml: {material}'s combustible is not true or false")
                    })
                });
                let fragility = (!spec["fragility"].is_badvalue())
                    .then(|| strings(&spec["fragility"], "a material's fragility"));
                let tear = read_divide(&material, "tear", &spec["tear"]);
                let smash = read_divide(&material, "smash", &spec["smash"]);
                (
                    material,
                    Material {
                        combustible,
                        fragility,
                        tear,
                        smash,
                        names: strings(&spec["names"], "a material's names"),
                    },
                )
            })
            .collect(),
        wear: pairs(&file["wear"], "wear"),
        footprints: entries(&file["footprints"], "footprints")
            .into_iter()
            .map(|(name, sides)| match integers(sides, "a footprint")[..] {
                [width, depth] => (name, (width, depth)),
                _ => panic!("item/kits.yml: {name}'s footprint is not [width, depth]"),
            })
            .collect(),
        windows: strings(&file["windows"], "windows"),
        on_an_outside_wall: strings(&file["on_an_outside_wall"], "on_an_outside_wall"),
        wall_pieces: strings(&file["wall_pieces"], "wall_pieces"),
        technologies: strings(&file["technologies"], "technologies"),
        needs: pairs(&file["needs"], "needs"),
    };
    check_kits(&kits);
    kits
}

/// `Item::Kit.checked!`: a table that cannot be right fails as it is read.
fn check_kits(kits: &Kits) {
    let words = [
        "nothing", "top", "hollow", "closed", "light", "handy", "heavy",
    ];
    let piece = |name: &str| kits.pieces.iter().find(|(p, _)| p == name).map(|(_, w)| w);
    for (name, word) in &kits.pieces {
        assert!(
            words.contains(&word.as_str()),
            "item/kits.yml: {name} is {word:?}"
        );
    }
    for (index, (name, (width, depth))) in kits.footprints.iter().enumerate() {
        assert!(
            piece(name).is_some(),
            "item/kits.yml: {name} has a footprint and is no piece"
        );
        assert!(
            *width >= 1 && *depth >= 1 && (*width, *depth) != (1, 1),
            "item/kits.yml: {name}'s footprint {width} by {depth} is not past one pace by one"
        );
        assert!(
            kits.footprints[..index]
                .iter()
                .all(|(other, _)| other != name),
            "item/kits.yml: {name} has two footprints"
        );
    }
    for name in &kits.on_an_outside_wall {
        assert!(
            piece(name).is_some(),
            "item/kits.yml: {name} stands on an outside wall and is no piece"
        );
        assert!(
            !kits.windows.contains(name),
            "item/kits.yml: {name} is listed as a window and as standing on a wall"
        );
    }
    for (index, name) in kits.wall_pieces.iter().enumerate() {
        assert!(
            matches!(
                piece(name).map(String::as_str),
                Some("nothing" | "top" | "hollow" | "closed")
            ),
            "item/kits.yml: {name} is a wall piece and is no fixed piece"
        );
        assert!(
            kits.wall_pieces[..index].iter().all(|other| other != name),
            "item/kits.yml: {name} is listed twice as a wall piece"
        );
        assert!(
            !kits.windows.contains(name) && !kits.on_an_outside_wall.contains(name),
            "item/kits.yml: {name} is a wall piece and stands on an outside wall"
        );
    }
    for (index, (name, technology)) in kits.needs.iter().enumerate() {
        assert!(
            kits.technologies.contains(technology),
            "item/kits.yml: {name} needs {technology:?}, which is no technology"
        );
        assert!(
            kits.needs[..index].iter().all(|(other, _)| other != name),
            "item/kits.yml: {name} has two needs"
        );
        let named = kits.pieces.iter().any(|(piece, _)| piece == name)
            || kits.pools.iter().any(|(_, pool)| pool.from.contains(name))
            || kits.kinds.iter().any(|(_, kit)| kit.loose.contains(name));
        assert!(
            named,
            "item/kits.yml: {name} has a need and no kit names it"
        );
    }
    for (kind, kit) in &kits.kinds {
        assert!(
            location_kind().kinds.contains(kind),
            "item/kits.yml: {kind} is not a kind"
        );
        for (name, _) in &kit.pieces {
            assert!(
                piece(name).is_some(),
                "item/kits.yml: {kind} lists {name}, which is no piece"
            );
        }
    }
    for (name, pool) in &kits.holding {
        assert!(
            kits.pools.iter().any(|(p, _)| p == pool),
            "item/kits.yml: {name} holds from {pool}, which is no pool"
        );
        assert!(
            piece(name).is_some_and(|w| ["top", "hollow", "closed"].contains(&w.as_str())),
            "item/kits.yml: {name} holds things and is not fixed"
        );
    }
    for (name, pool) in &kits.contents {
        assert!(
            kits.pools.iter().any(|(p, _)| p == pool),
            "item/kits.yml: {name}'s inside is drawn from {pool}, which is no pool"
        );
        assert!(
            piece(name).is_some_and(|w| w == "closed"),
            "item/kits.yml: {name} has an inside and is not closed"
        );
    }
    for (name, word) in &kits.pieces {
        if word == "closed" {
            assert!(
                kits.contents.iter().any(|(p, _)| p == name),
                "item/kits.yml: {name} is closed and has no inside"
            );
        }
        if ["top", "hollow"].contains(&word.as_str()) {
            assert!(
                kits.holding.iter().any(|(p, _)| p == name),
                "item/kits.yml: {name} is {word} and holds nothing"
            );
        }
    }
    let drawn = kits
        .pools
        .iter()
        .flat_map(|(_, pool)| &pool.from)
        .chain(kits.kinds.iter().flat_map(|(_, kit)| &kit.loose));
    for name in drawn {
        assert!(
            piece(name).is_none(),
            "item/kits.yml: {name} is both a piece and a thing"
        );
    }
    let moving = |bulk: &str| {
        physics()
            .bulk
            .iter()
            .any(|(b, penalty)| b == bulk && penalty.is_some())
    };
    for (name, parts) in &kits.parts {
        assert!(
            piece(name)
                .is_some_and(|w| ["nothing", "top", "hollow", "closed"].contains(&w.as_str())),
            "item/kits.yml: {name} has parts and is not fixed"
        );
        for (part, spec) in parts {
            assert!(
                piece(part).is_none(),
                "item/kits.yml: {part} is both a piece and a part"
            );
            assert!(
                !spec.count.is_empty() && spec.count.iter().all(|n| *n >= 0),
                "item/kits.yml: {name}'s {part} has no count"
            );
            assert!(
                kits.hold_penalty.iter().any(|(hold, _)| *hold == spec.hold),
                "item/kits.yml: {name}'s {part} holds {:?}, which has no penalty",
                spec.hold
            );
            assert!(
                moving(&spec.bulk),
                "item/kits.yml: {name}'s {part} is {:?}, which no hand moves",
                spec.bulk
            );
            assert!(
                physics()
                    .fragility
                    .iter()
                    .any(|(f, _)| *f == spec.fragility),
                "item/kits.yml: {name}'s {part} is {:?}, which is no fragility",
                spec.fragility
            );
        }
    }
    let made = |name: &str| {
        piece(name).is_some()
            || kits
                .pools
                .iter()
                .any(|(_, pool)| pool.from.iter().any(|n| n == name))
            || kits
                .kinds
                .iter()
                .any(|(_, kit)| kit.loose.iter().any(|n| n == name))
            || kits
                .parts
                .iter()
                .any(|(_, parts)| parts.iter().any(|(n, _)| n == name))
    };
    let part = |name: &str| {
        kits.parts
            .iter()
            .flat_map(|(_, parts)| parts)
            .find(|(n, _)| n == name)
            .map(|(_, spec)| spec)
    };
    let mut listed: Vec<&str> = Vec::new();
    for (material, spec) in &kits.materials {
        for fragility in spec.fragility.iter().flatten() {
            assert!(
                physics().fragility.iter().any(|(f, _)| f == fragility),
                "item/kits.yml: {material} may be {fragility:?}, which is no fragility"
            );
        }
        for name in &spec.names {
            assert!(
                made(name),
                "item/kits.yml: {material} names {name}, which no kit makes"
            );
            assert!(
                !listed.contains(&name.as_str()),
                "item/kits.yml: {name} is made of two materials"
            );
            listed.push(name);
            // What a kit writes it as: a part's own fragility, and anything
            // else the column's default.
            let fragility = part(name).map_or(&physics().fragility[0].0, |spec| &spec.fragility);
            let wrong = crate::material::contradictions(
                material,
                spec,
                kits.combustible.contains(name),
                fragility,
            );
            assert!(
                wrong.is_empty(),
                "item/kits.yml: {name} is {material}, but {}",
                wrong.join("; ")
            );
        }
    }
    for (word, _) in &kits.density {
        assert!(
            location_kind().densities.contains(word),
            "item/kits.yml: density {word} is not a density"
        );
    }
    for (name, place) in &kits.wear {
        assert!(
            wear().places.contains(place),
            "item/kits.yml: {name} is worn on {place:?}, which is no place on a body"
        );
        assert!(
            piece(name).is_none_or(|w| ["light", "handy"].contains(&w.as_str())),
            "item/kits.yml: {name} is worn and is fixed or too heavy to carry"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_loads_with_the_throw_tables_the_engine_has_always_played() {
        let physics = physics();
        let bulk: Vec<(&str, Option<i64>)> = physics
            .bulk
            .iter()
            .map(|(bulk, penalty)| (bulk.as_str(), *penalty))
            .collect();
        assert_eq!(
            bulk,
            [
                ("light", Some(0)),
                ("handy", Some(2)),
                ("heavy", Some(5)),
                ("immovable", None)
            ]
        );
        let damage: Vec<(&str, i64)> = physics
            .thrown_damage
            .iter()
            .map(|(bulk, die)| (bulk.as_str(), *die))
            .collect();
        assert_eq!(damage, [("light", 4), ("handy", 6), ("heavy", 8)]);
        assert_eq!(physics.fall_save, "dexterity");
        assert_eq!(physics.fragility[0], ("sturdy".to_string(), None));
    }

    #[test]
    fn carry_loads_hands_weight_and_room_for_every_bulk_that_moves() {
        let carry = &physics().carry;
        assert_eq!(carry.hands, 2);
        assert_eq!(carry.load_divisor, 2);
        let of = |rows: [(&str, i64); 3]| -> Vec<(String, i64)> {
            rows.iter()
                .map(|(bulk, n)| (bulk.to_string(), *n))
                .collect()
        };
        assert_eq!(
            carry.hands_for,
            of([("light", 1), ("handy", 1), ("heavy", 2)])
        );
        assert_eq!(carry.weight, of([("light", 0), ("handy", 1), ("heavy", 4)]));
        assert_eq!(carry.size, of([("light", 1), ("handy", 2), ("heavy", 4)]));
        let (place, about) = &carry.storage[0];
        assert_eq!(place, "about the person");
        assert_eq!(about.fits, ["light"]);
        assert_eq!(about.room, 2);
    }

    #[test]
    #[should_panic(expected = "carry.weight")]
    fn physics_refuses_a_moving_bulk_with_no_weight() {
        read_physics(&PHYSICS.replace("    heavy: 4\n  load_divisor", "  load_divisor"));
    }

    #[test]
    #[should_panic(expected = "does not move")]
    fn physics_refuses_storage_that_fits_what_does_not_move() {
        read_physics(&PHYSICS.replace(
            "fits: [light, handy, heavy]",
            "fits: [light, handy, heavy, immovable]",
        ));
    }

    #[test]
    #[should_panic(expected = "its keys")]
    fn physics_refuses_a_key_it_does_not_declare() {
        read_physics(&format!("{PHYSICS}wind: 3\n"));
    }

    #[test]
    #[should_panic(expected = "jug is glass, but it is sturdy")]
    fn kits_refuse_a_material_the_kit_written_thing_contradicts() {
        read_kits(&KITS.replace(
            "    smash: {leaves: shards}\n    names: []\n  pottery:",
            "    smash: {leaves: shards}\n    names: [jug]\n  pottery:",
        ));
    }

    #[test]
    #[should_panic(expected = "candle is cloth, but it is not combustible")]
    fn kits_refuse_paper_cloth_or_rope_that_does_not_burn() {
        read_kits(
            &KITS
                .replace("[rag, cloth,", "[candle, rag, cloth,")
                .replace("candle, candle stub,", "candle stub,"),
        );
    }

    #[test]
    #[should_panic(expected = "names writ, which no kit makes")]
    fn kits_refuse_a_material_name_no_kit_makes() {
        read_kits(&KITS.replace("names: [saddle, bridle]", "names: [saddle, bridle, writ]"));
    }

    #[test]
    #[should_panic(expected = "knife is made of two materials")]
    fn kits_refuse_a_name_under_two_materials() {
        read_kits(&KITS.replace("names: [saddle, bridle]", "names: [saddle, bridle, knife]"));
    }

    #[test]
    #[should_panic(expected = "thrown_damage")]
    fn physics_refuses_a_moving_bulk_with_no_damage_die() {
        read_physics(&PHYSICS.replace("  heavy: 8\n", ""));
    }

    #[test]
    fn wear_names_the_places_on_a_body_head_to_foot() {
        let wear = wear();
        assert_eq!(
            wear.places,
            ["head", "face", "neck", "outer", "body", "hands", "waist", "legs", "feet", "back"]
        );
        assert_eq!(wear.under, [("body".to_string(), "outer".to_string())]);
    }

    #[test]
    #[should_panic(expected = "its keys")]
    fn wear_refuses_a_key_it_does_not_declare() {
        read_wear(&format!("{WEAR}over: {{}}\n"));
    }

    #[test]
    #[should_panic(expected = "is no place")]
    fn wear_refuses_a_layer_over_no_place() {
        read_wear(&WEAR.replace("body: outer", "body: cloak"));
    }

    #[test]
    fn a_kit_garment_is_worn_on_a_place_and_nothing_else_is() {
        let thing = |name: &str| crate::kit::Thing {
            name: name.to_string(),
            tier: crate::kit::PORTABLE,
            holds: None,
            bulk: "light".to_string(),
            within: None,
            how: None,
            kit_key: format!("loose/{name}"),
            hold: None,
            fragility: None,
        };
        assert_eq!(thing("coat").wear(), Some("outer"));
        assert_eq!(thing("apron").wear(), Some("waist"));
        assert_eq!(thing("breathing mask").wear(), Some("face"));
        assert_eq!(thing("hand-bell").wear(), None);
        assert_eq!(thing("coin").wear(), None);
    }

    #[test]
    #[should_panic(expected = "which is no place on a body")]
    fn kits_refuse_a_garment_worn_on_no_place() {
        read_kits(&KITS.replace("  coat: outer\n", "  coat: shoulders\n"));
    }

    #[test]
    #[should_panic(expected = "is worn and is fixed")]
    fn kits_refuse_a_fixed_piece_that_is_worn() {
        read_kits(&KITS.replace("  coat: outer\n", "  coat: outer\n  wardrobe: body\n"));
    }

    /// Every YAML file under `data/` is one `files` hands out, byte for
    /// byte, so a file added here cannot be missing from what the game reads.
    #[test]
    fn files_are_every_data_file_exactly() {
        fn walk(
            directory: &std::path::Path,
            root: &std::path::Path,
            found: &mut Vec<(String, String)>,
        ) {
            for entry in std::fs::read_dir(directory).expect("data/") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    walk(&path, root, found);
                } else if path.extension().is_some_and(|extension| extension == "yml") {
                    let name = path
                        .strip_prefix(root)
                        .expect("under data/")
                        .with_extension("")
                        .to_string_lossy()
                        .replace('\\', "/");
                    found.push((name, std::fs::read_to_string(&path).expect("a file")));
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        let mut listed: Vec<(String, String)> = files()
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect();
        listed.sort();
        assert_eq!(listed, found);
    }
}
