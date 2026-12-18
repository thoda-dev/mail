//! Rédaction et envoi : réponse dans le fil, nouveau message, signature de chaque compte.

use chrono::{DateTime, Datelike, Local, Timelike};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use thoda_core::tr;
use thoda_core::{Account, AccountId, Address, MessageId, OutgoingMessage};
use thoda_html::compose::{Quoted, compose, reply_subject};
use thoda_store::{AccountAddress, ReplyTarget};

use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Champs d'une réponse, à relire avant l'envoi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReplyDraft {
    pub account_id: AccountId,
    /// Adresse d'envoi du compte à laquelle le message a été écrit : la réponse en part. `None` : l'adresse principale.
    pub from: Option<String>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub subject: String,
}

/// Message à envoyer. Les adresses sont telles que saisies : « Julien <julien@exemple.fr> » ou « julien@exemple.fr ».
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub account_id: AccountId,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    /// Corps en Markdown.
    pub body: String,
    /// Message auquel on répond.
    pub reply_to: Option<MessageId>,
    /// Son `Message-ID`, tel que l'interface l'a vu : l'identifiant SQLite peut désigner un autre message depuis.
    pub reply_to_header: Option<String>,
    /// Fichiers à joindre, choisis avec [`crate::attachments::pick_attachments`].
    pub attachments: Vec<String>,
    /// Adresse d'envoi choisie (la principale ou une adresse d'envoi du compte). `None` : la principale.
    pub from: Option<String>,
    /// Brouillon rangé sur le serveur ([`crate::drafts::save_draft`]) : remplacé à chaque enregistrement. L'envoi ne s'en sert pas : l'interface le retire une fois le message parti.
    pub draft_id: Option<String>,
}

/// Prépare la réponse à un message : à qui, sous quel objet.
#[tauri::command]
pub async fn reply_draft(state: State<'_, AppState>, message: MessageId) -> CmdResult<ReplyDraft> {
    let ticket = state.engine.ticket();
    let mut target = state.store.reply_target(message).await.map_err(err)?;
    if target.reply_to.is_none() {
        target.reply_to = Some(fetch_reply_to(&state, message, &target, ticket).await);
    }
    let account = state.store.account(target.account_id).await.map_err(err)?;
    let addresses = own_addresses(&state, account.id).await?;
    let (to, cc) = reply_recipients(&target, &my_emails(&account, &addresses));
    Ok(ReplyDraft {
        account_id: account.id,
        from: reply_sender(&target, &addresses),
        to,
        cc,
        subject: reply_subject(&target.subject),
    })
}

/// `Reply-To` d'un message synchronisé avant que l'appli le relève, lu sur le serveur et gardé. Sans réponse du serveur, on répond à l'expéditeur.
async fn fetch_reply_to(
    state: &AppState,
    message: MessageId,
    target: &ReplyTarget,
    ticket: thoda_sync::MailboxTicket,
) -> Vec<Address> {
    let Ok(provider) = state.engine.lease(target.account_id, ticket).await else {
        return vec![];
    };
    let Ok(Some(source)) = state.store.message_location(message).await else {
        return vec![];
    };
    let Ok(raw) = provider
        .fetch_raw(&source.folder, &source.remote_id, source.validity)
        .await
    else {
        return vec![];
    };
    let (message_id, reply_to) = thoda_imap::reply_to_of(&raw);
    // L'identifiant distant a pu changer de message entre-temps.
    if !source.matches(&message_id) {
        return vec![];
    }
    if let Err(e) = state.store.set_reply_to(message, &reply_to).await {
        log::warn!("Reply-To non enregistré : {e}");
    }
    reply_to
}

/// Adresses d'envoi du compte, en plus de sa principale.
pub(crate) async fn own_addresses(state: &AppState, account: AccountId) -> CmdResult<Vec<AccountAddress>> {
    Ok(state
        .store
        .account_addresses()
        .await
        .map_err(err)?
        .into_iter()
        .filter(|a| a.account_id == account)
        .collect())
}

