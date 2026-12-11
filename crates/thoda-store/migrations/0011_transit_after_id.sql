-- Plus grand identifiant de message au départ d'un déplacement : une copie relue à l'arrivée est forcément plus récente.
ALTER TABLE messages_in_transit ADD COLUMN after_id INTEGER NOT NULL DEFAULT 0;
