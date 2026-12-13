//! Recherche de la palette : texte libre dans l'index plein texte, et opérateurs `de:`, `dans:`, `compte:`.

use serde::{Deserialize, Serialize};
use specta::Type;
use thoda_core::{AccountId, FolderRole, MessageId, ThreadId};

use sqlx::Row;

use crate::ingest::sender_label;
use crate::{Result, Store, archived_message, draft_message, visible_message};

/// Recherche décomposée : chaque terme doit correspondre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// Mots ou expressions entre guillemets, cherchés dans l'objet, l'expéditeur et le corps.
    pub text: Vec<String>,
    /// `de:` — nom ou adresse de l'expéditeur.
    pub from: Vec<String>,
    /// `dans:` — dossier, par son rôle (réception, archives…) ou son nom.
    pub folder: Vec<String>,
    /// `compte:` — nom ou adresse du compte.
    pub account: Vec<String>,
}

impl SearchQuery {
    /// Les valeurs des opérateurs sont mises en minuscules ; une valeur entre guillemets peut contenir des espaces (`compte:"Perso pro"`). Un opérateur sans valeur, en cours de saisie, est ignoré.
    pub fn parse(input: &str) -> SearchQuery {
        let mut query = SearchQuery::default();
        for token in tokens(input) {
            let operator = token.split_once(':').and_then(|(key, value)| {
                let list = match key.to_lowercase().as_str() {
                    "de" | "from" => &mut query.from,
                    "dans" | "in" => &mut query.folder,
                    "compte" | "account" => &mut query.account,
                    _ => return None,
                };
                Some((list, value))
            });
            match operator {
                Some((list, value)) => {
                    let value = unquote(value).to_lowercase();
                    if !value.is_empty() {
                        list.push(value);
                    }
                }
                None => {
                    let text = unquote(&token);
                    if !text.is_empty() {
                        query.text.push(text);
                    }
                }
            }
        }
        query
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.from.is_empty() && self.folder.is_empty() && self.account.is_empty()
    }
}

/// Un fil trouvé, représenté par son message le plus récent qui correspond.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub account_label: String,
    pub account_color: String,
    pub sender: String,
    pub subject: String,
    pub snippet: String,
    /// Secondes Unix.
    pub date: i64,
    pub unread: bool,
}

