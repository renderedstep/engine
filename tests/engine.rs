//! The engine as a caller holds it: a database of its own, a line in, the
//! outcome out, and every failure a value.

use renderedstep_engine::engine::{Engine, Error};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::store::{shape, SCHEMA_VERSION, SHAPE};
use std::path::{Path, PathBuf};

fn world(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("parity/worlds")
        .join(format!("{name}.sql"));
    std::fs::read_to_string(path).expect("a world fixture")
}

/// A database file of its own under the system's temporary directory,
/// removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str, sql: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!(
            "renderedstep-engine-{name}-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        rusqlite::Connection::open(&path)
            .and_then(|conn| conn.execute_batch(sql))
            .expect("the fixture loads");
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_turn_is_written_to_the_database_and_read_back_by_the_next_connection() {
    let scratch = Scratch::new("turn", &world("the-quay-house"));
    let (playthrough, room) = {
        let mut engine = Engine::open(&scratch.0).expect("the database opens");
        let story = engine
            .story_titled(&format!("The Quay House{TITLE_SUFFIX}"))
            .unwrap();
        let playthrough = engine.start(story).unwrap();
        let mut chunks = Vec::new();
        let outcome = engine
            .play(playthrough, "go to The Custom House room 1", &mut |chunk| {
                chunks.push(chunk.to_string())
            })
            .unwrap();
        assert!(chunks.is_empty(), "nothing narrates with no model");
        assert_eq!(
            outcome.report.change.as_deref(),
            Some(
                "moved: The Quay -> The Custom House room 1 (a stub -- nobody has written this \
                 room, and no-model mode cannot)"
            )
        );
        (playthrough, outcome.state.location.unwrap())
    };
    let engine = Engine::open(&scratch.0).expect("the database opens again");
    let outcome = engine.read(playthrough, Vec::new()).unwrap();
    assert_eq!(outcome.state.location, Some(room));
}

/// The tolls the window over the yard's fall wrote after one jump, in a
/// world whose gravity is `gravity`.
fn a_jump_at(gravity: &str) -> (i64, Option<i64>) {
    let sql = format!(
        "{}UPDATE universes SET gravity = {gravity};",
        world("a-window-over-the-yard")
    );
    let scratch = Scratch::new(&format!("fall-{}", gravity.len()), &sql);
    let mut engine = Engine::open(&scratch.0).expect("the database opens");
    let story = engine
        .story_titled(&format!("A Window Over the Yard{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    for line in ["go to the yard", "go to the loft"] {
        engine.play(playthrough, line, &mut |_| {}).unwrap();
    }
    let outcome = engine
        .play(playthrough, "jump into the yard", &mut |_| {})
        .unwrap();
    assert_eq!(
        outcome.report.change.as_deref(),
        Some("moved: The Loft -> The Yard")
    );
    let tolls: i64 = rusqlite::Connection::open(&scratch.0)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM playthrough_tolls", [], |row| {
            row.get(0)
        })
        .unwrap();
    (tolls, outcome.state.hp)
}

#[test]
fn a_fall_costs_nothing_in_a_world_with_no_gravity() {
    assert_eq!(a_jump_at("NULL"), (0, Some(18)));
    let (tolls, hp) = a_jump_at("'heavy'");
    assert_eq!(tolls, 1);
    assert!(hp.is_some_and(|hp| hp < 18), "three d6 cost something");
}

