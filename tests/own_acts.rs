//! Putting a thing on, taking it off, picking it up and putting it down are
//! told in the game's own line, whether they worked or not. The narrator
//! never tells the act: on a turn where somebody else did something the
//! game recorded, it is asked to tell only that, and what it writes follows
//! the line in the scene. On a turn where nobody did, nobody is asked.

use renderedstep_engine::engine::{Engine, Submitted};
use renderedstep_engine::model::{Replay, Reply};
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use renderedstep_engine::playthrough::Mode;
use serde_json::{json, Value};
use std::path::Path;

/// Abel Moss's act, recorded by the game and told by no scene yet.
const ASKED: &str = "Abel Moss spoke up unasked and asked Wren Calloway for the wool scarf. \
                     Nothing changed hands.";

/// What the narrator is sent once it is asked for a reaction.
const ACT: &str = "The game has already told the player's act, in its own words: ";

/// The Cloakroom at the Ferry, a told game started in it: Wren wears an
/// oilskin coat and carries a linen shirt and a wool scarf, with a flat cap
/// and a hand-bell lying by the door, and Abel Moss, who never speaks up of
/// his own accord, beside her.
fn ferry() -> (Engine, i64) {
    let sql = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/the-cloakroom-at-the-ferry.sql"),
    )
    .expect("the world fixture");
    let mut engine = open_world(&sql).unwrap();
    let story = engine
        .story_titled(&format!("The Cloakroom at the Ferry{TITLE_SUFFIX}"))
        .unwrap();
    let playthrough = engine.start_in(story, Mode::Narrated).unwrap();
    (engine, playthrough)
}

/// Abel Moss's request, written as the volition step writes an applied
/// act, waiting for a paragraph to tell it.
fn abel_asks(engine: &Engine, playthrough: i64) {
    engine
        .store()
        .connection()
        .execute(
            "INSERT INTO playthrough_volitions (playthrough_id, character_id, location_id,
               chosen, status, fact, serves, round, decided_by, created_at, updated_at)
             SELECT ?1, id, location_id, 'speak:ask:1000000006', 'applied', ?2, 'none', 1,
               'die', datetime('now'), datetime('now')
             FROM characters WHERE fullname = 'Abel Moss'",
            rusqlite::params![playthrough, ASKED],
        )
        .unwrap();
}

/// Whether Abel's request is still waiting to be told.
fn untold(engine: &Engine) -> bool {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT scene_id IS NULL FROM playthrough_volitions WHERE fact = ?1",
            [ASKED],
            |row| row.get(0),
        )
        .unwrap()
}

/// What a turn left: the submission, what streamed, and every request a
/// model was sent.
struct Played {
    submitted: Submitted,
    streamed: String,
    sent: Vec<Value>,
}

