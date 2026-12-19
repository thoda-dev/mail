//! Cache local de Thoda Mail : SQLite (WAL) + FTS5, seule source de vérité de l'interface. La synchro y écrit, le front le relit après chaque événement.

mod accounts;
mod addresses;
mod contacts;
mod ingest;
mod list;
mod moves;
mod notify;
mod read;
mod reply;
mod search;
mod settings;

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Sqlite, SqlitePool, Transaction};
use thoda_core::AccountId;

pub use addresses::AccountAddress;
pub use contacts::{Contact, ContactId, RecipientSuggestion};
pub use list::{ListFilter, ListMode, ListQuery, ListRow, MonthCount};
pub use moves::{MAX_MOVE_BATCH, MoveBatch};
pub use notify::NewMail;
pub use read::{
    MessageSource, MessageSummary, PendingFlags, QuoteKind, StoredBody, StoredQuote, ThreadDraft, ThreadView,
};
pub use reply::ReplyTarget;
pub use search::{SearchHit, SearchQuery};

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Sans attribut `#[error]`, `thiserror` ne fournit que `Error` et les `From` : l'affichage, traduit, est écrit à la main ci-dessous.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    Sqlx(#[from] sqlx::Error),
    Migrate(#[from] sqlx::migrate::MigrateError),
    Json(#[from] serde_json::Error),
    NotFound(&'static str),
    /// Refus à montrer tel quel.
    Refused(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use thoda_core::{Lang, lang, tr};
        match self {
            StoreError::Sqlx(e) => f.write_str(&tr!("base de données : {e}", "database: {e}")),
            StoreError::Migrate(e) => f.write_str(&tr!("migration : {e}", "migration: {e}")),
            StoreError::Json(e) => f.write_str(&tr!("JSON : {e}", "JSON: {e}")),
            StoreError::NotFound(what) => {
                let what = match (lang(), *what) {
                    (Lang::En, "compte") => "account",
                    (Lang::En, "type de compte") => "account type",
                    (Lang::En, "message") => "message",
                    (Lang::En, "fil") => "thread",
                    (Lang::En, "adresse") => "address",
                    (Lang::En, "contact") => "contact",
                    _ => what,
                };
                f.write_str(&tr!("introuvable : {what}", "not found: {what}"))
            }
            StoreError::Refused(e) => f.write_str(e),
        }
    }
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Accès au cache. Clonable à moindre coût (le pool est partagé).
#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    /// Un seul écrivain à la fois : les autres attendent leur tour ici, sans limite, plutôt que d'échouer en « database is locked » au bout de `busy_timeout`.
    writer: Arc<tokio::sync::Mutex<()>>,
    /// Un verrou par compte, entre les marquages envoyés au serveur et les deltas de la synchro : voir [`Store::flags_turn`].
    flag_turns: Arc<std::sync::Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>>,
}

impl Store {
    /// Ouvre (ou crée) la base et applique les migrations.
    pub async fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, Duration::from_secs(5)).await
    }

    pub(crate) async fn open_with(path: &Path, busy_timeout: Duration) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(busy_timeout);
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await?;
        Self::init(pool).await
    }

    /// Base en mémoire, pour les tests.
    pub async fn open_in_memory() -> Result<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        // Une seule connexion : chaque connexion en mémoire aurait sa propre base.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        Self::init(pool).await
    }

    async fn init(pool: SqlitePool) -> Result<Self> {
        MIGRATOR.run(&pool).await?;
        Ok(Self {
            pool,
            writer: Arc::default(),
            flag_turns: Arc::default(),
        })
    }

    /// Tour d'un compte pour envoyer ses marquages au serveur, ou pour lire puis ranger un delta. Sans lui, un marquage acquitté entre la lecture d'un delta et son rangement serait défait par l'état d'avant.
    pub async fn flags_turn(&self, account: AccountId) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = self
            .flag_turns
            .lock()
            .expect("verrou des marquages")
            .entry(account)
            .or_default()
            .clone();
        turn.lock_owned().await
    }

    /// Transaction d'écriture, après les écrivains précédents. `BEGIN IMMEDIATE` prend le verrou de SQLite dès le début : une transaction qui lit puis écrit échouerait sinon face à un autre processus.
    pub(crate) async fn write_tx(&self) -> Result<WriteTx> {
        let turn = self.writer.clone().lock_owned().await;
        let tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Ok(WriteTx { tx, _turn: turn })
    }

    /// Tour d'écriture pour une requête seule, hors transaction.
    pub(crate) async fn write_turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.writer.lock().await
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

/// Transaction d'écriture qui garde le tour d'écriture jusqu'à sa fin.
pub(crate) struct WriteTx {
    tx: Transaction<'static, Sqlite>,
    _turn: tokio::sync::OwnedMutexGuard<()>,
}