/// The pottery on Mill Lane, with `sql` run over it, a game started in it
/// and `lines` played in turn; the outcome of the last, the scratch database
/// and the game, once the player has come in off the lane to the workshop.
/// Ada Hollin's strength is put past anything a d20 can miss,
/// so every lift passes and only the break die is left to the dice.
fn at_the_pottery(
    name: &str,
    sql: &str,
    lines: &[&str],
) -> (renderedstep_engine::outcome::Outcome, Scratch, i64) {
    let sql = format!(
        "{}UPDATE characters SET strength = 21 WHERE fullname = 'Ada Hollin';{sql}",
        world("the-pottery-on-mill-lane")
    );
    let scratch = Scratch::new(&format!("break-{name}"), &sql);
    let mut engine = Engine::open(&scratch.0).expect("the database opens");
    let story = engine
        .story_titled(&format!("The Pottery on Mill Lane{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let mut last = None;
    for line in std::iter::once(&"go to the workshop").chain(lines) {
        last = Some(engine.play(playthrough, line, &mut |_| {}).unwrap());
    }
    (last.expect("a line"), scratch, playthrough)
}

fn names(named: &[renderedstep_engine::outcome::Named]) -> Vec<&str> {
    named.iter().map(|thing| thing.name.as_str()).collect()
}

/// This game's copies of the thing called `name`, and their dispositions.
fn copies(scratch: &Scratch, playthrough: i64, name: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open(&scratch.0).unwrap();
    let mut statement = conn
        .prepare("SELECT disposition FROM items WHERE playthrough_id = ?1 AND name = ?2")
        .unwrap();
    statement
        .query_map(rusqlite::params![playthrough, name], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_brittle_thing_thrown_onto_a_hard_floor_breaks_and_a_sturdy_one_does_not() {
    let (outcome, scratch, game) = at_the_pottery(
        "brittle",
        "",
        &["throw the clay jar at the kiln yard", "go to the kiln yard"],
    );
    assert_eq!(copies(&scratch, game, "clay jar"), ["broken"]);
    assert!(!names(&outcome.state.here).contains(&"clay jar"));
    assert!(!names(&outcome.state.carrying).contains(&"clay jar"));

    let (thrown, _, _) = at_the_pottery("thrown", "", &["throw the clay jar at the kiln yard"]);
    assert_eq!(
        thrown.report.change.as_deref(),
        Some("it went through into The Kiln Yard and broke")
    );
    assert_eq!(
        thrown.report.note[1],
        "range: clay jar -- light, 16 paces at ordinary gravity; 3 paces to The Kiln Yard, REACHED"
    );
    let rolled = thrown.report.note.last().unwrap();
    assert!(rolled.starts_with("break: clay jar -- brittle, thrown on a hard floor: d6("));
    assert!(rolled.ends_with(") <= 6 BROKE"));

    let (outcome, scratch, game) = at_the_pottery(
        "sturdy",
        "UPDATE items SET fragility = 'sturdy';",
        &["throw the clay jar at the kiln yard", "go to the kiln yard"],
    );
    assert_eq!(copies(&scratch, game, "clay jar"), ["intact"]);
    assert!(names(&outcome.state.here).contains(&"clay jar"));
}

/// The Ropewalk at Saltmarsh, with `sql` run over it, and a game of it
/// started on the green.
fn at_the_ropewalk(name: &str, sql: &str) -> (Engine, Scratch, i64) {
    let sql = format!("{}{sql}", world("the-ropewalk-at-saltmarsh"));
    let scratch = Scratch::new(&format!("range-{name}"), &sql);
    let mut engine = Engine::open(&scratch.0).expect("the database opens");
    let story = engine
        .story_titled(&format!("The Ropewalk at Saltmarsh{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    (engine, scratch, playthrough)
}

/// A line submitted with one narration reply, whose prompt must include and
/// leave out the texts given; and the journal the line's command kept.
fn narrated(
    engine: &mut Engine,
    playthrough: i64,
    line: &str,
    includes: &[&str],
    excludes: &[&str],
) -> (renderedstep_engine::engine::Submitted, String) {
    use renderedstep_engine::model::Reply;
    let reply = Reply::from_value(&serde_json::json!({
        "purpose": "narration",
        "content": "It is thrown.",
        "prompt_includes": includes,
        "prompt_excludes": excludes,
    }))
    .unwrap();
    submitted_with(engine, playthrough, line, vec![reply])
}

/// A line submitted with no model reply at all: a put down with nothing
/// else on its turn is told in the engine's words. And the journal its
/// command kept.
fn quiet(
    engine: &mut Engine,
    playthrough: i64,
    line: &str,
) -> (renderedstep_engine::engine::Submitted, String) {
    submitted_with(engine, playthrough, line, Vec::new())
}

fn submitted_with(
    engine: &mut Engine,
    playthrough: i64,
    line: &str,
    replies: Vec<renderedstep_engine::model::Reply>,
) -> (renderedstep_engine::engine::Submitted, String) {
    use renderedstep_engine::model::Replay;
    let mut replay = Replay::new(replies);
    let submitted = engine
        .submit(playthrough, line, line, &mut replay, &mut |_| {})
        .unwrap();
    replay.finish().unwrap();
    let journal = engine
        .store()
        .connection()
        .query_row(
            "SELECT journal FROM playthrough_commands ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    (submitted, journal)
}

#[test]
fn a_throw_in_a_laid_out_room_that_falls_short_hits_nobody_and_lands_along_the_line() {
    // Strength 25 passes every lift (a d20 at or under 20), and adds no more
    // reach than 18 does. The player's row keeps a spot at the ropewalk's
    // east end, which is where they stand once they are in it, 11 paces from
    // Hester Vane and 24 from the tarring shed's door; and the floor is hard,
    // so a brittle thing thrown onto it always breaks.
    let (mut engine, _scratch, game) = at_the_ropewalk(
        "short",
        "UPDATE characters SET strength = 25, x = 29, y = 1, location_id = \
         (SELECT id FROM locations WHERE name = 'The Ropewalk') WHERE fullname = 'Jory Pask'; \
         UPDATE locations SET surface = 'hard' WHERE name = 'The Ropewalk';",
    );
    engine
        .play(game, "go to the ropewalk", &mut |_| {})
        .unwrap();
    let (short, journal) = narrated(
        &mut engine,
        game,
        "/throw lead sinker at Hester Vane",
        &[
            "Jory Pask threw the lead sinker at Hester Vane and it FELL SHORT: the lead sinker is \
           heavy and carries only 7 paces, and Hester Vane was 11 paces away. It hit nobody. The \
           lead sinker is NO LONGER CARRIED: it is lying on the floor between them",
        ],
        &["and it hit them"],
    );
    assert!(names(&short.state.here).contains(&"lead sinker"));
    assert_eq!(
        count(&engine, "SELECT COUNT(*) FROM playthrough_blows"),
        0,
        "no blow was struck"
    );
    assert!(journal.contains("\"reach\""), "{journal}");
    assert!(
        !journal.contains("Physics::Break"),
        "a sturdy thing throws no break die"
    );
    let (x, y): (i64, i64) = engine
        .store()
        .connection()
        .query_row(
            "SELECT x, y FROM items WHERE name = 'lead sinker' AND playthrough_id IS NOT NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    // Seven paces along the line from where the player stands, and the four
    // it did not carry short of Hester Vane, who stands at 18,1.
    assert_eq!((x, y), (22, 1));

    let (broke, journal) = narrated(
        &mut engine,
        game,
        "/throw tar pot at The Tarring Shed",
        &[
            "Jory Pask threw the tar pot at the way out into The Tarring Shed and it FELL SHORT: \
             the tar pot is light and carries only 16 paces, and the way out was 24 paces away.",
            "It did not go through, and it BROKE where it landed.",
            "in The Ropewalk or in The Tarring Shed",
        ],
        &[],
    );
    assert!(!names(&broke.state.here).contains(&"tar pot"));
    assert!(journal.contains("Physics::Break"), "{journal}");

    let (reached, _) = narrated(
        &mut engine,
        game,
        "/throw cork float at Hester Vane",
        &["Jory Pask threw the cork float at Hester Vane and it hit them."],
        &["FELL SHORT", "carries about"],
    );
    assert!(names(&reached.state.here).contains(&"cork float"));
}

#[test]
fn a_throw_where_nothing_is_laid_out_is_told_its_range_and_holds_nothing_back() {
    let (mut engine, _scratch, game) = at_the_ropewalk("told", "");
    narrated(
        &mut engine,
        game,
        "/throw cork float at Wat Coyle",
        &[
            "Jory Pask threw the cork float at Wat Coyle and it hit them.",
            "The cork float is light; a throw of it carries about 16 paces.",
        ],
        &["FELL SHORT"],
    );
    let (weightless, _scratch, game) =
        at_the_ropewalk("weightless", "UPDATE universes SET gravity = NULL;");
    let mut weightless = weightless;
    narrated(
        &mut weightless,
        game,
        "/throw cork float at Wat Coyle",
        &["Jory Pask threw the cork float at Wat Coyle and it hit them."],
        &["carries about", "FELL SHORT"],
    );
    let note = weightless.read(game, Vec::new()).unwrap();
    assert!(note.report.note.is_empty());
}

#[test]
fn a_break_die_is_kept_in_the_journal_of_the_line_that_threw_it() {
    let (mut engine, _scratch, game) = at_the_ropewalk("kept", "");
    let (_, journal) = quiet(&mut engine, game, "/drop tar pot");
    assert!(journal.contains("Physics::Break"), "{journal}");
    assert!(journal.contains("\"sides\""), "{journal}");
    let (_, journal) = quiet(&mut engine, game, "/drop hank of twine");
    assert!(
        !journal.contains("Physics::Break"),
        "a sturdy thing throws none"
    );
}

#[test]
fn a_check_thrown_on_a_line_is_kept_as_a_receipt_in_its_journal() {
    // Strength 25 passes every lift, so the throw's one check is a d20 at
    // or under 25 less the cork float's bulk penalty.
    let (mut engine, _scratch, game) = at_the_ropewalk(
        "check",
        "UPDATE characters SET strength = 25 WHERE fullname = 'Jory Pask';",
    );
    let (_, journal) = narrated(
        &mut engine,
        game,
        "/throw cork float at Wat Coyle",
        &["Jory Pask threw the cork float at Wat Coyle and it hit them."],
        &[],
    );
    let journal: serde_json::Value = serde_json::from_str(&journal).unwrap();
    let checks = journal["steps"]["checks"]["array"]
        .as_array()
        .unwrap_or_else(|| panic!("no checks were kept: {journal}"));
    assert_eq!(checks.len(), 1, "{journal}");
    assert_eq!(checks[0]["data"], "Character::Check");
    let fields: Vec<(String, serde_json::Value)> = checks[0]["fields"]["hash"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                pair[0]["symbol"].as_str().unwrap().to_string(),
                pair[1].clone(),
            )
        })
        .collect();
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(
        field("ability"),
        serde_json::json!({ "symbol": "strength" })
    );
    assert_eq!(field("score"), 25);
    let die = field("die").as_i64().expect("a die was thrown");
    assert!((1..=20).contains(&die), "{die}");

    let (_, journal) = narrated(&mut engine, game, "/drop hank of twine", &["twine"], &[]);
    assert!(
        !journal.contains("Character::Check"),
        "a line that checks nothing keeps no check"
    );
}

#[test]
fn a_thing_thrown_through_the_window_fell_only_in_a_world_with_a_gravity() {
    let up = [
        "go to the drying loft",
        "throw the glass float at the kiln yard",
    ];
    let (falling, _, _) = at_the_pottery("fell", "", &up);
    let rolled = falling.report.note.last().unwrap();
    assert!(rolled.starts_with("break: glass float -- fragile, fell on a hard floor: d6("));
    assert!(rolled.contains(") <= 5 "));
    let (weightless, _, _) =
        at_the_pottery("weightless", "UPDATE universes SET gravity = NULL;", &up);
    assert!(weightless.report.note[1]
        .starts_with("break: glass float -- fragile, thrown on a hard floor: d6("));
    assert!(weightless.report.note[1].contains(") <= 4 "));
}

#[test]
fn a_fragile_thing_dropped_on_a_soft_floor_holds_and_a_broken_one_is_not_copied_again() {
    let (outcome, _, _) =
        at_the_pottery("soft", "", &["go to the showroom", "drop the glass float"]);
    let [note] = outcome.report.note.as_slice() else {
        panic!("one break roll, not {:?}", outcome.report.note);
    };
    assert!(note.starts_with("break: glass float -- fragile, dropped on a soft floor: d6("));
    assert!(note.ends_with(") <= 0 HELD"));
    assert!(names(&outcome.state.here).contains(&"glass float"));

    let (outcome, scratch, game) = at_the_pottery(
        "gone",
        "UPDATE items SET fragility = 'brittle' WHERE name = 'glazed bowl';",
        &[
            "go to the showroom",
            "throw the glazed bowl at the workshop",
            "go to the workshop",
            "go to the showroom",
        ],
    );
    assert_eq!(copies(&scratch, game, "glazed bowl"), ["broken"]);
    assert!(!names(&outcome.state.here).contains(&"glazed bowl"));
    let world: String = rusqlite::Connection::open(&scratch.0)
        .unwrap()
        .query_row(
            "SELECT disposition FROM items WHERE playthrough_id IS NULL AND name = 'glazed bowl'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(world, "intact", "the world's own bowl is never broken");
}

#[test]
fn a_database_at_an_older_schema_is_refused() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("the-quay-house")).unwrap();
    conn.execute_batch(&format!(
        "DELETE FROM schema_migrations WHERE version >= '{SCHEMA_VERSION}'"
    ))
    .unwrap();
    match Engine::from_connection(conn) {
        Err(Error::SchemaMismatch { found, expected }) => {
            assert!(found.unwrap().as_str() < SCHEMA_VERSION);
            assert_eq!(expected, SCHEMA_VERSION);
        }
        other => panic!("expected a schema mismatch, got {:?}", other.err()),
    }
}

/// A world with one more migration run over it: `sql`, and its version
/// recorded after this engine's.
fn migrated(name: &str, sql: &str) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world(name)).unwrap();
    conn.execute_batch(sql).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (version) VALUES ('29990101000000')",
        [],
    )
    .unwrap();
    conn
}

fn changed(conn: rusqlite::Connection) -> Vec<String> {
    match Engine::from_connection(conn) {
        Err(Error::SchemaChanged { found, differences }) => {
            assert_eq!(found, "29990101000000");
            differences
        }
        other => panic!("expected a changed schema, got {:?}", other.err()),
    }
}

#[test]
fn every_world_has_the_shape_the_engine_is_written_against() {
    let worlds = Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds");
    for entry in std::fs::read_dir(worlds).unwrap() {
        let path = entry.unwrap().path();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(&std::fs::read_to_string(&path).unwrap())
            .unwrap();
        let found = shape(&conn).unwrap();
        assert!(
            found.iter().map(String::as_str).eq(SHAPE.lines()),
            "{} does not have store::SHAPE; its shape is:\n{}\n",
            path.display(),
            found.join("\n")
        );
    }
}

/// Every story of a world, by id.
fn stories(engine: &Engine) -> Vec<i64> {
    let connection = engine.store().connection();
    let mut statement = connection
        .prepare("SELECT id FROM stories ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn the_doctor_finds_no_material_out_of_line_in_any_world() {
    let worlds = Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds");
    for entry in std::fs::read_dir(worlds).unwrap() {
        let path = entry.unwrap().path();
        let engine = open_world(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for story in stories(&engine) {
            assert_eq!(
                engine.material_findings(story).unwrap(),
                Vec::new(),
                "{}",
                path.display()
            );
        }
    }
}

#[test]
fn the_doctor_reports_a_thing_its_material_contradicts() {
    let mut sql = world("the-unrecorded-hour");
    sql.push_str("UPDATE items SET material = 'glass' WHERE id = (SELECT MIN(id) FROM items);\n");
    let engine = open_world(&sql).unwrap();
    let story = engine
        .story_titled(&format!("The Unrecorded Hour{TITLE_SUFFIX}"))
        .unwrap();
    let found = engine.material_findings(story).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].code, "item_material_contradicts");
    assert!(
        found[0].message.ends_with(
            "is made of glass, but it is sturdy, and glass is only ever fragile or brittle"
        ),
        "{}",
        found[0].message
    );
    assert!(matches!(
        engine.material_findings(story + 1_000),
        Err(Error::NoSuchStory(_))
    ));
}

#[test]
fn a_newer_schema_that_only_adds_a_table_the_engine_never_touches_is_opened() {
    let conn = migrated(
        "the-quay-house",
        r#"CREATE TABLE "lanterns" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "player_id" integer NOT NULL, "lit" boolean DEFAULT FALSE NOT NULL, "created_at" datetime(6) NOT NULL, "updated_at" datetime(6) NOT NULL, CONSTRAINT "fk_rails_lanterns" FOREIGN KEY ("player_id") REFERENCES "players" ("id"));
           CREATE INDEX "index_lanterns_on_player_id" ON "lanterns" ("player_id");"#,
    );
    let mut engine = Engine::from_connection(conn).expect("the newer schema is opened");
    let story = engine
        .story_titled(&format!("The Quay House{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "look around", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_newer_schema_that_changes_a_column_the_engine_uses_is_refused() {
    let differences = changed(migrated(
        "the-quay-house",
        r#"CREATE TABLE "characters_scenes_new" ("character_id" integer NOT NULL, "scene_id" varchar NOT NULL);
           INSERT INTO "characters_scenes_new" SELECT * FROM "characters_scenes";
           DROP TABLE "characters_scenes";
           ALTER TABLE "characters_scenes_new" RENAME TO "characters_scenes";
           CREATE INDEX "index_characters_scenes_on_character_id_and_scene_id" ON "characters_scenes" ("character_id", "scene_id");
           CREATE INDEX "index_characters_scenes_on_scene_id_and_character_id" ON "characters_scenes" ("scene_id", "character_id");"#,
    ));
    assert_eq!(
        differences,
        [
            "expected column characters_scenes.scene_id integer not null pk=0",
            "found column characters_scenes.scene_id varchar not null pk=0",
        ]
    );
}

#[test]
fn a_newer_schema_that_adds_a_column_to_a_table_the_engine_uses_is_refused() {
    let differences = changed(migrated(
        "the-quay-house",
        r#"ALTER TABLE "items" ADD "weight" decimal NOT NULL DEFAULT 0;"#,
    ));
    assert_eq!(
        differences,
        ["found column items.weight decimal not null default 0 pk=0"]
    );
}

#[test]
fn a_database_from_before_the_story_limits_is_opened_and_plays_at_the_ordinary_limits() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("the-quay-house")).unwrap();
    conn.execute_batch(
        r#"ALTER TABLE "stories" DROP COLUMN "people_limit";
           ALTER TABLE "stories" DROP COLUMN "things_limit";
           DELETE FROM schema_migrations WHERE version = '20261030120000';"#,
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("The Quay House{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "look around", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_story_limit_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "the-quay-house",
        r#"ALTER TABLE "stories" DROP COLUMN "people_limit";
           ALTER TABLE "stories" ADD "people_limit" integer NOT NULL DEFAULT 12;"#,
    ));
    assert_eq!(
        differences,
        ["found column stories.people_limit integer not null default 12 pk=0"]
    );
}

#[test]
fn a_database_from_before_the_floors_is_opened_and_plays() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("two-floors-and-a-key")).unwrap();
    conn.execute_batch(
        r#"DROP TABLE "floors";
           DELETE FROM schema_migrations WHERE version = '20261030200000';"#,
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("Two Floors and a Key{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "look around", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_floors_table_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "the-quay-house",
        r#"DROP TABLE "floors";
           CREATE TABLE "floors" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "location_id" integer NOT NULL, "rooms" integer, "danger" varchar, "hazard" varchar, "down_location_id" integer, "created_at" datetime(6) NOT NULL, "updated_at" datetime(6) NOT NULL, CONSTRAINT "fk_rails_ce8b005cb2"
FOREIGN KEY ("location_id")
  REFERENCES "locations" ("id")
 ON DELETE CASCADE, CONSTRAINT "fk_rails_8a0268155a"
FOREIGN KEY ("down_location_id")
  REFERENCES "locations" ("id")
 ON DELETE SET NULL);
           CREATE UNIQUE INDEX "index_floors_on_location_id" ON "floors" ("location_id");
           CREATE INDEX "index_floors_on_down_location_id" ON "floors" ("down_location_id");"#,
    ));
    assert!(
        differences.contains(&"found column floors.rooms integer pk=0".to_string()),
        "{differences:?}"
    );
    let differences = changed(migrated(
        "the-quay-house",
        r#"DROP INDEX "index_floors_on_location_id";"#,
    ));
    assert!(
        differences.contains(&"found column floors.rooms integer not null pk=0".to_string()),
        "a floors table missing its unique index is not whole: {differences:?}"
    );
}