/// Morceaux séparés par des espaces, sauf entre guillemets.
fn tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in input.chars() {
        if c == '"' {
            quoted = !quoted;
        }
        if c.is_whitespace() && !quoted {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn unquote(value: &str) -> String {
    value.replace('"', "").trim().to_owned()
}

/// Minuscules et sans accents, pour comparer des noms quelle que soit leur casse (SQLite ne met en minuscules que l'ASCII).
pub(crate) fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .flat_map(|c| {
            let plain = match c {
                'à' | 'â' | 'ä' | 'á' | 'ã' => "a",
                'é' | 'è' | 'ê' | 'ë' => "e",
                'î' | 'ï' | 'í' | 'ì' => "i",
                'ô' | 'ö' | 'ó' | 'ò' | 'õ' => "o",
                'ù' | 'û' | 'ü' | 'ú' => "u",
                'ç' => "c",
                'ñ' => "n",
                'ÿ' => "y",
                'œ' => "oe",
                'æ' => "ae",
                _ => "",
            };
            if plain.is_empty() {
                vec![c]
            } else {
                plain.chars().collect()
            }
        })
        .collect()
}

/// Rôle de dossier désigné par un mot de `dans:`, accents et casse ignorés.
fn role_named(word: &str) -> Option<FolderRole> {
    Some(match fold(word).as_str() {
        "reception" | "boite de reception" | "inbox" => FolderRole::Inbox,
        "archives" | "archive" | "archived" => FolderRole::Archive,
        "envoyes" | "envoye" | "envois" | "sent" => FolderRole::Sent,
        "spam" | "indesirables" | "indesirable" | "junk" => FolderRole::Junk,
        "corbeille" | "trash" => FolderRole::Trash,
        "brouillons" | "brouillon" | "drafts" => FolderRole::Drafts,
        _ => return None,
    })
}

/// Expression FTS5 : chaque mot, entre guillemets, est cherché comme début de mot ; une expression entre guillemets garde l'ordre de ses mots. Un mot composé (`l'électricité`, `exemple.fr`) est cherché morceau par morceau, sans les élisions d'une lettre. Les valeurs de `de:` sont cherchées dans la colonne de l'expéditeur, dont l'index ignore la casse et les accents.
fn fts_expression(text: &[String], from: &[String]) -> Option<String> {
    let mut terms = Vec::new();
    for term in text {
        if term.contains(char::is_whitespace) {
            if term.chars().any(char::is_alphanumeric) {
                terms.push(format!("\"{}\"*", term.replace('"', "")));
            }
            continue;
        }
        let pieces: Vec<&str> = term
            .split(|c: char| !c.is_alphanumeric())
            .filter(|p| !p.is_empty())
            .collect();
        let several = pieces.len() > 1;
        terms.extend(
            pieces
                .into_iter()
                .filter(|p| !several || p.chars().count() > 1)
                .map(|p| format!("\"{p}\"*")),
        );
    }
    let mut filters = Vec::new();
    for value in from {
        let pieces: Vec<String> = value
            .split(|c: char| !c.is_alphanumeric())
            .filter(|p| !p.is_empty())
            .map(|p| format!("\"{p}\"*"))
            .collect();
        if !pieces.is_empty() {
            filters.push(format!("sender : ({})", pieces.join(" ")));
        }
    }
    // Un filtre de colonne ne se combine qu'avec un AND explicite.
    let parts: Vec<String> = (!terms.is_empty())
        .then(|| terms.join(" "))
        .into_iter()
        .chain(filters)
        .collect();
    (!parts.is_empty()).then(|| parts.join(" AND "))
}

impl Store {
    /// Fils dont un message correspond à la recherche, du plus récent au plus ancien. Le spam et la corbeille ne sortent que pour `dans:spam` ou `dans:corbeille`.
    pub async fn search(&self, input: &str, limit: u32) -> Result<Vec<SearchHit>> {
        let query = SearchQuery::parse(input);
        let fts = fts_expression(&query.text, &query.from);
        // Un texte ou un expéditeur sans mot (ponctuation seule) ne correspond à rien.
        if query.is_empty() || (fts.is_none() && !(query.text.is_empty() && query.from.is_empty())) {
            return Ok(vec![]);
        }
        let accounts = match self.accounts_named(&query.account).await? {
            Some(ids) if ids.is_empty() => return Ok(vec![]),
            ids => ids,
        };
        let Some(folders) = self.folders_named(&query.folder).await? else {
            return Ok(vec![]);
        };
        let hidden = query
            .folder
            .iter()
            .any(|w| matches!(role_named(w), Some(FolderRole::Junk | FolderRole::Trash)));
        // Les brouillons, hors des listes, se cherchent quand on les demande.
        let drafts = query
            .folder
            .iter()
            .any(|w| role_named(w) == Some(FolderRole::Drafts));
        let sql = concat!(
            "SELECT * FROM (
                 SELECT m.id, m.thread_id, m.account_id, a.label, a.color, m.from_name, m.from_addr, m.is_from_me,
                        m.subject, m.snippet, m.date, m.is_unread,
                        ROW_NUMBER() OVER (PARTITION BY m.thread_id ORDER BY m.date DESC, m.id DESC) AS rank
                 FROM messages m JOIN accounts a ON a.id = m.account_id
                 WHERE (?1 IS NULL OR m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?1))
                   AND (?2 IS NULL OR m.account_id IN (SELECT value FROM json_each(?2)))
                   AND NOT EXISTS (SELECT 1 FROM json_each(?3) j WHERE NOT (
                         (json_extract(j.value, '$.archive') = 1 AND ",
            archived_message!(),
            ")
                         OR EXISTS (SELECT 1 FROM message_locations sl
                                    WHERE sl.message_id = m.id
                                      AND sl.folder_id IN (SELECT value FROM json_each(j.value, '$.folders')))))
                   AND (?4 OR ",
            visible_message!(),
            " OR (?6 AND ",
            draft_message!(),
            ")))
             WHERE rank = 1
             ORDER BY date DESC, id DESC
             LIMIT ?5"
        );
        let rows = sqlx::query(sql)
            .bind(fts)
            .bind(accounts.map(|ids| serde_json::to_string(&ids)).transpose()?)
            .bind(serde_json::to_string(&folders)?)
            .bind(hidden)
            .bind(if limit == 0 { 50 } else { limit })
            .bind(drafts)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| SearchHit {
                thread_id: r.get("thread_id"),
                message_id: r.get("id"),
                account_id: r.get("account_id"),
                account_label: r.get("label"),
                account_color: r.get("color"),
                sender: sender_label(r.get("from_name"), r.get("from_addr"), r.get("is_from_me")),
                subject: r.get("subject"),
                snippet: r.get("snippet"),
                date: r.get("date"),
                unread: r.get("is_unread"),
            })
            .collect())
    }
    /// Comptes dont le nom ou l'adresse contient chacun des mots de `compte:` (None : pas de filtre).
    async fn accounts_named(&self, words: &[String]) -> Result<Option<Vec<AccountId>>> {
        if words.is_empty() {
            return Ok(None);
        }
        let words: Vec<String> = words.iter().map(|w| fold(w)).collect();
        let rows = sqlx::query("SELECT id, label, email FROM accounts")
            .fetch_all(&self.pool)
            .await?;
        Ok(Some(
            rows.into_iter()
                .filter(|r| {
                    let (label, email) = (fold(r.get("label")), fold(r.get("email")));
                    words
                        .iter()
                        .all(|w| label.contains(w.as_str()) || email.contains(w.as_str()))
                })
                .map(|r| r.get("id"))
                .collect(),
        ))
    }

    /// Pour chaque mot de `dans:`, les dossiers qu'il désigne, par leur rôle ou leur nom, et s'il vise les archives (chez Gmail, un message archivé n'est plus que dans « Tous les messages »). None : un mot ne désigne rien.
    async fn folders_named(&self, words: &[String]) -> Result<Option<Vec<serde_json::Value>>> {
        if words.is_empty() {
            return Ok(Some(vec![]));
        }
        let rows = sqlx::query("SELECT id, display_name, role FROM folders")
            .fetch_all(&self.pool)
            .await?;
        let folders: Vec<(i64, String, Option<FolderRole>)> = rows
            .into_iter()
            .map(|r| {
                let role: Option<String> = r.get("role");
                (
                    r.get("id"),
                    fold(r.get("display_name")),
                    role.as_deref().and_then(FolderRole::parse),
                )
            })
            .collect();
        let mut terms = Vec::new();
        for word in words {
            let role = role_named(word);
            let name = fold(word);
            let archive = role == Some(FolderRole::Archive);
            // Les archives suivent le filtre Archivés : un emplacement dans un dossier d'archives ne suffit pas (le message peut être encore dans la boîte de réception, ou masqué par le spam).
            let ids: Vec<i64> = if archive {
                vec![]
            } else {
                folders
                    .iter()
                    .filter(|(_, display, folder_role)| {
                        (role.is_some() && *folder_role == role) || display.contains(name.as_str())
                    })
                    .map(|(id, _, _)| *id)
                    .collect()
            };
            if ids.is_empty() && !archive {
                return Ok(None);
            }
            terms.push(serde_json::json!({ "archive": archive, "folders": ids }));
        }
        Ok(Some(terms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn operators_are_split_from_the_free_text() {
        let q = SearchQuery::parse(r#"facture de:julien dans:archives compte:"Perso pro" "mise en prod""#);
        assert_eq!(q.text, words(&["facture", "mise en prod"]));
        assert_eq!(q.from, words(&["julien"]));
        assert_eq!(q.folder, words(&["archives"]));
        assert_eq!(q.account, words(&["perso pro"]));
    }

    #[test]
    fn an_operator_being_typed_or_unknown_is_not_lost() {
        assert!(
            SearchQuery::parse("de:").is_empty(),
            "rien à chercher tant que la valeur manque"
        );
        assert!(SearchQuery::parse("   ").is_empty());
        let q = SearchQuery::parse("https://exemple.fr DE:Julien");
        assert_eq!(q.text, words(&["https://exemple.fr"]));
        assert_eq!(q.from, words(&["julien"]));
        assert_eq!(
            SearchQuery::parse(r#""guillemet ouvert"#).text,
            words(&["guillemet ouvert"])
        );
    }

    #[test]
    fn compound_words_are_searched_piece_by_piece() {
        let expr = |t: &[&str]| fts_expression(&words(t), &[]);
        assert_eq!(expr(&["l'électricité"]).as_deref(), Some("\"électricité\"*"));
        assert_eq!(expr(&["exemple.fr"]).as_deref(), Some("\"exemple\"* \"fr\"*"));
        assert_eq!(expr(&["mise en prod"]).as_deref(), Some("\"mise en prod\"*"));
        assert_eq!(expr(&["a"]).as_deref(), Some("\"a\"*"));
        assert_eq!(expr(&["- :"]), None);
    }

    #[test]
    fn senders_are_searched_in_their_column() {
        assert_eq!(
            fts_expression(&words(&["facture"]), &words(&["élodie", "exemple.fr"])).as_deref(),
            Some("\"facture\"* AND sender : (\"élodie\"*) AND sender : (\"exemple\"* \"fr\"*)")
        );
        assert_eq!(fts_expression(&[], &words(&["-"])), None);
    }

    #[test]
    fn folder_words_name_their_role() {
        for (word, role) in [
            ("réception", FolderRole::Inbox),
            ("inbox", FolderRole::Inbox),
            ("archives", FolderRole::Archive),
            ("archivés", FolderRole::Archive),
            ("envoyés", FolderRole::Sent),
            ("spam", FolderRole::Junk),
            ("indésirables", FolderRole::Junk),
            ("corbeille", FolderRole::Trash),
            ("brouillons", FolderRole::Drafts),
        ] {
            assert_eq!(role_named(word), Some(role), "{word}");
        }
        assert_eq!(role_named("projets"), None);
    }
}
