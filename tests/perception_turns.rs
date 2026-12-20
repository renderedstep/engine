//! Free real-turn-loop and prompt projection sweep. No live model is built.
use renderedstep_engine::{
    engine::{Engine, Error},
    model::Replay,
    moment::Moment,
    parity::open_world,
    perception::{state::State, Heading},
    playthrough::{Game, Mode},
    records::{id, int, string},
    turn::room_of,
};
const STORY: i64 = 1_000_000_001;
const HALL: i64 = 1_000_000_001;
const BACK: i64 = 1_000_000_002;
fn sql() -> String {
    format!(
        "{}{}{}",
        include_str!("../parity/worlds/a-turn-at-the-gate.sql"),
        include_str!("fixtures/rectilinear.sql"),
        include_str!("fixtures/viewpoint.sql")
    )
}
fn open() -> (Engine, i64) {
    let mut e = open_world(&sql()).unwrap();
    let g = e.start_in(STORY, Mode::PlayerNarrates).unwrap();
    (e, g)
}
fn state(e: &Engine, g: i64) -> State {
    Game::new(&e.store().load().unwrap(), g)
        .perception()
        .unwrap()
}
fn prompt(e: &Engine, g: i64) -> String {
    Moment::new(Game::new(&e.store().load().unwrap(), g)).line_context(true)
}
fn submit(e: &mut Engine, g: i64, line: &str, token: &str) {
    let mut replay = Replay::new(vec![]);
    e.submit(g, line, token, &mut replay, &mut |_| {}).unwrap();
    replay.finish().unwrap();
}
#[test]
fn new_game_view_and_hidden_exit_menu_are_separate() {
    let (e, g) = open();
    let r = e.store().load().unwrap();
    let p = prompt(&e, g);
    assert!(p.contains("You can see Maren ahead of you."));
    for hidden in [
        "Rowe",
        "green bag",
        "The Back Room",
        "bare stone hall",
        "green coat",
    ] {
        assert!(!p.contains(hidden), "leaked {hidden}: {p}");
    }
    assert!(room_of(&r, g).exits.iter().any(|x| x.place.id == BACK));
    assert!(!room_of(&r, g).lying.iter().any(|x| x.name == "green bag"));
    assert_eq!(state(&e, g).player.unwrap().heading, Heading::West);
}
#[test]
fn turn_retries_once_and_step_refuses_missing_corner() {
    let (mut e, g) = open();
    let mut replay = Replay::new(vec![]);
    let failed = e.submit_stopping(
        g,
        "/turn left",
        "turn",
        &mut replay,
        &mut |_| {},
        Some("perception_move"),
    );
    assert!(matches!(failed,Err(Error::Stopped(ref s)) if s=="perception_move"));
    let once = state(&e, g);
    assert_eq!(once.player.unwrap().heading, Heading::South);
    submit(&mut e, g, "/turn left", "turn");
    assert_eq!(once.player, state(&e, g).player);
    submit(&mut e, g, "/turn left", "turn");
    assert_eq!(once.player, state(&e, g).player);
    submit(&mut e, g, "/step ahead", "step-one");
    assert_eq!(state(&e, g).player.unwrap().y, 2);
    let before = state(&e, g);
    submit(&mut e, g, "/step ahead", "off-floor");
    assert_eq!(before.player, state(&e, g).player);
    let r = e.store().load().unwrap();
    let command = r
        .table("playthrough_commands")
        .iter()
        .find(|r| string(r, "request_token") == "off-floor")
        .unwrap();
    assert!(!command["refusal"].as_object().unwrap().is_empty());
}
#[test]
fn approach_uses_last_observed_cell_and_routes_around_corner() {
    let (mut e, g) = open();
    submit(&mut e, g, "/approach brass lamp", "near");
    assert_eq!(state(&e, g).player.unwrap().x, 5);
    // An unknown destination cannot be approached by its world name.
    let before = state(&e, g);
    submit(&mut e, g, "/approach green bag", "unknown");
    assert_eq!(before.player, state(&e, g).player);
    for (i, line) in [
        "/step ahead",
        "/step ahead",
        "/turn left",
        "/step ahead",
        "/step ahead",
        "/step ahead",
    ]
    .iter()
    .enumerate()
    {
        submit(&mut e, g, line, &format!("path-{i}"));
    }
    submit(&mut e, g, "/turn around", "view-arm");
    assert!(prompt(&e, g).contains("Rowe"));
    submit(&mut e, g, "/approach brass lamp", "return-to-memory");
    let r = e.store().load().unwrap();
    let c = r
        .table("playthrough_commands")
        .iter()
        .find(|r| string(r, "request_token") == "return-to-memory")
        .unwrap();
    let movement: serde_json::Value =
        serde_json::from_str(c["journal"]["steps"]["perception_move"].as_str().unwrap()).unwrap();
    let route = movement[0]["route"].as_array().unwrap();
    assert!(route.len() > 2);
    assert_eq!(state(&e, g).player.unwrap().x, 5);
}
#[test]
fn hidden_exit_is_usable_and_entry_is_journalled_inward() {
    let (mut e, g) = open();
    submit(&mut e, g, "/move The Back Room", "cross");
    let p = state(&e, g).player.unwrap();
    assert_eq!((p.room, p.x, p.y, p.heading), (BACK, 4, 5, Heading::East));
    let r = e.store().load().unwrap();
    let c = r
        .table("playthrough_commands")
        .iter()
        .find(|r| string(r, "request_token") == "cross")
        .unwrap();
    assert!(c["journal"]["steps"].get("perception_entry").is_some());
    submit(&mut e, g, "/move The Crooked Hall", "return");
    let p = state(&e, g).player.unwrap();
    assert_eq!((p.room, p.x, p.y, p.heading), (HALL, 3, 5, Heading::West));
}
#[test]
fn hidden_live_mutations_do_not_change_narrator_input() {
    let (e, g) = open();
    let before = prompt(&e, g);
    e.store().connection().execute_batch("UPDATE characters SET fullname='SECRET', appearance='SECRET INJURY',location_id=1000000002 WHERE fullname='Rowe'; UPDATE items SET name='SECRET ITEM' WHERE name='green bag';").unwrap();
    assert_eq!(before, prompt(&e, g));
}
#[test]
fn profile_is_frozen_per_game_and_null_profile_prompt_is_identical() {
    let mut e = open_world(&sql()).unwrap();
    e.store()
        .connection()
        .execute_batch("UPDATE stories SET perception_profile=NULL,starting_stance=NULL")
        .unwrap();
    let old = e.start(STORY).unwrap();
    let before = prompt(&e, old);
    e.store().connection().execute_batch("UPDATE stories SET perception_profile='walls_v1',starting_stance='{\"room\":1000000001,\"x\":7,\"y\":1,\"heading\":\"west\"}'").unwrap();
    let new = e.start(STORY).unwrap();
    assert_eq!(before, prompt(&e, old));
    assert_ne!(before, prompt(&e, new));
    assert!(Game::new(&e.store().load().unwrap(), old)
        .perception()
        .is_none());
    let baseline = sql().replace(
        "UPDATE stories SET perception_profile='walls_v1',",
        "UPDATE stories SET perception_profile=NULL,",
    );
    let mut b = open_world(&baseline).unwrap();
    let bg = b.start(STORY).unwrap();
    assert_eq!(before, prompt(&b, bg));
}
#[test]
fn state_copy_is_independent_and_unseen_attack_eligibility_is_unchanged() {
    let (mut e, g) = open();
    submit(&mut e, g, "/turn around", "rear");
    let before = state(&e, g);
    e.play(g, "/attack Maren", &mut |_| {}).unwrap();
    let r = e.store().load().unwrap();
    let game = Game::new(&r, g);
    assert!(!game.own("playthrough_blows").is_empty());
    let p = prompt(&e, g);
    assert!(p.contains("You attacked someone outside your view."));
    assert!(!p.contains("Maren is alive"));
    let cloned: State = serde_json::from_value(serde_json::to_value(&before).unwrap()).unwrap();
    assert_eq!(cloned, before);
    let other = e.start_in(STORY, Mode::PlayerNarrates).unwrap();
    assert_eq!(state(&e, other).player.unwrap().heading, Heading::West);
    assert_eq!(state(&e, g).player.unwrap().heading, Heading::East);
    assert!(r
        .table("playthrough_commands")
        .iter()
        .all(|c| int(c, "playthrough_id") == Some(g)));
    assert!(r.find("playthroughs", g).map(id).is_some());
}