impl WriteTx {
    pub(crate) async fn commit(self) -> Result<()> {
        Ok(self.tx.commit().await?)
    }
}

impl Deref for WriteTx {
    type Target = Transaction<'static, Sqlite>;
    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

impl DerefMut for WriteTx {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.tx
    }
}

/// Condition SQL « ce message est visible dans la liste » pour un message aliasé `m` : hors Corbeille et Spam ; « Tous les messages » (Gmail) ne compte que pour ce qui n'est ni dans la Corbeille ni dans le Spam. Un brouillon n'est pas un message du fil : il a son propre filtre ([`draft_message`]). Macro pour composer des requêtes littérales avec `concat!`.
macro_rules! visible_message {
    () => {
        "((EXISTS (SELECT 1 FROM message_locations l JOIN folders f ON f.id = l.folder_id WHERE l.message_id = m.id AND (f.role IS NULL OR f.role NOT IN ('trash', 'junk', 'all'))) OR (EXISTS (SELECT 1 FROM message_locations l JOIN folders f ON f.id = l.folder_id WHERE l.message_id = m.id AND f.role = 'all') AND NOT EXISTS (SELECT 1 FROM message_locations l JOIN folders f ON f.id = l.folder_id WHERE l.message_id = m.id AND f.role IN ('trash', 'junk'))))
          AND NOT EXISTS (SELECT 1 FROM message_locations dl JOIN folders df ON df.id = dl.folder_id WHERE dl.message_id = m.id AND df.role = 'drafts'))"
    };
}
pub(crate) use visible_message;

/// Message `m` rangé dans les brouillons, hors Corbeille et Spam.
macro_rules! draft_message {
    () => {
        "(EXISTS (SELECT 1 FROM message_locations dl JOIN folders df ON df.id = dl.folder_id WHERE dl.message_id = m.id AND df.role = 'drafts')
          AND NOT EXISTS (SELECT 1 FROM message_locations hl JOIN folders hf ON hf.id = hl.folder_id WHERE hl.message_id = m.id AND hf.role IN ('trash', 'junk')))"
    };
}
pub(crate) use draft_message;

/// Fil `t` archivé : aucun de ses messages dans la boîte de réception, et au moins un dans les archives. Chez Gmail, un message archivé n'est plus que dans « Tous les messages », avec ses éventuels libellés ; ceux de Envoyés et Brouillons n'en sont pas, ni ceux masqués par le spam ou la corbeille.
macro_rules! archived_thread {
    () => {
        "(NOT EXISTS (SELECT 1 FROM messages am JOIN message_locations al ON al.message_id = am.id JOIN folders af ON af.id = al.folder_id WHERE am.thread_id = t.id AND af.role = 'inbox')
          AND EXISTS (SELECT 1 FROM messages am JOIN message_locations al ON al.message_id = am.id JOIN folders af ON af.id = al.folder_id WHERE am.thread_id = t.id AND (af.role = 'archive' OR (af.role = 'all' AND NOT EXISTS (SELECT 1 FROM message_locations bl JOIN folders bf ON bf.id = bl.folder_id WHERE bl.message_id = am.id AND bf.role IN ('sent', 'drafts'))))
              AND NOT EXISTS (SELECT 1 FROM message_locations hl JOIN folders hf ON hf.id = hl.folder_id WHERE hl.message_id = am.id AND hf.role IN ('trash', 'junk'))))"
    };
}
pub(crate) use archived_thread;

/// Message `m` archivé, au sens de [`archived_thread`].
macro_rules! archived_message {
    () => {
        "(NOT EXISTS (SELECT 1 FROM message_locations al JOIN folders af ON af.id = al.folder_id WHERE al.message_id = m.id AND af.role = 'inbox')
          AND (EXISTS (SELECT 1 FROM message_locations al JOIN folders af ON af.id = al.folder_id WHERE al.message_id = m.id AND af.role = 'archive')
               OR (EXISTS (SELECT 1 FROM message_locations al JOIN folders af ON af.id = al.folder_id WHERE al.message_id = m.id AND af.role = 'all')
                   AND NOT EXISTS (SELECT 1 FROM message_locations al JOIN folders af ON af.id = al.folder_id WHERE al.message_id = m.id AND af.role IN ('sent', 'drafts'))))
          AND NOT EXISTS (SELECT 1 FROM message_locations al JOIN folders af ON af.id = al.folder_id WHERE al.message_id = m.id AND af.role IN ('trash', 'junk')))"
    };
}
pub(crate) use archived_message;

#[cfg(test)]
mod tests;
