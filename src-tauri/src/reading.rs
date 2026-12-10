//! Lecture : ouvrir un fil, afficher un message dans le mode choisi, le marquer lu.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use thoda_core::{AccountId, MessageId, ThreadId, ViewMode};
use thoda_store::{StoredBody, ThreadView};

use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Ce que le drawer affiche d'un message : un texte, ou un document HTML pour une iframe sandboxée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MessageContent {
    pub text: Option<String>,
    pub html: Option<String>,
    /// Images distantes retirées : le drawer propose de les charger.
    pub blocked_images: u32,
    /// Corps du cache affiché faute d'avoir pu télécharger le complet, avec la raison : le drawer propose de réessayer.
    pub incomplete: Option<String>,
}

/// Contenu affiché d'un message. Le mode HTML complet charge le contenu distant, mais aucun script, pas plus que l'assaini.
fn render(body: &StoredBody, mode: ViewMode, remote_images: bool) -> MessageContent {
    let as_text = || MessageContent {
        text: body
            .text_plain
            .clone()
            .or_else(|| body.html.as_deref().map(thoda_html::to_text)),
        html: None,
        blocked_images: 0,
        incomplete: None,
    };
    let Some(html) = body.html.as_deref().filter(|_| mode != ViewMode::Text) else {
        return as_text();
    };
    let remote = remote_images || mode == ViewMode::Full;
    let clean = thoda_html::sanitize(html, remote);
    MessageContent {
        text: None,
        html: Some(thoda_html::document(&clean.html, remote)),
        blocked_images: clean.blocked_images as u32,
        incomplete: None,
    }
}

/// Les messages visibles d'un fil, du plus ancien au plus récent.
#[tauri::command]
pub async fn open_thread(state: State<'_, AppState>, id: ThreadId) -> CmdResult<ThreadView> {
    state.store.thread(id).await.map_err(|e| e.to_string())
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
    let mut body = state.store.message_body(id).await.map_err(|e| e.to_string())?;
    if !body.fetched {
        match fetch_body(&state, id, body.account_id).await {
            Ok(thread) => {
                emit_changed(&app, body.account_id, thread);
                body = state.store.message_body(id).await.map_err(|e| e.to_string())?;
            }
            Err(e) => return or_cached(&body, e, mode, remote_images),
        }
    }
    Ok(render(&body, mode, remote_images))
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

async fn fetch_body(state: &AppState, id: MessageId, account: AccountId) -> CmdResult<ThreadId> {
    let provider = state
        .engine
        .provider(account)
        .ok_or("Ce compte ne se synchronise pas : impossible de télécharger le message.")?;
    let source = state
        .store
        .message_location(id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Ce message n'est plus sur le serveur.")?;
    let raw = provider
        .fetch_raw(&source.folder, &source.remote_id, source.validity)
        .await
        .map_err(|e| format!("Téléchargement du message impossible : {e}"))?;
    let (text, html, attachments) = thoda_imap::body_of(&raw);
    state
        .store
        .save_fetched_body(id, &source, text, html, attachments)
        .await
        .map_err(|e| e.to_string())
}

/// Marque le fil lu dans le cache, puis sur le serveur en tâche de fond. Un marquage que le serveur ne reçoit pas reste en attente et repart à chaque passe.
#[tauri::command]
pub async fn mark_thread_read(app: AppHandle, state: State<'_, AppState>, id: ThreadId) -> CmdResult<()> {
    let account = state
        .store
        .thread(id)
        .await
        .map_err(|e| e.to_string())?
        .account_id;
    if !state
        .store
        .mark_thread_read(id)
        .await
        .map_err(|e| e.to_string())?
    {
        return Ok(());
    }
    emit_changed(&app, account, id);
    if let Some(provider) = state.engine.provider(account) {
        let store = state.store.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = thoda_sync::push_pending_flags(&store, provider.as_ref(), account).await {
                log::info!("compte {account} : marquage lu en attente du serveur ({e})");
            }
        });
    }
    Ok(())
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
        }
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
        assert!(!html.contains("pixel.fr") && !html.contains("<script"));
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