#[test]
fn arrival_uses_the_same_view_not_saved_prose_or_hidden_cast() {
    let (e, g) = open();
    let r = e.store().load().unwrap();
    let game = Game::new(&r, g);
    let arrival = renderedstep_engine::arrival::Arrival {
        records: &r,
        location: game.current_location().unwrap(),
        previous_scene: game.current_scene(),
        game: Some(game),
        opening: false,
        reactions: &[],
        since: None,
    };
    let p = arrival.prompt();
    assert!(p.contains(
        &game
            .view_in(game.current_location().unwrap())
            .unwrap()
            .narrator_words()
    ));
    assert!(
        p.contains("One paragraph. Tell the moment of arriving from the recorded current view.")
    );
    for hidden in [
        "Rowe",
        "green bag",
        "The Back Room",
        "bare stone hall",
        "## Who Is Here",
        "ways out:",
    ] {
        assert!(!p.contains(hidden), "arrival leaked {hidden}: {p}");
    }
}

#[test]
fn database_snapshot_and_independent_copy_keep_stance_and_memories() {
    let (mut e, g) = open();
    submit(&mut e, g, "/turn right", "snapshot-turn");
    let before = state(&e, g);
    let words = prompt(&e, g);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("viewpoint-{}-{stamp}.sqlite3", std::process::id()));
    e.store()
        .connection()
        .execute("VACUUM main INTO ?1", [path.to_str().unwrap()])
        .unwrap();
    let mut fork = Engine::open(&path).unwrap();
    assert_eq!(before, state(&fork, g));
    assert_eq!(words, prompt(&fork, g));
    submit(&mut fork, g, "/turn left", "fork-turn");
    assert_ne!(state(&fork, g).player, state(&e, g).player);
    assert_eq!(before, state(&e, g));
    drop(fork);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn missing_stance_is_reported_without_backfill_or_repair() {
    let (e, g) = open();
    assert!(e.perception_findings(STORY).unwrap().is_empty());
    let mut s = state(&e, g);
    s.player = None;
    let json = serde_json::to_string(&s).unwrap();
    e.store()
        .connection()
        .execute(
            "UPDATE playthroughs SET perception_state=?1 WHERE id=?2",
            rusqlite::params![json, g],
        )
        .unwrap();
    assert!(e
        .perception_findings(STORY)
        .unwrap()
        .iter()
        .any(|f| f.code == "unknown_player_stance"));
    assert_eq!(s, state(&e, g));
}

