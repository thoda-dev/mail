//! Requêtes de la liste principale (modes Fils et Lignes).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::Row;
use thoda_core::{AccountId, Address, MessageId, ThreadId};

use crate::ingest::sender_label;
use crate::{Result, Store, archived_message, archived_thread, draft_message, visible_message};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ListMode {
    /// Une ligne par fil.
    #[default]
    Threads,
    /// Une ligne par message.
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ListFilter {
    #[default]
    All,
    Unread,
    /// Ce que j'ai écrit : les fils où j'ai répondu, ou mes seuls messages en mode Lignes.
    Sent,
    /// Ce qui a quitté la boîte de réception pour les archives. Les autres filtres ne le montrent pas.
    Archived,
    /// Les brouillons, un par ligne quel que soit le mode, absents des autres filtres.
    Drafts,
}

impl ListFilter {
    fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unread => "unread",
            Self::Sent => "sent",
            Self::Archived => "archived",
            Self::Drafts => "drafts",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    /// Comptes à afficher (None : tous).
    pub accounts: Option<Vec<AccountId>>,
    pub filter: ListFilter,
    pub mode: ListMode,
    /// Fil ouvert : reste parmi les non lus (filtre Non lus, ou en tête avec `unread_first`) tant qu'il a le focus.
    pub keep_thread: Option<ThreadId>,
    /// Les non lus en tête, puis les lus, chaque groupe par date.
    #[serde(default)]
    pub unread_first: bool,
    /// Début de la période affichée, inclus (secondes Unix ; None : sans borne).
    #[serde(default)]
    pub since: Option<i64>,
    /// Fin de la période affichée, exclue.
    #[serde(default)]
    pub until: Option<i64>,
    pub limit: u32,
}

/// Lignes d'un mois, en heure locale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonthCount {
    pub year: i32,
    /// De 1 à 12.
    pub month: u32,
    pub count: i64,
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
    /// Le message, ou un message visible du fil, a des pièces jointes.
    pub has_attachments: bool,
    /// Filtre Brouillons : le `Message-ID` du brouillon, qui le reconnaît dans la rédaction en cours.
    pub draft_id: Option<String>,
}

/// Badges de dossier (tableau JSON) des messages `fm` qui vérifient `$scope` : la boîte de réception d'abord, puis l'ordre alphabétique.
macro_rules! folders_of {
    ($scope:literal) => {
        concat!(
            "(SELECT json_group_array(name) FROM (
                 SELECT DISTINCT f.display_name AS name, f.role = 'inbox' AS is_inbox
                 FROM messages fm JOIN message_locations l ON l.message_id = fm.id
                 JOIN folders f ON f.id = l.folder_id
                 WHERE ",
            $scope,
            " AND (f.role IS NULL OR f.role NOT IN ('trash', 'junk', 'all') OR (f.role = 'all' AND NOT EXISTS (SELECT 1 FROM message_locations l2 JOIN folders f2 ON f2.id = l2.folder_id WHERE l2.message_id = fm.id AND (f2.role IS NULL OR f2.role <> 'all'))))
                 ORDER BY is_inbox DESC, name))"
        )
    };
}
pub(crate) use folders_of;

// Les trois portées de la liste partagent leurs paramètres : ?1 comptes, ?2 filtre, ?3 fil maintenu, ?4 et ?5 bornes de la période.

