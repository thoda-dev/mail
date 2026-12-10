//! Rangement des messages synchronisés : déduplication, threading, index FTS
//! et recalcul des agrégats de fils.

use std::collections::BTreeSet;

use sqlx::{Row, Sqlite, Transaction};
use thoda_core::threading::{clean_message_id, has_reply_prefix, normalize_subject};
use thoda_core::{Account, FolderDelta, FolderId, IncomingMessage, SyncCursor, ThreadId};

use crate::{Result, Store, visible_message};

/// Fenêtre du repli sur l'objet : au-delà, deux messages de même objet ne sont pas rattachés.
const SUBJECT_FALLBACK_WINDOW: i64 = 30 * 24 * 3600;
const SNIPPET_LEN: usize = 200;

impl Store {
    /// Applique le résultat d'une synchro de dossier : messages nouveaux ou modifiés,
    /// emplacements disparus et nouveau curseur, dans une seule transaction. Renvoie les fils
    /// touchés.
    ///
    /// Tout ou rien : si une écriture échoue, rien n'est validé et la tentative suivante
    /// rejoue le même delta, fils touchés compris. Validés séparément, une suppression passée
    /// suivie d'un curseur refusé ne serait plus jamais signalée à l'affichage.
    pub async fn apply_delta(
        &self,
        account: &Account,
        folder: FolderId,
        delta: &FolderDelta,
    ) -> Result<BTreeSet<ThreadId>> {
        let mut tx = self.write_tx().await?;
        let mut touched = BTreeSet::new();
        for msg in &delta.upserts {
            touched.extend(ingest_one(&mut tx, account, folder, msg).await?);
        }
        touched.extend(remove_in(&mut tx, folder, &delta.removed).await?);
        refresh_threads(&mut tx, &touched).await?;
        write_cursor(&mut tx, folder, &delta.cursor).await?;
        tx.commit().await?;
        Ok(touched)
    }

    /// Range des messages d'un dossier. Renvoie les fils touchés.
    pub async fn ingest(
        &self,
        account: &Account,
        folder: FolderId,
        messages: &[IncomingMessage],
    ) -> Result<BTreeSet<ThreadId>> {
        let mut touched = BTreeSet::new();
        if messages.is_empty() {
            return Ok(touched);
        }
        let mut tx = self.write_tx().await?;
        for msg in messages {
            touched.extend(ingest_one(&mut tx, account, folder, msg).await?);
        }
        refresh_threads(&mut tx, &touched).await?;
        tx.commit().await?;
        Ok(touched)
    }

    /// Retire des emplacements disparus d'un dossier. Les messages qui n'ont plus
    /// aucun emplacement sont nettoyés par [`Store::gc_orphans`].
    pub async fn remove_locations(
        &self,
        folder: FolderId,
        remote_ids: &[String],
    ) -> Result<BTreeSet<ThreadId>> {
        if remote_ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut tx = self.write_tx().await?;
        let touched = remove_in(&mut tx, folder, remote_ids).await?;
        refresh_threads(&mut tx, &touched).await?;
        tx.commit().await?;
        Ok(touched)
    }

