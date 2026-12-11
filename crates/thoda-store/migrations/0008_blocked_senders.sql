-- Expéditeurs bloqués : leurs messages partent dans le spam à chaque synchro, quel que soit le compte.
CREATE TABLE blocked_senders (
    address    TEXT    PRIMARY KEY,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
