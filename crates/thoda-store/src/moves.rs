//! Ranger : archiver, remettre dans la boîte de réception, signaler comme spam, bloquer un expéditeur.

use sqlx::Row;
use std::collections::BTreeSet;

use thoda_core::{AccountId, FolderId, FolderRole, MessageId, RemoteFolder, ThreadId};

use crate::{Result, Store};

/// Messages déplacés au plus par lot : sans MOVE, chacun coûte une recherche sur le serveur, et un lot doit tenir dans le délai d'une opération.
pub const MAX_MOVE_BATCH: usize = 100;

/// Messages à déplacer depuis un même dossier, au plus [`MAX_MOVE_BATCH`].
#[derive(Debug, Clone)]
pub struct MoveBatch {
    pub folder: RemoteFolder,
    pub folder_id: FolderId,
    /// UIDVALIDITY du dossier au moment où ces identifiants ont été relevés.
    pub validity: Option<i64>,
    pub remote_ids: Vec<String>,
    pub messages: Vec<MessageId>,
}

/// Emplacement `l` (dossier `f`) que quitte un message envoyé vers `?2`. Chez Gmail, un message archivé est pris dans « Tous les messages », libellés ou non ; pour le spam, seulement s'il n'est nulle part ailleurs.
macro_rules! source {
    () => {
        "(CASE ?2
    WHEN 'archive' THEN f.role = 'inbox'
    WHEN 'inbox' THEN f.role = 'archive' OR (f.role = 'all' AND NOT EXISTS (SELECT 1 FROM message_locations ol JOIN folders olf ON olf.id = ol.folder_id WHERE ol.message_id = l.message_id AND olf.role IN ('inbox', 'archive', 'sent', 'drafts', 'junk', 'trash')))
    WHEN 'trash' THEN f.role IS NULL OR f.role IN ('inbox', 'archive', 'sent', 'junk') OR (f.role = 'all' AND NOT EXISTS (SELECT 1 FROM message_locations ol JOIN folders olf ON olf.id = ol.folder_id WHERE ol.message_id = l.message_id AND (olf.role IS NULL OR olf.role <> 'all')))
    ELSE f.role IS NULL OR f.role IN ('inbox', 'archive') OR (f.role = 'all' AND NOT EXISTS (SELECT 1 FROM message_locations ol JOIN folders olf ON olf.id = ol.folder_id WHERE ol.message_id = l.message_id AND (olf.role IS NULL OR olf.role <> 'all')))
END)"
    };
}