/// Toutes mes adresses sur ce compte, en minuscules.
fn my_emails(account: &Account, addresses: &[AccountAddress]) -> Vec<String> {
    std::iter::once(account.email.to_lowercase())
        .chain(addresses.iter().map(|a| a.email.to_lowercase()))
        .collect()
}

/// L'expéditeur d'un message : l'adresse principale du compte, ou une de ses adresses d'envoi, sous son nom (celui du compte à défaut).
pub fn sender(
    account: &Account,
    addresses: &[AccountAddress],
    requested: Option<&str>,
) -> CmdResult<Address> {
    let name = account.display_name.as_deref().unwrap_or_default();
    let Some(requested) = requested
        .map(str::trim)
        .filter(|r| !r.eq_ignore_ascii_case(&account.email))
    else {
        return Ok(Address::new(name, &account.email));
    };
    addresses
        .iter()
        .find(|a| a.account_id == account.id && a.email.eq_ignore_ascii_case(requested))
        .map(|a| Address::new(a.display_name.as_deref().unwrap_or(name), &a.email))
        .ok_or_else(|| format!("{requested} n'est pas une adresse d'envoi de ce compte."))
}

/// Adresse d'envoi à laquelle le message a été écrit (ou d'où il est parti, si c'est le mien) : la réponse en part.
pub fn reply_sender(target: &ReplyTarget, addresses: &[AccountAddress]) -> Option<String> {
    let mine = |email: &str| {
        addresses
            .iter()
            .find(|a| a.account_id == target.account_id && a.email.eq_ignore_ascii_case(email))
            .map(|a| a.email.clone())
    };
    if target.from_me {
        return mine(&target.from.email);
    }
    target.to.iter().chain(&target.cc).find_map(|a| mine(&a.email))
}

/// Répondre à tous : l'auteur (ou son `Reply-To`), les autres destinataires en copie. À mon propre message : les mêmes destinataires. Aucune de mes adresses (`me`, en minuscules) n'est reprise.
pub fn reply_recipients(target: &ReplyTarget, me: &[String]) -> (Vec<Address>, Vec<Address>) {
    if target.from_me {
        return (dedup(&target.to, &[], me), dedup(&target.cc, &target.to, me));
    }
    let to = match &target.reply_to {
        Some(list) if !list.is_empty() => list.clone(),
        _ => vec![target.from.clone()],
    };
    let others: Vec<Address> = target.to.iter().chain(&target.cc).cloned().collect();
    let cc = dedup(&others, &to, me);
    (to, cc)
}

/// Sans doublon, sans moi, sans ce qui est déjà dans `already`.
fn dedup(list: &[Address], already: &[Address], me: &[String]) -> Vec<Address> {
    let mut out: Vec<Address> = Vec::new();
    for a in list {
        let taken = |b: &Address| b.email.eq_ignore_ascii_case(&a.email);
        if me.contains(&a.email.to_lowercase()) || already.iter().any(taken) || out.iter().any(taken) {
            continue;
        }
        out.push(a.clone());
    }
    out
}

/// Envoie un message rédigé dans l'appli. Une réponse reprend les en-têtes du fil et cite le message auquel elle répond. Renvoie ce qu'il faut signaler malgré l'envoi réussi.
#[tauri::command]
pub async fn send_message(state: State<'_, AppState>, draft: Draft) -> CmdResult<Option<String>> {
    // Avant de lire le compte et le message auquel on répond : remplacée entre-temps, la boîte ne reçoit pas ce qui a été préparé avec l'ancienne.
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
    let signature = state.store.signature(account.id).await.map_err(err)?;
    let mut message = outgoing(from, &draft, target.as_ref(), signature.as_deref(), now())?;
    message.attachments = crate::attachments::read_attachments(&state.picked_files, &draft.attachments)?;
    let provider = state.engine.lease(account.id, ticket).await.map_err(|e| {
        e.message(|| {
            tr!(
                "Ce compte n'est pas connecté : réessaie dans un instant.",
                "This account isn’t connected: try again in a moment."
            )
        })
    })?;
    let report = provider
        .send(&message)
        .await
        .map_err(|e| tr!("Envoi impossible : {e}", "Couldn’t send: {e}"))?;
    let warning = report.sent_copy_error.map(|e| {
        tr!(
            "Le message est parti, mais sa copie n'a pas pu être rangée dans Envoyés ({e}).",
            "The message was sent, but its copy couldn’t be filed in Sent ({e})."
        )
    });
    // La copie rangée dans Envoyés rejoint le fil à cette passe.
    state.engine.sync_now(account.id);
    Ok(warning)
}

