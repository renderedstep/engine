use renderedstep_engine::perception::state::{self, Kind, Observation, Position, State};
use renderedstep_engine::perception::view::{Knowledge, View};
use renderedstep_engine::perception::{Heading, Stance};
use renderedstep_engine::playthrough::Game;
use renderedstep_engine::records::Records;
use serde_json::json;

fn fixture() -> Records {
    Records::from_json(&json!({
        "stories":[{"id":1,"perception_profile":"walls_v1","starting_stance":{"room":1,"x":7,"y":1,"heading":"west"}}],
        "playthroughs":[{"id":1,"story_id":1,"character_id":1,"current_location_id":1}],
        "locations":[
            {"id":1,"story_id":1,"name":"The Crooked Hall","parent_location_id":3,"x":0,"y":0,"z":0,"width":8,"depth":8,"floor_shape":{"version":1,"type":"orthogonal_polygon","vertices":[[0,0],[8,0],[8,3],[4,3],[4,8],[0,8]]}},
            {"id":2,"story_id":1,"name":"The Back Room","parent_location_id":3,"x":4,"y":3,"z":0,"width":4,"depth":5},
            {"id":3,"story_id":1,"name":"The Old House"}],
        "location_connections":[{"id":1,"location_id":1,"connected_location_id":2},{"id":2,"location_id":2,"connected_location_id":1}],
        "characters":[
            {"id":1,"story_id":1,"fullname":"Player","is_protagonist":true,"location_id":1},
            {"id":2,"story_id":1,"fullname":"Maren","location_id":1,"x":6,"y":1},
            {"id":3,"story_id":1,"fullname":"Rowe","location_id":1,"x":1,"y":5}],
        "items":[
            {"id":1,"playthrough_id":1,"name":"brass lamp","location_id":1,"x":5,"y":1,"disposition":"intact"},
            {"id":2,"playthrough_id":1,"name":"green bag","location_id":1,"x":2,"y":5,"disposition":"intact"}]
    }))
}
fn initial(r: &Records) -> State {
    State::for_new_game(r, r.find("stories", 1).unwrap(), Some(1))
        .unwrap()
        .unwrap()
}
fn view(r: &Records, s: &State) -> View {
    View::compute(&Game::new(r, 1), s, r.find("locations", 1).unwrap())
}

#[test]
fn no_legacy_backfill_and_new_game_is_an_explicit_copy() {
    let mut r = fixture();
    assert_eq!(State::read(r.find("playthroughs", 1).unwrap()), Ok(None));
    let s = initial(&r);
    assert_eq!(s.player.unwrap().heading, Heading::West);
    r.set(
        "stories",
        1,
        "starting_stance",
        json!({"room":1,"x":1,"y":6,"heading":"north"}),
    );
    assert_eq!(s.player.unwrap().x, 7);
    r.set("stories", 1, "perception_profile", json!(null));
    assert_eq!(
        State::for_new_game(&r, r.find("stories", 1).unwrap(), Some(1)),
        Ok(None)
    );
    r.set("playthroughs", 1, "perception_profile", json!("walls_v1"));
    assert!(State::read(r.find("playthroughs", 1).unwrap()).is_err());
    r.set(
        "playthroughs",
        1,
        "perception_state",
        serde_json::to_value(&s).unwrap(),
    );
    assert_eq!(
        State::read(r.find("playthroughs", 1).unwrap()).unwrap(),
        Some(s)
    );
}

#[test]
fn first_view_hides_unseen_names_and_does_not_mutate_memory() {
    let r = fixture();
    let s = initial(&r);
    let v = view(&r, &s);
    assert_eq!(v.narrator_words(),"You are in The Crooked Hall, an L-shaped room.\nYou can see Maren ahead of you.\nThe brass lamp is ahead of you, within view.");
    assert!(s.observations.is_empty());
    assert!(v
        .audit
        .iter()
        .any(|a| a.kind == Kind::Door && a.knowledge == Knowledge::NeverSeen));
    assert_eq!(Game::new(&r, 1).exits().len(), 1);
}

#[test]
fn observations_survive_hidden_departure_without_reading_live_names_or_state() {
    let mut r = fixture();
    let mut s = initial(&r);
    view(&r, &s).remember(&mut s);
    s.player = Some(Stance {
        room: 1,
        x: 1,
        y: 6,
        heading: Heading::North,
    });
    let before = view(&r, &s).narrator_words();
    r.set("characters", 2, "fullname", json!("SECRET NEW NAME"));
    r.set("characters", 2, "appearance", json!("SECRET INJURY"));
    r.set("characters", 2, "location_id", json!(2));
    r.set("items", 1, "name", json!("SECRET ITEM NAME"));
    r.set("items", 1, "location_id", json!(2));
    let after = view(&r, &s).narrator_words();
    assert_eq!(before, after);
    assert!(!after.contains("SECRET"));
    assert!(after.contains("Maren is known from an earlier observation"));
}

