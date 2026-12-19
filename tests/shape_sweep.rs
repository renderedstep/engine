//! Free, real-turn-loop sweep. No live/replay model is constructed.
use renderedstep_engine::{
    boxes::Spot,
    engine::Engine,
    parity::open_world,
    playthrough::Game,
    records::{id, int, string},
    region::Region,
    spot,
};
use serde_json::{json, Value};

fn world() -> String {
    format!(
        "{}{}",
        include_str!("../parity/worlds/a-turn-at-the-gate.sql"),
        include_str!("fixtures/rectilinear.sql")
    )
}
fn opened() -> (Engine, i64) {
    let mut engine = open_world(&world()).unwrap();
    let game = engine.start(1_000_000_001).unwrap();
    (engine, game)
}
fn geometry(engine: &Engine) -> Vec<Value> {
    engine
        .store()
        .load()
        .unwrap()
        .table("locations")
        .iter()
        .map(|r| {
            json!([
                r.get("id"),
                r.get("parent_location_id"),
                r.get("x"),
                r.get("y"),
                r.get("z"),
                r.get("width"),
                r.get("depth"),
                r.get("floor_shape")
            ])
        })
        .collect()
}
fn assert_floor(engine: &Engine, game: i64, before: &[Value]) {
    assert_eq!(geometry(engine), before);
    let records = engine.store().load().unwrap();
    for table in ["items", "characters"] {
        for row in records.table(table) {
            if table == "items" && int(row, "character_id").is_some() {
                continue;
            }
            if let Some(room) =
                int(row, "location_id").and_then(|room| records.find("locations", room))
            {
                if let Some(region) = Region::of(room).unwrap() {
                    if let Some((x, y)) = int(row, "x").zip(int(row, "y")) {
                        assert!(
                            region.contains(Spot { x, y }),
                            "{table} {} at {x},{y}",
                            id(row)
                        );
                    }
                }
            }
        }
    }
    let state = Game::new(&records, game);
    let here = state.current_location().unwrap();
    let region = Region::of(here).unwrap().unwrap();
    let cast = state.cast_in(Some(here));
    assert!(
        cast.iter().any(|r| string(r, "fullname") == "Maren"),
        "companion follows to {}",
        string(here, "name")
    );
    for person in cast {
        let at = spot::on_floor(
            state.story_id(),
            here,
            spot::Record::Character(id(person)),
            Some(spot::Game {
                playthrough_id: game,
                story_now: 0,
            }),
        )
        .unwrap();
        assert!(region.contains(at));
    }
    assert!(engine
        .floor_shape_findings(state.story_id())
        .unwrap()
        .is_empty());
}
fn play(engine: &mut Engine, game: i64, line: &str, before: &[Value]) {
    let outcome = engine
        .play(game, line, &mut |_| panic!("no model output"))
        .unwrap();
    assert!(
        outcome.report.refusal.is_none(),
        "{line}: {:?}",
        outcome.report
    );
    assert!(
        outcome.report.change.is_some(),
        "{line} must actually move something: {:?}",
        outcome.report
    );
    assert_floor(engine, game, before);
}

#[test]
fn walk_every_exit_and_storey_carry_drop_pick_up_throw_and_move_the_party_without_reshaping() {
    let (mut engine, game) = opened();
    let before = geometry(&engine);
    assert_floor(&engine, game, &before);
    play(&mut engine, game, "take the red coin", &before);
    // Every directed doorway and both directions of the stair, repeatedly.
    for _ in 0..4 {
        for destination in [
            "The Back Room",
            "The Crooked Hall",
            "The Upper Hall",
            "The Crooked Hall",
        ] {
            play(&mut engine, game, "drop the red coin", &before);
            play(&mut engine, game, "take the red coin", &before);
            play(
                &mut engine,
                game,
                &format!("throw the red coin at {destination}"),
                &before,
            );
            let records = engine.store().load().unwrap();
            let state = Game::new(&records, game);
            let coin = records
                .first("items", |r| {
                    int(r, "playthrough_id") == Some(game) && string(r, "name") == "red coin"
                })
                .unwrap();
            let fell_short =
                int(coin, "location_id") == Some(id(state.current_location().unwrap()));
            if fell_short {
                play(&mut engine, game, "take the red coin", &before);
            }
            play(&mut engine, game, &format!("go to {destination}"), &before);
            if !fell_short {
                play(&mut engine, game, "take the red coin", &before);
            }
        }
    }
    assert!(engine
        .lay_out_rooms(1_000_000_001, true)
        .unwrap()
        .is_empty());
    assert_eq!(geometry(&engine), before);
}