/// Le message auquel on répond est bien celui que l'interface a montré, et il appartient au compte d'envoi.
pub fn check_target(account: &Account, draft: &Draft, target: Option<&ReplyTarget>) -> CmdResult<()> {
    let Some(target) = target else { return Ok(()) };
    if target.account_id != account.id {
        return Err(tr!(
            "La réponse doit partir du compte qui a reçu le message.",
            "The reply must be sent from the account that received the message."
        ));
    }
    if draft.reply_to_header.as_deref() != Some(target.message_id.as_str()) {
        return Err(tr!(
            "Le message auquel tu réponds a changé : rouvre le fil pour reprendre ta réponse.",
            "The message you’re replying to has changed: reopen the thread to resume your reply."
        ));
    }
    Ok(())
}

pub(crate) fn now() -> i64 {
    Local::now().timestamp()
}

/// Le message tel qu'il partira.
pub fn outgoing(
    from: Address,
    draft: &Draft,
    target: Option<&ReplyTarget>,
    signature: Option<&str>,
    date: i64,
) -> CmdResult<OutgoingMessage> {
    let to = addresses(&draft.to)?;
    let cc = addresses(&draft.cc)?;
    let bcc = addresses(&draft.bcc)?;
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(tr!(
            "Ajoute au moins un destinataire.",
            "Add at least one recipient."
        ));
    }
    let quote = target.and_then(|t| {
        let text = t.text.as_deref()?.trim();
        (!text.is_empty()).then(|| Quoted {
            attribution: attribution(t),
            text: text.to_owned(),
        })
    });
    let body = compose(&draft.body, signature, quote.as_ref());
    let mut references = target.map(|t| t.references.clone()).unwrap_or_default();
    if let Some(t) = target
        && !references.contains(&t.message_id)
    {
        references.push(t.message_id.clone());
    }
    Ok(OutgoingMessage {
        message_id: new_message_id(&from),
        date,
        from,
        to,
        cc,
        bcc,
        subject: draft.subject.trim().to_owned(),
        in_reply_to: target.map(|t| t.message_id.clone()),
        references,
        text: body.text,
        html: body.html,
        attachments: vec![],
    })
}

/// `Message-ID` neuf, au domaine de l'expéditeur.
pub fn new_message_id(from: &Address) -> String {
    let domain = from.email.rsplit_once('@').map_or("thoda.dev", |(_, d)| d);
    format!("{}@{domain}", uuid::Uuid::new_v4().simple())
}

fn addresses(list: &[String]) -> CmdResult<Vec<Address>> {
    list.iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| parse_address(s).ok_or_else(|| tr!("Adresse invalide : {s}", "Invalid address: {s}")))
        .collect()
}

/// « Julien <julien@exemple.fr> », « "Martin, Julien" <julien@exemple.fr> » ou « julien@exemple.fr ».
pub fn parse_address(input: &str) -> Option<Address> {
    let input = input.trim();
    let (name, email) = match input.rsplit_once('<') {
        Some((name, rest)) => (
            name.trim().trim_matches('"').trim(),
            rest.strip_suffix('>')?.trim(),
        ),
        None => ("", input),
    };
    let (local, domain) = email.split_once('@')?;
    let valid = !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | ',' | ';'))
        && !domain.contains('@');
    valid.then(|| Address::new(name, email))
}

/// « Le mer. 10 déc. 2026 à 14:32, Julien <julien@exemple.fr> a écrit : »
fn attribution(target: &ReplyTarget) -> String {
    attribution_in(thoda_core::lang(), target)
}

