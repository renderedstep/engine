//! Layout through the real realization path with canned replies only.
use renderedstep_engine::{
    engine::Engine,
    model::{Replay, Reply},
    parity::open_world,
    records::{id, int, string},
    region::{shaped, Region},
};
use serde_json::{json, Value};

fn started(columns: bool, enabled: bool) -> (Engine, i64) {
    let columns = if columns {
        "ALTER TABLE locations ADD COLUMN floor_shape json; ALTER TABLE stories ADD COLUMN layout_profile varchar; INSERT INTO schema_migrations VALUES ('20261219000000');"
    } else if enabled {
        // A staged migration may expose the switch before the shape column.
        "ALTER TABLE stories ADD COLUMN layout_profile varchar; INSERT INTO schema_migrations VALUES ('20261219000000');"
    } else {
        ""
    };
    let enabled = if enabled {
        "UPDATE stories SET layout_profile='rectilinear_v1';"
    } else {
        ""
    };
    let sql = format!(
        "{}{columns}{enabled} UPDATE locations SET width=24,depth=24 WHERE name='The Shrine';",
        include_str!("../parity/worlds/the-shrine-on-the-square.sql")
    );
    let mut engine = open_world(&sql).unwrap();
    let story = id(&engine.store().load().unwrap().table("stories")[0]);
    let game = engine.start(story).unwrap();
    (engine, game)
}

fn replies() -> Replay {
    Replay::new([
        json!({"purpose":"location","content":{
            "description":"A stone hall under a low dome.","lore":"Older than the square.","place_kind":"temple",
            "parameters":{"inside":"a few rooms","storeys_above":"ground floor only","storeys_below":"a cellar","danger":"safe","gradient":"the same throughout","hazard":"none"}
        }}),
        json!({"purpose":"location","content":{"description":"A plain stone room.","lore":"Old.","items":[],"people":[]}}),
        json!({"purpose":"arrival","content":{"description":"You arrive.","summary":"Arrived."}}),
    ].iter().map(|v|Reply::from_value(v).unwrap()).collect())
}

fn geometry(engine: &Engine) -> Vec<Value> {
    engine.store().load().unwrap().table("locations").iter().map(|r| json!({
        "id":id(r),"parent":int(r,"parent_location_id"),"x":int(r,"x"),"y":int(r,"y"),"z":int(r,"z"),
        "width":int(r,"width"),"depth":int(r,"depth"),"shape":r.get("floor_shape")
    })).collect()
}

#[test]
fn migrated_null_profile_preserves_the_exact_requests_layout_and_connections() {
    let mut runs = Vec::new();
    for (migrated, enabled) in [(false, false), (true, false), (false, true)] {
        let (mut engine, game) = started(migrated, enabled);
        let mut replay = replies();
        engine
            .submit(game, "/move The Shrine", "enter", &mut replay, &mut |_| {})
            .unwrap();
        replay.finish().unwrap();
        let records = engine.store().load().unwrap();
        assert!(!records.table("locations").iter().any(shaped));
        let edges: Vec<_> = records
            .table("location_connections")
            .iter()
            .map(|e| {
                json!([
                    int(e, "location_id"),
                    int(e, "connected_location_id"),
                    string(e, "distance"),
                    string(e, "travel_method")
                ])
            })
            .collect();
        runs.push((replay.sent().to_vec(), geometry(&engine), edges));
    }
    assert_eq!(runs[0], runs[1]);
    assert_eq!(
        runs[0], runs[2],
        "no shape column means no new geometry or draws"
    );
}

#[test]
fn opt_in_shapes_are_persisted_before_placement_and_never_regenerated_on_reentry() {
    reenter(true);
}

#[test]
fn enabling_the_profile_never_backfills_existing_rectangular_rooms() {
    reenter(false);
}

fn reenter(enabled: bool) {
    let (mut engine, game) = started(true, enabled);
    let records = engine.store().load().unwrap();
    let outside = string(
        renderedstep_engine::playthrough::Game::new(&records, game)
            .current_location()
            .unwrap(),
        "name",
    )
    .to_string();
    let mut replay = replies();
    engine
        .submit(game, "/move The Shrine", "enter", &mut replay, &mut |_| {})
        .unwrap();
    replay.finish().unwrap();
    let records = engine.store().load().unwrap();
    let rooms = records.select("locations", shaped);
    assert_eq!(!rooms.is_empty(), enabled, "only opt-in generates shapes");
    for room in &rooms {
        let region = Region::of(room).unwrap().unwrap();
        assert!(region.has_clearance(3));
        for table in ["items", "characters"] {
            for row in records.select(table, |r| int(r, "location_id") == Some(id(room))) {
                if let Some((x, y)) = int(row, "x").zip(int(row, "y")) {
                    assert!(region.contains(renderedstep_engine::boxes::Spot { x, y }));
                }
            }
        }
    }
    let state = renderedstep_engine::playthrough::Game::new(&records, game);
    let story = state.story_id();
    let entry = string(state.current_location().unwrap(), "name").to_string();
    assert!(engine.floor_shape_findings(story).unwrap().is_empty());
    let before = geometry(&engine);
    engine
        .store()
        .connection()
        .execute("UPDATE stories SET layout_profile='rectilinear_v1'", [])
        .unwrap();
    engine
        .play(game, &format!("go to {outside}"), &mut |_| {})
        .unwrap();
    // No place or room-writing call on reentry, just arrival.
    let mut replay = Replay::new(vec![Reply::from_value(&json!({
        "purpose":"arrival","content":{"description":"You return.","summary":"Returned."}
    }))
    .unwrap()]);
    engine
        .submit(
            game,
            &format!("/move {entry}"),
            "return",
            &mut replay,
            &mut |_| {},
        )
        .unwrap();
    replay.finish().unwrap();
    assert_eq!(geometry(&engine), before);
}
