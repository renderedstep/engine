//! Writing mode: the owner keeps, edits or rewrites a model's draft of a
//! paragraph of their own game, and the engine keeps their version beside
//! the scene (`Engine::revise_paragraph`), with which of the three it was;
//! and the same of what a person said in a conversation, a line of its own
//! (`Engine::revise_line`).
//! Every test stands at the gate with Maren, in a game the model narrates,
//! over the game's migration for it unless it says otherwise, and asks no
//! model but the replies it is handed.

use renderedstep_engine::engine::{Engine, Error};
use renderedstep_engine::model::{Replay, Reply};
use renderedstep_engine::narrates::{Consent, Revise};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::playthrough::Mode;
use renderedstep_engine::store::Store;
use serde_json::{json, Value};
use std::path::Path;

const MAREN: i64 = 1_000_000_002;

/// The game's migration for writing mode, as SQLite runs it: the columns,
/// and a unique key that takes in the game, with room for one person's
/// line (`store::PARAGRAPHS_REVISED`).
const MIGRATION: &str = r#"
    ALTER TABLE "playthrough_paragraphs" ADD COLUMN "revision" varchar;
    ALTER TABLE "playthrough_paragraphs" ADD COLUMN "character_id" integer
      CONSTRAINT "fk_rails_wm1" REFERENCES "characters" ("id");
    DROP INDEX "index_playthrough_paragraphs_on_scene_id_and_author";
    CREATE INDEX "index_playthrough_paragraphs_on_character_id"
      ON "playthrough_paragraphs" ("character_id");
    CREATE INDEX "index_playthrough_paragraphs_on_scene_id"
      ON "playthrough_paragraphs" ("scene_id");
    CREATE UNIQUE INDEX "index_playthrough_paragraphs_on_paragraph"
      ON "playthrough_paragraphs" ("playthrough_id", "scene_id", "author")
      WHERE character_id IS NULL;
    CREATE UNIQUE INDEX "index_playthrough_paragraphs_on_line"
      ON "playthrough_paragraphs" ("playthrough_id", "scene_id", "author", "character_id")
      WHERE character_id IS NOT NULL;
"#;

fn world() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-conversation-at-the-gate.sql"),
    )
    .expect("the gate's world")
}

/// The gate's world with Maren at peace and `sql` run over it.
fn gate_with(sql: &str) -> Engine {
    open_world(&format!(
        "{}UPDATE characters SET hostile = 0 WHERE id = {MAREN};{sql}",
        world()
    ))
    .unwrap()
}

fn story(engine: &Engine) -> i64 {
    engine
        .story_titled(&format!("A Conversation at the Gate{TITLE_SUFFIX}"))
        .unwrap()
}

/// The gate over the migration, and a game the model narrates started in
/// it.
fn gate() -> (Engine, i64) {
    let mut engine = gate_with(MIGRATION);
    let story = story(&engine);
    let playthrough = engine.start(story).unwrap();
    (engine, playthrough)
}

fn reply(value: Value) -> Reply {
    Reply::from_value(&value).unwrap()
}

/// Talks to Maren, who answers and is narrated in `narration`; the scene
/// it was answered with. `asked` is what both prompts must leave out.
fn talk(engine: &mut Engine, playthrough: i64, token: &str, narration: Value) -> i64 {
    let mut replay = Replay::new(vec![
        reply(json!({
            "purpose": "character",
            "content": {
                "pre_thought": "They need my help.",
                "pre_feeling": "concerned",
                "action": "\"Good morning,\" I say.",
                "post_feeling": "hopeful",
                "post_thought": "They seem kind.",
                "inner_resolution": "I will wait here.",
                "engine_action": "none",
            },
            "prompt_excludes": ["THE OWNER'S OWN WORDS"],
        })),
        reply(narration),
    ]);
    let scene = engine
        .submit(playthrough, "/talk Maren", token, &mut replay, &mut |_| {})
        .unwrap()
        .turned
        .scene
        .expect("a scene");
    replay.finish().unwrap();
    scene
}