fn attribution_in(lang: thoda_core::Lang, target: &ReplyTarget) -> String {
    let who = match target.from.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => format!("{name} <{}>", target.from.email),
        _ => target.from.email.clone(),
    };
    match DateTime::from_timestamp(target.date, 0) {
        Some(date) => {
            let date = date.with_timezone(&Local);
            match lang {
                thoda_core::Lang::Fr => format!("Le {}, {who} a écrit :", french_date(&date)),
                thoda_core::Lang::En => format!("On {}, {who} wrote:", english_date(&date)),
            }
        }
        None => match lang {
            thoda_core::Lang::Fr => format!("{who} a écrit :"),
            thoda_core::Lang::En => format!("{who} wrote:"),
        },
    }
}

pub(crate) fn english_date(date: &DateTime<Local>) -> String {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {} {}, {}, at {:02}:{:02}",
        DAYS[date.weekday().num_days_from_monday() as usize],
        MONTHS[date.month0() as usize],
        date.day(),
        date.year(),
        date.hour(),
        date.minute()
    )
}

pub(crate) fn french_date(date: &DateTime<Local>) -> String {
    const DAYS: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];
    const MONTHS: [&str; 12] = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc.",
    ];
    format!(
        "{} {} {} {} à {:02}:{:02}",
        DAYS[date.weekday().num_days_from_monday() as usize],
        date.day(),
        MONTHS[date.month0() as usize],
        date.year(),
        date.hour(),
        date.minute()
    )
}

/// Signature HTML du compte, telle que saisie.
#[tauri::command]
pub async fn account_signature(state: State<'_, AppState>, account: AccountId) -> CmdResult<Option<String>> {
    state.store.signature(account).await.map_err(err)
}

#[tauri::command]
pub async fn set_account_signature(
    state: State<'_, AppState>,
    account: AccountId,
    html: String,
) -> CmdResult<()> {
    state.store.set_signature(account, &html).await.map_err(err)
}

/// Aperçu d'une signature, assainie comme à l'envoi, dans un document pour l'iframe. Ses images s'affichent : c'est la nôtre.
#[tauri::command]
pub fn signature_preview(html: String) -> String {
    thoda_html::document(&thoda_html::sanitize(&html, true).html, true)
}

#[cfg(test)]
mod tests {
    use thoda_core::{AccountKind, ViewMode};

    use super::*;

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

    fn target() -> ReplyTarget {
        ReplyTarget {
            account_id: 1,
            thread_id: 7,
            message_id: "b@exemple.fr".into(),
            references: vec!["a@exemple.fr".into()],
            subject: "Mise en prod".into(),
            from: Address::new("Julien", "julien@exemple.fr"),
            reply_to: Some(vec![]),
            to: vec![
                Address::new("Moi", "MOI@exemple.fr"),
                Address::new("Marie", "marie@exemple.fr"),
            ],
            cc: vec![
                Address::new("", "julien@exemple.fr"),
                Address::new("", "paul@exemple.fr"),
            ],
            date: 1_765_373_520,
            from_me: false,
            text: Some("On livre jeudi ?".into()),
        }
    }

    fn draft(to: &[&str]) -> Draft {
        Draft {
            account_id: 1,
            to: to.iter().map(|s| (*s).to_owned()).collect(),
            cc: vec![],
            bcc: vec![],
            subject: "Re: Mise en prod".into(),
            body: "Oui, **jeudi**.".into(),
            reply_to: Some(2),
            reply_to_header: Some("b@exemple.fr".into()),
            attachments: vec![],
            from: None,
            draft_id: None,
        }
    }

    fn main() -> Address {
        Address::new("Thomas", "moi@exemple.fr")
    }

    /// Mes adresses : la principale et une adresse d'envoi.
    fn me() -> Vec<String> {
        vec!["moi@exemple.fr".into(), "hello@alex.example".into()]
    }

    fn alias() -> AccountAddress {
        AccountAddress {
            id: 3,
            account_id: 1,
            email: "hello@alex.example".into(),
            display_name: Some("Alex Studio".into()),
        }
    }

