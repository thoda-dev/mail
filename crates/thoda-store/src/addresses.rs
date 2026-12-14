//! Adresses d'envoi d'un compte, en plus de sa principale : ce qui en part est à moi.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::Row;
use thoda_core::{AccountId, Address, ThreadId, tr};

use crate::ingest::refresh_threads;
use crate::{Result, Store, StoreError, WriteTx};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountAddress {
    pub id: i64,
    pub account_id: AccountId,
    /// En minuscules.
    pub email: String,
    /// Nom affiché pour cette adresse ; celui du compte à défaut.
    pub display_name: Option<String>,
}

fn clean_name(name: Option<&str>) -> Option<&str> {
    name.map(str::trim).filter(|n| !n.is_empty())
}

/// Recalcule « à moi » pour les messages du compte d'après son adresse principale et ses adresses d'envoi. Renvoie les fils dont un message a changé, recalculés.
async fn refresh_from_me(tx: &mut WriteTx, account: AccountId) -> Result<BTreeSet<ThreadId>> {
    let threads: Vec<ThreadId> = sqlx::query_scalar(
        "UPDATE messages SET is_from_me = NOT is_from_me
         WHERE account_id = ?1 AND is_from_me <> (
             lower(from_addr) = (SELECT lower(email) FROM accounts WHERE id = ?1)
             OR lower(from_addr) IN (SELECT email FROM account_addresses WHERE account_id = ?1))
         RETURNING thread_id",
    )
    .bind(account)
    .fetch_all(&mut ***tx)
    .await?;
    let touched: BTreeSet<ThreadId> = threads.into_iter().collect();
    refresh_threads(tx, &touched).await?;
    Ok(touched)
}

impl Store {
    /// Adresses d'envoi de tous les comptes.
    pub async fn account_addresses(&self) -> Result<Vec<AccountAddress>> {
        let rows = sqlx::query(
            "SELECT id, account_id, email, display_name FROM account_addresses ORDER BY account_id, email",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| AccountAddress {
                id: r.get("id"),
                account_id: r.get("account_id"),
                email: r.get("email"),
                display_name: r.get("display_name"),
            })
            .collect())
    }

    /// Ajoute une adresse d'envoi. Les messages déjà en cache envoyés depuis elle deviennent les miens : renvoie leurs fils.
    pub async fn add_account_address(
        &self,
        account: AccountId,
        email: &str,
        display_name: Option<&str>,
    ) -> Result<(i64, BTreeSet<ThreadId>)> {
        let email = email.trim().to_lowercase();
        let mut tx = self.write_tx().await?;
        let main: Option<String> = sqlx::query_scalar("SELECT lower(email) FROM accounts WHERE id = ?1")
            .bind(account)
            .fetch_optional(&mut **tx)
            .await?;
        match main {
            None => return Err(StoreError::NotFound("compte")),
            Some(main) if main == email => {
                return Err(StoreError::Refused(tr!(
                    "C'est déjà l'adresse principale du compte.",
                    "That’s already the account’s primary address."
                )));
            }
            Some(_) => {}
        }
        let id: Option<i64> = sqlx::query_scalar(
            "INSERT INTO account_addresses (account_id, email, display_name) VALUES (?1, ?2, ?3)
             ON CONFLICT (account_id, email) DO NOTHING RETURNING id",
        )
        .bind(account)
        .bind(&email)
        .bind(clean_name(display_name))
        .fetch_optional(&mut **tx)
        .await?;
        let id = id.ok_or_else(|| {
            StoreError::Refused(tr!(
                "Ce compte a déjà cette adresse.",
                "This account already has this address."
            ))
        })?;
        let touched = refresh_from_me(&mut tx, account).await?;
        tx.commit().await?;
        Ok((id, touched))
    }

    pub async fn rename_account_address(&self, id: i64, display_name: Option<&str>) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("UPDATE account_addresses SET display_name = ?1 WHERE id = ?2")
            .bind(clean_name(display_name))
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Retire une adresse d'envoi : ses messages ne sont plus les miens. Renvoie le compte et les fils touchés.
    pub async fn remove_account_address(&self, id: i64) -> Result<(AccountId, BTreeSet<ThreadId>)> {
        let mut tx = self.write_tx().await?;
        let account: AccountId =
            sqlx::query_scalar("DELETE FROM account_addresses WHERE id = ?1 RETURNING account_id")
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or(StoreError::NotFound("adresse"))?;
        let touched = refresh_from_me(&mut tx, account).await?;
        tx.commit().await?;
        Ok((account, touched))
    }

    /// Adresses d'expéditeur trouvées dans le dossier Envoyés du compte qui ne sont pas encore les siennes : il en est parti du courrier, ailleurs que dans l'appli.
    pub async fn sending_address_suggestions(&self, account: AccountId) -> Result<Vec<Address>> {
        let rows = sqlx::query(
            "SELECT lower(m.from_addr) AS email, MAX(m.from_name) AS name, COUNT(*) AS sent
             FROM messages m
             WHERE m.account_id = ?1 AND m.is_from_me = 0
               AND EXISTS (SELECT 1 FROM message_locations l JOIN folders f ON f.id = l.folder_id
                           WHERE l.message_id = m.id AND f.role = 'sent')
             GROUP BY lower(m.from_addr)
             ORDER BY sent DESC, email",
        )
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Address {
                name: r.get("name"),
                email: r.get("email"),
            })
            .collect())
    }
}
