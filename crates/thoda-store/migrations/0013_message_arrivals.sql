-- Ordre d'arrivée des messages, jamais réutilisé (AUTOINCREMENT) : un identifiant de message libéré peut être repris par SQLite, pas un rang d'arrivée.
CREATE TABLE message_arrivals (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id INTEGER NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE
);

INSERT INTO message_arrivals (message_id) SELECT id FROM messages ORDER BY id;

CREATE TRIGGER message_arrival AFTER INSERT ON messages BEGIN
    INSERT OR REPLACE INTO message_arrivals (message_id) VALUES (new.id);
END;
