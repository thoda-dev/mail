//! Lecture : ouvrir un fil, afficher un message dans le mode choisi, le marquer lu.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use thoda_core::tr;
use thoda_core::{AccountId, Attachment, MessageId, ThreadId, ViewMode};
use thoda_store::{StoredBody, ThreadView};

use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Ce que le drawer affiche d'un message : un texte, ou un document HTML pour une iframe sandboxée. Sa citation et sa signature sont à part, pour être repliées.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MessageContent {
    pub text: Option<String>,
    pub html: Option<String>,
    /// Images distantes remplacées par un emplacement, citation et signature comprises : le drawer propose de les charger.
    pub blocked_images: u32,
    /// Fonds distants bloqués, chargés avec les images.
    pub blocked_backgrounds: u32,
    /// Corps du cache affiché faute d'avoir pu télécharger le complet, avec la raison : le drawer propose de réessayer.
    pub incomplete: Option<String>,
    pub quote: Option<QuoteContent>,
    pub signature: Option<Part>,
    /// Hors images affichées dans le corps.
    pub attachments: Vec<Attachment>,
}

/// Nature d'une citation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum QuoteKind {
    Reply,
    Forward,
}

impl From<thoda_store::QuoteKind> for QuoteKind {
    fn from(kind: thoda_store::QuoteKind) -> Self {
        match kind {
            thoda_store::QuoteKind::Reply => Self::Reply,
            thoda_store::QuoteKind::Forward => Self::Forward,
        }
    }
}

/// Partie citée : repliée si le fil contient déjà ce qu'elle reprend, visible sinon (transfert, message absent du cache).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuoteContent {
    pub kind: QuoteKind,
    /// Messages du fil qu'elle reprend.
    pub in_thread: u32,
    pub text: Option<String>,
    pub html: Option<String>,
    /// En-têtes d'un message transféré affiché en texte, à montrer en carte.
    pub headers: Vec<ForwardHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ForwardHeader {
    pub name: String,
    pub value: String,
}

/// Une partie repliable : en texte, ou en document HTML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct Part {
    pub text: Option<String>,
    pub html: Option<String>,
}

/// Contenu affiché d'un message. Le mode HTML complet charge le contenu distant, mais aucun script, pas plus que l'assaini.
fn render(body: &StoredBody, mode: ViewMode, remote_images: bool) -> MessageContent {
    let Some(html) = body.html.as_deref().filter(|_| mode != ViewMode::Text) else {
        return as_text(body);
    };
    let remote = remote_images || mode == ViewMode::Full;
    let mut split = thoda_html::quote::split_html(html);
    // Citation sans marqueur, trouvée par comparaison avec le fil : coupée là où son texte commence.
    if split.quote.is_none()
        && let Some(quote) = &body.quote
        && let Some(at) = thoda_html::quote::split_html_at(&split.useful, &quote.text)
    {
        split.useful = at.useful;
        split.quote = at.quote.map(|(_, html)| (quote.kind, html));
    }
    let (mut blocked, mut backgrounds) = (0, 0);
    let mut document = |html: &str| {
        let clean = thoda_html::sanitize(html, remote);
        blocked += clean.blocked_images as u32;
        backgrounds += clean.blocked_backgrounds as u32;
        thoda_html::document(&clean.html, remote)
    };
    // Un transfert sans commentaire : rien à afficher au-dessus de sa carte.
    let empty = split.quote.is_some()
        && thoda_html::to_text(&split.useful).trim().is_empty()
        && !split.useful.contains("<img");
    let main = (!empty).then(|| document(&split.useful));
    let quote = split.quote.map(|(kind, html)| QuoteContent {
        kind: kind.into(),
        in_thread: body.quote.as_ref().map_or(0, |q| q.in_thread),
        text: None,
        html: Some(document(&html)),
        headers: Vec::new(),
    });
    let signature = split.signature.map(|html| Part {
        text: None,
        html: Some(document(&html)),
    });
    MessageContent {
        text: None,
        html: main,
        blocked_images: blocked,
        blocked_backgrounds: backgrounds,
        incomplete: None,
        quote,
        signature,
        attachments: vec![],
    }
}

