//! Exact, half-open occupied floors. Bounds index a room; they need not all
//! be floor. A v1 ring is clockwise in screen coordinates (y south), starts
//! at its northernmost then westernmost vertex, and has no redundant edges.
//! Integer spots name unit cells, not boundary points. Scan bands partition
//! the floor without allocating a cell per pace.

use crate::boxes::{Axis, Box, SharedWall, Spot, EAST, MINIMUM_DOORWAY, NORTH, SOUTH, WEST};
use crate::records::Row;
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod doctor;
pub use doctor::findings;

pub fn shaped(row: &Row) -> bool {
    row.get("floor_shape").is_some_and(|value| !value.is_null())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorShape {
    pub version: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub vertices: Vec<[i64; 2]>,
}

impl FloorShape {
    /// Canonicalize an engine-owned template. Stored input must already be
    /// canonical: reading a world never rewrites its geometry.
    pub fn polygon(mut vertices: Vec<[i64; 2]>) -> Self {
        if signed_area(&vertices) < 0 {
            vertices.reverse();
        }
        if let Some(first) = (0..vertices.len()).min_by_key(|&i| (vertices[i][1], vertices[i][0])) {
            vertices.rotate_left(first);
        }
        Self {
            version: 1,
            kind: "orthogonal_polygon".into(),
            vertices,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    bounds: Box,
    shape: Option<FloorShape>,
    bands: Vec<Box>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boundary {
    pub segment: SharedWall,
    pub outward: &'static str,
}

impl Region {
    pub fn new(bounds: Box, shape: Option<FloorShape>) -> Result<Self, String> {
        if bounds.width <= 0
            || bounds.depth <= 0
            || bounds.x.checked_add(bounds.width).is_none()
            || bounds.y.checked_add(bounds.depth).is_none()
            || bounds.width.checked_mul(bounds.depth).is_none()
        {
            return Err("invalid floor bounds".into());
        }
        let Some(ref polygon) = shape else {
            return Ok(Self {
                bounds,
                shape,
                bands: vec![bounds],
            });
        };
        if polygon.version != 1 || polygon.kind != "orthogonal_polygon" {
            return Err("unsupported floor shape version or type".into());
        }
        let v = &polygon.vertices;
        if v.len() < 4 || v.len() > 128 || !v.len().is_multiple_of(2) {
            return Err("floor ring needs 4..128 vertices".into());
        }
        if v.iter()
            .any(|&[x, y]| x < 0 || y < 0 || x > bounds.width || y > bounds.depth)
            || v.iter().map(|p| p[0]).min() != Some(0)
            || v.iter().map(|p| p[1]).min() != Some(0)
            || v.iter().map(|p| p[0]).max() != Some(bounds.width)
            || v.iter().map(|p| p[1]).max() != Some(bounds.depth)
        {
            return Err("floor ring does not match its tight bounds".into());
        }
        for i in 0..v.len() {
            let (a, b, c) = (v[i], v[(i + 1) % v.len()], v[(i + 2) % v.len()]);
            if (a[0] == b[0]) == (a[1] == b[1]) {
                return Err("floor edges must be nonzero and orthogonal".into());
            }
            if (a[0] == b[0]) == (b[0] == c[0]) {
                return Err("floor ring has redundant or reversing edges".into());
            }
            for j in i + 1..v.len() {
                if j == i + 1 || (i == 0 && j == v.len() - 1) {
                    continue;
                }
                if segments_touch(a, b, v[j], v[(j + 1) % v.len()]) {
                    return Err("floor ring intersects or touches itself".into());
                }
            }
        }
        if signed_area(v) <= 0 || FloorShape::polygon(v.clone()) != *polygon {
            return Err("floor ring is not canonical clockwise".into());
        }
        let mut ys: Vec<i64> = v.iter().map(|p| p[1]).collect();
        ys.sort_unstable();
        ys.dedup();
        let mut bands = Vec::new();
        for pair in ys.windows(2) {
            let (top, bottom) = (pair[0], pair[1]);
            let mut xs = Vec::new();
            for i in 0..v.len() {
                let (a, b) = (v[i], v[(i + 1) % v.len()]);
                if a[0] == b[0] && a[1].min(b[1]) <= top && a[1].max(b[1]) >= bottom {
                    xs.push(a[0]);
                }
            }
            xs.sort_unstable();
            for span in xs.as_chunks::<2>().0 {
                bands.push(Box {
                    x: bounds.x + span[0],
                    y: bounds.y + top,
                    z: bounds.z,
                    width: span[1] - span[0],
                    depth: bottom - top,
                });
            }
        }
        Ok(Self {
            bounds,
            shape,
            bands,
        })
    }

    pub fn of(row: &Row) -> Result<Option<Self>, String> {
        let raw = row.get("floor_shape").filter(|v| !v.is_null());
        let Some(bounds) = crate::plan::box_of(row) else {
            return if raw.is_some() {
                Err("floor shape has incomplete bounds".into())
            } else {
                Ok(None)
            };
        };
        let shape = raw
            .map(|raw| {
                serde_json::from_value(raw.clone()).map_err(|e| format!("invalid floor shape: {e}"))
            })
            .transpose()?;
        Self::new(bounds, shape).map(Some)
    }

    pub fn bounds(&self) -> Box {
        self.bounds
    }
    pub fn shape(&self) -> Option<&FloorShape> {
        self.shape.as_ref()
    }

    /// Closed geometry-derived vocabulary, never inferred from saved prose.
    /// An explicit four-vertex polygon is still a rectangle.
    pub fn shape_words(&self) -> Option<(&'static str, &'static str)> {
        let vertices = &self.shape.as_ref()?.vertices;
        match vertices.len() {
            4 => None,
            6 => Some(("an", "L-shaped")),
            8 => {
                let reflex: Vec<usize> = (0..8)
                    .filter(|&i| {
                        let (a, b, c) = (vertices[(i + 7) % 8], vertices[i], vertices[(i + 1) % 8]);
                        i128::from(b[0] - a[0]) * i128::from(c[1] - b[1])
                            - i128::from(b[1] - a[1]) * i128::from(c[0] - b[0])
                            < 0
                    })
                    .collect();
                let [a, b] = reflex.as_slice() else {
                    unreachable!("simple eight-vertex ring")
                };
                let aligned =
                    vertices[*a][0] == vertices[*b][0] || vertices[*a][1] == vertices[*b][1];
                if aligned && matches!(b - a, 3 | 5) {
                    Some(("a", "T-shaped"))
                } else {
                    Some(("a", "stepped"))
                }
            }
            _ => Some(("a", "stepped")),
        }
    }
    pub fn to_json(&self) -> Value {
        serde_json::to_value(&self.shape).expect("floor shape")
    }
    pub fn bands(&self) -> &[Box] {
        &self.bands
    }
    pub fn area(&self) -> i64 {
        self.bands.iter().map(|b| b.width * b.depth).sum()
    }
    pub fn contains(&self, spot: Spot) -> bool {
        self.bands.iter().any(|b| b.contains(spot))
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        self.bounds.z == other.bounds.z && self.shares_ground(other)
    }
    pub fn shares_ground(&self, other: &Self) -> bool {
        !self.shared_ground(other).is_empty()
    }
    pub fn shared_ground(&self, other: &Self) -> Vec<Box> {
        self.bands
            .iter()
            .flat_map(|a| {
                other.bands.iter().filter_map(move |b| {
                    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
                    let (right, bottom) = (
                        (a.x + a.width).min(b.x + b.width),
                        (a.y + a.depth).min(b.y + b.depth),
                    );
                    if right > x && bottom > y {
                        Some(Box {
                            x,
                            y,
                            z: a.z,
                            width: right - x,
                            depth: bottom - y,
                        })
                    } else {
                        None
                    }
                })
            })
            .collect()
    }
    pub fn inside(&self, other: &Self) -> bool {
        self.shared_ground(other)
            .iter()
            .map(|b| b.width * b.depth)
            .sum::<i64>()
            == self.area()
    }

    /// A guaranteed floor cell, in the largest scan rectangle (north-west
    /// first on ties), not the concave polygon's possibly exterior centroid.
    pub fn anchor(&self) -> Spot {
        anchor(&self.bands)
    }

    /// Conservative v1 usable-neck policy: all horizontal and vertical
    /// slices and every positive-width join between scan bands are at least
    /// `minimum` paces. No grid expansion is needed.
    pub fn has_clearance(&self, minimum: i64) -> bool {
        let check = |bands: &[Box]| {
            bands.iter().all(|b| b.width >= minimum)
                && bands.iter().all(|a| {
                    bands.iter().filter(|b| a.y + a.depth == b.y).all(|b| {
                        let shared = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                        shared <= 0 || shared >= minimum
                    })
                })
        };
        if !check(&self.bands) {
            return false;
        }
        let Some(shape) = &self.shape else {
            return self.bounds.depth >= minimum;
        };
        let b = self.bounds;
        let transposed = FloorShape::polygon(shape.vertices.iter().map(|p| [p[1], p[0]]).collect());
        let turned = Self::new(
            Box {
                x: b.y,
                y: b.x,
                width: b.depth,
                depth: b.width,
                ..b
            },
            Some(transposed),
        )
        .expect("transposed valid ring");
        check(&turned.bands)
    }

    /// One interior anchor per connected projected landing. Disconnected
    /// landings must not be described as a single bounding-box landing.
    pub fn landing_anchors(&self, other: &Self) -> Vec<Spot> {
        let mut remaining = self.shared_ground(other);
        let mut result = Vec::new();
        while let Some(first) = remaining.pop() {
            let mut component = vec![first];
            let mut i = 0;
            while i < component.len() {
                let mut j = 0;
                while j < remaining.len() {
                    if component[i].shares_a_wall(&remaining[j])
                        || component[i].shares_ground(&remaining[j])
                    {
                        component.push(remaining.remove(j));
                    } else {
                        j += 1;
                    }
                }
                i += 1;
            }
            result.push(anchor(&component));
        }
        result.sort_by_key(|p| (p.y, p.x));
        result
    }

    pub fn boundary(&self) -> Vec<Boundary> {
        let b = self.bounds;
        let rectangle = vec![[0, 0], [b.width, 0], [b.width, b.depth], [0, b.depth]];
        let v = self.shape.as_ref().map_or(&rectangle, |s| &s.vertices);
        (0..v.len())
            .map(|i| {
                let (a, c) = (v[i], v[(i + 1) % v.len()]);
                let (axis, line, from, to, outward) = if a[0] == c[0] {
                    (
                        Axis::X,
                        b.x + a[0],
                        b.y + a[1].min(c[1]),
                        b.y + a[1].max(c[1]),
                        if c[1] > a[1] { EAST } else { WEST },
                    )
                } else {
                    (
                        Axis::Y,
                        b.y + a[1],
                        b.x + a[0].min(c[0]),
                        b.x + a[0].max(c[0]),
                        if c[0] > a[0] { NORTH } else { SOUTH },
                    )
                };
                Boundary {
                    segment: SharedWall {
                        axis,
                        line,
                        from,
                        to,
                    },
                    outward,
                }
            })
            .collect()
    }

    /// Shared walls with opposite normals, longest first, then canonical
    /// world endpoints. Both directions therefore select the same portal.
    pub fn shared_walls(&self, other: &Self) -> Vec<Boundary> {
        if self.bounds.z != other.bounds.z {
            return Vec::new();
        }
        let mut walls = Vec::new();
        for a in self.boundary() {
            for b in other.boundary() {
                let (a_seg, b_seg) = (a.segment, b.segment);
                if a_seg.axis == b_seg.axis && a_seg.line == b_seg.line && a.outward != b.outward {
                    let (from, to) = (a_seg.from.max(b_seg.from), a_seg.to.min(b_seg.to));
                    if to > from && to - from >= MINIMUM_DOORWAY {
                        walls.push(Boundary {
                            segment: SharedWall { from, to, ..a_seg },
                            ..a
                        });
                    }
                }
            }
        }
        walls.sort_by_key(|w| {
            let s = w.segment;
            let [a, b] = w.endpoints();
            (-(s.to - s.from), a, b)
        });
        walls
    }
    pub fn door(&self, other: &Self) -> Option<Boundary> {
        self.shared_walls(other).first().copied()
    }

    /// The walls of this room no sibling shares: each boundary segment that
    /// no room of `siblings` touches along at least [`MINIMUM_DOORWAY`] of
    /// it. A room standing alone has every wall. Shared walls are read as
    /// [`Region::shared_walls`] reads them, so a wall a door could stand in
    /// is never an outside wall.
    pub fn outside_walls(&self, siblings: &[Self]) -> Vec<Boundary> {
        let shared: Vec<Boundary> = siblings
            .iter()
            .flat_map(|other| self.shared_walls(other))
            .collect();
        self.boundary()
            .into_iter()
            .filter(|wall| {
                !shared.iter().any(|other| {
                    let (a, b) = (wall.segment, other.segment);
                    a.axis == b.axis
                        && a.line == b.line
                        && wall.outward == other.outward
                        && a.from.max(b.from) < a.to.min(b.to)
                })
            })
            .collect()
    }

    /// Whether the floor cell `cell` stands against `wall`, on its inside.
    pub fn against(wall: &Boundary, cell: Spot) -> bool {
        let s = wall.segment;
        match s.axis {
            Axis::X => {
                cell.x == s.line - i64::from(wall.outward == EAST)
                    && (s.from..s.to).contains(&cell.y)
            }
            Axis::Y => {
                cell.y == s.line - i64::from(wall.outward == SOUTH)
                    && (s.from..s.to).contains(&cell.x)
            }
        }
    }

    /// The source-side floor cell beside the selected wall, nearest `from`.
    pub fn beside_door(&self, other: &Self, from: Spot) -> Option<Spot> {
        let door = self.door(other)?;
        let s = door.segment;
        Some(match s.axis {
            Axis::X => Spot {
                x: s.line - i64::from(door.outward == EAST),
                y: from.y.clamp(s.from, s.to - 1),
            },
            Axis::Y => Spot {
                x: from.x.clamp(s.from, s.to - 1),
                y: s.line - i64::from(door.outward == SOUTH),
            },
        })
    }

    /// Uniform placement over occupied cells, with no rejection draws. Null
    /// shapes retain the old x-then-y draw sequence exactly.
    pub fn sample(&self, rng: &mut crate::random::Random) -> Spot {
        if self.shape_words().is_none() {
            return crate::spot::inside(&self.bounds, rng);
        }
        let mut n = crate::roll::one_of(self.area() as usize, rng) as i64;
        for b in &self.bands {
            let size = b.width * b.depth;
            if n < size {
                return Spot {
                    x: b.x + n % b.width,
                    y: b.y + n / b.width,
                };
            }
            n -= size;
        }
        unreachable!("nonempty floor")
    }

    /// A computed landing in a concavity is clipped to the nearest occupied
    /// cell, north-west on ties. This never changes a kept world position.
    pub fn clamp(&self, spot: Spot) -> Spot {
        self.bands
            .iter()
            .map(|b| Spot {
                x: spot.x.clamp(b.x, b.x + b.width - 1),
                y: spot.y.clamp(b.y, b.y + b.depth - 1),
            })
            .min_by_key(|p| {
                (
                    (i128::from(p.x) - i128::from(spot.x)).abs()
                        + (i128::from(p.y) - i128::from(spot.y)).abs(),
                    p.y,
                    p.x,
                )
            })
            .unwrap()
    }
}

impl Boundary {
    pub fn endpoints(self) -> [[i64; 2]; 2] {
        let s = self.segment;
        match s.axis {
            Axis::X => [[s.line, s.from], [s.line, s.to]],
            Axis::Y => [[s.from, s.line], [s.to, s.line]],
        }
    }
    pub fn local_endpoints(self, bounds: Box) -> [[i64; 2]; 2] {
        self.endpoints().map(|[x, y]| [x - bounds.x, y - bounds.y])
    }
}

fn anchor(parts: &[Box]) -> Spot {
    let b = parts
        .iter()
        .min_by_key(|b| (-(b.width * b.depth), b.y, b.x))
        .expect("occupied region");
    Spot {
        x: b.x + b.width / 2,
        y: b.y + b.depth / 2,
    }
}
fn signed_area(v: &[[i64; 2]]) -> i128 {
    (0..v.len())
        .map(|i| {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            i128::from(a[0]) * i128::from(b[1]) - i128::from(b[0]) * i128::from(a[1])
        })
        .sum()
}
fn segments_touch(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> bool {
    (0..2).all(|i| a[i].min(b[i]) <= c[i].max(d[i]) && c[i].min(d[i]) <= a[i].max(b[i]))
}