/// The guarded world with `characters` rebuilt as it was before
/// migration 20261030230000, the way Rails' SQLite adapter rebuilds a
/// table: no `posted_to_id`, its key or its index; and `floors` without
/// `monster_level`.
fn from_before_the_guards() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("a-guarded-stair")).unwrap();
    let create: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'characters'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let key = create
        .find(r#", CONSTRAINT "fk_rails_4c54fc506e""#)
        .expect("the posted_to key");
    let cascade = " ON DELETE SET NULL";
    let end = key + create[key..].find(cascade).expect("its action") + cascade.len();
    let older = format!("{}{}", &create[..key], &create[end..])
        .replace(r#", "posted_to_id" integer"#, "")
        .replacen(r#""characters""#, r#""older_characters""#, 1);
    let mut statement = conn
        .prepare(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND tbl_name = 'characters' \
             AND sql IS NOT NULL AND name <> 'index_characters_on_posted_to_id'",
        )
        .unwrap();
    let indexes: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    drop(statement);
    let mut statement = conn
        .prepare("SELECT name FROM pragma_table_info('characters') WHERE name <> 'posted_to_id'")
        .unwrap();
    let columns: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|name| format!("\"{}\"", name.unwrap()))
        .collect();
    drop(statement);
    let columns = columns.join(", ");
    conn.execute_batch(&format!(
        r#"PRAGMA foreign_keys = OFF;
           {older};
           INSERT INTO "older_characters" ({columns}) SELECT {columns} FROM "characters";
           DROP TABLE "characters";
           ALTER TABLE "older_characters" RENAME TO "characters";
           {};
           ALTER TABLE "floors" DROP COLUMN "monster_level";
           DELETE FROM schema_migrations WHERE version = '20261030230000';
           PRAGMA foreign_keys = ON;"#,
        indexes.join(";\n")
    ))
    .unwrap();
    conn
}

#[test]
fn a_database_from_before_the_guards_is_opened_and_plays() {
    let conn = from_before_the_guards();
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('characters') WHERE name = 'posted_to_id'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("A Guarded Stair{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "look around", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_monster_level_or_a_posting_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "a-deeper-floor",
        r#"ALTER TABLE "floors" DROP COLUMN "monster_level";
           ALTER TABLE "floors" ADD "monster_level" varchar;"#,
    ));
    assert_eq!(
        differences,
        ["found column floors.monster_level varchar pk=0"]
    );
    let differences = changed(migrated(
        "a-guarded-stair",
        r#"CREATE INDEX "index_characters_on_posted_to_id_and_id" ON "characters" ("posted_to_id", "id");"#,
    ));
    assert_eq!(differences, ["found index characters (posted_to_id, id)"]);
}

#[test]
fn a_database_from_before_the_levels_is_opened_and_plays() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("two-floors-and-a-key")).unwrap();
    conn.execute_batch(
        r#"DROP TABLE "playthrough_floors";
           ALTER TABLE "floors" DROP COLUMN "levels_up";
           DELETE FROM schema_migrations WHERE version = '20261031090000';"#,
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("Two Floors and a Key{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "look around", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_levels_up_or_a_playthrough_floors_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "two-floors-and-a-key",
        r#"ALTER TABLE "floors" DROP COLUMN "levels_up";
           ALTER TABLE "floors" ADD "levels_up" boolean;"#,
    ));
    assert_eq!(differences, ["found column floors.levels_up boolean pk=0"]);
    let differences = changed(migrated(
        "two-floors-and-a-key",
        r#"DROP INDEX "index_playthrough_floors_on_playthrough_and_location";"#,
    ));
    assert!(
        differences.contains(&"found column playthrough_floors.level integer pk=0".to_string()),
        "a playthrough_floors missing its unique index is not whole: {differences:?}"
    );
}

#[test]
fn a_database_from_before_the_countdown_is_opened_and_plays() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("a-floor-that-falls")).unwrap();
    conn.execute_batch(
        r#"ALTER TABLE "floors" DROP COLUMN "minutes";
           ALTER TABLE "playthrough_floors" DROP COLUMN "fell_at";
           DELETE FROM schema_migrations WHERE version = '20261031120000';"#,
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("A Floor That Falls{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "/move The First Floor", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_minutes_or_a_fell_at_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "a-floor-that-falls",
        r#"ALTER TABLE "floors" DROP COLUMN "minutes";
           ALTER TABLE "floors" ADD "minutes" varchar;"#,
    ));
    assert_eq!(differences, ["found column floors.minutes varchar pk=0"]);
    let differences = changed(migrated(
        "a-floor-that-falls",
        r#"ALTER TABLE "playthrough_floors" DROP COLUMN "fell_at";
           ALTER TABLE "playthrough_floors" ADD "fell_at" datetime(6) NOT NULL DEFAULT '';"#,
    ));
    assert_eq!(
        differences,
        ["found column playthrough_floors.fell_at datetime(6) not null default '' pk=0"]
    );
}

