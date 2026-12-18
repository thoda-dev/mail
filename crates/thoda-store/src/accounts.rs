use std::collections::BTreeSet;

use sqlx::Row;
use thoda_core::{
    Account, AccountGroup, AccountId, AccountKind, FolderId, GroupId, NewAccount, RemoteFolder, SyncCursor,
    ThreadId, ViewMode,
};

use crate::ingest::refresh_threads;
use crate::{Result, Store, StoreError};

impl Store {
    /// Crée le compte, ou renvoie celui qui existe déjà avec le même type et la même adresse.
    pub async fn create_account(&self, new: &NewAccount) -> Result<AccountId> {
        let _turn = self.write_turn().await;
        let id = sqlx::query_scalar(
            "INSERT INTO accounts (kind, label, email, display_name, color, config_json, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT COALESCE(MAX(position) + 1, 0) FROM accounts))
             ON CONFLICT (kind, email) DO UPDATE SET label = excluded.label
             RETURNING id",
        )
        .bind(new.kind.as_str())
        .bind(&new.label)
        .bind(&new.email)
        .bind(&new.display_name)
        .bind(&new.color)
        .bind(&new.config_json)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn accounts(&self) -> Result<Vec<Account>> {
        let rows = sqlx::query(
            "SELECT id, kind, label, email, display_name, color, group_id, position, view_mode
             FROM accounts ORDER BY position, id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(Account {
                    id: r.get("id"),
                    kind: AccountKind::parse(r.get("kind")).ok_or(StoreError::NotFound("type de compte"))?,
                    label: r.get("label"),
                    email: r.get("email"),
                    display_name: r.get("display_name"),
                    color: r.get("color"),
                    group_id: r.get("group_id"),
                    position: r.get("position"),
                    view_mode: ViewMode::parse(r.get("view_mode")),
                })
            })
            .collect()
    }

    pub async fn account(&self, id: AccountId) -> Result<Account> {
        self.accounts()
            .await?
            .into_iter()
            .find(|a| a.id == id)
            .ok_or(StoreError::NotFound("compte"))
    }

    /// Supprime tous les comptes d'un type (et, en cascade, leurs dossiers et messages).
    /// Renvoie les comptes supprimés.
    pub async fn delete_accounts_of_kind(&self, kind: AccountKind) -> Result<Vec<AccountId>> {
        let mut tx = self.write_tx().await?;
        let groups: Vec<GroupId> = sqlx::query_scalar(
            "SELECT DISTINCT group_id FROM accounts WHERE kind = ?1 AND group_id IS NOT NULL",
        )
        .bind(kind.as_str())
        .fetch_all(&mut **tx)
        .await?;
        sqlx::query(
            "DELETE FROM messages_fts WHERE rowid IN
             (SELECT m.id FROM messages m JOIN accounts a ON a.id = m.account_id WHERE a.kind = ?1)",
        )
        .bind(kind.as_str())
        .execute(&mut **tx)
        .await?;
        let deleted: Vec<AccountId> = sqlx::query_scalar("DELETE FROM accounts WHERE kind = ?1 RETURNING id")
            .bind(kind.as_str())
            .fetch_all(&mut **tx)
            .await?;
        for id in &deleted {
            sqlx::query("DELETE FROM settings WHERE key = ?1")
                .bind(crate::notify::mark_key(*id))
                .execute(&mut **tx)
                .await?;
        }
        // Les groupes que cette suppression a vidés disparaissent aussi.
        for group in groups {
            sqlx::query(
                "DELETE FROM account_groups WHERE id = ?1
                 AND NOT EXISTS (SELECT 1 FROM accounts WHERE group_id = ?1)",
            )
            .bind(group)
            .execute(&mut **tx)
            .await?;
        }
        tx.commit().await?;
        Ok(deleted)
    }

    /// Configuration propre au fournisseur (serveurs…), en JSON. Hors de [`Account`] : le front n'en a pas besoin.
    pub async fn account_config(&self, id: AccountId) -> Result<String> {
        sqlx::query_scalar("SELECT config_json FROM accounts WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound("compte"))
    }

    /// Remplace la configuration propre au fournisseur (serveurs corrigés…).
    pub async fn set_account_config(&self, id: AccountId, config_json: &str) -> Result<()> {
        let _turn = self.write_turn().await;
        let done = sqlx::query("UPDATE accounts SET config_json = ?2 WHERE id = ?1")
            .bind(id)
            .bind(config_json)
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Err(StoreError::NotFound("compte"));
        }
        Ok(())
    }

