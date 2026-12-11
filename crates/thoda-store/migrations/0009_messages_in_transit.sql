-- Messages en cours de déplacement : sans emplacement jusqu'à la lecture du dossier d'arrivée, ils ne doivent pas être nettoyés avec leur cache.
CREATE TABLE messages_in_transit (
    message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    since      INTEGER NOT NULL DEFAULT (unixepoch())
);
