//! Lecture d'une conversation : ses messages, leurs corps, et leur passage à « lu ».

use std::collections::BTreeSet;

use serde::Serialize;
use specta::Type;
use sqlx::Row;
use thoda_core::{AccountId, Address, Attachment, FolderRole, MessageId, RemoteFolder, ThreadId, ViewMode};
pub use thoda_html::quote::QuoteKind;

use crate::ingest::refresh_threads;
use crate::list::folders_of;
use crate::{Result, Store, StoreError, archived_message, archived_thread, draft_message, visible_message};

/// Une conversation ouverte dans le drawer.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    pub id: ThreadId,
    pub account_id: AccountId,
    pub subject: String,
    /// Plus rien dans la boîte de réception : le fil est dans les archives.
    pub archived: bool,
    /// Un de ses messages est dans la boîte de réception : il y a quelque chose à archiver.
    pub in_inbox: bool,
    /// Du plus ancien au plus récent.
    pub messages: Vec<MessageSummary>,
    /// Réponse en brouillon dans ce fil (avec un `In-Reply-To`), la plus récente : la rédaction la reprend.
    pub draft: Option<ThreadDraft>,
}

/// Brouillon d'une réponse : son message dans le cache, et son `Message-ID`, qui le reconnaît dans la rédaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDraft {
    pub message: MessageId,
    pub draft_id: String,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: MessageId,
    /// En-tête `Message-ID` (ou identifiant tiré de l'emplacement) : stable, contrairement à `id` que SQLite peut réattribuer.
    pub message_id: String,
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// Secondes Unix.
    pub date: i64,
    pub unread: bool,
    pub from_me: bool,
    pub has_attachments: bool,
    pub snippet: String,
    /// Badges de dossier.
    pub folders: Vec<String>,
    /// Messages du fil que sa citation reprend (`None` : rien de cité). Relu avec le fil, il suit l'arrivée ou le départ des originaux.
    pub quote_in_thread: Option<u32>,
    /// Hors de la boîte de réception, rangé dans les archives.
    pub archived: bool,
    pub in_inbox: bool,
    /// Dans la corbeille : affiché seulement trouvé par la recherche (`dans:corbeille`).
    pub in_trash: bool,
}

/// Marquage à envoyer au serveur pour des emplacements d'un même dossier.
#[derive(Debug, Clone)]
pub struct PendingFlags {
    pub folder: RemoteFolder,
    /// UIDVALIDITY du dossier au moment où ces identifiants ont été relevés.
    pub validity: Option<i64>,
    pub seen: bool,
    pub remote_ids: Vec<String>,
    /// Messages concernés, à sortir de l'attente une fois le serveur à jour.
    pub messages: Vec<MessageId>,
}

/// Où télécharger la source d'un message. Au retour, sert aussi à vérifier que son identifiant, réutilisable après un retrait de compte, désigne toujours ce message.
#[derive(Debug, Clone)]
pub struct MessageSource {
    pub folder: RemoteFolder,
    pub remote_id: String,
    /// UIDVALIDITY du dossier.
    pub validity: Option<i64>,
    pub(crate) message_id_hdr: String,
    pub(crate) account_id: AccountId,
    pub(crate) folder_id: thoda_core::FolderId,
}

impl MessageSource {
    pub fn account(&self) -> AccountId {
        self.account_id
    }

    /// La source téléchargée est bien ce message : même `Message-ID`, ou, pour un message qui n'en a pas, l'identifiant tiré de cet emplacement (dont l'UIDVALIDITY a été vérifiée au téléchargement).
    pub fn matches(&self, source_message_id: &str) -> bool {
        let id = thoda_core::threading::clean_message_id(source_message_id);
        if id.is_empty() {
            self.message_id_hdr
                == crate::ingest::synthetic_id(self.account_id, self.folder_id, &self.remote_id)
        } else {
            id == self.message_id_hdr
        }
    }

    /// Identité stable du message, pour un cache : son `Message-ID`, ou, sans lui, l'identifiant tiré de l'emplacement complété de l'UIDVALIDITY, puisqu'un même UID peut désigner un autre message après un changement de génération.
    pub fn identity(&self) -> String {
        if self.message_id_hdr
            == crate::ingest::synthetic_id(self.account_id, self.folder_id, &self.remote_id)
        {
            format!(
                "{}#{}",
                self.message_id_hdr,
                self.validity.map_or_else(|| "-".to_owned(), |v| v.to_string())
            )
        } else {
            self.message_id_hdr.clone()
        }
    }
}

/// Corps enregistré d'un message. `fetched` est faux quand seuls ses en-têtes ont été synchronisés.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredBody {
    pub account_id: AccountId,
    pub fetched: bool,
    pub text_plain: Option<String>,
    pub html: Option<String>,
    /// Ce que le message apporte, en texte, sans citation ni signature.
    pub useful_text: Option<String>,
    pub quote: Option<StoredQuote>,
    pub signature_text: Option<String>,
}