#[test]
fn a_database_from_before_the_supplies_is_opened_and_plays() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("a-stocked-floor")).unwrap();
    conn.execute_batch(
        r#"ALTER TABLE "floors" DROP COLUMN "safe_rooms";
           ALTER TABLE "floors" DROP COLUMN "healing_count";
           ALTER TABLE "floors" DROP COLUMN "healing_name";
           ALTER TABLE "floors" DROP COLUMN "healing_description";
           ALTER TABLE "locations" DROP COLUMN "sanctuary";
           ALTER TABLE "items" DROP COLUMN "supply";
           DELETE FROM schema_migrations WHERE version = '20261031150000';"#,
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("A Stocked Floor{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let outcome = engine
        .play(playthrough, "/move The Stocked Floor", &mut |_| {})
        .unwrap();
    assert!(outcome.state.location.is_some());
}

#[test]
fn a_supply_column_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "a-stocked-floor",
        r#"ALTER TABLE "floors" DROP COLUMN "safe_rooms";
           ALTER TABLE "floors" ADD "safe_rooms" integer;"#,
    ));
    assert_eq!(differences, ["found column floors.safe_rooms integer pk=0"]);
    let differences = changed(migrated(
        "a-stocked-floor",
        r#"ALTER TABLE "locations" DROP COLUMN "sanctuary";
           ALTER TABLE "locations" ADD "sanctuary" varchar;"#,
    ));
    assert_eq!(
        differences,
        ["found column locations.sanctuary varchar pk=0"]
    );
    let differences = changed(migrated(
        "a-stocked-floor",
        r#"ALTER TABLE "items" DROP COLUMN "supply";
           ALTER TABLE "items" ADD "supply" boolean DEFAULT FALSE NOT NULL;"#,
    ));
    assert_eq!(
        differences,
        ["found column items.supply boolean not null default FALSE pk=0"]
    );
}

#[test]
fn a_database_from_before_the_rests_is_opened_and_rests_with_no_row() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&world("a-place-to-rest")).unwrap();
    conn.execute_batch(
        r#"DROP TABLE "playthrough_rests";
           DELETE FROM schema_migrations WHERE version = '20261031180000';"#,
    )
    .unwrap();
    let mut engine = Engine::from_connection(conn).expect("the older shape is opened");
    let story = engine
        .story_titled(&format!("A Place To Rest{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    engine.play(playthrough, "harm 12", &mut |_| {}).unwrap();
    let outcome = engine.play(playthrough, "/wait", &mut |_| {}).unwrap();
    assert_eq!(outcome.state.hp, Some(14), "the rest still mends");
    assert!(
        outcome.report.note.is_empty(),
        "no row, so no notice: {:?}",
        outcome.report.note
    );
}

#[test]
fn a_playthrough_rests_declared_another_way_is_refused() {
    let differences = changed(migrated(
        "a-place-to-rest",
        r#"DROP INDEX "index_playthrough_rests_on_scene_id";"#,
    ));
    assert!(
        differences.contains(
            &"found column playthrough_rests.recovered integer not null pk=0".to_string()
        ),
        "a playthrough_rests missing an index is not whole: {differences:?}"
    );
}

#[test]
fn a_newer_schema_that_adds_a_unique_index_to_a_table_the_engine_uses_is_refused() {
    let differences = changed(migrated(
        "the-quay-house",
        r#"CREATE UNIQUE INDEX "index_items_on_name" ON "items" ("name");"#,
    ));
    assert_eq!(differences, ["found index items (name) unique"]);
}

#[test]
fn a_newer_table_that_points_into_one_the_engine_deletes_from_is_refused() {
    let differences = changed(migrated(
        "the-quay-house",
        r#"CREATE TABLE "message_flags" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "message_id" integer NOT NULL, CONSTRAINT "fk_rails_message_flags" FOREIGN KEY ("message_id") REFERENCES "messages" ("id"));"#,
    ));
    assert_eq!(
        differences,
        ["found foreign key message_flags.message_id -> messages.id on update NO ACTION on delete NO ACTION"]
    );
}

#[test]
fn a_database_with_no_migrations_is_refused() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    assert!(matches!(
        Engine::from_connection(conn),
        Err(Error::SchemaMismatch { found: None, .. })
    ));
}

#[test]
fn a_playthrough_that_is_not_there_is_an_error() {
    let mut engine = open_world(&world("the-quay-house")).unwrap();
    assert_eq!(
        engine.play(42, "look", &mut |_| {}).unwrap_err(),
        Error::NoSuchPlaythrough(42)
    );
}