    /// Remplace la configuration d'un compte qui désigne désormais une autre boîte, et efface la copie locale de l'ancienne : messages, fils, dossiers et leurs curseurs de synchro, index de recherche, point de départ des annonces. Ce qui appartient à l'utilisateur reste (adresses d'envoi, signature, groupe, couleur, affichage).
    pub async fn reset_account_mail(&self, id: AccountId, config_json: &str) -> Result<()> {
        let mut tx = self.write_tx().await?;
        let done = sqlx::query("UPDATE accounts SET config_json = ?2 WHERE id = ?1")
            .bind(id)
            .bind(config_json)
            .execute(&mut **tx)
            .await?;
        if done.rows_affected() == 0 {
            return Err(StoreError::NotFound("compte"));
        }
        sqlx::query(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE account_id = ?1)",
        )
        .bind(id)
        .execute(&mut **tx)
        .await?;
        for sql in [
            "DELETE FROM messages WHERE account_id = ?1",
            "DELETE FROM threads WHERE account_id = ?1",
            "DELETE FROM folders WHERE account_id = ?1",
        ] {
            sqlx::query(sql).bind(id).execute(&mut **tx).await?;
        }
        sqlx::query("DELETE FROM settings WHERE key = ?1")
            .bind(crate::notify::mark_key(id))
            .execute(&mut **tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Supprime un compte, ses dossiers, ses messages, leur index de recherche et le point de départ de ses annonces. Ses groupes restent : ils appartiennent à l'utilisateur.
    pub async fn delete_account(&self, id: AccountId) -> Result<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE account_id = ?1)",
        )
        .bind(id)
        .execute(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM accounts WHERE id = ?1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        // SQLite peut redonner son identifiant à un autre compte.
        sqlx::query("DELETE FROM settings WHERE key = ?1")
            .bind(crate::notify::mark_key(id))
            .execute(&mut **tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn create_group(&self, label: &str, hotkey: Option<u8>) -> Result<GroupId> {
        let _turn = self.write_turn().await;
        let id = sqlx::query_scalar(
            "INSERT INTO account_groups (label, hotkey, position)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM account_groups))
             RETURNING id",
        )
        .bind(label)
        .bind(hotkey)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Crée un groupe avec la première touche libre (1 à 9), choisie dans la même transaction : deux créations simultanées n'en prennent pas la même.
    pub async fn add_group(&self, label: &str) -> Result<GroupId> {
        let mut tx = self.write_tx().await?;
        let taken: Vec<i64> =
            sqlx::query_scalar("SELECT hotkey FROM account_groups WHERE hotkey IS NOT NULL")
                .fetch_all(&mut **tx)
                .await?;
        let hotkey = (1..=9).find(|key| !taken.contains(key));
        let id = sqlx::query_scalar(
            "INSERT INTO account_groups (label, hotkey, position)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM account_groups))
             RETURNING id",
        )
        .bind(label)
        .bind(hotkey)
        .fetch_one(&mut **tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn groups(&self) -> Result<Vec<AccountGroup>> {
        let rows =
            sqlx::query("SELECT id, label, position, hotkey FROM account_groups ORDER BY position, id")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|r| AccountGroup {
                id: r.get("id"),
                label: r.get("label"),
                position: r.get("position"),
                hotkey: r.get("hotkey"),
            })
            .collect())
    }

    /// Renomme un groupe et lui donne son raccourci, retiré au groupe qui l'avait.
    pub async fn update_group(&self, id: GroupId, label: &str, hotkey: Option<u8>) -> Result<()> {
        let mut tx = self.write_tx().await?;
        if hotkey.is_some() {
            sqlx::query("UPDATE account_groups SET hotkey = NULL WHERE hotkey = ?1 AND id <> ?2")
                .bind(hotkey)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        sqlx::query("UPDATE account_groups SET label = ?1, hotkey = ?2 WHERE id = ?3")
            .bind(label)
            .bind(hotkey)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Range les groupes dans l'ordre donné.
    pub async fn reorder_groups(&self, ids: &[GroupId]) -> Result<()> {
        let mut tx = self.write_tx().await?;
        for (position, id) in ids.iter().enumerate() {
            sqlx::query("UPDATE account_groups SET position = ?1 WHERE id = ?2")
                .bind(position as i64)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Supprime un groupe ; ses comptes restent, sans groupe.
    pub async fn delete_group(&self, id: GroupId) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("DELETE FROM account_groups WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_account_group(&self, account: AccountId, group: Option<GroupId>) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("UPDATE accounts SET group_id = ?1 WHERE id = ?2")
            .bind(group)
            .bind(account)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Crée ou met à jour un dossier. S'il change de rôle (devient la corbeille…) ou de nom, renvoie ses fils, recalculés.
    pub async fn upsert_folder(
        &self,
        account: AccountId,
        folder: &RemoteFolder,
    ) -> Result<(FolderId, BTreeSet<ThreadId>)> {
        let role = folder.role.map(|r| r.as_str());
        let mut tx = self.write_tx().await?;
        let before =
            sqlx::query("SELECT display_name, role FROM folders WHERE account_id = ?1 AND remote_name = ?2")
                .bind(account)
                .bind(&folder.remote_name)
                .fetch_optional(&mut **tx)
                .await?;
        let id: FolderId = sqlx::query_scalar(
            "INSERT INTO folders (account_id, remote_name, display_name, role) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_id, remote_name)
             DO UPDATE SET display_name = excluded.display_name, role = excluded.role
             RETURNING id",
        )
        .bind(account)
        .bind(&folder.remote_name)
        .bind(&folder.display_name)
        .bind(role)
        .fetch_one(&mut **tx)
        .await?;

        let changed = before.is_some_and(|r| {
            r.get::<String, _>("display_name") != folder.display_name
                || r.get::<Option<String>, _>("role").as_deref() != role
        });
        let mut touched = BTreeSet::new();
        if changed {
            let threads: Vec<ThreadId> = sqlx::query_scalar(
                "SELECT DISTINCT m.thread_id FROM message_locations l JOIN messages m ON m.id = l.message_id
                 WHERE l.folder_id = ?1",
            )
            .bind(id)
            .fetch_all(&mut **tx)
            .await?;
            touched.extend(threads);
            refresh_threads(&mut tx, &touched).await?;
        }
        tx.commit().await?;
        Ok((id, touched))
    }

    /// Supprime les dossiers que le fournisseur ne liste plus, et leurs emplacements. Renvoie les fils recalculés ; les messages orphelins partent ensuite avec [`Store::gc_orphans`].
    pub async fn remove_missing_folders(
        &self,
        account: AccountId,
        present: &[String],
    ) -> Result<BTreeSet<ThreadId>> {
        let present = serde_json::to_string(present)?;
        let mut tx = self.write_tx().await?;
        let threads: Vec<ThreadId> = sqlx::query_scalar(
            "SELECT DISTINCT m.thread_id FROM folders f
             JOIN message_locations l ON l.folder_id = f.id
             JOIN messages m ON m.id = l.message_id
             WHERE f.account_id = ?1 AND f.remote_name NOT IN (SELECT value FROM json_each(?2))",
        )
        .bind(account)
        .bind(&present)
        .fetch_all(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM folders WHERE account_id = ?1 AND remote_name NOT IN (SELECT value FROM json_each(?2))")
            .bind(account)
            .bind(&present)
            .execute(&mut **tx)
            .await?;
        let touched: BTreeSet<ThreadId> = threads.into_iter().collect();
        refresh_threads(&mut tx, &touched).await?;
        tx.commit().await?;
        Ok(touched)
    }

    pub async fn folder_cursor(&self, folder: FolderId) -> Result<SyncCursor> {
        let r =
            sqlx::query("SELECT uidvalidity, uidnext, highestmodseq, sync_token FROM folders WHERE id = ?1")
                .bind(folder)
                .fetch_one(&self.pool)
                .await?;
        Ok(SyncCursor {
            uidvalidity: r.get("uidvalidity"),
            uidnext: r.get("uidnext"),
            highestmodseq: r.get("highestmodseq"),
            token: r.get("sync_token"),
        })
    }
}
