-- Applied after a-turn-at-the-gate.sql and rectilinear.sql. Free sweep only.
ALTER TABLE stories ADD COLUMN perception_profile varchar;
ALTER TABLE stories ADD COLUMN starting_stance json;
ALTER TABLE playthroughs ADD COLUMN perception_profile varchar;
ALTER TABLE playthroughs ADD COLUMN perception_state json;
UPDATE stories SET perception_profile='walls_v1',
  starting_stance='{"room":1000000001,"x":7,"y":1,"heading":"west"}';
UPDATE characters SET x=6,y=1,is_companion=0 WHERE fullname='Maren';
INSERT INTO characters (id,story_id,race_id,fullname,nickname,appearance,location_id,x,y,created_at,updated_at)
VALUES (1000000003,1000000001,1000000001,'Rowe','Rowe','A green coat.',1000000001,1,5,datetime('now'),datetime('now'));
UPDATE items SET name='brass lamp',description='A brass lamp.',x=5,y=1 WHERE id=1000000001;
INSERT INTO items (id,name,description,location_id,x,y,created_at,updated_at)
VALUES (1000000003,'green bag','A green bag.',1000000001,2,5,datetime('now'),datetime('now'));