fn gate() -> (Engine, i64) {
    let mut engine = open_world(&world("a-turn-at-the-gate")).unwrap();
    let story = engine
        .story_titled(&format!("A Turn at the Gate{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    (engine, playthrough)
}

fn count(engine: &Engine, sql: &str) -> i64 {
    engine
        .store()
        .connection()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_submitted_line_is_told_and_a_second_delivery_plays_nothing() {
    use renderedstep_engine::model::Replay;
    let (mut engine, playthrough) = gate();
    let mut replay = Replay::new(Vec::new());
    let submitted = engine
        .submit(
            playthrough,
            "/take red coin",
            "one",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    let scene = submitted.turned.scene.expect("the turn's scene");
    assert!(submitted
        .state
        .carrying
        .iter()
        .any(|thing| thing.name == "red coin"));
    assert_eq!(
        engine
            .store()
            .connection()
            .query_row(
                "SELECT description || '|' || resolved_action || '|' || resolved_by FROM scenes WHERE id = ?1",
                [scene],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "You pick up the red coin.|take|grammar"
    );
    let scenes = count(&engine, "SELECT COUNT(*) FROM scenes");

    let mut nothing = Replay::new(Vec::new());
    let again = engine
        .submit(
            playthrough,
            "/take red coin",
            "one",
            &mut nothing,
            &mut |_| {},
        )
        .unwrap();
    nothing.finish().unwrap();
    assert_eq!(again.turned.scene, Some(scene));
    assert_eq!(count(&engine, "SELECT COUNT(*) FROM scenes"), scenes);
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM playthrough_commands WHERE status = 'completed'"
        ),
        1
    );
}

#[test]
fn with_no_model_access_an_effect_is_told_in_the_engines_own_words() {
    use renderedstep_engine::model::{Live, Route};
    let (mut engine, playthrough) = gate();
    let mut live = Live::new(Route::None);
    let mut chunks = String::new();
    let submitted = engine
        .submit(
            playthrough,
            "/take red coin",
            "t",
            &mut live,
            &mut |chunk| chunks.push_str(chunk),
        )
        .unwrap();
    // Nothing else has happened yet, so no narrator is needed: the take is
    // the engine's line, and nothing fell back.
    assert!(!submitted.turned.setup);
    assert!(chunks.is_empty());
    assert_eq!(
        engine
            .store()
            .connection()
            .query_row(
                "SELECT description FROM scenes WHERE id = ?1 AND engine_fallback = 0",
                [submitted.turned.scene.unwrap()],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "You pick up the red coin."
    );
    // The foe here struck back after it, and that waits to be told; there
    // is no narrator to tell it, so the put down's line stands alone.
    assert!(count(&engine, "SELECT COUNT(*) FROM playthrough_blows") > 0);
    let submitted = engine
        .submit(
            playthrough,
            "/drop red coin",
            "d",
            &mut live,
            &mut |chunk| chunks.push_str(chunk),
        )
        .unwrap();
    assert!(submitted.turned.setup);
    assert!(chunks.is_empty());
    let (description, fallback): (String, bool) = engine
        .store()
        .connection()
        .query_row(
            "SELECT description, engine_fallback FROM scenes WHERE id = ?1",
            [submitted.turned.scene.unwrap()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(
        description.starts_with("You put down the red coin in ") && !description.contains("\n"),
        "{description}"
    );
    assert!(fallback);
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM playthrough_commands WHERE error_kind = 'setup'"
        ),
        1
    );
    let unread = engine
        .submit(playthrough, "look around", "u", &mut live, &mut |_| {})
        .unwrap_err();
    assert_eq!(
        unread,
        Error::Model(renderedstep_engine::model::Failure::NoModel),
        "a line with no slash needs the classifier, and there is no model to ask"
    );
}

#[test]
fn with_no_model_access_a_look_at_a_plain_thing_is_told_in_the_engines_own_words() {
    use renderedstep_engine::model::{Live, Route};
    let (mut engine, playthrough) = gate();
    let mut live = Live::new(Route::None);
    let submitted = engine
        .submit(
            playthrough,
            "/examine red coin",
            "t",
            &mut live,
            &mut |_| {},
        )
        .unwrap();
    assert!(submitted.turned.setup);
    assert_eq!(
        engine
            .store()
            .connection()
            .query_row(
                "SELECT description FROM scenes WHERE id = ?1 AND engine_fallback = 1 \
                 AND engine_fact LIKE 'ON THIS TURN % looked closely at the red coin. %'",
                [submitted.turned.scene.unwrap()],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "You look closely at the red coin. A copper coin left on the flagstones."
    );
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM items WHERE name = 'red coin' AND character_id IS NOT NULL"
        ),
        0,
        "a look moves nothing"
    );
}

#[test]
fn a_look_at_a_plain_thing_hands_the_narrator_its_description_and_where_it_is() {
    use renderedstep_engine::model::{Replay, Reply};
    let (mut engine, playthrough) = gate();
    let look = |content: &str, now: &str| {
        Reply::from_value(&serde_json::json!({
            "purpose": "narration",
            "content": content,
            "prompt_includes": [
                "looked closely at the red coin. The game's description of it, written when it \
                 was put in the world: \"A copper coin left on the flagstones.\" Describe how it \
                 looks from that, in your own words, and do not contradict it.",
                format!("it may be out of date: {now}. The look moved nothing"),
                "The player is looking more closely at something that is here.",
            ],
            "prompt_excludes": ["Nothing is written on it."],
        }))
        .unwrap()
    };
    let take = Reply::from_value(&serde_json::json!({
        "purpose": "narration",
        "content": "You pocket the red coin.",
    }))
    .unwrap();
    let mut replay = Replay::new(vec![
        look("The coin is dull copper.", "it is lying here"),
        take,
        look("It is warm from your hand.", "they are carrying it"),
    ]);
    for (line, token) in [
        ("/examine red coin", "a"),
        ("/take red coin", "b"),
        ("/examine red coin", "c"),
    ] {
        engine
            .submit(playthrough, line, token, &mut replay, &mut |_| {})
            .unwrap();
    }
    replay.finish().unwrap();
}

/// Answers each post with the next body, and keeps what was sent.
struct Scripted {
    answers: Vec<(u16, serde_json::Value)>,
    sent: Vec<serde_json::Value>,
}

impl renderedstep_engine::model::http::Transport for Scripted {
    fn post(
        &mut self,
        _endpoint: &renderedstep_engine::model::route::Endpoint,
        body: &serde_json::Value,
        _options: &renderedstep_engine::model::http::Options,
        _on_line: Option<&mut (dyn FnMut(&str) + '_)>,
    ) -> Result<renderedstep_engine::model::http::Posted, renderedstep_engine::model::http::Unreached>
    {
        self.sent.push(body.clone());
        let (status, answer) = self.answers.remove(0);
        Ok(renderedstep_engine::model::http::Posted {
            status,
            body: answer.to_string(),
        })
    }
}

fn answered(content: serde_json::Value) -> (u16, serde_json::Value) {
    let content = match content {
        serde_json::Value::String(text) => text,
        other => other.to_string(),
    };
    (
        200,
        serde_json::json!({"choices": [{"message": {"content": content}, "finish_reason": "stop"}]}),
    )
}

#[test]
fn a_room_whose_ways_out_failed_is_picked_up_where_it_stopped_on_the_live_path() {
    use renderedstep_engine::model::{Live, Route, Secret};
    use serde_json::json;
    let mut engine = open_world(&world("the-unfinished-workshop")).unwrap();
    let story = engine
        .story_titled(&format!("The Unfinished Workshop{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let detail = json!({
        "description": "A bench, a vice and a brass token.",
        "lore": "The town's oldest workshop.",
        "items": [{"name": "brass token", "description": "A small brass disc.", "use_kind": "ordinary", "combustible": false, "readable": false}],
        "people": [{
            "fullname": "Sella Reed", "nickname": "Sella", "appearance": "A patched apron.",
            "personality": "Patient and careful.", "backstory": "A lifelong maker of keys.",
            "likes": "Honest work.", "dislikes": "Waste.", "fears": "Fire.",
        }],
    });
    let failed = (500, json!({"error": {"message": "upstream"}}));
    let transport = Scripted {
        answers: vec![answered(detail.clone()), failed.clone(), failed],
        sent: Vec::new(),
    };
    let route = Route::Direct {
        key: Secret::new("own"),
    };
    let mut live = Live::with_transport(route.clone(), transport);
    let first = engine.submit(playthrough, "/move Workshop", "a", &mut live, &mut |_| {});
    assert!(matches!(first, Err(Error::Model(_))), "{first:?}");
    let pending: Option<String> = engine
        .store()
        .connection()
        .query_row(
            "SELECT generation_checkpoint FROM locations WHERE name = 'Workshop'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(pending.unwrap().contains("exits_pending"));
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM items WHERE name = 'brass token' AND playthrough_id IS NULL"
        ),
        1
    );

    let exits = json!({"exits": [{"name": "Market", "teaser": "Back out.", "distance": "adjacent", "travel_method": "walking", "population": "nobody"}]});
    let arrival = json!({"description": "You step in.", "summary": "Into the workshop."});
    let transport = Scripted {
        answers: vec![answered(exits), answered(arrival)],
        sent: Vec::new(),
    };
    let mut live = Live::with_transport(route, transport);
    let submitted = engine
        .submit(playthrough, "/move Workshop", "b", &mut live, &mut |_| {})
        .unwrap();
    assert_eq!(submitted.state.location.as_ref().unwrap().name, "Workshop");
    let asked = &live.transport().sent[0]["messages"];
    let roles: Vec<&str> = asked
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        ["developer", "user", "assistant", "user"],
        "the ways out are asked after the kept detail"
    );
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM characters WHERE fullname = 'Sella Reed'"
        ),
        1
    );
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM items WHERE name = 'brass token' AND playthrough_id IS NULL"
        ),
        1,
        "the room's things are admitted once"
    );
    assert_eq!(
        count(&engine, "SELECT COUNT(*) FROM locations WHERE name = 'Workshop' AND detail_level = 'realized' AND generation_checkpoint IS NULL"),
        1
    );
}

/// The Lantern Inn's cellar walked into with `sql` run over the world first:
/// the room writer names three people and two things whatever it is told.
/// Returns how many people the story holds after, how many things lie in
/// the cellar, and the detail prompt the writer was sent.
fn into_the_crowded_cellar(sql: &str) -> (i64, i64, String) {
    use renderedstep_engine::model::{Live, Route, Secret};
    use serde_json::json;
    let mut world = world("a-crowded-cellar");
    world.push_str(sql);
    let mut engine = open_world(&world).unwrap();
    let story = engine
        .story_titled(&format!("A Crowded Cellar{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    let person = |fullname: &str| {
        json!({
            "fullname": fullname, "nickname": fullname, "appearance": "A wet hat.",
            "personality": "Calm.", "backstory": "Late for a bed.",
            "likes": "Quiet.", "dislikes": "Damp.", "fears": "Rats.",
        })
    };
    let thing = |name: &str| json!({"name": name, "description": "Left by a guest.", "use_kind": "ordinary", "combustible": false, "readable": false});
    let detail = json!({
        "description": "Barrels in rows.",
        "lore": "The cellar takes the overflow.",
        "items": [thing("tin cup"), thing("wool cap")],
        "people": [person("Orrin Vale"), person("Sabine Roe"), person("Kit Lowan")],
    });
    let exits = json!({"exits": [{"name": "Taproom", "teaser": "Steps up.", "distance": "adjacent", "travel_method": "walking"}]});
    let arrival = json!({"description": "You go down.", "summary": "Into the cellar."});
    let transport = Scripted {
        answers: vec![answered(detail), answered(exits), answered(arrival)],
        sent: Vec::new(),
    };
    let route = Route::Direct {
        key: Secret::new("own"),
    };
    let mut live = Live::with_transport(route, transport);
    engine
        .submit(playthrough, "/move Cellar", "a", &mut live, &mut |_| {})
        .unwrap();
    let prompt = live.transport().sent[0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|message| message["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let people = count(
        &engine,
        &format!("SELECT COUNT(*) FROM characters WHERE story_id = {story}"),
    );
    let things = count(
        &engine,
        "SELECT COUNT(*) FROM items WHERE playthrough_id IS NULL AND location_id = (SELECT id FROM locations WHERE name = 'Cellar')",
    );
    (people, things, prompt)
}

#[test]
fn a_story_with_no_people_limit_of_its_own_holds_twelve() {
    let (people, _, prompt) = into_the_crowded_cellar("UPDATE stories SET people_limit = NULL;\n");
    assert_eq!(
        people, 12,
        "nobody the writer names past the twelfth is born"
    );
    assert!(
        prompt.contains("## Who Is Here\nWrite NOBODY into this place."),
        "{prompt}"
    );
}

#[test]
fn a_story_s_own_people_limit_lets_a_room_be_born_past_twelve() {
    let (people, _, prompt) = into_the_crowded_cellar("");
    assert_eq!(people, 15, "the cellar's crowd of three is born");
    assert!(
        prompt.contains("Write EXACTLY 3 people who are in this place right now"),
        "{prompt}"
    );
    let (people, _, prompt) = into_the_crowded_cellar("UPDATE stories SET people_limit = 13;\n");
    assert_eq!(people, 13, "one place was left, and one person is born");
    assert!(
        prompt.contains("Write EXACTLY 1 person who is in this place right now"),
        "{prompt}"
    );
}

#[test]
fn a_story_s_own_things_limit_bounds_the_things_its_rooms_are_written_with() {
    let (_, things, prompt) = into_the_crowded_cellar("");
    assert_eq!(things, 2, "under the ordinary sixty both things lie there");
    assert!(
        prompt.contains("List AT MOST 3 portable things"),
        "{prompt}"
    );
    let (_, things, prompt) = into_the_crowded_cellar("UPDATE stories SET things_limit = 1;\n");
    assert_eq!(
        things, 1,
        "the story has room for one thing, and one is admitted"
    );
    assert!(prompt.contains("List AT MOST 1 portable thing"), "{prompt}");
}

#[test]
fn a_conversation_is_picked_up_again_on_the_next_talk_on_the_live_path() {
    use renderedstep_engine::model::{Live, Route, Secret};
    use serde_json::json;
    let (mut engine, playthrough) = gate();
    let reaction = json!({
        "pre_thought": "I will listen.", "pre_feeling": "attentive", "action": "Maren nods.",
        "post_thought": "That was fair.", "post_feeling": "calm",
        "inner_resolution": "I will sweep the market.", "engine_action": "none",
    });
    let transport = Scripted {
        answers: vec![
            answered(reaction.clone()),
            answered(json!("Maren nods to you.")),
            answered(reaction),
            answered(json!("Maren nods again.")),
        ],
        sent: Vec::new(),
    };
    let route = Route::Direct {
        key: Secret::new("own"),
    };
    let mut live = Live::with_transport(route, transport);
    for token in ["one", "two"] {
        engine
            .submit(playthrough, "/talk Maren", token, &mut live, &mut |_| {})
            .unwrap();
    }
    let sent = &live.transport().sent;
    let roles = |body: &serde_json::Value| -> Vec<String> {
        body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(roles(&sent[0]), ["developer", "user"]);
    assert_eq!(
        roles(&sent[2]),
        ["developer", "user", "assistant", "user"],
        "the second talk replays the first exchange"
    );
    assert_eq!(
        roles(&sent[1]),
        ["user"],
        "the narrator pass has no history"
    );
    assert_eq!(
        count(&engine, "SELECT COUNT(*) FROM interactions"),
        2,
        "each exchange keeps the person's side of it"
    );
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM chats WHERE purpose = 'character'"
        ),
        1
    );
}

#[test]
fn a_turn_stopped_after_its_take_is_finished_by_the_next_delivery_and_takes_once() {
    use renderedstep_engine::model::Replay;
    let (mut engine, playthrough) = gate();
    let mut nothing = Replay::new(Vec::new());
    let stopped = engine.submit_stopping(
        playthrough,
        "/take red coin",
        "pickup",
        &mut nothing,
        &mut |_| {},
        Some("take"),
    );
    assert_eq!(stopped.unwrap_err(), Error::Stopped("take".into()));
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM playthrough_commands WHERE status = 'running'"
        ),
        1,
        "a stopped worker leaves its submission running"
    );
    let taken = "SELECT COUNT(*) FROM items WHERE name = 'red coin' AND playthrough_id IS NOT NULL AND location_id IS NULL AND character_id IS NULL";
    assert_eq!(
        count(&engine, taken),
        1,
        "the take committed with its receipt"
    );

    let mut replay = Replay::new(Vec::new());
    let finished = engine
        .submit(
            playthrough,
            "/take red coin",
            "pickup",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert!(finished.turned.scene.is_some());
    assert_eq!(count(&engine, taken), 1);
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM playthrough_commands WHERE status = 'completed'"
        ),
        1
    );
}

