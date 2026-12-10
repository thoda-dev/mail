-- Schéma initial de Thoda Mail.
-- Posé en entier dès le jalon 1 pour limiter les migrations des jalons suivants.

CREATE TABLE account_groups (
    id        INTEGER PRIMARY KEY,
    label     TEXT    NOT NULL,
    position  INTEGER NOT NULL DEFAULT 0,
    hotkey    INTEGER UNIQUE CHECK (hotkey BETWEEN 1 AND 9)
);

CREATE TABLE accounts (
    id             INTEGER PRIMARY KEY,
    kind           TEXT    NOT NULL CHECK (kind IN ('imap', 'resend', 'demo')),
    label          TEXT    NOT NULL,
    email          TEXT    NOT NULL,
    display_name   TEXT,
    color          TEXT    NOT NULL,
    group_id       INTEGER REFERENCES account_groups (id) ON DELETE SET NULL,
    position       INTEGER NOT NULL DEFAULT 0,
    -- Serveurs, domaine Resend, filtre d'adresses… Jamais de secret : ils vont dans le trousseau.
    config_json    TEXT    NOT NULL DEFAULT '{}',
    view_mode      TEXT    NOT NULL DEFAULT 'clean' CHECK (view_mode IN ('text', 'clean', 'full')),
    signature_html TEXT,
    created_at     INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (kind, email)
);

CREATE TABLE folders (
    id            INTEGER PRIMARY KEY,
    account_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    remote_name   TEXT    NOT NULL,
    display_name  TEXT    NOT NULL,
    role          TEXT CHECK (role IN ('inbox', 'sent', 'archive', 'drafts', 'trash', 'junk', 'all')),
    -- Curseur de synchro.
    uidvalidity   INTEGER,
    uidnext       INTEGER,
    highestmodseq INTEGER,
    sync_token    TEXT,
    last_sync_at  INTEGER,
    UNIQUE (account_id, remote_name)
);

-- Agrégats dénormalisés, recalculés à chaque changement, pour une liste instantanée.
-- Ils ne comptent que les messages visibles (hors Corbeille, Spam et « Tous les messages »).
CREATE TABLE threads (
    id                INTEGER PRIMARY KEY,
    account_id        INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    subject           TEXT    NOT NULL,
    subject_norm      TEXT    NOT NULL,
    last_date         INTEGER NOT NULL DEFAULT 0,
    message_count     INTEGER NOT NULL DEFAULT 0,
    unread_count      INTEGER NOT NULL DEFAULT 0,
    participants_json TEXT    NOT NULL DEFAULT '[]',
    snippet           TEXT    NOT NULL DEFAULT ''
);
CREATE INDEX threads_list ON threads (account_id, last_date DESC);
CREATE INDEX threads_subject ON threads (account_id, subject_norm);

-- Un message logique par compte ; ses emplacements sont dans message_locations.
CREATE TABLE messages (
    id              INTEGER PRIMARY KEY,
    account_id      INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    thread_id       INTEGER NOT NULL REFERENCES threads (id),
    message_id_hdr  TEXT    NOT NULL,
    in_reply_to     TEXT,
    subject         TEXT    NOT NULL,
    subject_norm    TEXT    NOT NULL,
    from_name       TEXT,
    from_addr       TEXT    NOT NULL,
    to_json         TEXT    NOT NULL DEFAULT '[]',
    cc_json         TEXT    NOT NULL DEFAULT '[]',
    date            INTEGER NOT NULL,
    snippet         TEXT    NOT NULL DEFAULT '',
    is_unread       INTEGER NOT NULL DEFAULT 0,
    is_from_me      INTEGER NOT NULL DEFAULT 0,
    has_attachments INTEGER NOT NULL DEFAULT 0,
    -- 'headers' : en-têtes seulement ; 'full' : corps récupéré et analysé.
    fetch_state     TEXT    NOT NULL DEFAULT 'headers' CHECK (fetch_state IN ('headers', 'full')),
    UNIQUE (account_id, message_id_hdr)
);
CREATE INDEX messages_thread ON messages (thread_id, date);

-- References / In-Reply-To, pour retrouver un fil à partir d'un identifiant cité.
CREATE TABLE message_refs (
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    ref_msgid  TEXT    NOT NULL,
    position   INTEGER NOT NULL,
    PRIMARY KEY (message_id, position)
);
CREATE INDEX message_refs_ref ON message_refs (ref_msgid);

-- Un même message peut se trouver dans plusieurs dossiers : d'où les badges de dossier.
CREATE TABLE message_locations (
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    folder_id  INTEGER NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    remote_id  TEXT    NOT NULL,
    uid        INTEGER,
    modseq     INTEGER,
    PRIMARY KEY (folder_id, remote_id)
);
CREATE INDEX message_locations_message ON message_locations (message_id);

CREATE TABLE message_bodies (
    message_id      INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
    text_plain      TEXT,
    html_raw        TEXT,
    html_clean      TEXT,
    remote_images   INTEGER NOT NULL DEFAULT 0,
    -- Détection des citations (jalon 3) : corps utile, partie citée, statut.
    useful_text     TEXT,
    quoted_text     TEXT,
    quote_kind      TEXT CHECK (quote_kind IN ('reply', 'forward')),
    quote_in_thread INTEGER,
    signature_text  TEXT
);

CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    filename   TEXT,
    mime       TEXT    NOT NULL,
    size       INTEGER NOT NULL DEFAULT 0,
    content_id TEXT,
    is_inline  INTEGER NOT NULL DEFAULT 0,
    local_path TEXT
);
CREATE INDEX attachments_message ON attachments (message_id);

-- Recherche plein texte. Indexe le corps utile (sans les citations) pour éviter les doublons.
-- remove_diacritics 2 : accents et casse ignorés.
CREATE VIRTUAL TABLE messages_fts USING fts5 (
    subject,
    sender,
    body,
    content = '',
    contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE outbox (
    id         INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    raw        BLOB    NOT NULL,
    status     TEXT    NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sending', 'sent', 'failed')),
    error      TEXT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

-- Préférences de l'interface (filtres, comptes cochés, largeur du drawer, canal de mise à jour…).
CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);