impl Played {
    /// The scene's words, whether they are the engine's fallback, and its
    /// fact.
    fn scene(&self, engine: &Engine) -> (String, bool, Option<String>) {
        let scene = self.submitted.turned.scene.expect("the turn's scene");
        engine
            .store()
            .connection()
            .query_row(
                "SELECT description, engine_fallback, engine_fact FROM scenes WHERE id = ?1",
                [scene],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    }
}

fn play(engine: &mut Engine, playthrough: i64, line: &str, replies: &[Value]) -> Played {
    let mut replay = Replay::new(
        replies
            .iter()
            .map(|reply| Reply::from_value(reply).unwrap())
            .collect(),
    );
    let mut streamed = String::new();
    let submitted = engine
        .submit(playthrough, line, line, &mut replay, &mut |chunk| {
            streamed.push_str(chunk)
        })
        .unwrap();
    replay.finish().unwrap();
    Played {
        submitted,
        streamed,
        sent: replay.sent().to_vec(),
    }
}

/// Each act, its line, and the game's own words for it.
const ACTS: [(&str, &str); 4] = [
    ("/wear scarf", "You put on the wool scarf."),
    (
        "/remove oilskin coat",
        "You take off the oilskin coat. It stays in your hands.",
    ),
    ("/take flat cap", "You pick up the flat cap."),
    (
        "/drop linen shirt",
        "You put down the linen shirt in The Cloakroom.",
    ),
];

#[test]
fn with_nobody_reacting_each_act_is_the_games_line_and_no_model_is_asked() {
    for (line, words) in ACTS {
        let (mut engine, playthrough) = ferry();
        let played = play(&mut engine, playthrough, line, &[]);
        assert!(played.sent.is_empty(), "{line}: {:?}", played.sent);
        assert_eq!(played.submitted.turned.refusal, None, "{line}");
        let (description, fallback, _) = played.scene(&engine);
        assert_eq!(description, words, "{line}");
        assert!(!fallback, "{line}: nothing failed");
        assert!(!played.submitted.turned.setup, "{line}");
    }
}

#[test]
fn with_somebody_reacting_the_narrator_tells_only_the_reaction_after_the_games_line() {
    for (line, words) in ACTS {
        let (mut engine, playthrough) = ferry();
        abel_asks(&engine, playthrough);
        let reaction = "Abel holds out a hand for the scarf.";
        let played = play(
            &mut engine,
            playthrough,
            line,
            &[json!({
                "purpose": "narration",
                "content": reaction,
                "prompt_includes": [
                    format!("{ACT}{words}\n"),
                    format!("Tell only what else happened, as the game recorded it, and add nothing: {ASKED}\n"),
                    format!("Also on this turn, recorded by the game, and to be told: {ASKED}"),
                    // Each of the four marks the thing it moved as moved now.
                    "just now, on this turn)".to_string(),
                ],
                "prompt_excludes": [
                    "The player types",
                    "Narrate what happens",
                    "What happens on this turn",
                ],
            })],
        );
        assert_eq!(played.sent.len(), 1, "{line}: one call, for the reaction");
        assert_eq!(
            played.sent[0]["system"].as_str(),
            Some(renderedstep_engine::data::narrator_instructions()),
            "{line}: the narrator's own instructions, unchanged"
        );
        let (description, fallback, _) = played.scene(&engine);
        assert_eq!(description, format!("{words}\n\n{reaction}"), "{line}");
        assert!(!fallback, "{line}");
        assert_eq!(
            played.streamed, description,
            "{line}: what streamed is kept"
        );
        assert!(!untold(&engine), "{line}: the scene told Abel's request");
    }
}

#[test]
fn a_taken_or_dropped_thing_is_still_marked_in_the_moment_the_reaction_is_told_in() {
    for (line, mark) in [
        (
            "/take flat cap",
            "flat cap (picked up just now, on this turn)",
        ),
        (
            "/drop linen shirt",
            "linen shirt (put down just now, on this turn)",
        ),
    ] {
        let (mut engine, playthrough) = ferry();
        abel_asks(&engine, playthrough);
        play(
            &mut engine,
            playthrough,
            line,
            &[json!({
                "purpose": "narration",
                "content": "Abel watches.",
                "prompt_includes": [mark],
            })],
        );
    }
}

#[test]
fn a_refused_act_is_the_games_line_and_no_model_is_asked_even_with_a_reaction_waiting() {
    for (line, words) in [
        (
            "/wear hand-bell",
            "The hand-bell is not something you can wear.",
        ),
        (
            "/wear oilskin coat",
            "You are already wearing the oilskin coat.",
        ),
        ("/remove scarf", "You are not wearing the wool scarf."),
        (
            "/drop oilskin coat",
            "You are wearing the oilskin coat. Take it off first.",
        ),
    ] {
        let (mut engine, playthrough) = ferry();
        abel_asks(&engine, playthrough);
        let played = play(&mut engine, playthrough, line, &[]);
        assert!(played.sent.is_empty(), "{line}: {:?}", played.sent);
        let refusal = played.submitted.turned.refusal.expect("refused");
        assert_eq!(refusal.fact, words, "{line}");
        assert!(played.submitted.turned.scene.is_none(), "{line}");
        assert!(untold(&engine), "{line}: Abel's request waits to be told");
    }
}

#[test]
fn a_narrator_that_fails_leaves_the_games_line_alone_and_the_reaction_waiting() {
    for (line, words) in ACTS {
        let (mut engine, playthrough) = ferry();
        abel_asks(&engine, playthrough);
        let played = play(
            &mut engine,
            playthrough,
            line,
            &[json!({ "purpose": "narration", "unavailable": true })],
        );
        let (description, fallback, _) = played.scene(&engine);
        assert_eq!(description, words, "{line}");
        assert!(fallback, "{line}: the reaction fell back");
        assert!(played.streamed.is_empty(), "{line}");
        assert!(
            untold(&engine),
            "{line}: Abel's request waits for the next paragraph"
        );
    }

    // A blank answer is no answer.
    let (mut engine, playthrough) = ferry();
    abel_asks(&engine, playthrough);
    let played = play(
        &mut engine,
        playthrough,
        "/wear scarf",
        &[json!({ "purpose": "narration", "content": "  " })],
    );
    assert_eq!(
        played.scene(&engine),
        ("You put on the wool scarf.".to_string(), true, None)
    );
    assert!(untold(&engine));
}

#[test]
fn a_resumed_turn_keeps_the_reaction_it_was_told_and_asks_nobody_again() {
    let (mut engine, playthrough) = ferry();
    abel_asks(&engine, playthrough);
    let first = play(
        &mut engine,
        playthrough,
        "/wear scarf",
        &[json!({ "purpose": "narration", "content": "Abel frowns." })],
    );
    let again = play(&mut engine, playthrough, "/wear scarf", &[]);
    assert!(again.sent.is_empty());
    assert_eq!(again.submitted.turned.scene, first.submitted.turned.scene);
    assert_eq!(
        again.scene(&engine).0,
        "You put on the wool scarf.\n\nAbel frowns."
    );
}