/// `WorldMechanic::KINDS` and `::CADENCES` are the whole catalogue, and the
/// Ruby engine refuses to store a mechanic naming anything else. A row that
/// names another all the same is a world no engine can move, and the turn
/// fails on it, as the Ruby engine's `fetch` on either table fails it,
/// without a word of it kept.
#[test]
fn a_world_mechanic_of_a_kind_there_is_not_fails_the_line_and_keeps_nothing() {
    for (column, value, named) in [
        ("kind", "tide", "of kind \"tide\""),
        ("cadence", "fortnightly", "runs \"fortnightly\""),
    ] {
        let mut engine = open_world(&world("a-lock-in-the-moving-city")).unwrap();
        engine
            .store()
            .connection()
            .execute(
                &format!(
                    "UPDATE world_mechanics SET {column} = ?1, last_run_at = '2000-01-01 00:00:00'"
                ),
                [value],
            )
            .unwrap();
        let story = engine
            .story_titled(&format!("A Lock in the Moving City{TITLE_SUFFIX}"))
            .unwrap();
        let playthrough = engine.start(story).unwrap();
        let scenes = count(&engine, "SELECT COUNT(*) FROM scenes");
        match engine.play(playthrough, "look", &mut |_| {}) {
            Err(Error::Database(message)) => assert!(message.contains(named), "{message}"),
            other => panic!("{column} {value}: {other:?}"),
        }
        assert_eq!(count(&engine, "SELECT COUNT(*) FROM scenes"), scenes);
        assert_eq!(
            count(
                &engine,
                "SELECT COUNT(*) FROM world_mechanics WHERE last_run_at = '2000-01-01 00:00:00'"
            ),
            1
        );
    }
}