    #[test]
    fn a_message_leaves_from_the_chosen_address() {
        let a = account();
        assert_eq!(
            sender(&a, &[alias()], None).unwrap(),
            Address::new("Thomas", "moi@exemple.fr")
        );
        assert_eq!(
            sender(&a, &[alias()], Some("MOI@exemple.fr")).unwrap(),
            Address::new("Thomas", "moi@exemple.fr")
        );
        assert_eq!(
            sender(&a, &[alias()], Some("Hello@Alex.example")).unwrap(),
            Address::new("Alex Studio", "hello@alex.example")
        );
        let mut unnamed = alias();
        unnamed.display_name = None;
        assert_eq!(
            sender(&a, &[unnamed], Some("hello@alex.example")).unwrap(),
            Address::new("Thomas", "hello@alex.example"),
            "le nom du compte à défaut"
        );
        assert!(sender(&a, &[alias()], Some("autre@exemple.fr")).is_err());
        let mut elsewhere = alias();
        elsewhere.account_id = 2;
        assert!(
            sender(&a, &[elsewhere], Some("hello@alex.example")).is_err(),
            "adresse d'un autre compte"
        );
    }

    #[test]
    fn a_reply_leaves_from_the_address_it_was_sent_to() {
        let mut t = target();
        assert_eq!(
            reply_sender(&t, &[alias()]),
            None,
            "envoyé à l'adresse principale"
        );
        t.cc.push(Address::new("", "Hello@alex.example"));
        assert_eq!(
            reply_sender(&t, &[alias()]).as_deref(),
            Some("hello@alex.example")
        );
        let mut mine = target();
        mine.from_me = true;
        mine.from = Address::new("Alex", "hello@alex.example");
        assert_eq!(
            reply_sender(&mine, &[alias()]).as_deref(),
            Some("hello@alex.example"),
            "ma propre réponse"
        );
    }

    #[test]
    fn a_reply_never_copies_my_other_addresses() {
        let mut t = target();
        t.cc.push(Address::new("Alex", "HELLO@alex.example"));
        let (_, cc) = reply_recipients(&t, &me());
        assert_eq!(emails(&cc), ["marie@exemple.fr", "paul@exemple.fr"]);
    }

    fn emails(list: &[Address]) -> Vec<&str> {
        list.iter().map(|a| a.email.as_str()).collect()
    }

    #[test]
    fn a_reply_is_sent_only_to_the_message_seen_in_the_interface() {
        let d = draft(&["julien@exemple.fr"]);
        assert!(check_target(&account(), &d, Some(&target())).is_ok());

        let mut other = target();
        other.message_id = "autre@exemple.fr".into();
        assert!(
            check_target(&account(), &d, Some(&other)).is_err(),
            "identifiant réattribué à un autre message"
        );

        let mut unseen = draft(&["julien@exemple.fr"]);
        unseen.reply_to_header = None;
        assert!(check_target(&account(), &unseen, Some(&target())).is_err());

        let mut elsewhere = target();
        elsewhere.account_id = 9;
        assert!(check_target(&account(), &d, Some(&elsewhere)).is_err());
    }

    #[test]
    fn a_reply_goes_to_the_author_and_copies_the_others() {
        let (to, cc) = reply_recipients(&target(), &me());
        assert_eq!(emails(&to), ["julien@exemple.fr"]);
        assert_eq!(
            emails(&cc),
            ["marie@exemple.fr", "paul@exemple.fr"],
            "sans moi ni l'auteur"
        );
    }

    #[test]
    fn a_reply_goes_to_reply_to_when_there_is_one() {
        let mut t = target();
        t.reply_to = Some(vec![Address::new("", "liste@exemple.fr")]);
        let (to, cc) = reply_recipients(&t, &me());
        assert_eq!(emails(&to), ["liste@exemple.fr"]);
        assert_eq!(
            emails(&cc),
            ["marie@exemple.fr", "julien@exemple.fr", "paul@exemple.fr"]
        );
    }

