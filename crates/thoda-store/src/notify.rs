//! Nouveaux mails à annoncer par une notification système.

use serde::{Deserialize, Serialize};
use thoda_core::{AccountId, MessageId, ThreadId};

use crate::{Result, Store, visible_message};

/// Mail arrivé depuis la dernière annonce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMail {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    /// Nom de l'expéditeur, son adresse à défaut.
    pub sender: String,
    pub subject: String,
    pub snippet: String,
}

/// Jusqu'où un compte a été annoncé : son dernier rang d'arrivée (`message_arrivals`, jamais réutilisé, contrairement aux identifiants de message), et quand l'annonce a commencé.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Mark {
    arrival: i64,
    since: i64,
}

/// Marge sur la date d'un mail arrivé juste après le début des annonces (horloges décalées).
const SKEW: i64 = 600;

impl Store {
    /// Mails reçus non lus dans la boîte de réception, arrivés depuis le dernier appel, sauf mes envois et les expéditeurs bloqués. Le premier appel pour un compte n'annonce rien : il fixe le point de départ. Un mail plus ancien que ce départ, rapatrié plus tard (premières synchros, dossier relu), n'est jamais annoncé.
    pub async fn unannounced_mail(&self, account: AccountId, now: i64) -> Result<Vec<NewMail>> {
        let key = mark_key(account);
        let latest: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(a.seq), 0) FROM message_arrivals a JOIN messages m ON m.id = a.message_id WHERE m.account_id = ?1",
        )
        .bind(account)
        .fetch_one(&self.pool)
        .await?;
        let Some(mark) = self.setting::<Mark>(&key).await? else {
            self.save_mark(
                account,
                &Mark {
                    arrival: latest,
                    since: now,
                },
            )
            .await?;
            return Ok(vec![]);
        };
        let rows: Vec<(ThreadId, MessageId, Option<String>, String, String, String)> = sqlx::query_as(concat!(
            "SELECT m.thread_id, m.id, m.from_name, m.from_addr, m.subject, COALESCE(m.snippet, '')
             FROM messages m JOIN message_arrivals a ON a.message_id = m.id
             WHERE m.account_id = ?1 AND a.seq > ?2 AND a.seq <= ?4 AND m.date >= ?3 AND m.is_unread = 1 AND m.is_from_me = 0
               AND lower(m.from_addr) NOT IN (SELECT address FROM blocked_senders)
               AND EXISTS (SELECT 1 FROM message_locations il JOIN folders inf ON inf.id = il.folder_id WHERE il.message_id = m.id AND inf.role = 'inbox')
               AND ",
            visible_message!(),
            " ORDER BY m.date, m.id"
        ))
        .bind(account)
        .bind(mark.arrival)
        .bind(mark.since - SKEW)
        .bind(latest)
        .fetch_all(&self.pool)
        .await?;
        if latest > mark.arrival {
            self.save_mark(
                account,
                &Mark {
                    arrival: latest,
                    ..mark
                },
            )
            .await?;
        }
        Ok(rows
            .into_iter()
            .map(
                |(thread_id, message_id, name, address, subject, snippet)| NewMail {
                    thread_id,
                    message_id,
                    sender: name.filter(|n| !n.trim().is_empty()).unwrap_or(address),
                    subject,
                    snippet,
                },
            )
            .collect())
    }

    /// Enregistre le point de départ d'un compte, s'il existe encore : un compte retiré pendant une synchro ne laisse pas le sien à celui qui reprendrait son identifiant.
    async fn save_mark(&self, account: AccountId, mark: &Mark) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query(
            "INSERT INTO settings (key, value_json) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM accounts WHERE id = ?3)
             ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json",
        )
        .bind(mark_key(account))
        .bind(serde_json::to_string(mark)?)
        .bind(account)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// Clé du point de départ des annonces d'un compte, supprimée avec lui.
pub(crate) fn mark_key(account: AccountId) -> String {
    format!("notified:{account}")
}
