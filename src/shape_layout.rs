//! Opt-in tiling of a newly built layout, before any rows or positions exist.
//! Transfers one corner or middle strip across a full shared side. A pair's
//! union is unchanged; the middle-strip template gives a T and a stepped
//! partner. Existing doors, stairs, exit caps and entry slots are retained.

use crate::boxes::Box;
use crate::interior::{Layout, Place, Room, MINIMUM_SIDE};
use crate::region::{FloorShape, Region};
use crate::roll::{self, Seed};

pub const PROFILE: &str = "rectilinear_v1";

/// Missing profile is the old layout, without even constructing a generator.
/// This operates on fresh layout values only; it never accepts stored rows.
pub fn apply(layout: &mut Layout, place: &Place, profile: Option<&str>) -> Result<(), String> {
    match profile {
        None | Some("") => return Ok(()),
        Some(PROFILE) => (),
        Some(_) => return Err("unsupported layout profile".into()),
    }
    if layout.rooms.iter().any(|room| room.floor_shape.is_some()) {
        return Err("cannot reshape an already shaped layout".into());
    }
    let mut rng = Seed {
        story: place.story_id.into(),
        sequence: place.id.into(),
        kind: roll::FLOOR_SHAPE,
        ..Seed::default()
    }
    .generator();
    let mut pairs = Vec::new();
    for a in 0..layout.rooms.len() {
        for b in a + 1..layout.rooms.len() {
            if layout.rooms[a]
                .bounds
                .shares_a_wall(&layout.rooms[b].bounds)
            {
                pairs.push((a, b));
            }
        }
    }
    while !pairs.is_empty() {
        let (a, b) = pairs.remove(roll::one_of(pairs.len(), &mut rng));
        if layout.rooms[a].floor_shape.is_some() || layout.rooms[b].floor_shape.is_some() {
            continue;
        }
        let template = roll::one_of(3, &mut rng);
        let Some((one, two)) = transfer(&layout.rooms[a], &layout.rooms[b], template) else {
            continue;
        };
        let mut candidate = layout.clone();
        candidate.rooms[a] = one;
        candidate.rooms[b] = two;
        if valid(&candidate) {
            *layout = candidate;
        }
    }
    Ok(())
}

fn region(room: &Room) -> Region {
    Region::new(room.bounds, room.floor_shape.clone()).expect("validated template")
}

/// Validate the complete candidate, before accepting either side. Retaining
/// every edge also retains graph reachability and the reserved exit budgets.
pub fn valid(layout: &Layout) -> bool {
    let regions: Result<Vec<_>, _> = layout
        .rooms
        .iter()
        .map(|r| Region::new(r.bounds, r.floor_shape.clone()))
        .collect();
    let Ok(regions) = regions else {
        return false;
    };
    for (i, a) in regions.iter().enumerate() {
        if !a
            .bounds()
            .inside_footprint(layout.footprint.0, layout.footprint.1)
        {
            return false;
        }
        if a.shape().is_some() && !a.has_clearance(MINIMUM_SIDE) {
            return false;
        }
        if regions[i + 1..].iter().any(|b| a.overlaps(b)) {
            return false;
        }
    }
    layout.edges.iter().all(|e| {
        let (a, b) = (&regions[e.from], &regions[e.to]);
        if a.bounds().z == b.bounds().z {
            a.door(b).is_some()
        } else {
            a.shares_ground(b)
        }
    })
}

fn transfer(a: &Room, b: &Room, template: usize) -> Option<(Room, Room)> {
    let (ab, bb) = (a.bounds, b.bounds);
    let transpose = ab.y + ab.depth == bb.y || bb.y + bb.depth == ab.y;
    let orient = |b: Box| {
        if transpose {
            Box {
                x: b.y,
                y: b.x,
                width: b.depth,
                depth: b.width,
                ..b
            }
        } else {
            b
        }
    };
    let (aa, bb) = (orient(ab), orient(bb));
    let swapped = aa.x > bb.x;
    let (left, right) = if swapped { (bb, aa) } else { (aa, bb) };
    if left.z != right.z
        || left.x + left.width != right.x
        || left.y != right.y
        || left.depth != right.depth
    {
        return None;
    }
    let (w, d, h) = (left.width, right.width, left.depth);
    let cut = d / 2;
    if w < MINIMUM_SIDE || cut < MINIMUM_SIDE || d - cut < MINIMUM_SIDE {
        return None;
    }
    let (s, t) = match template {
        0 => (0, h / 2),
        1 => (h / 3, 2 * (h / 3)),
        _ => (h / 2, h),
    };
    if t - s < MINIMUM_SIDE || (s > 0 && s < MINIMUM_SIDE) || (t < h && h - t < MINIMUM_SIDE) {
        return None;
    }
    let lv = vec![
        [0, 0],
        [w, 0],
        [w, s],
        [w + cut, s],
        [w + cut, t],
        [w, t],
        [w, h],
        [0, h],
    ];
    let rv = vec![
        [w, 0],
        [w + d, 0],
        [w + d, h],
        [w, h],
        [w, t],
        [w + cut, t],
        [w + cut, s],
        [w, s],
    ];
    let make = |source: &Room, mut v: Vec<[i64; 2]>| -> Option<Room> {
        // Collapse only engine-template degeneracies (corner transfer at an
        // endpoint). Input records never pass through this normalization.
        loop {
            let redundant = (0..v.len()).find(|&i| {
                let (p, q, r) = (v[(i + v.len() - 1) % v.len()], v[i], v[(i + 1) % v.len()]);
                p == q || q == r || (p[0] == q[0] && q[0] == r[0]) || (p[1] == q[1] && q[1] == r[1])
            });
            if let Some(i) = redundant {
                v.remove(i);
            } else {
                break;
            }
        }
        for p in &mut v {
            p[0] += left.x;
            p[1] += left.y;
            if transpose {
                p.swap(0, 1);
            }
        }
        let x = v.iter().map(|p| p[0]).min()?;
        let y = v.iter().map(|p| p[1]).min()?;
        let width = v.iter().map(|p| p[0]).max()? - x;
        let depth = v.iter().map(|p| p[1]).max()? - y;
        for p in &mut v {
            p[0] -= x;
            p[1] -= y;
        }
        let bounds = Box {
            x,
            y,
            z: source.bounds.z,
            width,
            depth,
        };
        let shape = FloorShape::polygon(v);
        Region::new(bounds, Some(shape.clone())).ok()?;
        Some(Room {
            bounds,
            floor_shape: Some(shape),
            ..source.clone()
        })
    };
    let (l, r) = if swapped { (b, a) } else { (a, b) };
    let (l, r) = (make(l, lv)?, make(r, rv)?);
    if region(&l).area() + region(&r).area() != region(a).area() + region(b).area() {
        return None;
    }
    Some(if swapped { (r, l) } else { (l, r) })
}