fn narrated(words: &str) -> Value {
    json!({
        "purpose": "interaction-narration",
        "content": words,
        "prompt_excludes": ["THE OWNER'S OWN WORDS"],
    })
}

fn current_scene(engine: &Engine, playthrough: i64) -> i64 {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT current_scene_id FROM playthroughs WHERE id = ?1",
            [playthrough],
            |row| row.get(0),
        )
        .unwrap()
}

fn description(engine: &Engine, scene: i64) -> String {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT description FROM scenes WHERE id = ?1",
            [scene],
            |row| row.get(0),
        )
        .unwrap()
}

/// `(playthrough_id, scene_id, author, text, revision, consent, audit)` of
/// a paragraph row.
type Kept = (
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
);

fn kept(engine: &Engine, row: i64) -> Kept {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT playthrough_id, scene_id, author, text, revision, consent, audit
             FROM playthrough_paragraphs WHERE id = ?1",
            [row],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .unwrap()
}

fn rows(engine: &Engine) -> i64 {
    engine
        .store()
        .connection()
        .query_row("SELECT COUNT(*) FROM playthrough_paragraphs", [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn a_kept_opening_copies_the_draft_and_leaves_the_scene_as_it_was() {
    let (mut engine, playthrough) = gate();
    let opening = current_scene(&engine, playthrough);
    let draft = description(&engine, opening);
    assert!(!draft.trim().is_empty(), "the opening has a draft");
    let row = engine
        .revise_paragraph(playthrough, opening, Revise::Keep, Consent::Owner)
        .unwrap();
    assert_eq!(
        kept(&engine, row),
        (
            playthrough,
            opening,
            "player".to_string(),
            draft.clone(),
            Some("kept".to_string()),
            "owner".to_string(),
            None
        )
    );
    assert_eq!(description(&engine, opening), draft, "the draft stays put");
}

#[test]
fn two_games_each_keep_their_own_version_of_the_opening_they_share() {
    let (mut engine, first) = gate();
    let story = story(&engine);
    let second = engine.start(story).unwrap();
    let opening = current_scene(&engine, first);
    assert_eq!(current_scene(&engine, second), opening, "one opening scene");
    let mine = engine
        .revise_paragraph(first, opening, Revise::Edit("Mine."), Consent::Owner)
        .unwrap();
    let theirs = engine
        .revise_paragraph(second, opening, Revise::Rewrite("Theirs."), Consent::Owner)
        .unwrap();
    assert_ne!(mine, theirs);
    assert_eq!(kept(&engine, mine).3, "Mine.");
    assert_eq!(kept(&engine, theirs).3, "Theirs.");
}

#[test]
fn a_conversation_is_edited_then_rewritten_in_one_row_whose_check_is_cleared() {
    let (mut engine, playthrough) = gate();
    let scene = talk(
        &mut engine,
        playthrough,
        "talk",
        narrated("Maren looks up at you."),
    );
    let edited = engine
        .revise_paragraph(
            playthrough,
            scene,
            Revise::Edit("Maren looks up, slowly."),
            Consent::Owner,
        )
        .unwrap();
    let (.., words, revision, _, _) = kept(&engine, edited);
    assert_eq!(
        (words.as_str(), revision.as_deref()),
        ("Maren looks up, slowly.", Some("edited"))
    );
    engine
        .store()
        .connection()
        .execute(
            "UPDATE playthrough_paragraphs SET audit = '{\"flags\":[]}' WHERE id = ?1",
            [edited],
        )
        .unwrap();
    let rewritten = engine
        .revise_paragraph(
            playthrough,
            scene,
            Revise::Rewrite("THE OWNER'S OWN WORDS"),
            Consent::Owner,
        )
        .unwrap();
    assert_eq!(rewritten, edited, "a second revision replaces the first");
    let (.., words, revision, _, audit) = kept(&engine, rewritten);
    assert_eq!(words, "THE OWNER'S OWN WORDS");
    assert_eq!(revision.as_deref(), Some("rewritten"));
    assert_eq!(audit, None, "the game checks the new words again");
    assert_eq!(rows(&engine), 1);
    assert_eq!(description(&engine, scene), "Maren looks up at you.");
}

/// Decision 2 of the plan: the owner's words do not steer the models. The
/// next turn's prompts leave them out (each reply's `prompt_excludes`), and
/// the scene keeps the model's draft for the prompts that read it.
#[test]
fn the_next_turn_is_told_the_draft_and_never_the_owners_words() {
    let (mut engine, playthrough) = gate();
    let scene = talk(
        &mut engine,
        playthrough,
        "first",
        narrated("Maren looks up at you."),
    );
    engine
        .revise_paragraph(
            playthrough,
            scene,
            Revise::Rewrite("THE OWNER'S OWN WORDS"),
            Consent::Owner,
        )
        .unwrap();
    let opening = current_scene(&engine, playthrough);
    engine
        .revise_paragraph(
            playthrough,
            opening,
            Revise::Rewrite("THE OWNER'S OWN WORDS"),
            Consent::Owner,
        )
        .unwrap();
    talk(
        &mut engine,
        playthrough,
        "second",
        json!({
            "purpose": "interaction-narration",
            "content": "Maren nods again.",
            // The draft, labelled as what it is.
            "prompt_includes": ["The turn before this one: Earlier narration, not a record: Maren looks up at you."],
            "prompt_excludes": ["THE OWNER'S OWN WORDS"],
        }),
    );
}

#[test]
fn engine_copy_and_another_games_scene_hold_no_draft() {
    let (mut engine, playthrough) = gate();
    let fallback = talk(
        &mut engine,
        playthrough,
        "fails",
        json!({
            "purpose": "interaction-narration",
            "failure": { "kind": "provider", "message": "narrator unavailable" },
        }),
    );
    assert_eq!(
        engine.revise_paragraph(playthrough, fallback, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft {
            playthrough,
            scene: fallback
        }),
        "the engine's words in place of a narration that failed"
    );
    let story = story(&engine);
    let other = engine.start(story).unwrap();
    let theirs = talk(&mut engine, other, "theirs", narrated("Maren waves."));
    assert_eq!(
        engine.revise_paragraph(playthrough, theirs, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft {
            playthrough,
            scene: theirs
        })
    );
    assert_eq!(rows(&engine), 0);
}

#[test]
fn a_game_with_an_invited_player_gets_nothing() {
    let (mut engine, playthrough) = gate();
    let opening = current_scene(&engine, playthrough);
    let conn = engine.store().connection();
    conn.execute(
        "INSERT INTO players (id, created_at, updated_at, name, token_digest)
         VALUES (1, '2026-12-01', '2026-12-01', 'A guest', 'digest')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE playthroughs SET player_id = 1 WHERE id = ?1",
        [playthrough],
    )
    .unwrap();
    assert_eq!(
        engine.revise_paragraph(playthrough, opening, Revise::Keep, Consent::Owner),
        Err(Error::Invited { playthrough })
    );
    assert_eq!(rows(&engine), 0);
}

#[test]
fn an_edit_or_a_rewrite_with_no_words_is_refused() {
    let (mut engine, playthrough) = gate();
    let opening = current_scene(&engine, playthrough);
    for revise in [Revise::Edit("  "), Revise::Rewrite("")] {
        assert_eq!(
            engine.revise_paragraph(playthrough, opening, revise, Consent::Owner),
            Err(Error::NoWords {
                playthrough,
                scene: opening
            })
        );
    }
    assert_eq!(rows(&engine), 0);
}

/// A game the player narrates keeps its own path: its scenes hold the
/// engine's words and no draft, and its paragraphs are still written, now
/// one a game.
#[test]
fn a_game_the_player_narrates_keeps_its_own_path() {
    let mut engine = gate_with(MIGRATION);
    let story = story(&engine);
    let playthrough = engine.start_in(story, Mode::PlayerNarrates).unwrap();
    let mut replay = Replay::new(Vec::new());
    let scene = engine
        .act(playthrough, "act", false, &mut replay, &mut |_| {})
        .unwrap()
        .turned
        .scene
        .unwrap();
    assert_eq!(
        engine.revise_paragraph(playthrough, scene, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft { playthrough, scene })
    );
    let row = engine.write_paragraph(playthrough, scene, "Mine.").unwrap();
    let (.., words, revision, _, _) = kept(&engine, row);
    assert_eq!((words.as_str(), revision), ("Mine.", None));
    assert_eq!(
        engine.write_paragraph(playthrough, scene, "Mine, again."),
        Ok(row)
    );
}

/// Before the game's migration the engine still opens the database and
/// still writes a paragraph the player narrates, and refuses writing mode.
#[test]
fn before_the_migration_writing_mode_is_refused_and_nothing_else_changes() {
    let mut engine = gate_with("");
    let story = story(&engine);
    let playthrough = engine.start(story).unwrap();
    let opening = current_scene(&engine, playthrough);
    assert!(matches!(
        engine.revise_paragraph(playthrough, opening, Revise::Keep, Consent::Owner),
        Err(Error::Unsupported(_))
    ));
    let narrates = engine.start_in(story, Mode::PlayerNarrates).unwrap();
    let mut replay = Replay::new(Vec::new());
    let scene = engine
        .act(narrates, "act", false, &mut replay, &mut |_| {})
        .unwrap()
        .turned
        .scene
        .unwrap();
    engine.write_paragraph(narrates, scene, "Mine.").unwrap();
}

/// The world is at a newer schema than the engine is written against, so
/// opening it checks its shape: the migration whole reads as the shape the
/// engine knows, and the migration halfway is a difference.
#[test]
fn the_migration_opens_whole_and_is_refused_halfway() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!("{}{MIGRATION}", world()))
        .unwrap();
    Store::from_connection(conn).expect("the migration whole");

    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{}ALTER TABLE playthrough_paragraphs ADD COLUMN revision varchar;",
        world()
    ))
    .unwrap();
    match Store::from_connection(conn) {
        Err(Error::SchemaChanged { differences, .. }) => assert_eq!(
            differences,
            ["found column playthrough_paragraphs.revision varchar pk=0"]
        ),
        other => panic!("expected the shape refused, got {:?}", other.map(|_| ())),
    }

    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{}{MIGRATION}CREATE UNIQUE INDEX old ON playthrough_paragraphs (scene_id, author);",
        world()
    ))
    .unwrap();
    assert!(
        matches!(
            Store::from_connection(conn),
            Err(Error::SchemaChanged { .. })
        ),
        "the old key beside the new is not the migration"
    );
}

