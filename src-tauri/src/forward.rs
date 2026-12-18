//! Transférer un message : un nouveau message, avec l'en-tête et le texte entier de l'original, et ses pièces jointes.

use chrono::{DateTime, Local};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use thoda_core::{AccountId, Address, Lang, MessageId, OutgoingAttachment};
use thoda_store::{ReplyTarget, StoredBody};

use crate::attachments::PickedFile;
use crate::compose::{english_date, french_date};
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Message transféré, prêt pour la rédaction : les destinataires restent à choisir.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ForwardDraft {
    pub account_id: AccountId,
    pub subject: String,
    /// Corps en Markdown : une ligne vide pour écrire, puis l'en-tête et le texte de l'original, cité.
    pub body: String,
    pub attachments: Vec<PickedFile>,
}

/// Prépare le transfert d'un message. Son texte et ses pièces jointes sont relus dans sa source sur le serveur, même si le lecteur n'a pas encore chargé son corps ; hors connexion, le texte entier du cache suffit, sans les pièces jointes, et sans texte le transfert est refusé.
#[tauri::command]
pub async fn forward_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    message: MessageId,
) -> CmdResult<ForwardDraft> {
    let ticket = state.engine.ticket();
    let target = state
        .store
        .reply_target(message)
        .await
        .map_err(|e| e.to_string())?;
    let (text, attachments) = match crate::attachments::message_source(&state, message, ticket).await {
        Ok(raw) => {
            let (text, files) = source_parts(&raw);
            (
                text,
                crate::attachments::keep_for_draft(&app, &state.picked_files, files)?,
            )
        }
        Err(e) => {
            log::info!("message {message} : transfert sans la source ({e})");
            let body = state.store.message_body(message).await.ok();
            (offline_text(body.as_ref(), target.text.as_deref())?, vec![])
        }
    };
    let lang = thoda_core::lang();
    Ok(ForwardDraft {
        account_id: target.account_id,
        subject: forward_subject(lang, &target.subject),
        body: forward_body(lang, &target, &text),
        attachments,
    })
}

/// Texte entier et pièces jointes à transférer, lus dans la source : les images que le corps affiche restent dans le texte, pas en pièces jointes.
fn source_parts(raw: &[u8]) -> (String, Vec<OutgoingAttachment>) {
    let Some(draft) = thoda_imap::draft_of(raw) else {
        return (String::new(), vec![]);
    };
    // Même ordre des deux côtés : celui des pièces jointes de la source.
    let (_, _, listed) = thoda_imap::body_of(raw);
    let attachments = draft
        .attachments
        .into_iter()
        .zip(listed)
        .filter(|(_, listed)| !listed.inline)
        .map(|(file, listed)| OutgoingAttachment {
            mime: listed.mime,
            ..file
        })
        .collect();
    (draft.text, attachments)
}

/// Texte entier du message en cache (citations et signature comprises), le HTML ramené au texte s'il n'a que lui.
fn cached_text(body: &StoredBody) -> Option<String> {
    body.text_plain
        .clone()
        .filter(|text| !text.trim().is_empty())
        .or_else(|| body.html.as_deref().map(thoda_html::to_text))
        .filter(|text| !text.trim().is_empty())
}

/// Texte à transférer sans la source : celui du cache, ou à défaut celui de la réponse. Sans l'un ni l'autre, le transfert est refusé plutôt que vide.
fn offline_text(body: Option<&StoredBody>, fallback: Option<&str>) -> CmdResult<String> {
    body.and_then(cached_text)
        .or_else(|| fallback.filter(|text| !text.trim().is_empty()).map(str::to_owned))
        .ok_or_else(|| {
            thoda_core::tr!(
                "Le texte de ce message n'a pas encore été téléchargé : réessaie une fois connecté.",
                "This message's text hasn't been downloaded yet: try again once connected."
            )
        })
}

/// « Tr : » / « Fwd: » devant l'objet, sauf s'il marque déjà un transfert.
fn forward_subject(lang: Lang, subject: &str) -> String {
    let subject = subject.trim();
    let lower = subject.to_lowercase();
    if ["tr:", "tr :", "fwd:", "fw:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return subject.to_owned();
    }
    match lang {
        Lang::Fr => format!("Tr : {subject}"),
        Lang::En => format!("Fwd: {subject}"),
    }
}

fn person(address: &Address) -> String {
    match address.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => format!("{name} <{}>", address.email),
        _ => address.email.clone(),
    }
}