#[test]
fn state_roundtrip_keeps_route_turn_and_event_receipts() {
    let r = fixture();
    let mut s = initial(&r);
    let floor = state::indoor_floor(&r, r.find("locations", 1).unwrap()).unwrap();
    let moved = s
        .walk(1, &floor, renderedstep_engine::boxes::Spot { x: 1, y: 6 })
        .unwrap();
    assert!(moved.route.len() > 2);
    s.turn(1).unwrap();
    view(&r, &s).remember(&mut s);
    s.record_event("playthrough_volitions", 9, false);
    s.record_event("playthrough_volitions", 9, true);
    assert!(!s.witnessed("playthrough_volitions", 9));
    let copy: State = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!(copy, s);
    let mut fork = copy.clone();
    fork.turn(2).unwrap();
    assert_ne!(fork.player, s.player);
    assert_eq!(fork.observations, s.observations);
}

#[test]
fn entry_moves_people_and_unknown_moves_do_not_reuse_world_cells() {
    let r = fixture();
    let mut s = initial(&r);
    let entry = s.enter(&r, Some(2), 1);
    assert_eq!(
        entry.after,
        Some(Stance {
            room: 1,
            x: 3,
            y: 5,
            heading: Heading::West
        })
    );
    s.move_person(2, &r, Some(2), 1);
    assert_eq!(
        s.people[&2],
        Some(Position {
            room: 1,
            x: 3,
            y: 5
        })
    );
    s.move_person(2, &r, None, 1);
    assert_eq!(s.people[&2], None);
    assert!(!view(&r, &s).sees(Kind::Person, 2));
}

#[test]
fn unknown_facing_and_unplaced_targets_do_not_become_visible() {
    let r = fixture();
    let mut s = initial(&r);
    s.player = None;
    let v = view(&r, &s);
    assert!(v.visible.is_empty());
    assert!(v
        .narrator_words()
        .contains("position and facing in this room are not recorded"));
    assert!(!v.narrator_words().contains("Maren"));
    assert!(!v.narrator_words().contains("No one else"));
    s.remember(Observation {
        kind: Kind::Person,
        id: 2,
        name: "Maren".into(),
        room: 1,
        position: None,
        portal: None,
    });
    assert!(view(&r, &s)
        .narrator_words()
        .contains("Maren is known from an earlier observation"));
}

#[test]
fn attachments_inherit_parent_position_and_cycles_are_unknown() {
    let mut r = fixture();
    let s = initial(&r);
    r.push("items",json!({"id":3,"playthrough_id":1,"location_id":1,"name":"handle","tier":"part","disposition":"intact","within_id":1,"how":"on"}).as_object().unwrap().clone());
    assert!(view(&r, &s).sees(Kind::Item, 3));
    r.set("items", 1, "within_id", json!(3));
    assert!(!view(&r, &s).sees(Kind::Item, 3));
}

#[test]
fn approved_view_word_snapshots_each_arm_turn_rectangle_and_fallback() {
    let mut r = fixture();
    let mut s = initial(&r);
    let a = s.player;
    view(&r, &s).remember(&mut s);
    let b = Some(Stance {
        room: 1,
        x: 1,
        y: 6,
        heading: Heading::North,
    });
    s.player = b;
    view(&r, &s).remember(&mut s);
    s.player = a;
    assert_eq!(view(&r,&s).narrator_words(), "You are in The Crooked Hall, an L-shaped room.\nThe known door to The Back Room is ahead and to your left, out of view.\nYou can see Maren ahead of you.\nThe brass lamp is ahead of you, within view.\nRowe is known from an earlier observation, but is not in view. Do not infer their current whereabouts or condition.\nThe green bag is known from an earlier observation, but is not in view. Do not infer its current whereabouts or state.");
    s.player = b;
    assert_eq!(view(&r,&s).narrator_words(), "You are in The Crooked Hall, an L-shaped room.\nThe door to The Back Room is ahead and to your right, within view.\nYou can see Rowe ahead of you.\nThe green bag is ahead and to your right, within view.\nMaren is known from an earlier observation, but is not in view. Do not infer their current whereabouts or condition.\nThe brass lamp is known from an earlier observation, but is not in view. Do not infer its current whereabouts or state.");
    s.turn(2).unwrap();
    assert_eq!(view(&r,&s).narrator_words(), "You are in The Crooked Hall, an L-shaped room.\nThe known door to The Back Room is behind you and to your left, out of view.\nNo one else is in view.\nNo floor things are in view.\nMaren is known from an earlier observation, but is not in view. Do not infer their current whereabouts or condition.\nRowe is known from an earlier observation, but is not in view. Do not infer their current whereabouts or condition.\nThe brass lamp is known from an earlier observation, but is not in view. Do not infer its current whereabouts or state.\nThe green bag is known from an earlier observation, but is not in view. Do not infer its current whereabouts or state.");
    r.set("locations", 1, "floor_shape", json!(null));
    r.set("locations", 1, "name", json!("The Plain Hall"));
    r.set("locations", 2, "x", json!(8));
    s.player = b;
    assert_eq!(view(&r,&s).narrator_words(), "You are in The Plain Hall, a rectangular room.\nThe door to The Back Room is ahead and to your right, within view.\nYou can see Maren ahead and to your right.\nYou can see Rowe ahead of you.\nThe brass lamp is ahead and to your right, within view.\nThe green bag is ahead and to your right, within view.");
    s.player = None;
    s.observations.clear();
    assert_eq!(view(&r,&s).narrator_words(), "You are in The Plain Hall, a rectangular room.\nThe player's position and facing in this room are not recorded. Do not assign left, right, ahead or behind, or claim that a person or thing is in view.");
    r.set("locations", 1, "width", json!(null));
    assert_eq!(view(&r,&s).narrator_words(), "You are in The Plain Hall.\nA wall-based view is not available here. Do not claim that a person or thing is in view.");
}

