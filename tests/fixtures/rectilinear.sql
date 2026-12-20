-- Dedicated offline shape sweep, applied to the gate fixture's schema and cast.
-- No old world fixture is changed, and no model is called.
ALTER TABLE locations ADD COLUMN floor_shape json;
ALTER TABLE stories ADD COLUMN layout_profile varchar;
INSERT INTO schema_migrations VALUES ('20261219000000');
UPDATE stories SET layout_profile = 'rectilinear_v1';
INSERT INTO locations (id, name, story_id, width, depth, created_at, updated_at)
VALUES (1000000004, 'The Old House', 1000000001, 8, 8, '2026-12-19 00:00:00', '2026-12-19 00:00:00');
UPDATE locations SET parent_location_id=1000000004, x=0, y=0, z=0, width=8, depth=8
WHERE id IN (1000000001,1000000002,1000000003);
UPDATE locations SET name='The Crooked Hall',
  description='A bare stone hall bends around the back room.',
  teaser='A room inside The Old House, with an L-shaped floor occupying 44 square paces on storey 0.',
  floor_shape='{"version":1,"type":"orthogonal_polygon","vertices":[[0,0],[8,0],[8,3],[4,3],[4,8],[0,8]]}'
WHERE id=1000000001;
UPDATE locations SET name='The Back Room', x=4, y=3, width=4, depth=5 WHERE id=1000000002;
UPDATE locations SET name='The Upper Hall', z=1,
  floor_shape='{"version":1,"type":"orthogonal_polygon","vertices":[[0,0],[8,0],[8,3],[4,3],[4,8],[0,8]]}'
WHERE id=1000000003;
UPDATE location_connections SET hazard=NULL, hazard_die=NULL, distance='adjacent', time_to_travel='about a minute';
UPDATE location_connections SET location_id=1000000001, travel_method='taking stairs' WHERE id=1000000003;
UPDATE location_connections SET connected_location_id=1000000001, travel_method='taking stairs' WHERE id=1000000004;
UPDATE characters SET x=1,y=1,location_id=1000000001,hostile=0;
UPDATE characters SET is_companion=1 WHERE fullname='Maren';
-- This fixture's throw die is 15: make the lift pass so geometry is tested.
UPDATE characters SET strength=21 WHERE fullname='Cal';
UPDATE universes SET gravity='ordinary';
UPDATE items SET x=2,y=2 WHERE character_id IS NULL;