/// Run in development, Rails ends every statement with its query log tags,
/// which SQLite keeps in the index's SQL after the condition. The
/// migration still reads whole, with that comment or a line comment; a
/// different condition is still a difference.
#[test]
fn a_comment_after_a_partial_index_condition_is_not_part_of_it() {
    for comment in [
        " /*application='TextAdventure'*/",
        "/*application='TextAdventure'*/ /* another */ ",
        " -- application='TextAdventure'\n",
    ] {
        let migration = MIGRATION
            .replace(
                "WHERE character_id IS NULL;",
                &format!("WHERE character_id IS NULL{comment};"),
            )
            .replace(
                "WHERE character_id IS NOT NULL;",
                &format!("WHERE character_id IS NOT NULL{comment};"),
            );
        assert_ne!(migration, MIGRATION);
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(&format!("{}{migration}", world()))
            .unwrap();
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'index_playthrough_paragraphs_on_line'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(sql.contains("application='TextAdventure'"), "{sql}");
        Store::from_connection(conn).expect(comment);
    }

    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "{}{} /*application='TextAdventure'*/",
        world(),
        MIGRATION.replace("WHERE character_id IS NOT NULL;", "WHERE id > 0;")
    ))
    .unwrap();
    assert!(matches!(
        Store::from_connection(conn),
        Err(Error::SchemaChanged { .. })
    ));
}

