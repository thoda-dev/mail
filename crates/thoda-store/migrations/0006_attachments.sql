-- Pièces jointes : leur rang dans la source, pour les relire à l'ouverture. Les messages qui en ont sont retéléchargés à leur prochaine ouverture pour en dresser la liste, affichés tels quels en attendant.
ALTER TABLE attachments ADD COLUMN part_index INTEGER NOT NULL DEFAULT 0;
UPDATE messages SET fetch_state = 'headers' WHERE has_attachments = 1 AND fetch_state = 'full';
