//! Windows: a window (`data/item/kits.yml`'s `windows`) and a piece the kits
//! stand on an outside wall (`on_an_outside_wall`, the windowsill) are
//! placed on a cell against a wall of their room no sibling room shares --
//! every wall of a room standing alone -- and every other thing is placed
//! as it always was. The doctor reports a window that stands anywhere else.

use renderedstep_engine::boxes::Box;
use renderedstep_engine::footprint::{self, Rect, WINDOW_OFF_AN_OUTSIDE_WALL};
use renderedstep_engine::records::{Records, Row};
use renderedstep_engine::region::Region;
use renderedstep_engine::spot::{self, Record};
use serde_json::json;

/// The Ward Office block on its ground floor: a hall whose south wall is
/// shared with the office and whose east wall is shared with the records
/// closet, so that only its north and west walls face outside.
fn ward_block() -> Records {
    let room = |id: i64, name: &str, x: i64, y: i64, width: i64, depth: i64| {
        json!({"id": id, "story_id": 1, "name": name, "parent_location_id": 10,
               "x": x, "y": y, "z": 0, "width": width, "depth": depth})
    };
    Records::from_json(&json!({
        "stories": [{"id": 1}],
        "locations": [
            {"id": 10, "story_id": 1, "name": "Ward Office Block", "parent_location_id": null,
             "x": 0, "y": 0, "z": 0, "width": 11, "depth": 7},
            room(11, "Ward Hall", 0, 0, 8, 4),
            room(12, "Unrecorded Ward Office 12", 0, 4, 8, 3),
            room(13, "Records Closet", 8, 0, 3, 4),
        ],
        "items": [],
        "characters": []
    }))
}

fn thing(id: i64, name: &str, at: Option<(i64, i64)>) -> Row {
    let mut row = json!({"id": id, "name": name, "location_id": 11, "playthrough_id": null,
                         "character_id": null, "within_id": null, "kit_key": null,
                         "x": at.map(|a| a.0), "y": at.map(|a| a.1)});
    row.as_object_mut().unwrap().clone()
}

fn placed(records: &Records, room: i64, id: i64, name: &str) -> Rect {
    let row = records.find("locations", room).unwrap();
    let region = Region::of(row).unwrap().unwrap();
    let siblings = footprint::siblings_of(records, row);
    let item = thing(id, name, None);
    let footprint = footprint::of_item(&item);
    let at = footprint::fit_row(
        1,
        &region,
        &siblings,
        Record::Item(id),
        Some(&item),
        footprint,
        &[],
    );
    Rect::at(at, footprint)
}

#[test]
fn a_hall_with_a_neighbour_south_and_east_draws_its_windows_on_its_north_and_west_walls() {
    let records = ward_block();
    for id in 1..120 {
        for name in ["window", "barred window", "windowsill"] {
            let rect = placed(&records, 11, id, name);
            assert!(
                rect.x == 0 || rect.y == 0,
                "{name} #{id} stands at {},{}, off the hall's north and west walls",
                rect.x,
                rect.y
            );
        }
    }
}

#[test]
fn a_room_standing_alone_draws_a_window_on_any_of_its_four_walls() {
    let kitchen = Box {
        x: 0,
        y: 0,
        z: 0,
        width: 6,
        depth: 5,
    };
    let region = Region::new(kitchen, None).unwrap();
    let mut walls = [false; 4];
    for id in 1..200 {
        let item = thing(id, "window", None);
        let at = footprint::fit_row(
            1,
            &region,
            &[],
            Record::Item(id),
            Some(&item),
            footprint::ONE,
            &[],
        );
        assert!(
            at.x == 0 || at.y == 0 || at.x == 5 || at.y == 4,
            "{at:?} is inside the room"
        );
        walls[0] |= at.y == 0;
        walls[1] |= at.x == 5;
        walls[2] |= at.y == 4;
        walls[3] |= at.x == 0;
    }
    assert_eq!(walls, [true; 4], "a lone room offers every wall");
}

#[test]
fn a_thing_that_is_not_a_window_is_placed_exactly_as_it_always_was() {
    let records = ward_block();
    let row = records.find("locations", 11).unwrap();
    let region = Region::of(row).unwrap().unwrap();
    let siblings = footprint::siblings_of(&records, row);
    for id in 1..120 {
        let stove = thing(id, "stove", None);
        let by_row = footprint::fit_row(
            1,
            &region,
            &siblings,
            Record::Item(id),
            Some(&stove),
            footprint::ONE,
            &[],
        );
        assert_eq!(
            by_row,
            spot::fit(1, &region, Record::Item(id), None, footprint::ONE, &[])
        );
    }
}

#[test]
fn a_window_goes_to_a_clear_wall_cell_when_the_drawn_one_is_taken() {
    let kitchen = Box {
        x: 0,
        y: 0,
        z: 0,
        width: 3,
        depth: 3,
    };
    let region = Region::new(kitchen, None).unwrap();
    let item = thing(5, "window", None);
    let walls = region.outside_walls(&[]);
    let first = spot::fit_against(
        1,
        &region,
        Record::Item(5),
        None,
        footprint::ONE,
        &[],
        &walls,
    );
    let taken = [Rect::at(first, footprint::ONE)];
    let second = spot::fit_against(
        1,
        &region,
        Record::Item(5),
        None,
        footprint::ONE,
        &taken,
        &walls,
    );
    assert_ne!(first, second);
    assert!(Rect::at(second, footprint::ONE).against_any(&walls));
    assert!(footprint::is_a_window(&item));
}

fn doctor(window_at: (i64, i64)) -> Vec<(&'static str, (&'static str, i64))> {
    let mut records = ward_block();
    records.push("items", thing(40, "window", Some(window_at)));
    footprint::findings(&records, 1)
        .into_iter()
        .filter(|found| found.code == WINDOW_OFF_AN_OUTSIDE_WALL)
        .map(|found| (found.code, found.subject))
        .collect()
}

#[test]
fn the_doctor_reports_a_window_in_the_middle_or_on_a_shared_wall_and_not_one_on_an_outside_wall() {
    let reported = vec![(WINDOW_OFF_AN_OUTSIDE_WALL, ("items", 40))];
    assert_eq!(doctor((3, 2)), reported, "the middle of the hall");
    assert_eq!(
        doctor((3, 3)),
        reported,
        "against the wall the office shares"
    );
    assert_eq!(
        doctor((7, 1)),
        reported,
        "against the wall the closet shares"
    );
    assert_eq!(doctor((3, 0)), vec![], "the north wall");
    assert_eq!(doctor((0, 2)), vec![], "the west wall");
}
