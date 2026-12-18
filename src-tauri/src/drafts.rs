//! Brouillons rangés sur le serveur : la rédaction s'y enregistre au fil de l'écriture, et se reprend après un redémarrage ou depuis un autre client.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use thoda_core::tr;
use thoda_core::{Account, AccountId, Address, MessageId, OutgoingMessage, ProviderError};
use thoda_imap::DraftSource;
use thoda_store::{AccountAddress, ReplyTarget};

use crate::attachments::PickedFile;
use crate::compose::{Draft, check_target, new_message_id, now, own_addresses, parse_address, sender};
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Brouillon relu, prêt pour la rédaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResumedDraft {
    /// À repasser aux enregistrements suivants et à l'envoi, qui le retire du serveur.
    pub draft_id: String,
    pub account_id: AccountId,
    /// Adresse d'envoi du compte. `None` : la principale.
    pub from: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    /// Corps en Markdown.
    pub body: String,
    /// Message auquel il répond, s'il est toujours là.
    pub reply_to: Option<MessageId>,
    pub reply_to_header: Option<String>,
    pub attachments: Vec<PickedFile>,
}

/// Résultat d'un enregistrement de brouillon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedDraft {
    /// Identifiant (`Message-ID`) à repasser aux enregistrements suivants et à l'envoi, même après un échec : la copie a pu être rangée avant, et le prochain essai la remplace au lieu d'en ajouter une. `None` pour un compte qui ne garde pas de brouillons (démonstration) : il reste dans l'appli.
    pub draft_id: Option<String>,
    /// Échec du serveur, au résultat incertain.
    pub failure: Option<String>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Range le brouillon sur le serveur, à la place de sa version précédente. Une erreur : rien n'a été envoyé au serveur.
#[tauri::command]
pub async fn save_draft(state: State<'_, AppState>, draft: Draft) -> CmdResult<SavedDraft> {
    let ticket = state.engine.ticket();
    let account = state.store.account(draft.account_id).await.map_err(err)?;
    let target = match draft.reply_to {
        Some(id) => Some(state.store.reply_target(id).await.map_err(err)?),
        None => None,
    };
    check_target(&account, &draft, target.as_ref())?;
    let from = sender(
        &account,
        &own_addresses(&state, account.id).await?,
        draft.from.as_deref(),
    )?;
    let mut message = draft_message(from, &draft, target.as_ref(), now())?;
    message.attachments = crate::attachments::read_attachments(&state.picked_files, &draft.attachments)?;
    let provider = state.engine.lease(account.id, ticket).await.map_err(|e| {
        e.message(|| {
            tr!(
                "Ce compte n'est pas connecté : brouillon gardé dans l'appli.",
                "This account isn’t connected: the draft is kept in the app."
            )
        })
    })?;
    let result = provider.save_draft(&message).await;
    Ok(saved(message.message_id, result, || {
        // Le filtre Brouillons le montre après cette passe.
        state.engine.sync_now(account.id);
    }))
}

fn saved(message_id: String, result: Result<(), ProviderError>, done: impl FnOnce()) -> SavedDraft {
    match result {
        Ok(()) => {
            done();
            SavedDraft {
                draft_id: Some(message_id),
                failure: None,
            }
        }
        Err(ProviderError::Unsupported) => SavedDraft {
            draft_id: None,
            failure: None,
        },
        Err(e) => SavedDraft {
            draft_id: Some(message_id),
            failure: Some(tr!(
                "Brouillon non enregistré sur le serveur : {e}",
                "Draft not saved on the server: {e}"
            )),
        },
    }
}