/// Message en texte, découpé comme la synchro l'a rangé. Un corps rangé avant la détection des citations s'affiche entier.
fn as_text(body: &StoredBody) -> MessageContent {
    let whole = || {
        body.text_plain
            .clone()
            .or_else(|| body.html.as_deref().map(thoda_html::to_text))
    };
    let text = match &body.useful_text {
        Some(useful) => Some(useful.clone()).filter(|t| !t.trim().is_empty()),
        None => whole(),
    };
    let quote = body.quote.as_ref().map(|quote| {
        let (headers, text) = match quote.kind {
            thoda_store::QuoteKind::Forward => {
                let (headers, text) = thoda_html::quote::forward_headers(&quote.text);
                let headers = headers
                    .into_iter()
                    .map(|(name, value)| ForwardHeader { name, value })
                    .collect();
                (headers, text)
            }
            thoda_store::QuoteKind::Reply => (Vec::new(), quote.text.clone()),
        };
        QuoteContent {
            kind: quote.kind.into(),
            in_thread: quote.in_thread,
            text: Some(text),
            html: None,
            headers,
        }
    });
    MessageContent {
        text,
        html: None,
        blocked_images: 0,
        blocked_backgrounds: 0,
        incomplete: None,
        quote,
        signature: body.signature_text.clone().map(|text| Part {
            text: Some(text),
            html: None,
        }),
        attachments: vec![],
    }
}

/// Les messages visibles d'un fil, du plus ancien au plus récent, plus `reveal` : un message du spam ou de la corbeille ouvert depuis la recherche.
#[tauri::command]
pub async fn open_thread(
    state: State<'_, AppState>,
    id: ThreadId,
    reveal: Option<MessageId>,
) -> CmdResult<ThreadView> {
    state
        .store
        .thread_revealing(id, reveal)
        .await
        .map_err(|e| e.to_string())
}

/// Fil actuel d'un message : le drawer suit ainsi un fil que la synchro a réuni à un autre.
#[tauri::command]
pub async fn message_thread(state: State<'_, AppState>, id: MessageId) -> CmdResult<Option<ThreadId>> {
    state.store.message_thread(id).await.map_err(|e| e.to_string())
}

/// Contenu d'un message dans le mode choisi. Un message synchronisé sans son corps (gros message) est d'abord téléchargé.
#[tauri::command]
pub async fn message_content(
    app: AppHandle,
    state: State<'_, AppState>,
    id: MessageId,
    mode: ViewMode,
    remote_images: bool,
) -> CmdResult<MessageContent> {
    let ticket = state.engine.ticket();
    let mut body = state.store.message_body(id).await.map_err(|e| e.to_string())?;
    let mut content = None;
    if !body.fetched {
        match fetch_body(&state, id, body.account_id, ticket).await {
            Ok(thread) => {
                emit_changed(&app, body.account_id, thread);
                body = state.store.message_body(id).await.map_err(|e| e.to_string())?;
            }
            Err(e) => content = Some(or_cached(&body, e, mode, remote_images)?),
        }
    }
    let mut content = content.unwrap_or_else(|| render(&body, mode, remote_images));
    content.attachments = state.store.attachments(id).await.map_err(|e| e.to_string())?;
    Ok(content)
}

/// Un corps déjà rangé mais à retélécharger (images intégrées d'avant leur prise en charge) reste lisible quand le téléchargement échoue, signalé incomplet.
fn or_cached(
    body: &StoredBody,
    error: String,
    mode: ViewMode,
    remote_images: bool,
) -> CmdResult<MessageContent> {
    if body.text_plain.is_none() && body.html.is_none() {
        return Err(error);
    }
    log::info!("corps en cache affiché : {error}");
    Ok(MessageContent {
        incomplete: Some(error),
        ..render(body, mode, remote_images)
    })
}