/// Partie citée d'un message, en texte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredQuote {
    pub kind: QuoteKind,
    pub text: String,
    /// Messages du fil qu'elle reprend : repliée s'il y en a.
    pub in_thread: u32,
}

impl Store {
    pub async fn thread(&self, id: ThreadId) -> Result<ThreadView> {
        self.thread_revealing(id, None).await
    }

    /// Fil avec ses messages visibles, plus `reveal` s'il en fait partie : un message du spam ou de la corbeille trouvé par la recherche.
    pub async fn thread_revealing(&self, id: ThreadId, reveal: Option<MessageId>) -> Result<ThreadView> {
        let thread = sqlx::query(concat!(
            "SELECT t.account_id, t.subject, ",
            archived_thread!(),
            " AS archived,
             EXISTS (SELECT 1 FROM messages im JOIN message_locations il ON il.message_id = im.id JOIN folders inf ON inf.id = il.folder_id
                     WHERE im.thread_id = t.id AND inf.role = 'inbox') AS in_inbox
             FROM threads t WHERE t.id = ?1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StoreError::NotFound("fil"))?;
        let rows = sqlx::query(concat!(
            "SELECT m.id, m.message_id_hdr, m.from_name, m.from_addr, m.to_json, m.cc_json, m.date, m.is_unread, m.is_from_me,
                 m.has_attachments, m.snippet,
                 CASE WHEN b.quoted_text IS NULL THEN NULL ELSE COALESCE(b.quote_in_thread, 0) END AS quote_in_thread, ",
            archived_message!(),
            " AS archived,
                 EXISTS (SELECT 1 FROM message_locations il JOIN folders inf ON inf.id = il.folder_id WHERE il.message_id = m.id AND inf.role = 'inbox') AS in_inbox,
                 EXISTS (SELECT 1 FROM message_locations tl JOIN folders tf ON tf.id = tl.folder_id WHERE tl.message_id = m.id AND tf.role = 'trash') AS in_trash, ",
            folders_of!("fm.id = m.id"),
            " AS folders_json FROM messages m LEFT JOIN message_bodies b ON b.message_id = m.id
             WHERE m.thread_id = ?1 AND (m.id IS ?2 OR ",
            visible_message!(),
            ") ORDER BY m.date, m.id"
        ))
        .bind(id)
        .bind(reveal)
        .fetch_all(&self.pool)
        .await?;
        let messages = rows
            .into_iter()
            .map(|r| {
                Ok(MessageSummary {
                    id: r.get("id"),
                    message_id: r.get("message_id_hdr"),
                    from: Address {
                        name: r.get("from_name"),
                        email: r.get("from_addr"),
                    },
                    to: serde_json::from_str(r.get("to_json"))?,
                    cc: serde_json::from_str(r.get("cc_json"))?,
                    date: r.get("date"),
                    unread: r.get("is_unread"),
                    from_me: r.get("is_from_me"),
                    has_attachments: r.get("has_attachments"),
                    snippet: r.get("snippet"),
                    folders: r
                        .get::<Option<String>, _>("folders_json")
                        .map(|f| serde_json::from_str(&f))
                        .transpose()?
                        .unwrap_or_default(),
                    quote_in_thread: r.get::<Option<i64>, _>("quote_in_thread").map(|n| n as u32),
                    archived: r.get("archived"),
                    in_inbox: r.get("in_inbox"),
                    in_trash: r.get("in_trash"),
                })
            })
            .collect::<Result<_>>()?;
        let draft = sqlx::query(concat!(
            "SELECT m.id, m.message_id_hdr FROM messages m WHERE m.thread_id = ?1 AND m.in_reply_to IS NOT NULL AND ",
            draft_message!(),
            " ORDER BY m.date DESC, m.id DESC LIMIT 1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .map(|r| ThreadDraft {
            message: r.get("id"),
            draft_id: r.get("message_id_hdr"),
        });
        Ok(ThreadView {
            id,
            account_id: thread.get("account_id"),
            subject: thread.get("subject"),
            archived: thread.get("archived"),
            in_inbox: thread.get("in_inbox"),
            messages,
            draft,
        })
    }

    pub async fn message_body(&self, id: MessageId) -> Result<StoredBody> {
        let row = sqlx::query(
            "SELECT m.account_id, m.fetch_state, b.text_plain, b.html_raw, b.useful_text, b.quoted_text, b.quote_kind,
                 b.quote_in_thread, b.signature_text
             FROM messages m LEFT JOIN message_bodies b ON b.message_id = m.id WHERE m.id = ?1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StoreError::NotFound("message"))?;
        Ok(StoredBody {
            account_id: row.get("account_id"),
            fetched: row.get::<String, _>("fetch_state") == "full",
            text_plain: row.get("text_plain"),
            html: row.get("html_raw"),
            useful_text: row.get("useful_text"),
            quote: row
                .get::<Option<String>, _>("quoted_text")
                .map(|text| StoredQuote {
                    kind: match row.get::<Option<String>, _>("quote_kind").as_deref() {
                        Some("forward") => QuoteKind::Forward,
                        _ => QuoteKind::Reply,
                    },
                    text,
                    in_thread: row.get::<Option<i64>, _>("quote_in_thread").unwrap_or_default() as u32,
                }),
            signature_text: row.get("signature_text"),
        })
    }

    /// Message visible de ce compte dont le `Message-ID` est `header` (sans chevrons) : celui auquel répond un brouillon repris.
    pub async fn message_by_header(&self, account: AccountId, header: &str) -> Result<Option<MessageId>> {
        Ok(sqlx::query_scalar(concat!(
            "SELECT m.id FROM messages m WHERE m.account_id = ?1 AND m.message_id_hdr = ?2 AND ",
            visible_message!(),
            " ORDER BY m.id LIMIT 1"
        ))
        .bind(account)
        .bind(header)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Fil actuel d'un message, qui change quand la synchro réunit deux fils. `None` si le message n'existe plus.
    pub async fn message_thread(&self, id: MessageId) -> Result<Option<ThreadId>> {
        Ok(sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Un emplacement du message sur le serveur, pour en télécharger la source, avec l'UIDVALIDITY du dossier : le premier connu, celui du contenu en cache (un brouillon peut garder une copie plus ancienne ailleurs). « Tous les messages » (Gmail) en dernier recours.
    pub async fn message_location(&self, id: MessageId) -> Result<Option<MessageSource>> {
        let row = sqlx::query(
            "SELECT f.id AS folder_id, f.remote_name, f.display_name, f.role, f.uidvalidity, l.remote_id, m.message_id_hdr,
                 m.account_id
             FROM message_locations l JOIN folders f ON f.id = l.folder_id JOIN messages m ON m.id = l.message_id
             WHERE l.message_id = ?1 ORDER BY f.role IS 'all', l.rowid LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| MessageSource {
            folder: remote_folder(&r),
            remote_id: r.get("remote_id"),
            validity: r.get("uidvalidity"),
            message_id_hdr: r.get("message_id_hdr"),
            account_id: r.get("account_id"),
            folder_id: r.get("folder_id"),
        }))
    }

    /// Marque lus les messages visibles du fil, et met en attente leur marquage sur le serveur. Renvoie `true` s'il y avait du non lu.
    pub async fn mark_thread_read(&self, id: ThreadId) -> Result<bool> {
        self.mark_thread_read_revealing(id, None).await
    }

    /// [`Self::mark_thread_read`], message révélé par la recherche compris (voir [`Self::thread_revealing`]).
    pub async fn mark_thread_read_revealing(&self, id: ThreadId, reveal: Option<MessageId>) -> Result<bool> {
        let mut tx = self.write_tx().await?;
        let marked: Vec<MessageId> = sqlx::query_scalar(concat!(
            "UPDATE messages AS m SET is_unread = 0 WHERE m.thread_id = ?1 AND m.is_unread = 1 AND (m.id IS ?2 OR ",
            visible_message!(),
            ") RETURNING id"
        ))
        .bind(id)
        .bind(reveal)
        .fetch_all(&mut **tx)
        .await?;
        if marked.is_empty() {
            return Ok(false);
        }
        sqlx::query(
            // `WHERE true` : sans lui, SQLite lit ON CONFLICT comme une jointure du SELECT.
            "INSERT INTO pending_flags (message_id, seen) SELECT value, 1 FROM json_each(?1) WHERE true
             ON CONFLICT (message_id) DO UPDATE SET seen = excluded.seen",
        )
        .bind(serde_json::to_string(&marked)?)
        .execute(&mut **tx)
        .await?;
        refresh_threads(&mut tx, &BTreeSet::from([id])).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Marque `messages` lus ou non lus (seulement ceux à changer), et met en attente leur marquage sur le serveur. Choisis un par un, ils peuvent être dans le spam ou la corbeille, trouvés par la recherche. Renvoie les fils touchés.
    pub async fn mark_messages(&self, messages: &[MessageId], unread: bool) -> Result<BTreeSet<ThreadId>> {
        let mut tx = self.write_tx().await?;
        let marked: Vec<(MessageId, ThreadId)> = sqlx::query_as(
            "UPDATE messages AS m SET is_unread = ?2 WHERE m.id IN (SELECT value FROM json_each(?1)) AND m.is_unread <> ?2
             RETURNING id, thread_id",
        )
        .bind(serde_json::to_string(messages)?)
        .bind(unread)
        .fetch_all(&mut **tx)
        .await?;
        if marked.is_empty() {
            return Ok(BTreeSet::new());
        }
        let ids: Vec<MessageId> = marked.iter().map(|(id, _)| *id).collect();
        sqlx::query(
            // `WHERE true` : sans lui, SQLite lit ON CONFLICT comme une jointure du SELECT.
            "INSERT INTO pending_flags (message_id, seen) SELECT value, ?2 FROM json_each(?1) WHERE true
             ON CONFLICT (message_id) DO UPDATE SET seen = excluded.seen",
        )
        .bind(serde_json::to_string(&ids)?)
        .bind(!unread)
        .execute(&mut **tx)
        .await?;
        let threads: BTreeSet<ThreadId> = marked.into_iter().map(|(_, thread)| thread).collect();
        refresh_threads(&mut tx, &threads).await?;
        tx.commit().await?;
        Ok(threads)
    }

    /// Remet le fil en non lu, pour y revenir : son dernier message visible reçu (le dernier tout court s'il n'y a que les miens) redevient non lu. Le message révélé par la recherche compte parmi les visibles.
    pub async fn mark_thread_unread(
        &self,
        id: ThreadId,
        reveal: Option<MessageId>,
    ) -> Result<BTreeSet<ThreadId>> {
        let last: Option<MessageId> = sqlx::query_scalar(concat!(
            "SELECT m.id FROM messages m WHERE m.thread_id = ?1 AND (m.id IS ?2 OR ",
            visible_message!(),
            ") ORDER BY m.is_from_me, m.date DESC, m.id DESC LIMIT 1"
        ))
        .bind(id)
        .bind(reveal)
        .fetch_optional(&self.pool)
        .await?;
        match last {
            Some(message) => self.mark_messages(&[message], true).await,
            None => Ok(BTreeSet::new()),
        }
    }

    /// Marquages en attente d'un compte, regroupés par dossier et par valeur.
    pub async fn pending_flags(&self, account: AccountId) -> Result<Vec<PendingFlags>> {
        let rows = sqlx::query(
            "SELECT p.message_id, p.seen, f.remote_name, f.display_name, f.role, f.uidvalidity, l.remote_id
             FROM pending_flags p JOIN messages m ON m.id = p.message_id
             JOIN message_locations l ON l.message_id = m.id JOIN folders f ON f.id = l.folder_id
             WHERE m.account_id = ?1 ORDER BY f.id, p.seen, l.remote_id",
        )
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        let mut pending: Vec<PendingFlags> = Vec::new();
        for r in &rows {
            let folder = remote_folder(r);
            let seen: bool = r.get("seen");
            let (remote_id, message): (String, MessageId) = (r.get("remote_id"), r.get("message_id"));
            match pending.last_mut() {
                Some(last) if last.folder.remote_name == folder.remote_name && last.seen == seen => {
                    last.remote_ids.push(remote_id);
                    last.messages.push(message);
                }
                _ => pending.push(PendingFlags {
                    folder,
                    validity: r.get("uidvalidity"),
                    seen,
                    remote_ids: vec![remote_id],
                    messages: vec![message],
                }),
            }
        }
        Ok(pending)
    }

    /// Le serveur a reçu ces marquages. Un marquage plus récent, de valeur différente, reste en attente.
    pub async fn clear_pending_flags(&self, messages: &[MessageId], seen: bool) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query(
            "DELETE FROM pending_flags WHERE seen = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
        )
        .bind(seen)
        .bind(serde_json::to_string(messages)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Pièces jointes d'un message, hors images affichées dans son corps.
    pub async fn attachments(&self, id: MessageId) -> Result<Vec<Attachment>> {
        let rows = sqlx::query(
            "SELECT part_index, filename, mime, size, content_id FROM attachments
             WHERE message_id = ?1 AND is_inline = 0 ORDER BY part_index",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| Attachment {
                index: r.get::<i64, _>("part_index") as u32,
                filename: r.get::<Option<String>, _>("filename").unwrap_or_default(),
                mime: r.get("mime"),
                size: r.get::<i64, _>("size") as u64,
                content_id: r.get("content_id"),
                inline: false,
            })
            .collect())
    }

    pub async fn set_view_mode(&self, account: AccountId, mode: ViewMode) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("UPDATE accounts SET view_mode = ?1 WHERE id = ?2")
            .bind(mode.as_str())
            .bind(account)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

pub(crate) fn remote_folder(r: &sqlx::sqlite::SqliteRow) -> RemoteFolder {
    RemoteFolder {
        remote_name: r.get("remote_name"),
        display_name: r.get("display_name"),
        role: r
            .get::<Option<String>, _>("role")
            .as_deref()
            .and_then(FolderRole::parse),
    }
}