/// Retire le brouillon du serveur : la rédaction est abandonnée.
#[tauri::command]
pub async fn discard_draft(
    state: State<'_, AppState>,
    account: AccountId,
    draft_id: String,
) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    if !valid_draft_id(&draft_id) {
        return Err(tr!(
            "Identifiant de brouillon invalide : {draft_id}",
            "Invalid draft identifier: {draft_id}"
        ));
    }
    let provider = state.engine.lease(account, ticket).await.map_err(|e| {
        e.message(|| {
            tr!(
                "Ce compte n'est pas connecté : le brouillon reste sur le serveur.",
                "This account isn’t connected: the draft stays on the server."
            )
        })
    })?;
    match provider.delete_draft(&draft_id).await {
        Ok(()) => {
            state.engine.sync_now(account);
            Ok(())
        }
        Err(ProviderError::Unsupported) => Ok(()),
        Err(e) => Err(tr!(
            "Brouillon non supprimé du serveur : {e}",
            "Draft not deleted from the server: {e}"
        )),
    }
}

/// Relit un brouillon du serveur pour en reprendre la rédaction : le sien, ou celui d'un autre client.
#[tauri::command]
pub async fn open_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    message: MessageId,
) -> CmdResult<ResumedDraft> {
    let ticket = state.engine.ticket();
    let source = state
        .store
        .message_location(message)
        .await
        .map_err(err)?
        .ok_or_else(|| {
            tr!(
                "Ce brouillon n'est plus sur le serveur.",
                "This draft is no longer on the server."
            )
        })?;
    let account = state.store.account(source.account()).await.map_err(err)?;
    let provider = state.engine.lease(account.id, ticket).await.map_err(|e| {
        e.message(|| {
            tr!(
                "Ce compte n'est pas connecté : réessaie dans un instant.",
                "This account isn’t connected: try again in a moment."
            )
        })
    })?;
    let raw = provider
        .fetch_raw(&source.folder, &source.remote_id, source.validity)
        .await
        .map_err(|e| tr!("Brouillon illisible : {e}", "Unreadable draft: {e}"))?;
    let mut parsed =
        thoda_imap::draft_of(&raw).ok_or_else(|| tr!("Brouillon illisible.", "Unreadable draft."))?;
    if !source.matches(&parsed.message_id) {
        return Err(tr!(
            "Ce brouillon a changé sur le serveur : réessaie après la synchro.",
            "This draft has changed on the server: try again after the sync."
        ));
    }
    let reply_to = match &parsed.in_reply_to {
        Some(header) => state
            .store
            .message_by_header(account.id, header)
            .await
            .map_err(err)?,
        None => None,
    };
    let files = std::mem::take(&mut parsed.attachments);
    let addresses = own_addresses(&state, account.id).await?;
    let mut draft = resumed(parsed, &account, &addresses, reply_to);
    if !valid_draft_id(&draft.draft_id) {
        // Sans identifiant utilisable, il ne pourra pas être remplacé : la reprise en devient un nouveau.
        draft.draft_id = new_message_id(&Address::new("", &account.email));
    }
    draft.attachments = crate::attachments::keep_for_draft(&app, &state.picked_files, files)?;
    Ok(draft)
}

/// Le brouillon tel qu'il sera rangé : le Markdown en texte, rendu en HTML, sans signature ni citation (ajoutées à l'envoi). Une adresse encore incomplète n'est pas gardée. Il garde son identifiant d'un enregistrement à l'autre.
pub fn draft_message(
    from: Address,
    draft: &Draft,
    target: Option<&ReplyTarget>,
    date: i64,
) -> CmdResult<OutgoingMessage> {
    let message_id = match &draft.draft_id {
        Some(id) if valid_draft_id(id) => id.clone(),
        Some(id) => {
            return Err(tr!(
                "Identifiant de brouillon invalide : {id}",
                "Invalid draft identifier: {id}"
            ));
        }
        None => new_message_id(&from),
    };
    let lenient = |list: &[String]| list.iter().filter_map(|a| parse_address(a)).collect::<Vec<_>>();
    let mut references = target.map(|t| t.references.clone()).unwrap_or_default();
    if let Some(t) = target
        && !references.contains(&t.message_id)
    {
        references.push(t.message_id.clone());
    }
    Ok(OutgoingMessage {
        message_id,
        date,
        from,
        to: lenient(&draft.to),
        cc: lenient(&draft.cc),
        bcc: lenient(&draft.bcc),
        subject: draft.subject.trim().to_owned(),
        in_reply_to: target.map(|t| t.message_id.clone()),
        references,
        text: draft.body.clone(),
        html: thoda_html::compose::markdown_to_html(&draft.body),
        attachments: vec![],
    })
}