    /// Supprime les messages sans emplacement (à lancer en fin de passe de synchro,
    /// pour qu'un déplacement entre deux dossiers ne perde pas le cache).
    pub async fn gc_orphans(&self, account: &Account) -> Result<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT m.id FROM messages m WHERE m.account_id = ?1
             AND NOT EXISTS (SELECT 1 FROM message_locations l WHERE l.message_id = m.id))",
        )
        .bind(account.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM messages WHERE account_id = ?1
             AND NOT EXISTS (SELECT 1 FROM message_locations l WHERE l.message_id = messages.id)",
        )
        .bind(account.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM threads WHERE account_id = ?1
             AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = threads.id)",
        )
        .bind(account.id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Retire des emplacements, sans recalculer les fils : à l'appelant de le faire.
async fn remove_in(
    tx: &mut Transaction<'_, Sqlite>,
    folder: FolderId,
    remote_ids: &[String],
) -> Result<BTreeSet<ThreadId>> {
    if remote_ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let ids = serde_json::to_string(remote_ids)?;
    let threads: Vec<ThreadId> = sqlx::query_scalar(
        "SELECT DISTINCT m.thread_id FROM message_locations l JOIN messages m ON m.id = l.message_id
         WHERE l.folder_id = ?1 AND l.remote_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(folder)
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM message_locations WHERE folder_id = ?1 AND remote_id IN (SELECT value FROM json_each(?2))")
        .bind(folder)
        .bind(&ids)
        .execute(&mut **tx)
        .await?;
    Ok(threads.into_iter().collect())
}

async fn write_cursor(tx: &mut Transaction<'_, Sqlite>, folder: FolderId, cursor: &SyncCursor) -> Result<()> {
    sqlx::query(
        "UPDATE folders SET uidvalidity = ?1, uidnext = ?2, highestmodseq = ?3, sync_token = ?4,
         last_sync_at = unixepoch() WHERE id = ?5",
    )
    .bind(cursor.uidvalidity)
    .bind(cursor.uidnext)
    .bind(cursor.highestmodseq)
    .bind(&cursor.token)
    .bind(folder)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn ingest_one(
    tx: &mut Transaction<'static, Sqlite>,
    account: &Account,
    folder: FolderId,
    msg: &IncomingMessage,
) -> Result<Vec<ThreadId>> {
    let mut message_id = clean_message_id(&msg.message_id);
    if message_id.is_empty() {
        // Message sans Message-ID : identifiant stable dérivé de son emplacement.
        message_id = format!("thoda-{}-{}-{}", account.id, folder, msg.remote_id);
    }

    // Déjà connu (même message dans un autre dossier, ou flags modifiés) ?
    if let Some(row) = sqlx::query(
        "SELECT id, thread_id, fetch_state FROM messages WHERE account_id = ?1 AND message_id_hdr = ?2",
    )
    .bind(account.id)
    .bind(&message_id)
    .fetch_optional(&mut **tx)
    .await?
    {
        let id: i64 = row.get("id");
        let thread: ThreadId = row.get("thread_id");
        sqlx::query("UPDATE messages SET is_unread = ?1 WHERE id = ?2")
            .bind(msg.is_unread)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        let mut touched = vec![thread];
        touched.extend(insert_location(tx, id, folder, &msg.remote_id).await?);
        // Connu par ses seuls en-têtes et le corps arrive maintenant : on le complète.
        if row.get::<String, _>("fetch_state") == "headers"
            && let Some(body) = body_text(msg)
        {
            write_body(tx, id, msg, &body).await?;
            index_message(tx, id, msg, Some(&body)).await?;
        }
        return Ok(touched);
    }

    let subject_norm = normalize_subject(&msg.subject);
    let mut refs: Vec<String> = msg.references.iter().map(|r| clean_message_id(r)).collect();
    if let Some(parent) = msg.in_reply_to.as_deref().map(clean_message_id)
        && !refs.contains(&parent)
    {
        refs.push(parent);
    }
    refs.retain(|r| !r.is_empty() && *r != message_id);

    let thread = find_or_create_thread(tx, account, msg, &message_id, &refs, &subject_norm).await?;

    let is_from_me = msg.from.email.eq_ignore_ascii_case(&account.email);
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO messages (account_id, thread_id, message_id_hdr, in_reply_to, subject, subject_norm,
             from_name, from_addr, to_json, cc_json, date, is_unread, is_from_me, has_attachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         RETURNING id",
    )
    .bind(account.id)
    .bind(thread)
    .bind(&message_id)
    .bind(msg.in_reply_to.as_deref().map(clean_message_id))
    .bind(&msg.subject)
    .bind(&subject_norm)
    .bind(&msg.from.name)
    .bind(&msg.from.email)
    .bind(serde_json::to_string(&msg.to)?)
    .bind(serde_json::to_string(&msg.cc)?)
    .bind(msg.date)
    .bind(msg.is_unread)
    .bind(is_from_me)
    .bind(msg.has_attachments)
    .fetch_one(&mut **tx)
    .await?;

    for (position, r) in refs.iter().enumerate() {
        sqlx::query("INSERT INTO message_refs (message_id, ref_msgid, position) VALUES (?1, ?2, ?3)")
            .bind(id)
            .bind(r)
            .bind(position as i64)
            .execute(&mut **tx)
            .await?;
    }
    let mut touched = vec![thread];
    touched.extend(insert_location(tx, id, folder, &msg.remote_id).await?);

    let body = body_text(msg);
    if let Some(body) = &body {
        write_body(tx, id, msg, body).await?;
    }
    index_message(tx, id, msg, body.as_deref()).await?;

    Ok(touched)
}

/// Texte du corps : la partie texte brut, sinon le HTML grossièrement converti.
fn body_text(msg: &IncomingMessage) -> Option<String> {
    msg.text_plain
        .clone()
        .or_else(|| msg.html.as_deref().map(strip_html))
}

/// Enregistre le corps d'un message et en déduit son aperçu.
async fn write_body(
    tx: &mut Transaction<'static, Sqlite>,
    id: i64,
    msg: &IncomingMessage,
    body: &str,
) -> Result<()> {
    sqlx::query("UPDATE messages SET snippet = ?1, fetch_state = 'full', has_attachments = ?2 WHERE id = ?3")
        .bind(snippet_of(body))
        .bind(msg.has_attachments)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    // Les champs useful_text / quoted_text seront remplis par la détection des citations (jalon 3).
    sqlx::query(
        "INSERT INTO message_bodies (message_id, text_plain, html_raw, useful_text) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (message_id) DO UPDATE SET text_plain = excluded.text_plain,
             html_raw = excluded.html_raw, useful_text = excluded.useful_text",
    )
    .bind(id)
    .bind(&msg.text_plain)
    .bind(&msg.html)
    .bind(body)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// (Ré)indexe un message pour la recherche plein texte.
async fn index_message(
    tx: &mut Transaction<'static, Sqlite>,
    id: i64,
    msg: &IncomingMessage,
    body: Option<&str>,
) -> Result<()> {
    sqlx::query("DELETE FROM messages_fts WHERE rowid = ?1")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    let sender = format!("{} {}", msg.from.name.as_deref().unwrap_or(""), msg.from.email);
    sqlx::query("INSERT INTO messages_fts (rowid, subject, sender, body) VALUES (?1, ?2, ?3, ?4)")
        .bind(id)
        .bind(&msg.subject)
        .bind(sender.trim())
        .bind(body.unwrap_or(""))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Range un message à un emplacement distant. Si cet emplacement désignait un autre
/// message (UID réattribué…), renvoie le fil de l'ancien occupant, à recalculer.
async fn insert_location(
    tx: &mut Transaction<'static, Sqlite>,
    message: i64,
    folder: FolderId,
    remote_id: &str,
) -> Result<Option<ThreadId>> {
    let previous: Option<ThreadId> = sqlx::query_scalar(
        "SELECT m.thread_id FROM message_locations l JOIN messages m ON m.id = l.message_id
         WHERE l.folder_id = ?1 AND l.remote_id = ?2 AND l.message_id != ?3",
    )
    .bind(folder)
    .bind(remote_id)
    .bind(message)
    .fetch_optional(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO message_locations (message_id, folder_id, remote_id, uid) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (folder_id, remote_id) DO UPDATE SET message_id = excluded.message_id",
    )
    .bind(message)
    .bind(folder)
    .bind(remote_id)
    .bind(remote_id.parse::<i64>().ok())
    .execute(&mut **tx)
    .await?;
    Ok(previous)
}

/// Trouve le fil d'un nouveau message :
/// 1. un message connu qu'il cite (References / In-Reply-To) ;
/// 2. des messages connus qui citent le même ancêtre, ou qui le citent lui (arrivés avant lui) ;
/// 3. en repli, une réponse dont l'objet normalisé correspond à un fil récent.
///
/// Si plusieurs fils sont concernés, ils sont fusionnés.
async fn find_or_create_thread(
    tx: &mut Transaction<'static, Sqlite>,
    account: &Account,
    msg: &IncomingMessage,
    message_id: &str,
    refs: &[String],
    subject_norm: &str,
) -> Result<ThreadId> {
    let mut candidates: Vec<ThreadId> = Vec::new();

    if !refs.is_empty() {
        let found: Vec<ThreadId> = sqlx::query_scalar(
            "SELECT DISTINCT thread_id FROM messages
             WHERE account_id = ?1 AND message_id_hdr IN (SELECT value FROM json_each(?2))",
        )
        .bind(account.id)
        .bind(serde_json::to_string(refs)?)
        .fetch_all(&mut **tx)
        .await?;
        candidates.extend(found);

        // Messages qui citent un même ancêtre, même absent du cache (supprimé, jamais reçu) :
        // ils appartiennent à la même conversation.
        let siblings: Vec<ThreadId> = sqlx::query_scalar(
            "SELECT DISTINCT m.thread_id FROM message_refs r JOIN messages m ON m.id = r.message_id
             WHERE m.account_id = ?1 AND r.ref_msgid IN (SELECT value FROM json_each(?2))",
        )
        .bind(account.id)
        .bind(serde_json::to_string(refs)?)
        .fetch_all(&mut **tx)
        .await?;
        candidates.extend(siblings);
    }

    let children: Vec<ThreadId> = sqlx::query_scalar(
        "SELECT DISTINCT m.thread_id FROM message_refs r JOIN messages m ON m.id = r.message_id
         WHERE m.account_id = ?1 AND r.ref_msgid = ?2",
    )
    .bind(account.id)
    .bind(message_id)
    .fetch_all(&mut **tx)
    .await?;
    candidates.extend(children);
    candidates.sort_unstable();
    candidates.dedup();

    if candidates.is_empty() && is_reply(msg) && !subject_norm.is_empty() {
        // Recherche dans les messages déjà rangés, lot en cours compris : les agrégats
        // des fils (last_date) ne sont recalculés qu'en fin de lot.
        let by_subject: Option<ThreadId> = sqlx::query_scalar(
            // Fenêtre dans les deux sens : l'import peut arriver dans le désordre.
            "SELECT thread_id FROM messages
             WHERE account_id = ?1 AND subject_norm = ?2 AND date BETWEEN ?3 - ?4 AND ?3 + ?4
             ORDER BY ABS(date - ?3) LIMIT 1",
        )
        .bind(account.id)
        .bind(subject_norm)
        .bind(msg.date)
        .bind(SUBJECT_FALLBACK_WINDOW)
        .fetch_optional(&mut **tx)
        .await?;
        candidates.extend(by_subject);
    }

    match candidates.split_first() {
        Some((&keep, others)) => {
            for &other in others {
                sqlx::query("UPDATE messages SET thread_id = ?1 WHERE thread_id = ?2")
                    .bind(keep)
                    .bind(other)
                    .execute(&mut **tx)
                    .await?;
                sqlx::query("DELETE FROM threads WHERE id = ?1")
                    .bind(other)
                    .execute(&mut **tx)
                    .await?;
            }
            Ok(keep)
        }
        None => {
            let id = sqlx::query_scalar(
                "INSERT INTO threads (account_id, subject, subject_norm) VALUES (?1, ?2, ?3) RETURNING id",
            )
            .bind(account.id)
            .bind(&msg.subject)
            .bind(subject_norm)
            .fetch_one(&mut **tx)
            .await?;
            Ok(id)
        }
    }
}

/// Le message se présente comme une réponse ou un transfert (préfixe d'objet ou parent cité).
fn is_reply(msg: &IncomingMessage) -> bool {
    msg.in_reply_to.is_some() || has_reply_prefix(&msg.subject)
}

/// Recalcule les agrégats des fils touchés, sur leurs seuls messages visibles.
pub(crate) async fn refresh_threads(
    tx: &mut Transaction<'static, Sqlite>,
    threads: &BTreeSet<ThreadId>,
) -> Result<()> {
    for &thread in threads {
        let rows = sqlx::query(concat!(
            "SELECT m.subject, m.from_name, m.from_addr, m.is_from_me, m.is_unread, m.date, m.snippet
             FROM messages m WHERE m.thread_id = ?1 AND ",
            visible_message!(),
            " ORDER BY m.date, m.id"
        ))
        .bind(thread)
        .fetch_all(&mut **tx)
        .await?;

        let mut participants: Vec<String> = Vec::new();
        for r in &rows {
            let name = sender_label(r.get("from_name"), r.get("from_addr"), r.get("is_from_me"));
            if !participants.contains(&name) {
                participants.push(name);
            }
        }
        let unread = rows.iter().filter(|r| r.get::<bool, _>("is_unread")).count() as i64;
        let last = rows.last();
        sqlx::query(
            "UPDATE threads SET message_count = ?1, unread_count = ?2, last_date = ?3,
                 participants_json = ?4, snippet = ?5, subject = COALESCE(?6, subject)
             WHERE id = ?7",
        )
        .bind(rows.len() as i64)
        .bind(unread)
        .bind(last.map_or(0, |r| r.get::<i64, _>("date")))
        .bind(serde_json::to_string(&participants)?)
        .bind(last.map_or(String::new(), |r| r.get("snippet")))
        .bind(rows.first().map(|r| r.get::<String, _>("subject")))
        .bind(thread)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Nom affiché d'un expéditeur dans la liste.
pub(crate) fn sender_label(name: Option<String>, addr: String, is_from_me: bool) -> String {
    if is_from_me {
        return "moi".to_owned();
    }
    match name {
        Some(n) if !n.trim().is_empty() => n.trim().to_owned(),
        _ => addr,
    }
}

fn snippet_of(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(SNIPPET_LEN)
        .collect()
}

/// Conversion HTML → texte grossière, suffisante pour l'aperçu et l'index.
/// Le rendu propre (assainissement, mode texte) arrive au jalon 3.
fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_for_snippets() {
        assert_eq!(
            snippet_of(&strip_html("<p>Bonjour&nbsp;<b>Thomas</b></p>")),
            "Bonjour Thomas"
        );
    }
}
