# Recorded wall-only perception (`walls_v1`)

Perception is a separate, versioned **new-game opt-in**, not a consequence of a room having a floor shape. Null-profile games retain their existing prompt, draw, command and replay paths. Changing a world's profile never changes its existing games. No saved descriptions or old stances are backfilled.

## Host schema and creation

The engine accepts these nullable optional columns:

- `stories.perception_profile varchar`: supported value `walls_v1`;
- `stories.starting_stance json`: an optional explicit opening stance, such as `{"room":12,"x":7,"y":1,"heading":"west"}`;
- `playthroughs.perception_profile varchar`: copied once at creation;
- `playthroughs.perception_state json`: the complete versioned per-game record.

`Engine::start` / `start_in` copy the profile and initial placements. The host must provide the game columns before opting in a world. An absent starting stance remains unknown until a physical doorway entry supplies one. Invalid profiles/state fail closed; reading never repairs them from prose or consults a world's later starting stance. `Engine::perception_findings` reports missing or invalid placements without modifying them.

The state contains the player's stance, NPC cells (including explicit unknowns), observation snapshots and event-time receipts. Host snapshots/restores and per-game forks must copy **both game columns verbatim**, along with their existing command journals and other per-game records. A fork must not call new-game initialization over the copied state. Database-copy tests verify the state survives copying/reopening and then evolves independently; host-specific snapshot/fork wiring is a separate integration requirement.

## Geometry and commands

Sight uses occupied cell centres and exact rational arithmetic. Any floor-boundary contact blocks a ray, including a reflex-corner graze. Facing is cardinal; the forward half-plane includes both sides. Furniture, lighting, windows, inter-room sight, sound propagation and combat cover do not participate. Towns and their streets receive an honest unavailable-view fallback rather than indoor walls.

A v1 portal is one pace wide, centred on the selected shared boundary. `Opening::endpoints` returns doubled coordinates, preserving half-pace endpoints. Visibility tests positive opening extent, partitioned at exact rays through boundary vertices and the facing boundary—not merely its midpoint or endpoints. `perception::portals` exposes the same aperture to host maps: version, connection/destination IDs, local doubled endpoints and the entry stance for this room. It leaves legacy Plan JSON unchanged. This map/audit output is not a narrator input. Entry selects the adjacent destination-side floor cell and faces inward; ties choose the northern/western cell. A way out of a room that stands on its own opens at its door cell (`layout::doors_of`): a one-pace opening on that cell's outer wall edge, and a room that stands on its own is entered at the door of its own way back from any room, a building's included, at the cell itself facing inward. Between rooms that do not share a parent, and for stairs and nonphysical openings, no other stance is inferred. 

Fixed engine commands, also offered through the glance's verbs where playable:

- `/turn left`, `/turn right`, `/turn around`;
- `/step ahead`, `/step left`, `/step right`, `/step back`;
- `/approach <previously observed name>`: walk to its **last observed cell**, not its unseen current position;
- `/look`: refresh the current forward view without changing facing;
- `/look around`: a recorded half-turn followed by a look at what was behind. It leaves the player facing the opposite direction, not silently restored to the old heading.

Movement uses a deterministic shortest Manhattan route with compressed coordinates, so memory depends on polygon complexity rather than room area. Every intermediate cell between its axis-aligned waypoints is occupied. Walking preserves facing. These actions use the existing action duration and world-answer loop; they do not change attack eligibility, attack rolls, foe activation or damage rules.

Submission steps `perception_move` and `perception_entry` keep before/after stance and route waypoints in the same transaction as their effects. Both block later commands while interrupted. Retrying a submission does not move or turn twice. Observation updates also belong to engine transactions, never to prompt reads. NPC room moves update their per-game placement or record it as unknown.

## One view and safe event projections

`View::compute` supplies ordinary narration, arrival, look, appearances, notice, item targets and revisit filtering. It distinguishes visible now, known out of view, never seen, and unknown placement. Attached items and revealed container contents inherit their parent's cell; cycles fail closed. Broken visible floor objects remain describable but are not takeable.

Remembered names and portal geometry are observation snapshots, not pointers to current hidden state. A hidden departure, rename or doorway rearrangement cannot change a remembered narrator fact into a current-state disclosure. Never-seen doors are omitted from the narrator but remain in the full ways-out menu and remain usable. The narrator is not handed the saved full-room description, room-wide cast/inventory or legacy omniscient scene recap. The description remains untouched in storage; this version uses reduced, grounded view words rather than writer backfill or new inference.

Visual event receipts are stamped when effects occur. Their safe text is kept with the receipt, so a later turn cannot retroactively expose an unseen actor's condition. Direct attacks on the player and existing heard events retain nonvisual projections; hidden opponent conditions and unseen doorway destinations are not leaked by those projections. A visible corpse does not reveal an unwitnessed killing. Revisit reports require currently visible evidence and never turn an empty partial-view comparison into a claim that hidden state stayed unchanged.

## Free validation

Tests cover both L arms, opposite facing, rectangles, side visibility, exact corner grazing, partial portal extent, inward entry, large-coordinate geometry, floor-valid routes, approved-word snapshots, interrupted/resubmitted actions, hidden usable exits, real-turn approaches, null-profile prompt parity, hidden-state projection invariance, stored doorway memory, unknown positions, attachment/container inheritance, database copying and read-only doctor findings. All tests use fixed/no-model paths; no paid call is needed to run them.