    #[test]
    fn replying_to_my_own_message_writes_to_the_same_people() {
        let mut t = target();
        t.from_me = true;
        t.from = Address::new("Moi", "moi@exemple.fr");
        t.to = vec![Address::new("Julien", "julien@exemple.fr")];
        t.cc = vec![
            Address::new("", "julien@exemple.fr"),
            Address::new("", "paul@exemple.fr"),
        ];
        let (to, cc) = reply_recipients(&t, &me());
        assert_eq!(emails(&to), ["julien@exemple.fr"]);
        assert_eq!(emails(&cc), ["paul@exemple.fr"]);
    }

    #[test]
    fn a_reply_carries_the_thread_headers_and_quotes_the_message() {
        let m = outgoing(
            Address::new("Thomas", "moi@exemple.fr"),
            &draft(&["Julien <julien@exemple.fr>"]),
            Some(&target()),
            Some("<p>Thomas</p>"),
            1,
        )
        .unwrap();
        assert_eq!(m.in_reply_to.as_deref(), Some("b@exemple.fr"));
        assert_eq!(m.references, ["a@exemple.fr", "b@exemple.fr"]);
        assert_eq!(m.to, vec![Address::new("Julien", "julien@exemple.fr")]);
        assert_eq!(m.from, Address::new("Thomas", "moi@exemple.fr"));
        assert!(m.message_id.ends_with("@exemple.fr"));
        assert!(m.html.contains("<strong>jeudi</strong>"));
        assert!(m.text.contains("-- \nThomas"));
        assert!(
            m.text
                .contains("Julien <julien@exemple.fr> a écrit :\n> On livre jeudi ?"),
            "{}",
            m.text
        );
    }

    #[test]
    fn a_new_message_has_no_thread_headers() {
        let mut d = draft(&["julien@exemple.fr"]);
        d.reply_to = None;
        let m = outgoing(main(), &d, None, None, 1).unwrap();
        assert_eq!(m.in_reply_to, None);
        assert!(m.references.is_empty());
        assert_eq!(m.text, "Oui, **jeudi**.\n");
    }

    #[test]
    fn every_message_gets_its_own_id() {
        let a = outgoing(main(), &draft(&["julien@exemple.fr"]), None, None, 1).unwrap();
        let b = outgoing(main(), &draft(&["julien@exemple.fr"]), None, None, 1).unwrap();
        assert_ne!(a.message_id, b.message_id);
    }

    #[test]
    fn a_message_needs_a_valid_recipient() {
        assert!(outgoing(main(), &draft(&[]), None, None, 1).is_err());
        let e = outgoing(main(), &draft(&["julien"]), None, None, 1).unwrap_err();
        assert!(e.contains("julien"));
    }

    #[test]
    fn addresses_as_typed() {
        assert_eq!(
            parse_address(" julien@exemple.fr "),
            Some(Address::new("", "julien@exemple.fr"))
        );
        assert_eq!(
            parse_address("Julien <julien@exemple.fr>"),
            Some(Address::new("Julien", "julien@exemple.fr"))
        );
        assert_eq!(
            parse_address("\"Martin, Julien\" <julien@exemple.fr>"),
            Some(Address::new("Martin, Julien", "julien@exemple.fr"))
        );
        for bad in [
            "julien",
            "julien@exemple",
            "julien@",
            "@exemple.fr",
            "julien @exemple.fr",
            "a@b@c.fr",
            "Julien <julien@exemple.fr",
        ] {
            assert_eq!(parse_address(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_attribution_is_written_in_the_chosen_language() {
        let text = attribution_in(thoda_core::Lang::En, &target());
        assert!(
            text.starts_with("On ") && text.ends_with(", Julien <julien@exemple.fr> wrote:"),
            "{text}"
        );
        assert!(text.contains("Dec ") && text.contains(", 2025, at "), "{text}");
    }

    #[test]
    fn the_attribution_names_the_author_and_the_date() {
        let text = attribution(&target());
        assert!(
            text.starts_with("Le ") && text.ends_with(", Julien <julien@exemple.fr> a écrit :"),
            "{text}"
        );
        assert!(text.contains("déc. 2025"), "{text}");
    }
}
