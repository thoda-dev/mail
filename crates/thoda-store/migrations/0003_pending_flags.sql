-- Marquages lu / non lu faits dans l'appli et pas encore reçus par le serveur : rejoués à chaque passe, ils protègent l'état local jusque-là.
CREATE TABLE pending_flags (
    message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    seen       INTEGER NOT NULL
);
