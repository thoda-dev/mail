//! Carnet d'adresses et suggestions de destinataires.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::Row;

use crate::search::fold;
use crate::{Result, Store, StoreError};

pub type ContactId = i64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: ContactId,
    pub name: String,
    /// En minuscules, dans l'ordre choisi.
    pub emails: Vec<String>,
}

/// Destinataire proposé pendant la saisie : un contact enregistré, ou quelqu'un à qui j'ai déjà écrit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RecipientSuggestion {
    pub name: Option<String>,
    pub email: String,
    /// Dans le carnet d'adresses.
    pub saved: bool,
}

fn local_part(email: &str) -> &str {
    email.split('@').next().unwrap_or(email)
}

/// Adresses en minuscules, sans doublon ni vide, dans l'ordre donné.
fn clean_emails(emails: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for email in emails {
        let email = email.trim().to_lowercase();
        if !email.is_empty() && !out.contains(&email) {
            out.push(email);
        }
    }
    out
}

/// Ce que j'ai envoyé à une adresse : combien de fois, quand pour la dernière fois, et sous quel nom.
struct Sent {
    count: i64,
    last: i64,
    name: Option<String>,
    named_at: i64,
}

impl Store {
    /// Le carnet, par nom.
    pub async fn contacts(&self) -> Result<Vec<Contact>> {
        let rows = sqlx::query(
            "SELECT c.id, c.name, a.email FROM contacts c LEFT JOIN contact_addresses a ON a.contact_id = c.id
             ORDER BY c.id, a.position",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut contacts: Vec<Contact> = Vec::new();
        for r in rows {
            let id: ContactId = r.get("id");
            if contacts.last().is_none_or(|c| c.id != id) {
                contacts.push(Contact {
                    id,
                    name: r.get("name"),
                    emails: vec![],
                });
            }
            if let (Some(contact), Some(email)) = (contacts.last_mut(), r.get::<Option<String>, _>("email")) {
                contact.emails.push(email);
            }
        }
        contacts.sort_by_cached_key(|c| (fold(&c.name), c.id));
        Ok(contacts)
    }

    /// Crée (`id` vide) ou met à jour un contact. Une adresse déjà à un autre contact est refusée.
    pub async fn save_contact(
        &self,
        id: Option<ContactId>,
        name: &str,
        emails: &[String],
    ) -> Result<ContactId> {
        let emails = clean_emails(emails);
        let Some(first) = emails.first() else {
            return Err(StoreError::Refused(thoda_core::tr!(
                "Ajoute au moins une adresse.",
                "Add at least one address."
            )));
        };
        let name = match name.trim() {
            "" => local_part(first).to_owned(),
            name => name.to_owned(),
        };
        let mut tx = self.write_tx().await?;
        let taken = sqlx::query(
            "SELECT a.email, c.name FROM contact_addresses a JOIN contacts c ON c.id = a.contact_id
             WHERE a.email IN (SELECT value FROM json_each(?1)) AND a.contact_id IS NOT ?2 LIMIT 1",
        )
        .bind(serde_json::to_string(&emails)?)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(r) = taken {
            let (email, owner): (String, String) = (r.get("email"), r.get("name"));
            return Err(StoreError::Refused(thoda_core::tr!(
                "{email} est déjà dans le contact {owner}.",
                "{email} is already in the contact {owner}."
            )));
        }
        let id = match id {
            Some(id) => {
                sqlx::query("UPDATE contacts SET name = ?1 WHERE id = ?2 RETURNING id")
                    .bind(&name)
                    .bind(id)
                    .fetch_optional(&mut **tx)
                    .await?
                    .ok_or(StoreError::NotFound("contact"))?;
                sqlx::query("DELETE FROM contact_addresses WHERE contact_id = ?1")
                    .bind(id)
                    .execute(&mut **tx)
                    .await?;
                id
            }
            None => {
                sqlx::query_scalar("INSERT INTO contacts (name) VALUES (?1) RETURNING id")
                    .bind(&name)
                    .fetch_one(&mut **tx)
                    .await?
            }
        };
        for (position, email) in emails.iter().enumerate() {
            sqlx::query("INSERT INTO contact_addresses (contact_id, email, position) VALUES (?1, ?2, ?3)")
                .bind(id)
                .bind(email)
                .bind(position as i64)
                .execute(&mut **tx)
                .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub async fn delete_contact(&self, id: ContactId) -> Result<()> {
        let _turn = self.write_turn().await;
        sqlx::query("DELETE FROM contacts WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Enregistre une adresse vue dans un message : le contact qui l'a déjà, sinon un nouveau, nommé d'après le message.
    pub async fn save_contact_address(&self, name: Option<&str>, email: &str) -> Result<ContactId> {
        let email = email.trim().to_lowercase();
        let existing: Option<ContactId> =
            sqlx::query_scalar("SELECT contact_id FROM contact_addresses WHERE email = ?1")
                .bind(&email)
                .fetch_optional(&self.pool)
                .await?;
        match existing {
            Some(id) => Ok(id),
            None => self.save_contact(None, name.unwrap_or_default(), &[email]).await,
        }
    }

    /// Destinataires dont le nom ou l'adresse contient `query` (casse et accents ignorés) : les contacts, puis les gens à qui j'ai écrit, les plus fréquents d'abord. Jamais mes adresses, les expéditeurs bloqués ni ceux déjà choisis (`chosen`), écartés avant la limite.
    pub async fn recipient_suggestions(
        &self,
        query: &str,
        chosen: &[String],
        limit: usize,
    ) -> Result<Vec<RecipientSuggestion>> {
        let query = fold(query.trim());
        if query.is_empty() {
            return Ok(vec![]);
        }
        let mut excluded: HashSet<String> = sqlx::query_scalar(
            "SELECT lower(email) FROM accounts UNION SELECT email FROM account_addresses UNION SELECT address FROM blocked_senders",
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();
        excluded.extend(chosen.iter().map(|e| e.trim().to_lowercase()));

        // Une ligne par adresse et nom employé : peu nombreuses, regroupées ici.
        let rows = sqlx::query(
            "WITH sent AS (
                 SELECT lower(json_extract(r.value, '$.email')) AS email, json_extract(r.value, '$.name') AS name, m.date
                 FROM messages m, json_each(m.to_json) r WHERE m.is_from_me = 1
                 UNION ALL
                 SELECT lower(json_extract(r.value, '$.email')), json_extract(r.value, '$.name'), m.date
                 FROM messages m, json_each(m.cc_json) r WHERE m.is_from_me = 1)
             SELECT email, name, COUNT(*) AS count, MAX(date) AS last FROM sent
             WHERE email IS NOT NULL GROUP BY email, name",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut sent: HashMap<String, Sent> = HashMap::new();
        for r in rows {
            let email: String = r.get("email");
            let name: Option<String> = r
                .get::<Option<String>, _>("name")
                .filter(|n| !n.trim().is_empty());
            let (count, last): (i64, i64) = (r.get("count"), r.get("last"));
            let entry = sent.entry(email).or_insert(Sent {
                count: 0,
                last: 0,
                name: None,
                named_at: i64::MIN,
            });
            entry.count += count;
            entry.last = entry.last.max(last);
            if name.is_some() && last > entry.named_at {
                entry.name = name;
                entry.named_at = last;
            }
        }

        let saved = sqlx::query(
            "SELECT a.email, c.name FROM contact_addresses a JOIN contacts c ON c.id = a.contact_id",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut candidates: Vec<(RecipientSuggestion, i64, i64)> = Vec::new();
        let mut seen = HashSet::new();
        for r in saved {
            let email: String = r.get("email");
            let (count, last) = sent.get(&email).map_or((0, 0), |s| (s.count, s.last));
            seen.insert(email.clone());
            candidates.push((
                RecipientSuggestion {
                    name: Some(r.get("name")),
                    email,
                    saved: true,
                },
                count,
                last,
            ));
        }
        for (email, s) in sent {
            if !seen.contains(&email) {
                candidates.push((
                    RecipientSuggestion {
                        name: s.name,
                        email,
                        saved: false,
                    },
                    s.count,
                    s.last,
                ));
            }
        }
        candidates.retain(|(s, _, _)| {
            !excluded.contains(&s.email)
                && (fold(&s.email).contains(&query)
                    || s.name.as_deref().is_some_and(|n| fold(n).contains(&query)))
        });
        candidates.sort_by(|(a, a_count, a_last), (b, b_count, b_last)| {
            b.saved
                .cmp(&a.saved)
                .then(b_count.cmp(a_count))
                .then(b_last.cmp(a_last))
                .then_with(|| a.email.cmp(&b.email))
        });
        Ok(candidates.into_iter().take(limit).map(|(s, _, _)| s).collect())
    }
}
