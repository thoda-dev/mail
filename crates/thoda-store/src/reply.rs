//! Ce qu'il faut savoir d'un message pour y répondre, et la signature de chaque compte.

use sqlx::Row;
use thoda_core::{AccountId, Address, MessageId, ThreadId};

use crate::{Result, Store, StoreError};

/// Message auquel on répond.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyTarget {
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    /// `Message-ID`, sans chevrons.
    pub message_id: String,
    /// Ses `References` (et son `In-Reply-To`), du plus ancien au plus récent.
    pub references: Vec<String>,
    pub subject: String,
    pub from: Address,
    /// `None` : pas encore relevé, le message a été synchronisé avant que l'appli lise cet en-tête.
    pub reply_to: Option<Vec<Address>>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// Secondes Unix.
    pub date: i64,
    pub from_me: bool,
    /// Ce que le message apporte, sans sa citation ni sa signature ; son texte entier à défaut.
    pub text: Option<String>,
}

impl Store {
    pub async fn reply_target(&self, id: MessageId) -> Result<ReplyTarget> {
        let r = sqlx::query(
            "SELECT m.account_id, m.thread_id, m.message_id_hdr, m.subject, m.from_name, m.from_addr, m.reply_to_json,
                 m.to_json, m.cc_json, m.date, m.is_from_me, COALESCE(b.useful_text, b.text_plain) AS text
             FROM messages m LEFT JOIN message_bodies b ON b.message_id = m.id WHERE m.id = ?1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StoreError::NotFound("message"))?;
        let references =
            sqlx::query_scalar("SELECT ref_msgid FROM message_refs WHERE message_id = ?1 ORDER BY position")
                .bind(id)
                .fetch_all(&self.pool)
                .await?;
        Ok(ReplyTarget {
            account_id: r.get("account_id"),
            thread_id: r.get("thread_id"),
            message_id: r.get("message_id_hdr"),
            references,
            subject: r.get("subject"),
            from: Address {
                name: r.get("from_name"),
                email: r.get("from_addr"),
            },
            reply_to: r
                .get::<Option<String>, _>("reply_to_json")
                .map(|json| serde_json::from_str(&json))
                .transpose()?,
            to: serde_json::from_str(r.get("to_json"))?,
            cc: serde_json::from_str(r.get("cc_json"))?,
            date: r.get("date"),
            from_me: r.get("is_from_me"),
            text: r.get("text"),
        })
    }

    /// Enregistre le `Reply-To` d'un message synchronisé avant que l'appli le relève.
    pub async fn set_reply_to(&self, id: MessageId, reply_to: &[Address]) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("UPDATE messages SET reply_to_json = ?1 WHERE id = ?2")
            .bind(serde_json::to_string(reply_to)?)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Signature HTML du compte, telle que saisie.
    pub async fn signature(&self, account: AccountId) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT signature_html FROM accounts WHERE id = ?1")
            .bind(account)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound("compte"))
    }

    /// Une signature vide est retirée.
    pub async fn set_signature(&self, account: AccountId, html: &str) -> Result<()> {
        let _turn = self.write_turn().await;
        let html = Some(html).filter(|h| !h.trim().is_empty());
        sqlx::query("UPDATE accounts SET signature_html = ?1 WHERE id = ?2")
            .bind(html)
            .bind(account)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