#[test]
fn hidden_portal_rearrangement_uses_observed_geometry_not_live_bearing() {
    let mut r = fixture();
    let mut s = initial(&r);
    let a = s.player;
    s.player = Some(Stance {
        room: 1,
        x: 1,
        y: 6,
        heading: Heading::North,
    });
    view(&r, &s).remember(&mut s);
    s.player = a;
    let before = view(&r, &s).narrator_words();
    r.set("location_connections", 1, "connected_location_id", json!(3));
    assert_eq!(before, view(&r, &s).narrator_words());
}

#[test]
fn map_portals_share_exact_view_opening_and_entry_for_both_sides() {
    let r = fixture();
    let near = renderedstep_engine::perception::portals(&r, r.find("locations", 1).unwrap());
    let far = renderedstep_engine::perception::portals(&r, r.find("locations", 2).unwrap());
    assert_eq!(near[0].opening_local_doubled, [[8, 10], [8, 12]]);
    assert_eq!(far[0].opening_local_doubled, [[0, 4], [0, 6]]);
    assert_eq!(
        near[0].entry,
        Stance {
            room: 1,
            x: 3,
            y: 5,
            heading: Heading::West
        }
    );
    assert_eq!(
        far[0].entry,
        Stance {
            room: 2,
            x: 4,
            y: 5,
            heading: Heading::East
        }
    );
    assert_eq!(serde_json::to_value(&near).unwrap()[0]["version"], json!(1));
}

#[test]
fn held_items_inherit_the_positioned_visible_holder_without_becoming_floor_targets() {
    let mut r = fixture();
    let mut s = initial(&r);
    r.push("items",json!({"id":3,"playthrough_id":1,"character_id":2,"name":"brass key","disposition":"intact"}).as_object().unwrap().clone());
    assert!(view(&r, &s).sees(Kind::Item, 3));
    assert!(view(&r, &s)
        .narrator_words()
        .contains("Maren has the brass key now."));
    assert!(!Game::new(&r, 1)
        .items_lying_in(r.find("locations", 1))
        .iter()
        .any(|i| i["id"] == json!(3)));
    view(&r, &s).remember(&mut s);
    s.player = Some(Stance {
        room: 1,
        x: 1,
        y: 6,
        heading: Heading::North,
    });
    let before = view(&r, &s).narrator_words();
    r.set("items", 3, "name", json!("SECRET HELD ITEM"));
    assert_eq!(before, view(&r, &s).narrator_words());
}

#[test]
fn searched_contents_and_visible_broken_objects_are_grounded() {
    let mut r = fixture();
    let mut s = initial(&r);
    r.set("items", 1, "holds", json!("closed"));
    r.push("items",json!({"id":3,"playthrough_id":1,"location_id":1,"name":"note","disposition":"intact","within_id":1,"how":"in"}).as_object().unwrap().clone());
    assert!(!view(&r, &s).sees(Kind::Item, 3));
    r.set("items", 1, "searched_at", json!(123));
    assert!(view(&r, &s).sees(Kind::Item, 3));
    r.set("items", 1, "disposition", json!("broken"));
    assert!(view(&r, &s)
        .narrator_words()
        .contains("The brass lamp lies broken."));
    view(&r, &s).remember(&mut s);
    r.set("items", 1, "location_id", json!(null));
    r.set("items", 1, "disposition", json!("intact"));
    assert!(!view(&r, &s)
        .narrator_words()
        .contains("brass lamp is known"));
}
