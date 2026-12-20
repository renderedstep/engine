# Rectilinear floors (v1)

Room bounds remain `x/y/z/width/depth`. A nullable `locations.floor_shape` JSON
column describes occupied floor inside those bounds. Missing/null means the
existing rectangle: the legacy placement draws and prompt text are unchanged.

```json
{"version":1,"type":"orthogonal_polygon","vertices":[[0,0],[8,0],[8,3],[4,3],[4,8],[0,8]]}
```

Vertices are integer pace offsets from the bounds' north-west corner; x goes
east and y south. The ring closes implicitly. V1 requires a simple, connected,
hole-free orthogonal ring with nonzero edges, no redundant collinear vertices,
clockwise winding in this coordinate frame, and its northernmost then
westernmost vertex first. Bounds must be tight. Unsupported versions/types,
unknown fields, malformed rings, diagonal edges and overflowing bounds are
errors, not rectangle fallbacks. There may be 4–128 vertices. An explicit
four-vertex rectangle keeps rectangular wording and placement draws.

## Occupied geometry

`region::Region` validates a shape and represents it as disjoint scan bands,
without allocating one entry per pace. It owns:

- half-open integer cell containment and uniform occupied-cell placement;
- positive-area overlap, including interlocking bounds with disjoint floors;
- projected occupied overlap across storeys;
- boundary normals and shared segments at least `boxes::MINIMUM_DOORWAY` long;
- a guaranteed interior label cell and one anchor per connected stair-overlap
  region;
- a conservative minimum-neck check for layout acceptance and doctor findings.

`Region::door` selects the longest shared segment, then canonical absolute
endpoints to break ties. Opposite directions select the same physical segment;
local endpoints and outward normals are derived separately for each room.
Corner contact is not a door. Independent parent planes never share a door or
stair through Plan.

Overlap anchors are usable interior cells, **not recorded stair landing
positions**. Plan names a stair bearing only when the shaped overlap consistently
supports it. Disconnected or whole-room overlap does not justify a guessed
single bearing.

Short computed throw landings in a recess are clamped to the nearest occupied
cell by Manhattan distance, north-west on ties. This is a placement rule, not
wall collision, pathfinding, facing or visibility. None of those systems is
introduced here.

## New layout opt-in

The optional `stories.layout_profile` varchar accepts `rectilinear_v1` for new
interior/floor layouts. Missing/null/empty retains the old generator. Town
layouts are not reshaped. The default is off.

The engine first makes the original rectangular partition, rooms and edges.
`shape_layout::apply` then uses its own `Roll::FLOOR_SHAPE` axis to try a small
catalog of paired transfers across a full shared side:

- a corner strip produces L-shaped rooms;
- a middle strip produces a T-shaped room and a stepped partner.

Both floors remain connected and hole-free; their union stays unchanged. A
candidate is accepted only if the complete layout retains usable doors, true
stair overlap, footprint containment, no occupied overlap and at least the
existing three-pace usable width. Retaining every edge retains reachability,
exit budgets and reserved entry slots. Counts, conditions, hazards, kinds,
supplies and legacy layout draws do not change. Rejected candidates leave the
rectangular partition intact.

This transform consumes fresh layout values only, before rows or positions are
written. Reentry does not regenerate a layout. Enabling the profile later never
backfills existing rectangular rooms. No model selects vertices or doors.

## Two prompt audiences

`Plan::sentences` / `to_prompt` are the room writer's exact survey: shape label,
occupied area, enclosing dimensions, boundary coordinates and each selected door
segment, followed by storey and connection facts. `interior::Room::teaser`
produces the shaped stub teaser from the same validated geometry.

`Plan::narrator_sentences` / `to_narrator_prompt` give a shaped room only its plain
shape name, storey and today's wall/stair/way-out clauses. They do not include
coordinates, a vertex list, enclosing dimensions or viewpoint claims. Rectangular
and outdoor branches retain their existing exact sentences. `Moment` uses the
narrator form; `Realization` uses the writer form. Arrival/revisit instructions
are unchanged.

Labels come from the ring, not the name or saved prose: a six-vertex ring is L;
a recognized eight-vertex T is T; other nonrectangular v1 rings are stepped.

`Plan::to_json` adds `floor_shape`, `area`, a room-local `label_anchor` and
`coordinate_frame` for an explicitly shaped room. Door records involving shaped
geometry add local `segment.from/to`. Stair records add local
`overlap_anchors`. Null-only plans retain the existing JSON fields exactly.
These facts let a companion renderer/audit use occupied geometry without parsing
prompt sentences.

## Schema and companion application

The engine accepts optional declarations:

```text
column locations.floor_shape json pk=0
column stories.layout_profile varchar pk=0
```

It checks for the shape column before generating or writing a shape. A database
from before the migration, including a staged database with only the profile
column, keeps the old path. Normal loads reject malformed shape records.
`Engine::floor_shape_findings` uses a diagnostic read to report those records
without repairing them. Every shape remedy is manual.

The companion application must add nullable columns, validate/import/export
shapes, retain them in snapshots/forks, consume real outlines/segments in its
shared map renderer, expose doctor findings, and pin the merged engine before
any world enables writes. There is no migration or seed backfill in this engine
change. Downgrading after shaped data exists must not silently interpret it as
bounding rectangles; keep a compatible reader and the schema compatibility
check.

## Free validation

- `tests/regions.rs`: validation, half-open cells, exact geometry, labels,
  placements, symmetric doors, stair components and 300 tilings.
- `tests/shape_words.rs`: exact writer/teaser and narrator snapshots,
  geometry-derived labels, unknown/stair fallbacks, rectangle parity and real
  request separation. The request-identity digest changes on shaped content;
  the global narrator instruction/scaffold version does not hash scene facts.
- `tests/shape_generation.rs`: actual realization with canned responses,
  schema capability, exact null-profile requests, and no backfill on reentry.
- `tests/shape_sweep.rs`: a dedicated L-room world, every exit/storey traversed,
  following characters, drops/pickups/throws, unchanged geometry and on-floor
  positions. Failed lifts are checked separately from actual landings.
- Existing vector and old-world replay/golden tests remain unchanged.

No paid model evaluation is implied by these checks. The server's
`rake eval:prompt_digest` and its map/seed/doctor integration checks belong to the
companion application validation after the engine update; request identity and
the broad instruction digest must not be conflated.
