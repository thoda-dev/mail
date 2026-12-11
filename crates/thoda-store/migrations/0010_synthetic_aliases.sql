-- Un message sans Message-ID est reconnu par l'identifiant tiré d'un de ses emplacements. Copié ailleurs par l'appli (Gmail : remis dans la boîte de réception), il garde aussi celui de sa copie, pour être retrouvé quand ce dossier est relu.
CREATE TABLE synthetic_aliases (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    alias      TEXT    NOT NULL,
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    PRIMARY KEY (account_id, alias)
);