#[test]
fn look_around_records_a_half_turn_while_plain_look_preserves_heading() {
    let (mut e, g) = open();
    submit(&mut e, g, "/look around", "survey");
    assert_eq!(state(&e, g).player.unwrap().heading, Heading::East);
    let records = e.store().load().unwrap();
    let scene = Game::new(&records, g).current_scene().unwrap();
    assert!(string(scene, "description").contains("You turn around."));
    assert!(string(scene, "description").contains("No one else is in view."));
    submit(&mut e, g, "/look", "forward-look");
    assert_eq!(state(&e, g).player.unwrap().heading, Heading::East);
    submit(&mut e, g, "/look around", "survey");
    assert_eq!(state(&e, g).player.unwrap().heading, Heading::East);
}

#[test]
fn paired_narrator_requests_are_built_without_any_model_calls() {
    let mut cases = Vec::new();
    for (name, x, y, heading, rectangle) in [
        ("l_a", 7, 1, "west", false),
        ("l_b", 1, 6, "north", false),
        ("rectangle", 1, 6, "north", true),
    ] {
        for enabled in [false, true] {
            let mut e = open_world(&sql()).unwrap();
            e.store()
                .connection()
                .execute(
                    "UPDATE stories SET perception_profile=?1,starting_stance=?2",
                    rusqlite::params![
                        enabled.then_some("walls_v1"),
                        serde_json::json!({"room":HALL,"x":x,"y":y,"heading":heading}).to_string()
                    ],
                )
                .unwrap();
            e.store()
                .connection()
                .execute_batch("UPDATE locations SET width=12 WHERE id=1000000004")
                .unwrap();
            if rectangle {
                e.store().connection().execute_batch("UPDATE locations SET floor_shape=NULL,name='The Plain Hall' WHERE id=1000000001; UPDATE locations SET x=8 WHERE id=1000000002").unwrap();
            }
            let g = e.start(STORY).unwrap();
            if enabled {
                let r = e.store().load().unwrap();
                let game = Game::new(&r, g);
                let mut s = game.perception().unwrap();
                let original = s.player;
                // Explicit fixture knowledge, corresponding to prior observations
                // from both arms; never production backfill or inferred prose.
                for (x, y, heading) in [(7, 1, Heading::West), (1, 6, Heading::North)] {
                    s.player = Some(renderedstep_engine::perception::Stance {
                        room: HALL,
                        x,
                        y,
                        heading,
                    });
                    renderedstep_engine::perception::view::View::compute(
                        &game,
                        &s,
                        game.current_location().unwrap(),
                    )
                    .remember(&mut s);
                }
                s.player = original;
                e.store()
                    .connection()
                    .execute(
                        "UPDATE playthroughs SET perception_state=?1 WHERE id=?2",
                        rusqlite::params![serde_json::to_string(&s).unwrap(), g],
                    )
                    .unwrap();
            }
            let r = e.store().load().unwrap();
            let call = renderedstep_engine::narration::call(
                Game::new(&r, g),
                "look",
                None,
                Some(renderedstep_engine::narration::LOOK),
                None,
            );
            let input_bytes = call.user.len() + call.system.as_ref().map_or(0, String::len);
            assert!(input_bytes < 10_000);
            cases.push(serde_json::json!({"case":name,"enabled":enabled,"input_bytes":input_bytes,"request":call.to_request()}));
        }
    }
    assert_eq!(
        cases[0]["request"], cases[2]["request"],
        "legacy L prompt is independent of stance"
    );
    assert_ne!(cases[1]["request"], cases[3]["request"]);
    if std::env::var_os("VIEWPOINT_PRINT_REQUESTS").is_some() {
        println!(
            "VIEWPOINT_REQUESTS {}",
            serde_json::to_string(&cases).unwrap()
        );
    }
}

#[test]
fn visual_receipts_do_not_become_observed_after_a_later_turn() {
    let (mut e, g) = open();
    submit(&mut e, g, "/turn around", "away");
    e.play(g, "/attack Maren", &mut |_| {}).unwrap();
    let before = state(&e, g);
    let event=before.events.iter().find(|event|event.fact.as_deref()==Some("You attacked someone outside your view. Their condition is not a visual observation.")).unwrap().clone();
    assert!(!event.observed);
    submit(&mut e, g, "/turn around", "back");
    assert_eq!(
        state(&e, g)
            .events
            .iter()
            .find(|e| e.table == event.table && e.id == event.id),
        Some(&event)
    );
}