/// Maren's answer in the talk turn ([`talk`]), as the model wrote it.
const ANSWER: &str = "\"Good morning,\" I say.";

/// `(character_id, text, revision, audit)` of a row.
fn line_of(engine: &Engine, row: i64) -> (Option<i64>, String, Option<String>, Option<String>) {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT character_id, text, revision, audit FROM playthrough_paragraphs WHERE id = ?1",
            [row],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap()
}

fn answer(engine: &Engine, scene: i64) -> String {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT action FROM interactions WHERE scene_id = ?1 AND character_id = ?2",
            [scene, MAREN],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_kept_line_copies_the_answer_and_sits_beside_the_paragraph() {
    let (mut engine, playthrough) = gate();
    let scene = talk(
        &mut engine,
        playthrough,
        "talk",
        narrated("Maren looks up at you."),
    );
    let line = engine
        .revise_line(playthrough, scene, MAREN, Revise::Keep, Consent::Owner)
        .unwrap();
    let paragraph = engine
        .revise_paragraph(playthrough, scene, Revise::Keep, Consent::Owner)
        .unwrap();
    assert_ne!(line, paragraph, "a line is a row of its own");
    assert_eq!(
        line_of(&engine, line),
        (
            Some(MAREN),
            ANSWER.to_string(),
            Some("kept".to_string()),
            None
        )
    );
    let (played, at, author, _, _, consent, _) = kept(&engine, line);
    assert_eq!(
        (played, at, author.as_str(), consent.as_str()),
        (playthrough, scene, "player", "owner")
    );
    assert_eq!(line_of(&engine, paragraph).0, None);
    assert_eq!(line_of(&engine, paragraph).1, "Maren looks up at you.");
    assert_eq!(answer(&engine, scene), ANSWER, "the answer stays put");
    assert_eq!(description(&engine, scene), "Maren looks up at you.");
}

#[test]
fn a_line_is_edited_then_rewritten_in_one_row_whose_check_is_cleared() {
    let (mut engine, playthrough) = gate();
    let scene = talk(&mut engine, playthrough, "talk", narrated("Maren nods."));
    let edited = engine
        .revise_line(
            playthrough,
            scene,
            MAREN,
            Revise::Edit("\"Morning,\" I say."),
            Consent::Owner,
        )
        .unwrap();
    assert_eq!(
        line_of(&engine, edited).2.as_deref(),
        Some("edited"),
        "an edit"
    );
    engine
        .store()
        .connection()
        .execute(
            "UPDATE playthrough_paragraphs SET audit = '{\"flags\":[]}' WHERE id = ?1",
            [edited],
        )
        .unwrap();
    let rewritten = engine
        .revise_line(
            playthrough,
            scene,
            MAREN,
            Revise::Rewrite("THE OWNER'S OWN WORDS"),
            Consent::Owner,
        )
        .unwrap();
    assert_eq!(rewritten, edited, "a second revision replaces the first");
    assert_eq!(
        line_of(&engine, rewritten),
        (
            Some(MAREN),
            "THE OWNER'S OWN WORDS".to_string(),
            Some("rewritten".to_string()),
            None
        )
    );
    assert_eq!(rows(&engine), 1);
    assert_eq!(answer(&engine, scene), ANSWER);
}

/// Decision 2 of the plan holds for a line: the next conversation, the
/// person's and the narrator's prompts alike, leaves the owner's words out.
#[test]
fn the_next_conversation_is_never_told_the_owners_line() {
    let (mut engine, playthrough) = gate();
    let scene = talk(&mut engine, playthrough, "first", narrated("Maren nods."));
    engine
        .revise_line(
            playthrough,
            scene,
            MAREN,
            Revise::Rewrite("THE OWNER'S OWN WORDS"),
            Consent::Owner,
        )
        .unwrap();
    talk(
        &mut engine,
        playthrough,
        "second",
        narrated("Maren nods again."),
    );
}

/// The person answers before the narrator writes, so a narration that
/// failed leaves the scene engine copy and the line still the model's.
#[test]
fn a_failed_narration_still_leaves_the_line_a_draft() {
    let (mut engine, playthrough) = gate();
    let scene = talk(
        &mut engine,
        playthrough,
        "fails",
        json!({
            "purpose": "interaction-narration",
            "failure": { "kind": "provider", "message": "narrator unavailable" },
        }),
    );
    assert_eq!(
        engine.revise_paragraph(playthrough, scene, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft { playthrough, scene })
    );
    let line = engine
        .revise_line(playthrough, scene, MAREN, Revise::Keep, Consent::Owner)
        .unwrap();
    assert_eq!(line_of(&engine, line).1, ANSWER);
}

#[test]
fn a_scene_with_no_answer_from_that_person_holds_no_line() {
    let (mut engine, playthrough) = gate();
    let opening = current_scene(&engine, playthrough);
    assert_eq!(
        engine.revise_line(playthrough, opening, MAREN, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft {
            playthrough,
            scene: opening
        }),
        "the opening, where nobody answered"
    );
    let scene = talk(&mut engine, playthrough, "talk", narrated("Maren nods."));
    let nobody = MAREN + 1_000;
    assert_eq!(
        engine.revise_line(playthrough, scene, nobody, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft { playthrough, scene }),
        "somebody who did not answer"
    );
    let story = story(&engine);
    let other = engine.start(story).unwrap();
    assert_eq!(
        engine.revise_line(other, scene, MAREN, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft {
            playthrough: other,
            scene
        }),
        "another game's conversation"
    );
    for revise in [Revise::Edit(" "), Revise::Rewrite("")] {
        assert_eq!(
            engine.revise_line(playthrough, scene, MAREN, revise, Consent::Owner),
            Err(Error::NoWords { playthrough, scene })
        );
    }
    assert_eq!(rows(&engine), 0);
}

#[test]
fn a_line_is_refused_in_an_invited_game_and_before_the_migration() {
    let (mut engine, playthrough) = gate();
    let scene = talk(&mut engine, playthrough, "talk", narrated("Maren nods."));
    let conn = engine.store().connection();
    conn.execute(
        "INSERT INTO players (id, created_at, updated_at, name, token_digest)
         VALUES (1, '2026-12-01', '2026-12-01', 'A guest', 'digest')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE playthroughs SET player_id = 1 WHERE id = ?1",
        [playthrough],
    )
    .unwrap();
    assert_eq!(
        engine.revise_line(playthrough, scene, MAREN, Revise::Keep, Consent::Owner),
        Err(Error::Invited { playthrough })
    );
    assert_eq!(rows(&engine), 0);

    let mut engine = gate_with("");
    let story = story(&engine);
    let playthrough = engine.start(story).unwrap();
    let scene = talk(&mut engine, playthrough, "talk", narrated("Maren nods."));
    assert!(matches!(
        engine.revise_line(playthrough, scene, MAREN, Revise::Keep, Consent::Owner),
        Err(Error::Unsupported(_))
    ));
}

/// A game the player narrates keeps the engine's words, and so has no
/// person's answer for the owner to make theirs.
#[test]
fn a_game_the_player_narrates_has_no_line_to_revise() {
    let mut engine = gate_with(MIGRATION);
    let story = story(&engine);
    let playthrough = engine.start_in(story, Mode::PlayerNarrates).unwrap();
    let mut replay = Replay::new(Vec::new());
    let scene = engine
        .act(playthrough, "act", false, &mut replay, &mut |_| {})
        .unwrap()
        .turned
        .scene
        .unwrap();
    assert_eq!(
        engine.revise_line(playthrough, scene, MAREN, Revise::Keep, Consent::Owner),
        Err(Error::NoDraft { playthrough, scene })
    );
}
