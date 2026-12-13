//! The world clock: the latest story time any game of the story stands at,
//! which world mechanics and scheduled events run up to. A restore to a
//! checkpoint points a game back at an earlier scene and leaves what was
//! played since as a dead branch; no game stands on it, so it is not world
//! time, and nothing comes due over it.
//!
//! A Lock in the Moving City turns its two outer doorways on the hour, and
//! its story starts five minutes before one. Each test schedules an event
//! half an hour in.

use renderedstep_engine::engine::Engine;
use renderedstep_engine::parity::{open_world, TITLE_SUFFIX};
use std::path::Path;

fn count(engine: &Engine, query: &str) -> i64 {
    engine
        .store()
        .connection()
        .query_row(query, [], |row| row.get(0))
        .unwrap()
}

fn current_scene(engine: &Engine, game: i64) -> i64 {
    engine
        .store()
        .connection()
        .query_row(
            "SELECT current_scene_id FROM playthroughs WHERE id = ?1",
            [game],
            |row| row.get(0),
        )
        .unwrap()
}

/// The moving city with an event scheduled half an hour after its start,
/// and the story's id.
fn the_moving_city() -> (Engine, i64) {
    let world = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/a-lock-in-the-moving-city.sql"),
    )
    .unwrap();
    let engine = open_world(&world).unwrap();
    let story = engine
        .story_titled(&format!("A Lock in the Moving City{TITLE_SUFFIX}"))
        .unwrap();
    engine
        .store()
        .connection()
        .execute(
            "INSERT INTO world_events (story_id, source, summary, occurred_at, scheduled_for, created_at, updated_at)
             SELECT id, 'scheduled', 'The bell rings the half hour.', datetime(start_time, '+30 minutes'),
                    datetime(start_time, '+30 minutes'), start_time, start_time
             FROM stories WHERE id = ?1",
            [story],
        )
        .unwrap();
    (engine, story)
}

/// Writes a scene `minutes` after the story's start in the room the game
/// stands in, and makes it the game's current one: the clock as a turn
/// that took that long would leave it.
fn pass_to(engine: &Engine, game: i64, minutes: i64) {
    let conn = engine.store().connection();
    conn.execute(
        "INSERT INTO scenes (story_id, location_id, previous_scene_id, description, story_timestamp, engine_fallback, is_opening, created_at, updated_at)
         SELECT s.id, p.current_location_id, p.current_scene_id, 'Time passes.', datetime(s.start_time, '+' || ?2 || ' minutes'), 0, 0, s.start_time, s.start_time
         FROM playthroughs p JOIN stories s ON s.id = p.story_id WHERE p.id = ?1",
        [game, minutes],
    )
    .unwrap();
    conn.execute(
        "UPDATE playthroughs SET current_scene_id = last_insert_rowid() WHERE id = ?1",
        [game],
    )
    .unwrap();
}

/// Points the game back at `scene`, as a restore to the checkpoint taken
/// there does, leaving every scene played after it where it is.
fn restore_to(engine: &Engine, game: i64, scene: i64) {
    engine
        .store()
        .connection()
        .execute(
            "UPDATE playthroughs SET current_scene_id = ?2 WHERE id = ?1",
            [game, scene],
        )
        .unwrap();
}

fn mechanic_runs(engine: &Engine) -> i64 {
    count(
        engine,
        "SELECT COUNT(*) FROM world_mechanics WHERE last_run_at IS NOT NULL",
    )
}

fn fired(engine: &Engine) -> i64 {
    count(
        engine,
        "SELECT COUNT(*) FROM world_events WHERE scheduled_for IS NOT NULL AND fired_at IS NOT NULL",
    )
}

/// Two hours played on a branch the game was then restored off: the hour and
/// the half hour lie only on the dead branch, so the next line runs no
/// mechanic and fires no event. Played up to them again on the game's own
/// line, both come due.
#[test]
fn a_dead_branch_later_than_every_game_does_not_move_the_world_clock() {
    let (mut engine, story) = the_moving_city();
    let game = engine.start(story).unwrap();
    let checkpoint = current_scene(&engine, game);
    pass_to(&engine, game, 120);
    restore_to(&engine, game, checkpoint);

    engine.play(game, "look", &mut |_| {}).unwrap();
    assert_eq!(
        mechanic_runs(&engine),
        0,
        "no hour has come on the game's line"
    );
    assert_eq!(
        fired(&engine),
        0,
        "the half hour has not come on the game's line"
    );
    assert_eq!(
        count(
            &engine,
            "SELECT COUNT(*) FROM world_events WHERE world_mechanic_id IS NOT NULL"
        ),
        0,
        "no doorway turned"
    );

    pass_to(&engine, game, 40);
    engine.play(game, "look", &mut |_| {}).unwrap();
    assert_eq!(
        mechanic_runs(&engine),
        1,
        "the hour came on the game's own line"
    );
    assert_eq!(fired(&engine), 1, "and the half hour with it");
    assert_eq!(
        minutes_in(
            &engine,
            "SELECT fired_at FROM world_events WHERE scheduled_for IS NOT NULL"
        ),
        40,
        "fired at the game's own time, not the dead branch's"
    );
    assert_eq!(
        minutes_in(&engine, "SELECT last_run_at FROM world_mechanics"),
        5,
        "run for the one hour the game reached, not the dead branch's two"
    );
}

/// The minutes after the story's start of the one time `query` selects.
fn minutes_in(engine: &Engine, query: &str) -> i64 {
    count(
        engine,
        &format!(
            "SELECT (CAST(strftime('%s', ({query})) AS INTEGER)
                     - CAST(strftime('%s', start_time) AS INTEGER)) / 60
             FROM stories"
        ),
    )
}

/// The world clock is the story's, not one game's: another game standing
/// two hours on brings the hour and the half hour due for a game still at
/// the start. Only a scene no game stands on is left out.
#[test]
fn the_world_clock_is_the_furthest_any_game_stands() {
    let (mut engine, story) = the_moving_city();
    let behind = engine.start(story).unwrap();
    let ahead = engine.start(story).unwrap();
    pass_to(&engine, ahead, 120);

    engine.play(behind, "look", &mut |_| {}).unwrap();
    assert_eq!(mechanic_runs(&engine), 1, "the hour came for everybody");
    assert_eq!(fired(&engine), 1, "and the half hour");
}

/// A game restored off a branch while another game of the story stands
/// further on still answers to that other game's time: the dead branch is
/// left out, the live game is not.
#[test]
fn a_dead_branch_is_left_out_and_every_live_game_kept() {
    let (mut engine, story) = the_moving_city();
    let restored = engine.start(story).unwrap();
    let other = engine.start(story).unwrap();
    let checkpoint = current_scene(&engine, restored);
    pass_to(&engine, restored, 120);
    restore_to(&engine, restored, checkpoint);
    pass_to(&engine, other, 40);

    engine.play(restored, "look", &mut |_| {}).unwrap();
    assert_eq!(mechanic_runs(&engine), 1, "the other game is past the hour");
    assert_eq!(fired(&engine), 1, "and past the half hour");
    assert_eq!(
        minutes_in(&engine, "SELECT last_run_at FROM world_mechanics"),
        5,
        "the one hour the live games reached, not the dead branch's two"
    );
    assert_eq!(
        minutes_in(
            &engine,
            "SELECT fired_at FROM world_events WHERE scheduled_for IS NOT NULL"
        ),
        40,
        "at the furthest live game's time"
    );
}
