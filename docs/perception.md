# Wall-only perception foundation

This is the deterministic foundation for `walls_v1`, not an enabled gameplay feature. The turn loop and new-game creation do not enable it yet. Existing prompts, menus, combat, draws and journals remain on their existing paths.

## Geometry

`perception` uses occupied cell centres and exact rational arithmetic. A floor-boundary intersection blocks a sightline, including a ray that merely grazes a reflex corner. Facing is cardinal; the forward half-plane includes both sides. Furniture, light, windows, inter-room sight and fight cover do not participate.

A version-one opening is one pace wide, centred on the selected shared boundary. Doubled endpoints preserve half-pace endpoints. Visibility tests positive opening extent, partitioned at exact rays through boundary vertices and the facing boundary; neither midpoint-only nor endpoint-only tests suffice. The destination-side entry cell is adjacent to that opening and faces inward. Ties choose the northern/western cell. Different coordinate planes, stairs and nonphysical openings have no inferred entry stance.

`route` computes a deterministic shortest Manhattan route with compressed coordinates. Memory is bounded by polygon complexity, not room area. All intermediate cells between its axis-aligned waypoints are occupied. Walking preserves recorded facing; explicit turns and entries change it.

## State

The optional schema contract is:

- `stories.perception_profile varchar`, nullable, with supported value `walls_v1`;
- `stories.starting_stance json`, nullable, an explicit new-game starting stance;
- `playthroughs.perception_profile varchar`, nullable, frozen when a game starts;
- `playthroughs.perception_state json`, nullable, the versioned per-game record.

`State::for_new_game` is a creation helper, not a backfill. `State::read` never consults the world's present profile or starting stance. Invalid profiles/state fail closed rather than silently becoming legacy. An absent profile is always legacy. A profile alone cannot fabricate a position.

The version-one state contains the player's stance, per-person placements (including explicit unknowns), snapshot observations, and observation-time event receipts. Its movement result carries before/after stances and route waypoints for transactional journal integration. Serializing/copying the complete state preserves it for future snapshot/fork integration. Receipts cannot be changed from unobserved to observed by retrying after a later turn.

## View projection

`View::compute` is pure. Reading it never discovers something or changes saved state. The enclosing engine action must call `View::remember` and persist the result in its transaction.

The view distinguishes visible, known out of view, never seen, and unknown placements. Attached items inherit their parent's placement; cycles fail closed. Unplaced targets are unknown. Closed-container contents are not automatically visible.

Remembered names come from observation snapshots, not current hidden rows. A hidden departure or rename must not change the narrator projection. Never-seen doors are absent from the narrator projection without altering `Game::exits` or movement eligibility. The full saved room description is neither rewritten nor inserted into the view block.

## Integration still required

Before enabling the profile: wire creation, journalled movement/turn commands, NPC movement, observation-time event capture, all narration/arrival/look/notice/revisit consumers, target offering, doctor diagnostics and host snapshot/fork handling. Door memories also need to preserve observed portal geometry when world connections can be rearranged; a hidden rearrangement must not leak a new bearing. Combat rules must remain unchanged. Do not use this foundation alone as a feature switch.

Free tests currently cover both arms of the worked L, opposite facing, rectangles, side visibility, exact corner grazing, partial doorway extent, inward entry, large-coordinate geometry, floor-valid routes, state serialization, no legacy backfill, unknown positions, attachment inheritance, and hidden-state projection invariance.