/// Un `Message-ID` sans chevrons, qu'on peut chercher sur le serveur.
fn valid_draft_id(id: &str) -> bool {
    id.split_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty())
        && !id.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\\'))
}

/// Champs d'un brouillon relu, pour la rédaction : l'expéditeur seulement s'il est une adresse d'envoi du compte, les adresses telles qu'on les saisit.
pub fn resumed(
    source: DraftSource,
    account: &Account,
    addresses: &[AccountAddress],
    reply_to: Option<MessageId>,
) -> ResumedDraft {
    let from = addresses
        .iter()
        .find(|a| a.account_id == account.id && a.email.eq_ignore_ascii_case(&source.from.email))
        .map(|a| a.email.clone());
    let typed = |list: &[Address]| list.iter().map(format_address).collect();
    ResumedDraft {
        draft_id: source.message_id.clone(),
        account_id: account.id,
        from,
        to: typed(&source.to),
        cc: typed(&source.cc),
        bcc: typed(&source.bcc),
        subject: source.subject,
        body: source.text.trim_end().to_owned(),
        reply_to,
        reply_to_header: reply_to.and(source.in_reply_to),
        attachments: vec![],
    }
}

/// « Julien <julien@exemple.fr> », « "Martin, Marie" <marie@exemple.fr> », ou l'adresse seule.
fn format_address(a: &Address) -> String {
    match a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        None => a.email.clone(),
        Some(name) if name.contains([',', ';', '"', '<', '>', '@']) => {
            format!("\"{}\" <{}>", name.replace('"', ""), a.email)
        }
        Some(name) => format!("{name} <{}>", a.email),
    }
}

#[cfg(test)]
mod tests {
    use thoda_core::{AccountKind, ViewMode};

    use super::*;

    #[test]
    fn a_failed_save_still_gives_back_its_id() {
        let failed = saved(
            "d1@exemple.fr".into(),
            Err(ProviderError::Network("coupé".into())),
            || panic!("pas de synchro après un échec"),
        );
        assert_eq!(
            failed.draft_id.as_deref(),
            Some("d1@exemple.fr"),
            "la copie a pu être rangée : le prochain essai la remplace"
        );
        assert!(failed.failure.unwrap().contains("coupé"));
        assert_eq!(
            saved("d1@exemple.fr".into(), Err(ProviderError::Unsupported), || {}),
            SavedDraft {
                draft_id: None,
                failure: None
            }
        );
    }

    fn account() -> Account {
        Account {
            id: 1,
            kind: AccountKind::Imap,
            label: "Travail".into(),
            email: "moi@exemple.fr".into(),
            display_name: Some("Thomas".into()),
            color: "#000".into(),
            group_id: None,
            position: 0,
            view_mode: ViewMode::Clean,
        }
    }

    fn alias() -> AccountAddress {
        AccountAddress {
            id: 3,
            account_id: 1,
            email: "hello@alex.example".into(),
            display_name: None,
        }
    }

    fn target() -> ReplyTarget {
        ReplyTarget {
            account_id: 1,
            thread_id: 7,
            message_id: "b@exemple.fr".into(),
            references: vec!["a@exemple.fr".into()],
            subject: "Mise en prod".into(),
            from: Address::new("Julien", "julien@exemple.fr"),
            reply_to: Some(vec![]),
            to: vec![],
            cc: vec![],
            date: 1_765_373_520,
            from_me: false,
            text: Some("On livre jeudi ?".into()),
        }
    }

