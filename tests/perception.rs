use renderedstep_engine::boxes::{Box, Spot};
use renderedstep_engine::perception::{self, Heading, Opening, Stance, Visibility::*};
use renderedstep_engine::region::{FloorShape, Region};

fn hall(shaped: bool) -> Region {
    Region::new(
        Box {
            x: 0,
            y: 0,
            z: 0,
            width: 8,
            depth: 8,
        },
        shaped.then(|| FloorShape::polygon(vec![[0, 0], [8, 0], [8, 3], [4, 3], [4, 8], [0, 8]])),
    )
    .unwrap()
}
fn pose(x: i64, y: i64, heading: Heading) -> Stance {
    Stance {
        room: 1,
        x,
        y,
        heading,
    }
}
fn spot(x: i64, y: i64) -> Spot {
    Spot { x, y }
}
fn door(region: &Region) -> Opening {
    let back = Region::new(
        Box {
            x: 4,
            y: 3,
            z: 0,
            width: 4,
            depth: 5,
        },
        None,
    )
    .unwrap();
    Opening::between(region, &back).unwrap()
}

#[test]
fn worked_l_each_arm_turn_and_unknown() {
    let r = hall(true);
    let a = pose(7, 1, Heading::West);
    let b = pose(1, 6, Heading::North);
    let maren = spot(6, 1);
    let rowe = spot(1, 5);
    let lamp = spot(5, 1);
    let bag = spot(2, 5);
    for (p, visible, hidden) in [
        (a, [maren, lamp], [rowe, bag]),
        (b, [rowe, bag], [maren, lamp]),
    ] {
        for target in visible {
            assert_eq!(perception::cell_view(&r, Some(p), Some(target)), Visible);
        }
        for target in hidden {
            assert_eq!(perception::cell_view(&r, Some(p), Some(target)), OutOfView);
        }
    }
    let opening = door(&r);
    assert_eq!(opening.endpoints(), [[8, 10], [8, 12]]);
    assert_eq!(perception::opening_view(&r, Some(a), opening), OutOfView);
    assert_eq!(perception::opening_view(&r, Some(b), opening), Visible);
    assert_eq!(
        perception::opening_bearing(b, opening).words(),
        "ahead and to your right"
    );
    let turned = Stance {
        heading: b.heading.turn(2),
        ..b
    };
    assert_eq!(
        perception::opening_view(&r, Some(turned), opening),
        OutOfView
    );
    assert_eq!(
        perception::opening_bearing(turned, opening).words(),
        "behind you and to your left"
    );
    assert_eq!(perception::cell_view(&r, Some(b), None), Unknown);
    assert_eq!(perception::cell_view(&r, None, Some(rowe)), Unknown);
    assert_eq!(
        perception::cell_view(&r, Some(b), Some(spot(5, 5))),
        Unknown
    );
}

#[test]
fn rectangular_forward_view_includes_sides_not_behind() {
    let r = hall(false);
    let b = pose(1, 6, Heading::North);
    for p in [
        spot(6, 1),
        spot(1, 5),
        spot(5, 1),
        spot(2, 5),
        spot(0, 6),
        spot(7, 6),
    ] {
        assert_eq!(perception::cell_view(&r, Some(b), Some(p)), Visible);
    }
    assert_eq!(
        perception::cell_view(&r, Some(b), Some(spot(1, 7))),
        OutOfView
    );
    assert_eq!(perception::cell_view(&r, Some(b), Some(b.cell())), Visible);
}

#[test]
fn reflex_corner_grazing_is_not_sight() {
    let r = hall(true);
    // Segment meets the reflex vertex (4,3) exactly.
    assert!(!perception::sight(&r, spot(4, 2), spot(3, 3)));
    assert!(perception::sight(&r, spot(3, 2), spot(3, 3)));
    assert!(perception::sight(&r, spot(4, 1), spot(2, 3)));
    for y in 0..8 {
        for x in 0..8 {
            for v in 0..8 {
                for u in 0..8 {
                    assert_eq!(
                        perception::sight(&r, spot(x, y), spot(u, v)),
                        perception::sight(&r, spot(u, v), spot(x, y))
                    );
                }
            }
        }
    }
}

#[test]
fn entry_is_inward_and_reciprocal_openings_match() {
    let r = hall(true);
    let back = Region::new(
        Box {
            x: 4,
            y: 3,
            z: 0,
            width: 4,
            depth: 5,
        },
        None,
    )
    .unwrap();
    let out = Opening::between(&r, &back).unwrap();
    let into = Opening::between(&back, &r).unwrap();
    assert_eq!(out.endpoints(), into.endpoints());
    assert_eq!(out.entry(1), pose(3, 5, Heading::West));
    assert_eq!(
        into.entry(2),
        Stance {
            room: 2,
            x: 4,
            y: 5,
            heading: Heading::East
        }
    );
    assert!(r.contains(out.entry(1).cell()));
    assert!(back.contains(into.entry(2).cell()));
}

#[test]
fn opening_extent_not_just_midpoint() {
    let r = hall(true);
    let next = Region::new(
        Box {
            x: 8,
            y: 1,
            z: 0,
            width: 2,
            depth: 2,
        },
        None,
    )
    .unwrap();
    let opening = Opening::between(&r, &next).unwrap();
    // The east opening runs from y=1.5 to 2.5. The corner blocks all
    // y >= 5/3, including the midpoint; its upper sliver remains visible.
    let p = pose(2, 3, Heading::North);
    assert_eq!(perception::opening_view(&r, Some(p), opening), Visible);
}

#[test]
fn routes_stay_on_floor_and_take_shortest_manhattan_distance() {
    let r = hall(true);
    let a = spot(7, 1);
    let b = spot(1, 6);
    let path = perception::route(&r, a, b).unwrap();
    assert_eq!(path.first(), Some(&a));
    assert_eq!(path.last(), Some(&b));
    let mut distance = 0;
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(a.x == b.x || a.y == b.y);
        for y in a.y.min(b.y)..=a.y.max(b.y) {
            for x in a.x.min(b.x)..=a.x.max(b.x) {
                assert!(r.contains(spot(x, y)));
            }
        }
        distance += (a.x - b.x).abs() + (a.y - b.y).abs();
    }
    assert_eq!(distance, 11);
    assert_eq!(path, perception::route(&r, a, b).unwrap());
    assert!(perception::route(&r, a, spot(7, 7)).is_none());
}

#[test]
fn large_translated_geometry_is_exact_and_routes_do_not_expand_cells() {
    let r = Region::new(
        Box {
            x: i64::MIN,
            y: i64::MAX - 2,
            z: 0,
            width: i64::MAX / 2,
            depth: 2,
        },
        None,
    )
    .unwrap();
    let a = spot(i64::MIN, i64::MAX - 2);
    let b = spot(i64::MIN + i64::MAX / 2 - 1, i64::MAX - 1);
    assert!(perception::sight(&r, a, b));
    let path = perception::route(&r, a, b).unwrap();
    assert!(path.len() <= 4);
}