/// Fils `t` du filtre, des comptes et de la période.
macro_rules! thread_scope {
    () => {
        concat!(
            " FROM threads t JOIN accounts a ON a.id = t.account_id
             WHERE t.message_count > 0
               AND (?1 IS NULL OR t.account_id IN (SELECT value FROM json_each(?1)))
               AND (?2 IN ('all', 'archived') OR (?2 = 'unread' AND (t.unread_count > 0 OR t.id = ?3))
                    OR (?2 = 'sent' AND EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = t.id AND m.is_from_me = 1 AND ",
            visible_message!(),
            ")))
               AND (?2 = 'archived') = ",
            archived_thread!(),
            "
               AND (?4 IS NULL OR t.last_date >= ?4) AND (?5 IS NULL OR t.last_date < ?5)"
        )
    };
}

/// Messages `m` du filtre, des comptes et de la période (mode Lignes).
macro_rules! line_scope {
    () => {
        concat!(
            " FROM messages m JOIN accounts a ON a.id = m.account_id
             WHERE ",
            visible_message!(),
            "
               AND (?1 IS NULL OR m.account_id IN (SELECT value FROM json_each(?1)))
               AND (?2 IN ('all', 'archived') OR (?2 = 'unread' AND (m.is_unread = 1 OR m.thread_id = ?3)) OR (?2 = 'sent' AND m.is_from_me = 1))
               AND (?2 = 'archived') = ",
            archived_message!(),
            "
               AND (?4 IS NULL OR m.date >= ?4) AND (?5 IS NULL OR m.date < ?5)"
        )
    };
}

/// Brouillons `m` des comptes et de la période.
macro_rules! draft_scope {
    () => {
        concat!(
            " FROM messages m JOIN accounts a ON a.id = m.account_id
             WHERE ",
            draft_message!(),
            " AND (?1 IS NULL OR m.account_id IN (SELECT value FROM json_each(?1)))
               AND (?4 IS NULL OR m.date >= ?4) AND (?5 IS NULL OR m.date < ?5)"
        )
    };
}

/// Mois local d'une date `$date`, puis le nombre de lignes de chacun.
macro_rules! by_month {
    ($date:literal) => {
        concat!(
            "SELECT CAST(strftime('%Y', ",
            $date,
            ", 'unixepoch', 'localtime') AS INTEGER) AS year, CAST(strftime('%m', ",
            $date,
            ", 'unixepoch', 'localtime') AS INTEGER) AS month, COUNT(*) AS n"
        )
    };
}

macro_rules! month_order {
    () => {
        " GROUP BY year, month ORDER BY year DESC, month DESC"
    };
}

/// Lie les paramètres communs des portées.
macro_rules! bind_scope {
    ($sql:expr, $q:expr, $accounts:expr) => {
        sqlx::query($sql)
            .bind($accounts)
            .bind($q.filter.as_str())
            .bind($q.keep_thread)
            .bind($q.since)
            .bind($q.until)
    };
}

impl Store {
    pub async fn list_rows(&self, q: &ListQuery) -> Result<Vec<ListRow>> {
        let accounts = q.accounts.as_ref().map(serde_json::to_string).transpose()?;
        let limit = if q.limit == 0 { 500 } else { q.limit };
        if q.filter == ListFilter::Drafts {
            return self.list_drafts(q, accounts, limit).await;
        }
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
                 t.snippet, t.last_date, t.unread_count,
                 EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = t.id AND m.has_attachments = 1 AND ",
            visible_message!(),
            ") AS has_attachments, ",
            folders_of!("fm.thread_id = t.id"),
            " AS folders_json",
            thread_scope!(),
            "
             ORDER BY ?7 AND (t.unread_count > 0 OR t.id IS ?3) DESC, t.last_date DESC, t.id DESC
             LIMIT ?6"
        );
        let rows = bind_scope!(sql, q, accounts)
            .bind(limit)
            .bind(q.unread_first)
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
                    has_attachments: r.get("has_attachments"),
                    draft_id: None,
                })
            })
            .collect()
    }

    async fn list_lines(&self, q: &ListQuery, accounts: Option<String>, limit: u32) -> Result<Vec<ListRow>> {
        let sql = concat!(
            "SELECT m.id, m.thread_id, m.account_id, a.label, a.color, m.from_name, m.from_addr, m.is_from_me,
                 m.subject, m.snippet, m.date, m.is_unread, m.has_attachments, ",
            folders_of!("fm.id = m.id"),
            " AS folders_json",
            line_scope!(),
            "
             ORDER BY ?7 AND (m.is_unread = 1 OR m.thread_id IS ?3) DESC, m.date DESC, m.id DESC
             LIMIT ?6"
        );
        let rows = bind_scope!(sql, q, accounts)
            .bind(limit)
            .bind(q.unread_first)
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
                    has_attachments: r.get("has_attachments"),
                    draft_id: None,
                })
            })
            .collect()
    }

    /// Brouillons, du plus récent au plus ancien. À la place des expéditeurs, leurs destinataires ; à la place du nombre de messages, celui du fil auquel ils répondent.
    async fn list_drafts(&self, q: &ListQuery, accounts: Option<String>, limit: u32) -> Result<Vec<ListRow>> {
        let sql = concat!(
            "SELECT m.id, m.thread_id, m.account_id, a.label, a.color, m.message_id_hdr, m.to_json, m.cc_json, m.subject, m.snippet, m.date, m.has_attachments,
                 CASE WHEN m.in_reply_to IS NULL THEN 0
                      ELSE COALESCE((SELECT t.message_count FROM threads t WHERE t.id = m.thread_id), 0) END AS answered",
            draft_scope!(),
            "
             ORDER BY m.date DESC, m.id DESC
             LIMIT ?6"
        );
        let rows = bind_scope!(sql, q, accounts)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter()
            .map(|r| {
                let to: Vec<Address> = serde_json::from_str(r.get("to_json"))?;
                let cc: Vec<Address> = serde_json::from_str(r.get("cc_json"))?;
                let recipients = to
                    .iter()
                    .chain(&cc)
                    .map(|a| match a.name.as_deref().map(str::trim) {
                        Some(name) if !name.is_empty() => name.to_owned(),
                        _ => a.email.clone(),
                    })
                    .collect();
                Ok(ListRow {
                    thread_id: r.get("thread_id"),
                    message_id: Some(r.get("id")),
                    account_id: r.get("account_id"),
                    account_label: r.get("label"),
                    account_color: r.get("color"),
                    senders: recipients,
                    // Messages du fil auquel il répond : aucun pour un nouveau message, c'est-à-dire sans `In-Reply-To` (un objet « Re: » peut le rattacher à un fil sans qu'il y réponde).
                    message_count: r.get("answered"),
                    subject: r.get("subject"),
                    snippet: r.get("snippet"),
                    folders: vec![],
                    date: r.get("date"),
                    unread: false,
                    from_me: true,
                    has_attachments: r.get("has_attachments"),
                    draft_id: Some(r.get("message_id_hdr")),
                })
            })
            .collect()
    }

    /// Nombre de lignes de la requête, sans sa limite.
    pub async fn count_rows(&self, q: &ListQuery) -> Result<i64> {
        let accounts = q.accounts.as_ref().map(serde_json::to_string).transpose()?;
        let sql = match (q.filter, q.mode) {
            (ListFilter::Drafts, _) => concat!("SELECT COUNT(*) AS n", draft_scope!()),
            (_, ListMode::Threads) => concat!("SELECT COUNT(*) AS n", thread_scope!()),
            (_, ListMode::Lines) => concat!("SELECT COUNT(*) AS n", line_scope!()),
        };
        let row = bind_scope!(sql, q, accounts).fetch_one(&self.pool).await?;
        Ok(row.get("n"))
    }

    /// Lignes de la requête par mois, du plus récent au plus ancien, sans sa période ni sa limite.
    pub async fn month_counts(&self, q: &ListQuery) -> Result<Vec<MonthCount>> {
        let accounts = q.accounts.as_ref().map(serde_json::to_string).transpose()?;
        let q = ListQuery {
            since: None,
            until: None,
            ..q.clone()
        };
        let sql = match (q.filter, q.mode) {
            (ListFilter::Drafts, _) => concat!(by_month!("m.date"), draft_scope!(), month_order!()),
            (_, ListMode::Threads) => concat!(by_month!("t.last_date"), thread_scope!(), month_order!()),
            (_, ListMode::Lines) => concat!(by_month!("m.date"), line_scope!(), month_order!()),
        };
        let rows = bind_scope!(sql, q, accounts).fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .map(|r| MonthCount {
                year: r.get::<i64, _>("year") as i32,
                month: r.get::<i64, _>("month") as u32,
                count: r.get("n"),
            })
            .collect())
    }

    /// Nombre de fils non lus dans les comptes donnés (None : tous).
    pub async fn unread_thread_count(&self, accounts: Option<&[AccountId]>) -> Result<i64> {
        let accounts = accounts.map(serde_json::to_string).transpose()?;
        let n = sqlx::query_scalar(concat!(
            "SELECT COUNT(*) FROM threads t WHERE t.message_count > 0 AND t.unread_count > 0
             AND (?1 IS NULL OR t.account_id IN (SELECT value FROM json_each(?1))) AND NOT ",
            archived_thread!()
        ))
        .bind(accounts)
        .fetch_one(&self.pool)
        .await?;
        Ok(n)
    }
}

impl Store {
    /// Fils non lus de chaque compte qui en a.
    pub async fn unread_by_account(&self) -> Result<HashMap<AccountId, i64>> {
        Ok(sqlx::query_as(concat!(
            "SELECT t.account_id, COUNT(*) FROM threads t WHERE t.message_count > 0 AND t.unread_count > 0 AND NOT ",
            archived_thread!(),
            " GROUP BY t.account_id"
        ))
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect())
    }
}

fn parse_folders(raw: Option<String>) -> Result<Vec<String>> {
    Ok(match raw {
        Some(s) => serde_json::from_str(&s)?,
        None => Vec::new(),
    })
}