#[test]
fn schema_capability_round_trip_and_malformed_shape_refusal_are_explicit() {
    let (engine, _) = opened();
    assert!(engine.store().has_column("locations", "floor_shape"));
    let records = engine.store().load().unwrap();
    let room = records.find("locations", 1_000_000_001).unwrap();
    assert!(room["floor_shape"].is_object());
    assert_eq!(Region::of(room).unwrap().unwrap().area(), 44);
    engine
        .store()
        .connection()
        .execute(
            "UPDATE locations SET floor_shape=?1 WHERE id=1000000001",
            ["{\"version\":99}"],
        )
        .unwrap();
    assert!(engine.store().load().is_err());
    assert!(engine
        .floor_shape_findings(1_000_000_001)
        .unwrap()
        .iter()
        .any(|f| f.code == "invalid_floor_shape" && f.remedy == "manual"));
    let legacy = open_world(include_str!("../parity/worlds/a-turn-at-the-gate.sql")).unwrap();
    assert!(!legacy.store().has_column("locations", "floor_shape"));
    assert!(legacy.store().load().is_ok());
}

#[test]
fn a_short_throw_whose_straight_landing_is_in_the_recess_still_lands_on_floor() {
    for shaped in [false, true] {
        let clear = if shaped {
            ""
        } else {
            "UPDATE locations SET floor_shape=NULL;"
        };
        let sql=format!("{}{clear} UPDATE universes SET gravity='heavy'; UPDATE characters SET x=0,y=7 WHERE fullname='Cal'; UPDATE characters SET x=7,y=0 WHERE fullname='Maren';",world());
        let mut engine = open_world(&sql).unwrap();
        let game = engine.start(1_000_000_001).unwrap();
        let before = geometry(&engine);
        play(&mut engine, game, "take the red coin", &before);
        let outcome = engine
            .play(game, "throw the red coin at Maren", &mut |_| {})
            .unwrap();
        assert!(outcome
            .report
            .change
            .as_deref()
            .unwrap()
            .starts_with("it fell short"));
        let reach = outcome.report.reach.unwrap();
        assert_eq!((reach.range, reach.distance), (9, Some(14)));
        assert_floor(&engine, game, &before);
        let records = engine.store().load().unwrap();
        let coin = records
            .first("items", |r| {
                int(r, "playthrough_id") == Some(game) && string(r, "name") == "red coin"
            })
            .unwrap();
        assert_eq!(
            (int(coin, "x"), int(coin, "y")),
            (Some(4), Some(if shaped { 2 } else { 3 }))
        );
    }
}

#[test]
fn a_failed_lift_keeps_the_coin_carried_on_both_geometry_branches() {
    for shaped in [false, true] {
        let clear = if shaped {
            ""
        } else {
            "UPDATE locations SET floor_shape=NULL;"
        };
        let mut engine = open_world(&format!(
            "{}{clear} UPDATE characters SET strength=10 WHERE fullname='Cal';",
            world()
        ))
        .unwrap();
        let game = engine.start(1_000_000_001).unwrap();
        engine.play(game, "take the red coin", &mut |_| {}).unwrap();
        let before = engine.store().load().unwrap().table("items").to_vec();
        let outcome = engine
            .play(game, "throw the red coin at Maren", &mut |_| {})
            .unwrap();
        assert!(outcome.report.refusal.is_none());
        assert!(outcome.report.change.is_none());
        assert!(outcome
            .report
            .note
            .iter()
            .any(|n| n.contains("the lift failed")));
        assert_eq!(engine.store().load().unwrap().table("items"), before);
    }
}