async fn fetch_body(
    state: &AppState,
    id: MessageId,
    account: AccountId,
    ticket: thoda_sync::MailboxTicket,
) -> CmdResult<ThreadId> {
    let provider = state.engine.lease(account, ticket).await.map_err(|e| {
        e.message(|| {
            tr!(
                "Ce compte ne se synchronise pas : impossible de télécharger le message.",
                "This account doesn’t sync: the message can’t be downloaded."
            )
        })
    })?;
    let source = state
        .store
        .message_location(id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            tr!(
                "Ce message n'est plus sur le serveur.",
                "This message is no longer on the server."
            )
        })?;
    let raw = provider
        .fetch_raw(&source.folder, &source.remote_id, source.validity)
        .await
        .map_err(|e| {
            tr!(
                "Téléchargement du message impossible : {e}",
                "Couldn’t download the message: {e}"
            )
        })?;
    let (text, html, attachments) = thoda_imap::body_of(&raw);
    state
        .store
        .save_fetched_body(id, &source, text, html, &attachments)
        .await
        .map_err(|e| e.to_string())
}

/// Marque le fil lu dans le cache, puis sur le serveur en tâche de fond. Un marquage que le serveur ne reçoit pas reste en attente et repart à chaque passe.
#[tauri::command]
pub async fn mark_thread_read(app: AppHandle, state: State<'_, AppState>, id: ThreadId) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    let account = state
        .store
        .thread(id)
        .await
        .map_err(|e| e.to_string())?
        .account_id;
    let _held = hold(&state, account, ticket).await?;
    if !state
        .store
        .mark_thread_read(id)
        .await
        .map_err(|e| e.to_string())?
    {
        return Ok(());
    }
    emit_changed(&app, account, id);
    push_flags_later(&state, account);
    Ok(())
}

/// Marque un message (`message`), ou le fil `thread` entier, lu ou non lu. Un fil remis en non lu l'est par son dernier message reçu ; marqué lu, il l'est en entier. `revealed`, le message que la recherche a fait afficher (spam, corbeille), compte dans le fil. Le serveur suit en tâche de fond, comme pour [`mark_thread_read`].
#[tauri::command]
pub async fn set_unread(
    app: AppHandle,
    state: State<'_, AppState>,
    thread: ThreadId,
    message: Option<MessageId>,
    unread: bool,
    revealed: Option<MessageId>,
) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    let account = state
        .store
        .thread(thread)
        .await
        .map_err(|e| e.to_string())?
        .account_id;
    let _held = hold(&state, account, ticket).await?;
    // Les messages visés sont du même compte que le fil : c'est sa boîte qui est tenue.
    for id in message.iter().chain(&revealed) {
        let owner = state
            .store
            .reply_target(*id)
            .await
            .map_err(|e| e.to_string())?
            .account_id;
        if owner != account {
            return Err(tr!(
                "Ce message n'est pas dans ce fil.",
                "This message isn’t in this thread."
            ));
        }
    }
    let touched = match (message, unread) {
        (Some(message), _) => state.store.mark_messages(&[message], unread).await,
        (None, true) => state.store.mark_thread_unread(thread, revealed).await,
        (None, false) => state
            .store
            .mark_thread_read_revealing(thread, revealed)
            .await
            .map(|marked| {
                if marked {
                    [thread].into()
                } else {
                    Default::default()
                }
            }),
    }
    .map_err(|e| e.to_string())?;
    for id in touched {
        emit_changed(&app, account, id);
    }
    push_flags_later(&state, account);
    Ok(())
}

/// Retient le remplacement de la boîte du compte pendant une écriture dans sa copie locale, et la refuse si la boîte a été remplacée depuis le début de la commande.
async fn hold(
    state: &AppState,
    account: AccountId,
    ticket: thoda_sync::MailboxTicket,
) -> CmdResult<thoda_sync::Hold> {
    state
        .engine
        .hold(account, ticket)
        .await
        .map_err(|e| e.message(String::new))
}

/// Envoie au serveur les marquages en attente du compte, en tâche de fond. Un marquage qu'il ne reçoit pas reste en attente et repart à chaque passe.
fn push_flags_later(state: &AppState, account: AccountId) {
    let (engine, store) = (state.engine.clone(), state.store.clone());
    tauri::async_runtime::spawn(async move {
        // Les marquages en attente sont relus dans le cache au moment de l'envoi : ceux de la boîte actuelle.
        let Ok(provider) = engine.lease(account, engine.ticket()).await else {
            return;
        };
        if let Err(e) = thoda_sync::push_pending_flags(&store, provider.as_ref(), account).await {
            log::info!("compte {account} : marquage en attente du serveur ({e})");
        }
    });
}

