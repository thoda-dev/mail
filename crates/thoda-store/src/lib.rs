//! Cache local de Thoda Mail : SQLite (WAL) + FTS5.
//!
//! SQLite est la seule source de vérité de l'interface : la synchro y écrit,
//! le front relit via les commandes Tauri après chaque événement.

mod accounts;
mod ingest;
mod list;
mod settings;

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub use list::{ListMode, ListQuery, ListRow};

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("base de données : {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration : {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("JSON : {0}")]
    Json(#[from] serde_json::Error),
    #[error("introuvable : {0}")]
    NotFound(&'static str),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Accès au cache. Clonable à moindre coût (le pool est partagé).
#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    /// Ouvre (ou crée) la base et applique les migrations.
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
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
        Ok(Self { pool })
    }

    /// Transaction d'écriture. `BEGIN IMMEDIATE` prend le verrou d'écriture dès le début :
    /// une transaction qui lit puis écrit échouerait sinon (SQLITE_BUSY) quand plusieurs
    /// comptes se synchronisent en parallèle, sans que `busy_timeout` puisse l'attendre.
    pub(crate) async fn write_tx(&self) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

/// Condition SQL « ce message est visible dans la liste » (hors Corbeille, Spam,
/// « Tous les messages »), pour un message aliasé `m`. Macro plutôt que constante
/// pour composer des requêtes littérales avec `concat!`.
macro_rules! visible_message {
    () => {
        "EXISTS (SELECT 1 FROM message_locations l JOIN folders f ON f.id = l.folder_id \
         WHERE l.message_id = m.id AND (f.role IS NULL OR f.role NOT IN ('trash', 'junk', 'all')))"
    };
}
pub(crate) use visible_message;

#[cfg(test)]
mod tests;