/// Corps du transfert : l'en-tête de l'original (de, date, objet, à, cc), puis son texte, cité ligne à ligne.
fn forward_body(lang: Lang, target: &ReplyTarget, text: &str) -> String {
    let list = |people: &[Address]| people.iter().map(person).collect::<Vec<_>>().join(", ");
    let date = DateTime::from_timestamp(target.date, 0).map(|d| d.with_timezone(&Local));
    let mut header = Vec::new();
    match lang {
        Lang::Fr => {
            header.push("---------- Message transféré ----------".to_owned());
            header.push(format!("De : {}", person(&target.from)));
            if let Some(date) = &date {
                header.push(format!("Date : {}", french_date(date)));
            }
            header.push(format!("Objet : {}", target.subject.trim()));
            if !target.to.is_empty() {
                header.push(format!("À : {}", list(&target.to)));
            }
            if !target.cc.is_empty() {
                header.push(format!("Cc : {}", list(&target.cc)));
            }
        }
        Lang::En => {
            header.push("---------- Forwarded message ----------".to_owned());
            header.push(format!("From: {}", person(&target.from)));
            if let Some(date) = &date {
                header.push(format!("Date: {}", english_date(date)));
            }
            header.push(format!("Subject: {}", target.subject.trim()));
            if !target.to.is_empty() {
                header.push(format!("To: {}", list(&target.to)));
            }
            if !target.cc.is_empty() {
                header.push(format!("Cc: {}", list(&target.cc)));
            }
        }
    }
    let quoted = text
        .trim_end()
        .lines()
        .map(|line| {
            if line.trim().is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("\n\n{}\n\n{quoted}", header.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> ReplyTarget {
        ReplyTarget {
            account_id: 1,
            thread_id: 1,
            message_id: "m@exemple.fr".into(),
            references: vec![],
            subject: "Devis".into(),
            from: Address::new("Julien", "julien@exemple.fr"),
            reply_to: None,
            to: vec![Address::new("", "moi@exemple.fr")],
            cc: vec![Address::new("Marie", "marie@exemple.fr")],
            date: 1_765_000_000,
            from_me: false,
            text: None,
        }
    }

    #[test]
    fn the_subject_is_marked_once() {
        assert_eq!(forward_subject(Lang::Fr, "Devis"), "Tr : Devis");
        assert_eq!(forward_subject(Lang::En, "Devis"), "Fwd: Devis");
        assert_eq!(forward_subject(Lang::En, "TR : Devis"), "TR : Devis");
        assert_eq!(forward_subject(Lang::Fr, "Fwd: Devis"), "Fwd: Devis");
    }

    #[test]
    fn the_body_leaves_room_then_quotes_the_original_with_its_header() {
        let body = forward_body(Lang::Fr, &target(), "Bonjour,\n\nVoici le devis.\n");
        assert!(
            body.starts_with(
                "\n\n---------- Message transféré ----------\nDe : Julien <julien@exemple.fr>\nDate : "
            ),
            "{body}"
        );
        assert!(body.contains("\nObjet : Devis\nÀ : moi@exemple.fr\nCc : Marie <marie@exemple.fr>\n\n> Bonjour,\n>\n> Voici le devis."), "{body}");
        let english = forward_body(Lang::En, &target(), "Hello");
        assert!(
            english.contains(
                "---------- Forwarded message ----------\nFrom: Julien <julien@exemple.fr>\nDate: "
            ),
            "{english}"
        );
        assert!(
            english.ends_with("Subject: Devis\nTo: moi@exemple.fr\nCc: Marie <marie@exemple.fr>\n\n> Hello"),
            "{english}"
        );
    }
    const SOURCE: &str = "From: Julien <julien@exemple.fr>\r\n\
To: moi@exemple.fr\r\n\
Subject: Devis\r\n\
Message-ID: <m@exemple.fr>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"mixed\"\r\n\
\r\n\
--mixed\r\n\
Content-Type: multipart/related; boundary=\"rel\"\r\n\
\r\n\
--rel\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<p>Voici le devis.</p><img src=\"cid:logo@exemple.fr\">\r\n\
--rel\r\n\
Content-Type: image/png\r\n\
Content-ID: <logo@exemple.fr>\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
iVBORw0KGgo=\r\n\
--rel--\r\n\
--mixed\r\n\
Content-Type: application/pdf; name=\"devis.pdf\"\r\n\
Content-Disposition: attachment; filename=\"devis.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
JVBERi0xLjQ=\r\n\
--mixed--\r\n";

    #[test]
    fn the_attachments_come_from_the_source_without_the_images_the_body_shows() {
        let (text, attachments) = source_parts(SOURCE.as_bytes());
        assert!(text.contains("Voici le devis."), "{text}");
        let names: Vec<_> = attachments.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(names, ["devis.pdf"]);
        assert_eq!(attachments[0].mime, "application/pdf");
        assert_eq!(attachments[0].data, b"%PDF-1.4");
    }

    #[test]
    fn offline_the_cached_text_keeps_its_quote_and_signature() {
        let body = StoredBody {
            fetched: true,
            text_plain: Some("Oui.\n\n-- \nJulien\n\n> On livre jeudi ?".into()),
            useful_text: Some("Oui.".into()),
            ..Default::default()
        };
        assert_eq!(
            cached_text(&body).as_deref(),
            Some("Oui.\n\n-- \nJulien\n\n> On livre jeudi ?")
        );
        let html = StoredBody {
            fetched: true,
            html: Some("<p>Bonjour</p><blockquote>Avant</blockquote>".into()),
            useful_text: Some("Bonjour".into()),
            ..Default::default()
        };
        let text = cached_text(&html).unwrap();
        assert!(text.contains("Bonjour") && text.contains("Avant"), "{text}");
        assert_eq!(cached_text(&StoredBody::default()), None);
    }
    #[test]
    fn offline_a_message_never_loaded_is_not_forwarded_empty() {
        let loaded = StoredBody {
            fetched: true,
            text_plain: Some("Bonjour".into()),
            ..Default::default()
        };
        assert_eq!(offline_text(Some(&loaded), None).unwrap(), "Bonjour");
        assert_eq!(offline_text(None, Some("Extrait")).unwrap(), "Extrait");
        assert!(offline_text(Some(&StoredBody::default()), None).is_err());
        assert!(offline_text(None, Some("  ")).is_err());
    }
}