/// Mode d'affichage par défaut des messages d'un compte.
#[tauri::command]
pub async fn set_view_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    account: AccountId,
    mode: ViewMode,
) -> CmdResult<()> {
    state
        .store
        .set_view_mode(account, mode)
        .await
        .map_err(|e| e.to_string())?;
    tauri_specta::Event::emit(&crate::events::AccountsChanged, &app).map_err(|e| e.to_string())
}

fn emit_changed(app: &AppHandle, account: AccountId, thread: ThreadId) {
    let event = crate::events::MailChanged {
        account_id: account,
        thread_ids: vec![thread],
    };
    if let Err(e) = tauri_specta::Event::emit(&event, app) {
        log::warn!("événement MailChanged non émis : {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(text: Option<&str>, html: Option<&str>) -> StoredBody {
        StoredBody {
            account_id: 1,
            fetched: true,
            text_plain: text.map(str::to_owned),
            html: html.map(str::to_owned),
            ..StoredBody::default()
        }
    }

    /// Corps tel que la synchro le range : découpé, sa citation reprenant `in_thread` messages du fil.
    fn split_body(text: &str, in_thread: u32) -> StoredBody {
        let split = thoda_html::quote::split_text(text);
        StoredBody {
            useful_text: Some(split.useful),
            quote: split.quote.map(|(kind, text)| thoda_store::StoredQuote {
                kind,
                text,
                in_thread,
            }),
            signature_text: split.signature,
            ..body(Some(text), None)
        }
    }

    #[test]
    fn text_mode_sets_the_quote_and_the_signature_apart() {
        let content = render(
            &split_body(
                "Parfait.\n\n-- \nJulien\n\nLe mer. 10 déc., Thomas a écrit :\n> Jeudi 14h ?\n",
                1,
            ),
            ViewMode::Text,
            false,
        );
        assert_eq!(content.text.as_deref(), Some("Parfait."));
        assert_eq!(content.signature.unwrap().text.as_deref(), Some("Julien"));
        let quote = content.quote.unwrap();
        assert_eq!(quote.kind, QuoteKind::Reply);
        assert_eq!(quote.in_thread, 1);
        assert!(quote.text.unwrap().contains("> Jeudi 14h ?"));
        assert!(quote.headers.is_empty());
    }

    #[test]
    fn html_mode_folds_a_quote_found_only_through_the_thread() {
        let html = "<p>C'est confirmé pour le 14.</p><p>Bonjour, pouvez-vous me confirmer la date de la formation ?</p>";
        let mut stored = body(None, Some(html));
        stored.quote = Some(thoda_store::StoredQuote {
            kind: thoda_store::QuoteKind::Reply,
            text: "Bonjour, pouvez-vous me confirmer la date de la formation ?".into(),
            in_thread: 1,
        });
        let content = render(&stored, ViewMode::Clean, false);
        assert!(!content.html.unwrap().contains("pouvez-vous"));
        let quote = content.quote.unwrap();
        assert_eq!(quote.in_thread, 1);
        assert!(quote.html.unwrap().contains("pouvez-vous"));
    }

    #[test]
    fn a_bare_forward_shows_no_empty_html_above_it() {
        let html =
            r#"<div class="moz-forward-container">-------- Forwarded Message --------<br>Voici.</div>"#;
        let content = render(&body(None, Some(html)), ViewMode::Clean, false);
        assert_eq!(content.html, None);
        assert_eq!(content.quote.unwrap().kind, QuoteKind::Forward);
    }

    #[test]
    fn a_forward_shows_its_headers_apart() {
        let content = render(
            &split_body(
                "Pour info.\n\n---------- Forwarded message ---------\nDe : Direction\nObjet : Sessions T1\n\nDeux sessions.\n",
                0,
            ),
            ViewMode::Text,
            false,
        );
        let quote = content.quote.unwrap();
        assert_eq!(quote.kind, QuoteKind::Forward);
        assert_eq!(quote.text.as_deref(), Some("Deux sessions."));
        assert_eq!(
            quote.headers,
            vec![
                ForwardHeader {
                    name: "De".into(),
                    value: "Direction".into()
                },
                ForwardHeader {
                    name: "Objet".into(),
                    value: "Sessions T1".into()
                },
            ]
        );
    }

    #[test]
    fn html_mode_folds_the_quoted_html_and_counts_all_its_images() {
        let html = r#"<div>Merci.<img src="https://a.fr/1.png"></div><div class="gmail_quote"><div class="gmail_attr">Le 10 déc., Julien a écrit :</div><blockquote class="gmail_quote">Salut <img src="https://b.fr/2.png"></blockquote></div>"#;
        let mut stored = body(None, Some(html));
        stored.quote = Some(thoda_store::StoredQuote {
            kind: thoda_store::QuoteKind::Reply,
            text: "Salut".into(),
            in_thread: 2,
        });
        let content = render(&stored, ViewMode::Clean, false);
        let main = content.html.unwrap();
        assert!(main.contains("Merci.") && !main.contains("Salut"), "{main}");
        let quote = content.quote.unwrap();
        assert_eq!(quote.in_thread, 2);
        let quoted = quote.html.unwrap();
        assert!(
            quoted.contains("Salut") && quoted.contains("Content-Security-Policy"),
            "{quoted}"
        );
        assert_eq!(content.blocked_images, 2);
        assert_eq!(content.blocked_backgrounds, 0);
    }

    const NEWSLETTER: &str = r#"<p>Bonjour</p><img src="https://pixel.fr/t.gif"><script>x()</script>"#;

    #[test]
    fn text_mode_prefers_the_plain_part_then_converts_the_html() {
        let both = render(
            &body(Some("Bonjour en texte"), Some(NEWSLETTER)),
            ViewMode::Text,
            false,
        );
        assert_eq!(both.text.as_deref(), Some("Bonjour en texte"));
        assert_eq!(both.html, None);
        let html_only = render(&body(None, Some(NEWSLETTER)), ViewMode::Text, false);
        assert_eq!(html_only.text.as_deref().map(str::trim), Some("Bonjour"));
    }

    #[test]
    fn clean_mode_blocks_remote_images_until_asked() {
        let blocked = render(&body(Some("texte"), Some(NEWSLETTER)), ViewMode::Clean, false);
        let html = blocked.html.unwrap();
        assert!(!html.contains(r#" src="https://pixel.fr"#) && !html.contains("<script"));
        assert!(html.contains(r#"class="thoda-image""#));
        assert_eq!(blocked.blocked_images, 1);
        let loaded = render(&body(None, Some(NEWSLETTER)), ViewMode::Clean, true);
        assert!(loaded.html.unwrap().contains("https://pixel.fr/t.gif"));
        assert_eq!(loaded.blocked_images, 0);
    }

    #[test]
    fn full_mode_loads_remote_content_but_never_scripts() {
        let full = render(&body(None, Some(NEWSLETTER)), ViewMode::Full, false);
        let html = full.html.unwrap();
        assert!(html.contains("https://pixel.fr/t.gif"));
        assert!(!html.contains("<script"));
    }

    #[test]
    fn a_failed_download_shows_the_cached_body_as_incomplete() {
        let cached = body(Some("ancien corps"), None);
        let content = or_cached(&cached, "hors ligne".into(), ViewMode::Text, false).unwrap();
        assert_eq!(content.text.as_deref(), Some("ancien corps"));
        assert_eq!(content.incomplete.as_deref(), Some("hors ligne"));
        assert_eq!(
            or_cached(&body(None, None), "hors ligne".into(), ViewMode::Text, false),
            Err("hors ligne".into())
        );
        assert_eq!(render(&cached, ViewMode::Text, false).incomplete, None);
    }

    #[test]
    fn a_text_only_message_shows_its_text_in_every_mode() {
        for mode in [ViewMode::Text, ViewMode::Clean, ViewMode::Full] {
            let content = render(&body(Some("Juste du texte"), None), mode, false);
            assert_eq!(content.text.as_deref(), Some("Juste du texte"));
            assert_eq!(content.html, None);
        }
    }
}