#[test]
fn an_act_waits_out_a_paragraph_in_the_engines_own_words() {
    use renderedstep_engine::model::{Replay, Reply};
    let mut engine = open_world(&world("a-clerk-with-somewhere-to-be")).unwrap();
    let story = engine
        .story_titled(&format!("A Clerk With Somewhere To Be{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();
    // Five minutes on, the speech die leaves Bell quiet on the take, so what
    // she does is an act, settled before the take is told.
    engine
        .store()
        .connection()
        .execute(
            "UPDATE scenes SET story_timestamp = datetime(story_timestamp, '+300 seconds')",
            [],
        )
        .unwrap();
    let untold = "SELECT COUNT(*) FROM playthrough_volitions WHERE scene_id IS NULL";
    let spoken = "SELECT COUNT(*) FROM playthrough_volitions WHERE chosen LIKE 'speak:%'";
    let play = |engine: &mut Engine, line: &str, token: &str, replies: Vec<serde_json::Value>| {
        let replies = replies
            .iter()
            .map(|reply| Reply::from_value(reply).unwrap())
            .collect();
        let mut replay = Replay::new(replies);
        engine
            .submit(playthrough, line, token, &mut replay, &mut |_| {})
            .unwrap();
        replay.finish().unwrap();
    };

    // The clerk acts on the take before it is told, in the room the player
    // stands in, so the narrator is asked to tell her act after the take,
    // and the take's scene tells it.
    let then = "Then, recorded by the game, and to be told after the player's act: Bell ";
    play(
        &mut engine,
        "/take quarter receipt",
        "take",
        vec![serde_json::json!({
            "purpose": "narration",
            "content": "Bell watches you take it.",
            "prompt_includes": ["Bell "],
        })],
    );
    assert_eq!(count(&engine, spoken), 0, "the clerk says nothing");
    assert_eq!(count(&engine, untold), 0, "the take's scene tells her act");

    // A paragraph that fails is the engine's own words, which tell nobody's
    // act: what she does on the drop waits for the next paragraph, which
    // tells it after the player's act.
    play(
        &mut engine,
        "/drop quarter receipt",
        "drop",
        vec![serde_json::json!({"purpose": "narration", "unavailable": true})],
    );
    assert_eq!(
        count(&engine, untold),
        1,
        "the engine's own words tell nobody's act"
    );
    play(
        &mut engine,
        "/wait",
        "wait",
        vec![serde_json::json!({
            "purpose": "narration",
            "content": "The office is quiet.",
            "prompt_includes": [then],
        })],
    );
    assert_eq!(count(&engine, untold), 0, "the next paragraph tells it");
}

/// The engine is a guest on the host's database: closing it leaves the
/// write-ahead log where it was for the host's own connections, which a
/// second copy of SQLite in the host's process could not otherwise tell
/// from nobody.
#[test]
fn closing_the_engine_leaves_the_write_ahead_log_to_the_host() {
    let scratch = Scratch::new("wal", &world("the-quay-house"));
    let host = rusqlite::Connection::open(&scratch.0).unwrap();
    host.pragma_update(None, "journal_mode", "WAL").unwrap();
    host.execute("UPDATE stories SET summary = summary", [])
        .unwrap();
    let engine = Engine::open(&scratch.0).expect("the database opens");
    let conn = engine.store().connection();
    assert!(conn
        .db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE)
        .unwrap());
    drop(engine);
    let wal = scratch.0.with_extension("sqlite3-wal");
    assert!(wal.exists(), "the host's log is still there");
    drop(host);
    for leftover in ["sqlite3-wal", "sqlite3-shm"] {
        let _ = std::fs::remove_file(scratch.0.with_extension(leftover));
    }
}

/// A line read as a fixed reading says, where the classifier would have been
/// asked: the turn plays that reading, asks no classifier, and asks its
/// models for the prose alone.
#[test]
fn a_fixed_reading_stands_in_for_the_classifier_and_nothing_else() {
    use renderedstep_engine::model::{Replay, Reply};
    use renderedstep_engine::turn::Fixed;
    let (mut engine, playthrough) = gate();
    let reply = Reply::from_value(&serde_json::json!({
        "purpose": "narration",
        "content": "You pocket the red coin.",
        "prompt_includes": ["The player types: I would like that coin", "picked the red coin up"],
    }))
    .unwrap();
    let mut replay = Replay::new(vec![reply]);
    let fixed = Fixed {
        action: "take".into(),
        target: Some("red coin".into()),
    };
    let submitted = engine
        .submit_fixed(
            playthrough,
            "I would like that coin",
            "fixed",
            &fixed,
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert_eq!(replay.calls(), ["narration"], "no classifier call");
    assert!(submitted
        .state
        .carrying
        .iter()
        .any(|thing| thing.name == "red coin"));
    let scene = submitted.turned.scene.expect("the turn's scene");
    assert_eq!(
        engine
            .store()
            .connection()
            .query_row(
                "SELECT resolved_action || '|' || resolved_by FROM scenes WHERE id = ?1",
                [scene],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "take|fixed"
    );
}

/// A plain take asks no narrator, but the same take on a fixed reading does:
/// a bench plays a fixed reading to measure the narrator's request.
#[test]
fn a_fixed_reading_take_is_narrated_where_a_plain_take_is_not() {
    use renderedstep_engine::model::{Replay, Reply};
    use renderedstep_engine::turn::Fixed;
    // Maren made peaceable, so no foe strikes back and the take is plain.
    let peaceable = || {
        let mut engine = open_world(&format!(
            "{}UPDATE characters SET hostile = 0;",
            world("a-turn-at-the-gate")
        ))
        .unwrap();
        let story = engine
            .story_titled(&format!("A Turn at the Gate{TITLE_SUFFIX}"))
            .unwrap();
        let playthrough = engine.start(story).unwrap();
        (engine, playthrough)
    };
    let (mut plain, playthrough) = peaceable();
    let mut replay = Replay::new(Vec::new());
    plain
        .submit(
            playthrough,
            "/take red coin",
            "plain",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert!(replay.calls().is_empty(), "a plain take asks nobody");

    let (mut benched, playthrough) = peaceable();
    let reply = Reply::from_value(&serde_json::json!({
        "purpose": "narration",
        "content": "You pocket the red coin.",
    }))
    .unwrap();
    let mut replay = Replay::new(vec![reply]);
    let fixed = Fixed {
        action: "take".into(),
        target: Some("red coin".into()),
    };
    benched
        .submit_fixed(
            playthrough,
            "/take red coin",
            "fixed",
            &fixed,
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert_eq!(replay.calls(), ["narration"]);
}

/// A free-typed line read through the local reader, in a whole turn: a throw
/// is asked nothing and pointed at `/throw`, and a put-on is asked nothing
/// and pointed at `/wear` and `/remove`; a down reader refuses the line
/// and points at the slash menu; a target it surely reads as absent is
/// refused with what is here; and the model call is never made.
#[test]
fn the_local_reader_reads_a_typed_line_alone() {
    use renderedstep_engine::model::{Replay, Reply};
    use renderedstep_engine::refusal::{DRESS_UNREAD, READER_DOWN, THROW_UNREAD};
    let local = |reply: serde_json::Value| {
        let mut reply = reply;
        reply["purpose"] = serde_json::json!("local_classifier");
        Reply::from_value(&reply).unwrap()
    };
    // A refused line writes no scene; its journal keeps the reading and the
    // reader that gave it.
    let journal = |engine: &Engine| -> String {
        engine
            .store()
            .connection()
            .query_row(
                "SELECT journal FROM playthrough_commands ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let resolved_by = |engine: &Engine| -> &'static str {
        let kept = journal(engine);
        [
            "typed_model_throw",
            "typed_model_dress",
            "typed_model_down",
            "typed_model_unsure",
            "typed_model",
        ]
        .into_iter()
        .find(|path| kept.contains(&format!("\"{path}\"")))
        .unwrap_or_else(|| panic!("no local reader in {kept}"))
    };

    let (mut engine, playthrough) = gate();
    let mut replay = Replay::new(Vec::new()).with_local_classifier();
    let submitted = engine
        .submit(
            playthrough,
            "throw the red coin at the gate",
            "throw",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert!(replay.calls().is_empty(), "a throw asks nothing");
    let refusal = submitted.turned.refusal.expect("a refusal");
    assert_eq!(
        (refusal.kind.as_str(), refusal.fact.as_str()),
        ("unreadable", THROW_UNREAD)
    );
    assert_eq!(resolved_by(&engine), "typed_model_throw");
    assert!(
        journal(&engine).contains(r#"{"symbol":"throw"}"#),
        "a resumed turn reads the line as unread again"
    );

    let mut replay = Replay::new(Vec::new()).with_local_classifier();
    let submitted = engine
        .submit(
            playthrough,
            "put on my coat",
            "dress",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert!(replay.calls().is_empty(), "a put-on asks nothing");
    let refusal = submitted.turned.refusal.expect("a refusal");
    assert_eq!(
        (refusal.kind.as_str(), refusal.fact.as_str()),
        ("unreadable", DRESS_UNREAD)
    );
    assert_eq!(resolved_by(&engine), "typed_model_dress");
    assert!(
        journal(&engine).contains(r#"{"symbol":"dress"}"#),
        "a resumed turn reads the line as unread again"
    );

    let mut replay = Replay::new(vec![local(serde_json::json!({ "unavailable": true }))]);
    let submitted = engine
        .submit(
            playthrough,
            "take red coin",
            "down",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    let refusal = submitted.turned.refusal.expect("a refusal");
    assert_eq!(
        (refusal.kind.as_str(), refusal.fact.as_str()),
        ("unreadable", READER_DOWN)
    );
    assert_eq!(resolved_by(&engine), "typed_model_down");

    let mut replay = Replay::new(vec![local(serde_json::json!({
        "content": { "intent": "take", "target_present": 0.05, "named_more_than_one": 0.0 }
    }))]);
    let submitted = engine
        .submit(
            playthrough,
            "take the brass key",
            "absent",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    let refusal = submitted.turned.refusal.expect("a refusal");
    assert_eq!(refusal.kind, "unresolved");
    assert!(
        refusal
            .offer
            .as_deref()
            .is_some_and(|offer| offer.contains("red coin")),
        "{refusal:?}"
    );
    assert_eq!(resolved_by(&engine), "typed_model");
}

/// The local reader's reply for a typed line, as a replay declares it.
fn local_reply(content: serde_json::Value) -> renderedstep_engine::model::Reply {
    renderedstep_engine::model::Reply::from_value(&serde_json::json!({
        "purpose": "local_classifier",
        "content": content,
    }))
    .unwrap()
}

/// The newest command's journal, where a refused line keeps its reading.
fn newest_journal(engine: &Engine) -> String {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT journal FROM playthrough_commands ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// A line the local reader is unsure of is not played: the game says so in
/// the captain's words and offers its best guess as a slash line, which the
/// grammar then plays with no reader asked. An answer that gives no
/// probability for its own choice is unsure too.
#[test]
fn an_unsure_reading_is_asked_about_and_its_guess_plays() {
    use renderedstep_engine::model::Replay;
    use renderedstep_engine::refusal::UNSURE_FACT;
    let (mut engine, playthrough) = gate();
    let held = |state: &renderedstep_engine::outcome::State| {
        state.carrying.iter().any(|thing| thing.name == "red coin")
    };
    let scenes = |engine: &Engine| count(engine, "SELECT COUNT(*) FROM scenes");
    let before = scenes(&engine);

    let mut replay = Replay::new(vec![local_reply(serde_json::json!({
        "intent": { "choice": "take", "probabilities": { "take": 0.52, "examine": 0.48 } },
        "target_take": "available_item_1",
        "target_present": 0.95,
    }))]);
    let submitted = engine
        .submit(
            playthrough,
            "approach the coin",
            "unsure",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    let refusal = submitted.turned.refusal.expect("an ask");
    assert_eq!(refusal.kind, "unsure");
    assert_eq!(refusal.fact, UNSURE_FACT);
    assert_eq!(
        refusal.text(),
        "The game is not sure what you meant by that, so nothing has happened. Its best guess \
         was `/take red coin`. Type that to do it, or say what you meant another way."
    );
    assert_eq!(scenes(&engine), before, "an ask writes no scene");
    assert!(!held(&submitted.state), "nothing was taken");
    let kept = newest_journal(&engine);
    assert!(kept.contains("\"typed_model_unsure\""), "{kept}");
    assert!(
        kept.contains(r#"{"symbol":"unsure"}"#),
        "a resumed turn asks again: {kept}"
    );

    let mut replay = Replay::new(Vec::new()).with_local_classifier();
    let submitted = engine
        .submit(
            playthrough,
            "/take red coin",
            "guess",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert!(
        replay.calls().is_empty(),
        "the guess asks no reader, and the take no narrator"
    );
    assert!(submitted.turned.refusal.is_none());
    assert!(held(&submitted.state), "the guess played");

    // A reply with no probability for the act it chose is not taken as sure.
    let mut replay = Replay::new(vec![local_reply(serde_json::json!({
        "intent": { "choice": "move" },
        "target_move": "way_1",
        "target_present": 0.95,
    }))]);
    let submitted = engine
        .submit(
            playthrough,
            "wander toward the noise",
            "silent",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    let refusal = submitted.turned.refusal.expect("an ask");
    assert_eq!(refusal.kind, "unsure");
    assert!(
        refusal
            .offer
            .as_deref()
            .is_some_and(|offer| offer.contains("`/go ")),
        "{refusal:?}"
    );
}

/// The refusal corpus as the game's migration writes it: the shape
/// `refused_lines` must have for the engine to keep a refused line in it.
const REFUSED_LINES: &str = r#"CREATE TABLE "refused_lines" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "typed" text NOT NULL, "state" json NOT NULL, "answers" json, "reading" json NOT NULL, "act_confidence" float, "thing_confidence" float, "refusal" json NOT NULL, "place" varchar, "weights" varchar, "playthrough_id" integer, "location_id" integer, "status" varchar DEFAULT 'new' NOT NULL, "label" json, "labelled_at" datetime(6), "note" text, "created_at" datetime(6) NOT NULL, "updated_at" datetime(6) NOT NULL)"#;

/// Where the host asks for it, every free-typed line the local reader's
/// reading refuses is kept with what the reader was shown and answered,
/// and how sure it was; a line it plays, and a refusal of a reading that
/// was right, are not. Nothing is kept where the host does not ask, and a
/// database without the table plays as before.
#[test]
fn a_refused_free_typed_line_is_kept_where_the_host_asks() {
    use renderedstep_engine::model::Replay;
    let kept = |engine: &Engine| count(engine, "SELECT COUNT(*) FROM refused_lines");
    let unsure = || {
        local_reply(serde_json::json!({
            "intent": { "choice": "take", "probabilities": { "take": 0.52, "examine": 0.48 } },
            "target_take": "available_item_1",
            "target_present": 0.95,
        }))
    };

    // No table: the ask is made all the same, and a host that asks for the
    // line to be kept is told the table is missing.
    let (mut engine, playthrough) = gate();
    let mut replay = Replay::new(vec![unsure()]);
    let submitted = engine
        .submit(
            playthrough,
            "approach the coin",
            "a",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(submitted.turned.refusal.expect("an ask").kind, "unsure");
    let mut replay = Replay::new(vec![unsure()]).with_kept_refusals();
    let missing = engine
        .submit(
            playthrough,
            "approach the coin",
            "z",
            &mut replay,
            &mut |_| {},
        )
        .expect_err("no table to keep it in");
    assert!(missing.to_string().contains("refused_lines"), "{missing}");

    let scratch = Scratch::new(
        "refused-lines",
        &format!("{}\n{REFUSED_LINES};", world("a-turn-at-the-gate")),
    );
    let mut engine = Engine::open(&scratch.0).expect("the database opens");
    let story = engine
        .story_titled(&format!("A Turn at the Gate{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start(story).unwrap();

    let mut replay = Replay::new(vec![unsure()]);
    engine
        .submit(
            playthrough,
            "approach the coin",
            "b",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(kept(&engine), 0, "the host did not ask");

    let mut replay = Replay::new(vec![unsure()]).with_kept_refusals();
    engine
        .submit(
            playthrough,
            "approach the coin",
            "c",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert_eq!(kept(&engine), 1);
    let row: (
        String,
        String,
        Option<String>,
        String,
        f64,
        Option<f64>,
        String,
        String,
        String,
    ) = engine
        .store()
        .connection()
        .query_row(
            "SELECT typed, state, answers, reading, act_confidence, thing_confidence, \
                 refusal, place, status FROM refused_lines",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .unwrap();
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    let (typed, state, answers, reading, act, thing, refusal, place, status) = row;
    assert_eq!(typed, "approach the coin");
    let state = json(&state);
    assert_eq!(state["player_action"], "approach the coin");
    assert_eq!(
        state["available_items"]["available_item_1"]["name"],
        "red coin"
    );
    let answers = json(&answers.expect("the reader's reply"));
    assert_eq!(answers["answers"]["intent"]["probabilities"]["take"], 0.52);
    assert_eq!(
        json(&reading),
        serde_json::json!({
            "action": "take",
            "target": "red coin",
            "also_named": null,
            "resolved_by": "typed_model_unsure",
        })
    );
    assert_eq!((act, thing), (0.52, Some(1.0)));
    let refusal = json(&refusal);
    assert_eq!(refusal["kind"], "unsure");
    assert!(refusal["offer"]
        .as_str()
        .is_some_and(|offer| offer.contains("`/take red coin`")));
    assert_eq!(place, state["location"].as_str().unwrap());
    assert_eq!(status, "new");

    // A line the reader is sure of and plays is not kept.
    let mut replay = Replay::new(vec![local_reply(serde_json::json!({
        "intent": "take",
        "target_take": "available_item_1",
        "target_present": 0.95,
    }))])
    .with_kept_refusals();
    let submitted = engine
        .submit(playthrough, "take the coin", "d", &mut replay, &mut |_| {})
        .unwrap();
    replay.finish().unwrap();
    assert!(submitted.turned.refusal.is_none());
    assert_eq!(kept(&engine), 1, "a played line is not kept");

    // A reach for nothing, read surely, is kept with its own refusal; so is
    // a line the reader is down for, with no reply to keep.
    let mut replay = Replay::new(vec![local_reply(serde_json::json!({
        "intent": "take",
        "target_present": 0.05,
    }))])
    .with_kept_refusals();
    engine
        .submit(
            playthrough,
            "take the brass key",
            "e",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    let mut replay = Replay::new(vec![renderedstep_engine::model::Reply::from_value(
        &serde_json::json!({ "purpose": "local_classifier", "unavailable": true }),
    )
    .unwrap()])
    .with_kept_refusals();
    engine
        .submit(
            playthrough,
            "take the brass key",
            "f",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    let kinds: Vec<(String, Option<String>)> = {
        let connection = engine.store().connection();
        let mut statement = connection
            .prepare(
                "SELECT json_extract(refusal, '$.kind'), json_extract(reading, '$.resolved_by') \
                 FROM refused_lines ORDER BY id",
            )
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        kinds,
        vec![
            ("unsure".to_string(), Some("typed_model_unsure".to_string())),
            ("unresolved".to_string(), Some("typed_model".to_string())),
            (
                "unreadable".to_string(),
                Some("typed_model_down".to_string())
            ),
        ]
    );
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM refused_lines WHERE answers IS NULL"
        ),
        1,
        "a reader that never answered leaves no reply"
    );
}

/// The classifier's reading over rows, with no turn: System One composes
/// what it can, and the model call answers what it escalates.
#[test]
fn a_line_is_read_over_rows_as_a_turn_reads_it() {
    use renderedstep_engine::classifier::{self, Reader};
    use renderedstep_engine::model::{Answer, Call, Failure, Unavailable};
    use renderedstep_engine::turn::room_of;
    use serde_json::{json, Value};

    struct Answers {
        system_one: bool,
        asked: Vec<&'static str>,
    }
    impl Reader for Answers {
        fn system_one(&self) -> bool {
            self.system_one
        }
        fn questions(&mut self, _state: &Value, _questions: &Value) -> Result<Value, Unavailable> {
            self.asked.push("system_one");
            Err(Unavailable("timed out".into()))
        }
        fn classifier(&mut self, call: &Call) -> Result<Answer, Failure> {
            self.asked.push("classifier");
            assert!(call.user.ends_with("## The Player Types\ntake red coin\n"));
            Ok(Answer {
                content: json!({ "intent": "take", "target": "red coin", "also_named": "nothing" }),
                model: None,
            })
        }
    }

    let (engine, playthrough) = gate();
    let records = engine.store().load().unwrap();
    let room = room_of(&records, playthrough);
    let call = classifier::call(&records, &room, "take red coin");
    for (system_one, path, asked) in [
        (false, "model", vec!["classifier"]),
        (
            true,
            "typed_model_unavailable",
            vec!["system_one", "classifier"],
        ),
    ] {
        let mut answers = Answers {
            system_one,
            asked: Vec::new(),
        };
        let reading = classifier::read(&room, &call, "take red coin", &mut answers).unwrap();
        assert_eq!(reading.path, path);
        assert_eq!(answers.asked, asked);
        assert_eq!(reading.intent.action, "take");
        assert_eq!(
            reading.intent.subject().map(|record| record.label()),
            Some("red coin".to_string())
        );

        // A line that takes a coat off is asked of neither.
        let mut answers = Answers {
            system_one,
            asked: Vec::new(),
        };
        let reading = classifier::read(&room, &call, "take off my coat", &mut answers).unwrap();
        assert_eq!(reading.path, classifier::DRESS);
        assert!(answers.asked.is_empty(), "{:?}", answers.asked);
        assert_eq!(
            reading.intent.unread,
            Some(renderedstep_engine::intent::Unread::Dress)
        );
    }
}

/// An arrival's description the provider stopped at its 900-character cap,
/// mid-word, as a provider that enforces `maxLength` leaves it.
fn cut_at_the_cap() -> String {
    let base = "You step into the courtyard and the market's noise falls away behind the wall. ";
    let text: String = base.repeat(12).chars().take(900).collect();
    assert_eq!(text.chars().count(), 900);
    text
}

/// The first scene written in the courtyard: the arrival, and whether it is
/// the engine's own words.
fn courtyard_arrival(engine: &Engine) -> (String, bool) {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT description, COALESCE(engine_fallback, 0) FROM scenes \
             WHERE location_id = (SELECT id FROM locations WHERE name = 'Courtyard') \
             ORDER BY id LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

#[test]
fn an_arrival_cut_off_at_its_cap_is_asked_of_the_next_model_and_never_kept() {
    use renderedstep_engine::model::{Live, Route, Secret};
    use serde_json::json;
    let (mut engine, playthrough) = gate();
    let finished = "You step into the courtyard, and the market's noise falls away.";
    let transport = Scripted {
        answers: vec![
            answered(json!({"description": cut_at_the_cap(), "summary": "Into the courtyard."})),
            answered(json!({"description": finished, "summary": "Into the courtyard."})),
        ],
        sent: Vec::new(),
    };
    let route = Route::Direct {
        key: Secret::new("own"),
    };
    let mut live = Live::with_transport(route, transport);
    let submitted = engine
        .submit(playthrough, "/move Courtyard", "a", &mut live, &mut |_| {})
        .unwrap();
    assert_eq!(submitted.state.location.as_ref().unwrap().name, "Courtyard");
    assert_eq!(
        live.transport().sent.len(),
        2,
        "the cut answer is asked again"
    );
    assert_eq!(courtyard_arrival(&engine), (finished.to_string(), false));
}

#[test]
fn an_arrival_no_model_finished_is_told_in_the_engines_own_words() {
    use renderedstep_engine::model::{Live, Route, Secret};
    use serde_json::json;
    let (mut engine, playthrough) = gate();
    let cut = answered(json!({"description": cut_at_the_cap(), "summary": "Into the courtyard."}));
    let transport = Scripted {
        answers: vec![cut.clone(), cut],
        sent: Vec::new(),
    };
    let route = Route::Direct {
        key: Secret::new("own"),
    };
    let mut live = Live::with_transport(route, transport);
    engine
        .submit(playthrough, "/move Courtyard", "a", &mut live, &mut |_| {})
        .unwrap();
    let (description, fallback) = courtyard_arrival(&engine);
    assert!(fallback, "the arrival is the engine's own: {description:?}");
    assert!(
        description.starts_with("You arrive at Courtyard."),
        "{description:?}"
    );
}