    fn draft() -> Draft {
        Draft {
            account_id: 1,
            to: vec!["Julien <julien@exemple.fr>".into(), "jul".into()],
            cc: vec![],
            bcc: vec!["cache@exemple.fr".into()],
            subject: " Re: Mise en prod ".into(),
            body: "Oui, **jeudi**.".into(),
            reply_to: Some(2),
            reply_to_header: Some("b@exemple.fr".into()),
            attachments: vec![],
            from: None,
            draft_id: None,
        }
    }

    #[test]
    fn a_draft_keeps_what_was_typed() {
        let from = Address::new("Thomas", "moi@exemple.fr");
        let message = draft_message(from.clone(), &draft(), Some(&target()), 100).unwrap();
        assert_eq!(
            message.to,
            [Address::new("Julien", "julien@exemple.fr")],
            "« jul » n'est pas encore une adresse"
        );
        assert_eq!(message.bcc, [Address::new("", "cache@exemple.fr")]);
        assert_eq!(message.subject, "Re: Mise en prod");
        assert_eq!(
            message.text, "Oui, **jeudi**.",
            "le Markdown, sans signature ni citation"
        );
        assert!(
            message.html.contains("<strong>jeudi</strong>"),
            "{}",
            message.html
        );
        assert!(!message.html.contains("On livre jeudi"), "pas de citation");
        assert_eq!(message.in_reply_to.as_deref(), Some("b@exemple.fr"));
        assert_eq!(message.references, ["a@exemple.fr", "b@exemple.fr"]);
        assert!(message.message_id.ends_with("@exemple.fr"));

        let again = Draft {
            draft_id: Some(message.message_id.clone()),
            ..draft()
        };
        assert_eq!(
            draft_message(from.clone(), &again, None, 200).unwrap().message_id,
            message.message_id,
            "un enregistrement remplace le précédent"
        );
        let forged = Draft {
            draft_id: Some("x@exemple.fr\"\r\nA".into()),
            ..draft()
        };
        assert!(draft_message(from, &forged, None, 200).is_err());
    }

    #[test]
    fn a_resumed_draft_comes_back_as_typed() {
        let source = DraftSource {
            message_id: "d@exemple.fr".into(),
            from: Address::new("Alex", "Hello@alex.example"),
            to: vec![
                Address::new("Julien", "julien@exemple.fr"),
                Address::new("Martin, Marie", "marie@exemple.fr"),
            ],
            cc: vec![Address::new("", "paul@exemple.fr")],
            bcc: vec![],
            subject: "Re: Mise en prod".into(),
            in_reply_to: Some("b@exemple.fr".into()),
            text: "Oui, **jeudi**.\r\n".into(),
            attachments: vec![],
        };
        let back = resumed(source.clone(), &account(), &[alias()], Some(2));
        assert_eq!(back.from.as_deref(), Some("hello@alex.example"));
        assert_eq!(
            back.to,
            [
                "Julien <julien@exemple.fr>",
                "\"Martin, Marie\" <marie@exemple.fr>"
            ]
        );
        assert_eq!(back.cc, ["paul@exemple.fr"]);
        assert_eq!(back.body, "Oui, **jeudi**.");
        assert_eq!(
            (back.reply_to, back.reply_to_header.as_deref()),
            (Some(2), Some("b@exemple.fr"))
        );
        assert_eq!(back.draft_id, "d@exemple.fr");

        let main = DraftSource {
            from: Address::new("", "moi@exemple.fr"),
            ..source.clone()
        };
        assert_eq!(
            resumed(main, &account(), &[alias()], None).from,
            None,
            "l'adresse principale"
        );
        let gone = resumed(source, &account(), &[], None);
        assert_eq!(gone.from, None, "une adresse retirée du compte : la principale");
        assert_eq!(
            gone.reply_to_header, None,
            "le message auquel il répondait n'est plus là"
        );
    }
}
