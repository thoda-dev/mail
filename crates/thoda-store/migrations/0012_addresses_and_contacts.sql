-- Adresses d'envoi d'un compte en plus de la principale (alias, domaine perso…). Ce qui en part est à moi. Adresses en minuscules.
CREATE TABLE account_addresses (
    id           INTEGER PRIMARY KEY,
    account_id   INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    email        TEXT    NOT NULL,
    display_name TEXT,
    UNIQUE (account_id, email)
);

-- Carnet d'adresses, commun à tous les comptes. Une adresse (en minuscules) n'appartient qu'à un contact.
CREATE TABLE contacts (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE contact_addresses (
    contact_id INTEGER NOT NULL REFERENCES contacts (id) ON DELETE CASCADE,
    email      TEXT    NOT NULL UNIQUE,
    position   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX contact_addresses_contact ON contact_addresses (contact_id, position);

-- Suggestions de destinataires : ce que j'ai envoyé.
CREATE INDEX messages_from_me ON messages (account_id, date) WHERE is_from_me = 1;