impl Store {
    /// Où sont rangés ces messages, dossier par dossier, parmi les dossiers qu'un déplacement vers `target` (archives, boîte de réception, spam ou corbeille) leur fait quitter. Mes envois restent dans Envoyés, sauf supprimés, et mes messages ne vont jamais dans le spam.
    pub async fn move_sources(&self, messages: &[MessageId], target: FolderRole) -> Result<Vec<MoveBatch>> {
        let sql = concat!(
            "SELECT l.message_id, l.remote_id, f.id AS folder_id, f.remote_name, f.display_name, f.role, f.uidvalidity
             FROM message_locations l JOIN folders f ON f.id = l.folder_id JOIN messages m ON m.id = l.message_id
             WHERE l.message_id IN (SELECT value FROM json_each(?1)) AND (?2 <> 'junk' OR m.is_from_me = 0) AND ",
            source!(),
            " ORDER BY f.id, l.remote_id"
        );
        let rows = sqlx::query(sql)
            .bind(serde_json::to_string(messages)?)
            .bind(target.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(batches(&rows))
    }

    /// Où sont ces messages dans la corbeille : à remettre dans la boîte de réception. Séparé de [`Store::move_sources`], qui ne sort jamais un message de la corbeille en remettant son fil.
    pub async fn trash_sources(&self, messages: &[MessageId]) -> Result<Vec<MoveBatch>> {
        let rows = sqlx::query(
            "SELECT l.message_id, l.remote_id, f.id AS folder_id, f.remote_name, f.display_name, f.role, f.uidvalidity
             FROM message_locations l JOIN folders f ON f.id = l.folder_id
             WHERE l.message_id IN (SELECT value FROM json_each(?1)) AND f.role = 'trash'
             ORDER BY f.id, l.remote_id",
        )
        .bind(serde_json::to_string(messages)?)
        .fetch_all(&self.pool)
        .await?;
        Ok(batches(&rows))
    }

    /// Messages d'expéditeurs bloqués encore hors du spam dans ce compte.
    pub async fn blocked_sources(&self, account: AccountId) -> Result<Vec<MoveBatch>> {
        let sql = concat!(
            "SELECT l.message_id, l.remote_id, f.id AS folder_id, f.remote_name, f.display_name, f.role, f.uidvalidity
             FROM message_locations l JOIN folders f ON f.id = l.folder_id JOIN messages m ON m.id = l.message_id
             WHERE m.account_id = ?1 AND m.is_from_me = 0
               AND lower(m.from_addr) IN (SELECT address FROM blocked_senders) AND ",
            source!(),
            " ORDER BY f.id, l.remote_id"
        );
        let rows = sqlx::query(sql)
            .bind(account)
            .bind(FolderRole::Junk.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(batches(&rows))
    }

    pub async fn block_sender(&self, address: &str) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("INSERT OR IGNORE INTO blocked_senders (address) VALUES (?1)")
            .bind(address.trim().to_lowercase())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn unblock_sender(&self, address: &str) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("DELETE FROM blocked_senders WHERE address = ?1")
            .bind(address.trim().to_lowercase())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Messages qui vont perdre leur emplacement le temps d'un déplacement : [`Store::gc_orphans`] les garde.
    pub async fn mark_in_transit(&self, messages: &[MessageId]) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query(
            "INSERT OR REPLACE INTO messages_in_transit (message_id, after_id)
             SELECT id, (SELECT MAX(id) FROM messages) FROM messages WHERE id IN (SELECT value FROM json_each(?1))",
        )
        .bind(serde_json::to_string(messages)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Un message sans `Message-ID` est reconnu par son emplacement : déplacé, il est relu à l'arrivée comme un nouveau message. Cette copie est rattachée au message d'origine, qui garde son identifiant, son cache et ses marquages en attente.
    ///
    /// `folder` : le dossier d'arrivée, s'il est connu ; sinon, la copie est cherchée partout.
    pub async fn reattach_moved(
        &self,
        account: AccountId,
        moved: &[MessageId],
        folder: Option<FolderId>,
    ) -> Result<BTreeSet<ThreadId>> {
        let prefix = format!("thoda-{account}-");
        let moved_json = serde_json::to_string(moved)?;
        let mut tx = self.write_tx().await?;
        // Messages déplacés que rien ne distingue d'un autre message déplacé. Copié depuis « Tous les messages » (Gmail), un message y garde son emplacement.
        let originals = sqlx::query(
            "SELECT m.id, m.thread_id, m.from_addr, m.date, m.subject, t.after_id,
                    EXISTS (SELECT 1 FROM message_locations l WHERE l.message_id = m.id) AS located
             FROM messages m
             JOIN messages_in_transit t ON t.message_id = m.id
             WHERE m.id IN (SELECT value FROM json_each(?1)) AND substr(m.message_id_hdr, 1, length(?2)) = ?2
               AND (SELECT COUNT(*) FROM messages o WHERE o.id IN (SELECT value FROM json_each(?1))
                    AND o.from_addr = m.from_addr AND o.date = m.date AND o.subject = m.subject) = 1
             ORDER BY m.id",
        )
        .bind(&moved_json)
        .bind(&prefix)
        .fetch_all(&mut **tx)
        .await?;
        let mut touched = BTreeSet::new();
        for original in &originals {
            let id: MessageId = original.get("id");
            // Seule une copie créée depuis le départ peut être la sienne, et seulement si elle est seule à lui ressembler : dans le doute, rien n'est rattaché.
            let copies = sqlx::query(
                "SELECT DISTINCT m.id, m.thread_id, m.message_id_hdr FROM messages m JOIN message_locations l ON l.message_id = m.id
                 WHERE (?1 IS NULL OR l.folder_id = ?1) AND m.account_id = ?2 AND substr(m.message_id_hdr, 1, length(?3)) = ?3
                   AND m.id NOT IN (SELECT value FROM json_each(?4)) AND m.id > ?8
                   AND m.from_addr = ?5 AND m.date = ?6 AND m.subject = ?7
                 LIMIT 2",
            )
            .bind(folder)
            .bind(account)
            .bind(&prefix)
            .bind(&moved_json)
            .bind(original.get::<String, _>("from_addr"))
            .bind(original.get::<i64, _>("date"))
            .bind(original.get::<String, _>("subject"))
            .bind(original.get::<i64, _>("after_id"))
            .fetch_all(&mut **tx)
            .await?;
            let [copy] = copies.as_slice() else { continue };
            let copy_id: MessageId = copy.get("id");
            sqlx::query("UPDATE message_locations SET message_id = ?1 WHERE message_id = ?2")
                .bind(id)
                .bind(copy_id)
                .execute(&mut **tx)
                .await?;
            sqlx::query("DELETE FROM messages_fts WHERE rowid = ?1")
                .bind(copy_id)
                .execute(&mut **tx)
                .await?;
            sqlx::query("DELETE FROM messages WHERE id = ?1")
                .bind(copy_id)
                .execute(&mut **tx)
                .await?;
            // Déplacé, il prend l'identifiant tiré de son nouvel emplacement : la synchro suivante de ce dossier le retrouve. Copié, il garde celui de l'emplacement qu'il a toujours.
            let copy_hdr: String = copy.get("message_id_hdr");
            if original.get::<bool, _>("located") {
                // Copié : l'identifiant de la copie reste valable, pour la relecture de son dossier.
                sqlx::query("INSERT OR REPLACE INTO synthetic_aliases (account_id, alias, message_id) VALUES (?1, ?2, ?3)")
                    .bind(account)
                    .bind(&copy_hdr)
                    .bind(id)
                    .execute(&mut **tx)
                    .await?;
            } else {
                sqlx::query("UPDATE messages SET message_id_hdr = ?1 WHERE id = ?2")
                    .bind(&copy_hdr)
                    .bind(id)
                    .execute(&mut **tx)
                    .await?;
            }
            touched.insert(original.get::<ThreadId, _>("thread_id"));
            touched.insert(copy.get::<ThreadId, _>("thread_id"));
        }
        crate::ingest::refresh_threads(&mut tx, &touched).await?;
        tx.commit().await?;
        Ok(touched)
    }

    /// Messages encore en cours de déplacement dans ce compte.
    pub async fn in_transit(&self, account: AccountId) -> Result<Vec<MessageId>> {
        Ok(sqlx::query_scalar(
            "SELECT t.message_id FROM messages_in_transit t JOIN messages m ON m.id = t.message_id
             WHERE m.account_id = ?1 ORDER BY t.message_id",
        )
        .bind(account)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Déplacements arrivés : leur dossier d'arrivée a été lu.
    pub async fn arrived(&self, messages: &[MessageId]) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("DELETE FROM messages_in_transit WHERE message_id IN (SELECT value FROM json_each(?1))")
            .bind(serde_json::to_string(messages)?)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Fin d'une passe complète commencée à `started` (secondes Unix) : les déplacements d'avant ont trouvé leur dossier d'arrivée, ou ont échoué.
    pub async fn end_transit(&self, account: AccountId, started: i64) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query(
            "DELETE FROM messages_in_transit WHERE since < ?2
             AND message_id IN (SELECT id FROM messages WHERE account_id = ?1)",
        )
        .bind(account)
        .bind(started)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Adresses bloquées, par ordre alphabétique.
    pub async fn blocked_senders(&self) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT address FROM blocked_senders ORDER BY address")
                .fetch_all(&self.pool)
                .await?,
        )
    }
}

fn batches(rows: &[sqlx::sqlite::SqliteRow]) -> Vec<MoveBatch> {
    let mut out: Vec<MoveBatch> = Vec::new();
    for r in rows {
        let folder_id: FolderId = r.get("folder_id");
        let (remote_id, message): (String, MessageId) = (r.get("remote_id"), r.get("message_id"));
        match out.last_mut() {
            Some(last) if last.folder_id == folder_id && last.remote_ids.len() < MAX_MOVE_BATCH => {
                last.remote_ids.push(remote_id);
                last.messages.push(message);
            }
            _ => out.push(MoveBatch {
                folder: crate::read::remote_folder(r),
                folder_id,
                validity: r.get("uidvalidity"),
                remote_ids: vec![remote_id],
                messages: vec![message],
            }),
        }
    }
    out
}
