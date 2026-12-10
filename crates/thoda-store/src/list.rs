//! Requêtes de la liste principale (modes Fils et Lignes).

use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::Row;
use thoda_core::{AccountId, MessageId, ThreadId};

use crate::ingest::sender_label;
use crate::{Result, Store, visible_message};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ListMode {
    /// Une ligne par fil.
    #[default]
    Threads,
    /// Une ligne par message.
    Lines,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    /// Comptes à afficher (None : tous).
    pub accounts: Option<Vec<AccountId>>,
    pub unread_only: bool,
    pub mode: ListMode,
    /// Fil ouvert : reste visible en mode Non lus tant qu'il a le focus.
    pub keep_thread: Option<ThreadId>,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ListRow {
    pub thread_id: ThreadId,
    /// Renseigné en mode Lignes.
    pub message_id: Option<MessageId>,
    pub account_id: AccountId,
    pub account_label: String,
    pub account_color: String,
    pub senders: Vec<String>,
    pub message_count: i64,
    pub subject: String,
    pub snippet: String,
    /// Badges de dossier.
    pub folders: Vec<String>,
    /// Secondes Unix.
    pub date: i64,
    pub unread: bool,
    pub from_me: bool,
}

/// Badges de dossier (tableau JSON) des messages `fm` qui vérifient `$scope`.
/// La boîte de réception vient en premier, puis les autres par ordre alphabétique.
macro_rules! folders_of {
    ($scope:literal) => {
        concat!(
            "(SELECT json_group_array(name) FROM (
                 SELECT DISTINCT f.display_name AS name, f.role = 'inbox' AS is_inbox
                 FROM messages fm JOIN message_locations l ON l.message_id = fm.id
                 JOIN folders f ON f.id = l.folder_id
                 WHERE ",
            $scope,
            " AND (f.role IS NULL OR f.role NOT IN ('trash', 'junk', 'all'))
                 ORDER BY is_inbox DESC, name))"
        )
    };
}

impl Store {
    pub async fn list_rows(&self, q: &ListQuery) -> Result<Vec<ListRow>> {
        let accounts = q.accounts.as_ref().map(serde_json::to_string).transpose()?;
        let limit = if q.limit == 0 { 500 } else { q.limit };
        match q.mode {
            ListMode::Threads => self.list_threads(q, accounts, limit).await,
            ListMode::Lines => self.list_lines(q, accounts, limit).await,
        }
    }

    async fn list_threads(
        &self,
        q: &ListQuery,
        accounts: Option<String>,
        limit: u32,
    ) -> Result<Vec<ListRow>> {
        let sql = concat!(
            "SELECT t.id, t.account_id, a.label, a.color, t.participants_json, t.message_count, t.subject,
                 t.snippet, t.last_date, t.unread_count, ",
            folders_of!("fm.thread_id = t.id"),
            " AS folders_json
             FROM threads t JOIN accounts a ON a.id = t.account_id
             WHERE t.message_count > 0
               AND (?1 IS NULL OR t.account_id IN (SELECT value FROM json_each(?1)))
               AND (?2 = 0 OR t.unread_count > 0 OR t.id = ?3)
             ORDER BY t.last_date DESC, t.id DESC
             LIMIT ?4"
        );
        let rows = sqlx::query(sql)
            .bind(accounts)
            .bind(q.unread_only)
            .bind(q.keep_thread)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ListRow {
                    thread_id: r.get("id"),
                    message_id: None,
                    account_id: r.get("account_id"),
                    account_label: r.get("label"),
                    account_color: r.get("color"),
                    senders: serde_json::from_str(r.get("participants_json"))?,
                    message_count: r.get("message_count"),
                    subject: r.get("subject"),
                    snippet: r.get("snippet"),
                    folders: parse_folders(r.get("folders_json"))?,
                    date: r.get("last_date"),
                    unread: r.get::<i64, _>("unread_count") > 0,
                    from_me: false,
                })
            })
            .collect()
    }

    async fn list_lines(&self, q: &ListQuery, accounts: Option<String>, limit: u32) -> Result<Vec<ListRow>> {
        let sql = concat!(
            "SELECT m.id, m.thread_id, m.account_id, a.label, a.color, m.from_name, m.from_addr, m.is_from_me,
                 m.subject, m.snippet, m.date, m.is_unread, ",
            folders_of!("fm.id = m.id"),
            " AS folders_json
             FROM messages m JOIN accounts a ON a.id = m.account_id
             WHERE ",
            visible_message!(),
            "
               AND (?1 IS NULL OR m.account_id IN (SELECT value FROM json_each(?1)))
               AND (?2 = 0 OR m.is_unread = 1 OR m.thread_id = ?3)
             ORDER BY m.date DESC, m.id DESC
             LIMIT ?4"
        );
        let rows = sqlx::query(sql)
            .bind(accounts)
            .bind(q.unread_only)
            .bind(q.keep_thread)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter()
            .map(|r| {
                let from_me: bool = r.get("is_from_me");
                Ok(ListRow {
                    thread_id: r.get("thread_id"),
                    message_id: Some(r.get("id")),
                    account_id: r.get("account_id"),
                    account_label: r.get("label"),
                    account_color: r.get("color"),
                    senders: vec![sender_label(r.get("from_name"), r.get("from_addr"), from_me)],
                    message_count: 1,
                    subject: r.get("subject"),
                    snippet: r.get("snippet"),
                    folders: parse_folders(r.get("folders_json"))?,
                    date: r.get("date"),
                    unread: r.get("is_unread"),
                    from_me,
                })
            })
            .collect()
    }

    /// Nombre de fils non lus dans les comptes donnés (None : tous).
    pub async fn unread_thread_count(&self, accounts: Option<&[AccountId]>) -> Result<i64> {
        let accounts = accounts.map(serde_json::to_string).transpose()?;
        let n = sqlx::query_scalar(
            "SELECT COUNT(*) FROM threads t WHERE t.message_count > 0 AND t.unread_count > 0
             AND (?1 IS NULL OR t.account_id IN (SELECT value FROM json_each(?1)))",
        )
        .bind(accounts)
        .fetch_one(&self.pool)
        .await?;
        Ok(n)
    }
}

fn parse_folders(raw: Option<String>) -> Result<Vec<String>> {
    Ok(match raw {
        Some(s) => serde_json::from_str(&s)?,
        None => Vec::new(),
    })
}
