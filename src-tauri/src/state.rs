use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thoda_core::tr;

use serde::Serialize;
use specta::Type;

use tauri::AppHandle;
use tauri_specta::Event;
use thoda_core::demo::DemoProvider;
use thoda_core::{Account, AccountId, AccountKind, MailProvider, ThreadId};
use thoda_imap::{ImapAccountConfig, ImapProvider, Login, OauthTokens};
use thoda_store::Store;
use thoda_sync::{EventSink, SyncEngine};

use crate::credentials;
use crate::events::{MailChanged, SyncStatus};

pub struct AppState {
    pub store: Store,
    pub engine: Arc<SyncEngine>,
    pub sink: Arc<TauriSink>,
    pub account_locks: crate::accounts::AccountLocks,
    /// Création et retrait de comptes, un à la fois : un identifiant libéré n'est réattribué qu'une fois sa synchro arrêtée et son état oublié.
    pub account_ids: tokio::sync::Mutex<()>,
    pub picked_files: crate::attachments::PickedFiles,
    pub sign_ins: crate::oauth::SignIns,
}

impl AppState {
    /// Lance la synchro d'un compte, si son type est pris en charge. Une erreur de trousseau s'affiche comme une erreur de synchro.
    pub fn start_sync(&self, account: Account) {
        match account.kind {
            AccountKind::Demo => {
                if let Some(p) = DemoProvider::for_email(&account.email) {
                    self.engine.start(account, Arc::new(p));
                }
            }
            AccountKind::Imap => {
                let engine = self.engine.clone();
                let sink = self.sink.clone();
                let store = self.store.clone();
                // Le trousseau peut attendre une autorisation : un retrait pendant ce temps annule le démarrage.
                let ticket = engine.prepare(account.id);
                tauri::async_runtime::spawn(async move {
                    match imap_provider(&store, &account).await {
                        Ok(p) => {
                            engine.start_prepared(ticket, account, p);
                        }
                        Err(e) if engine.is_current(&ticket) => {
                            log::warn!("compte {} : {e}", account.id);
                            sink.sync_status(account.id, false, Some(e));
                        }
                        Err(_) => {}
                    }
                });
            }
            // Jalon 6.
            AccountKind::Resend => {}
        }
    }
}

async fn imap_provider(store: &Store, account: &Account) -> Result<Arc<dyn MailProvider>, String> {
    let json = store
        .account_config(account.id)
        .await
        .map_err(|e| e.to_string())?;
    let config: ImapAccountConfig = serde_json::from_str(&json).map_err(|e| {
        tr!(
            "configuration du compte illisible : {e}",
            "unreadable account configuration: {e}"
        )
    })?;
    let login = match config.oauth {
        None => Login::from(credentials::load(AccountKind::Imap, &account.email).await?),
        Some(provider) => {
            let client = crate::oauth::client(provider).ok_or_else(|| crate::oauth::unavailable(provider))?;
            let token = credentials::load_token(AccountKind::Imap, &account.email).await?;
            let email = account.email.clone();
            Login::from(Arc::new(OauthTokens::new(client, token, move |rotation| {
                let email = email.clone();
                Box::pin(async move {
                    // Le jeton précédent sert encore un moment : un échec ici n'interrompt pas la synchro.
                    match credentials::replace_token(AccountKind::Imap, &email, rotation).await {
                        Ok(()) => true,
                        Err(e) => {
                            log::warn!("nouveau jeton non rangé dans le trousseau, à retenter : {e}");
                            false
                        }
                    }
                })
            })))
        }
    };
    Ok(Arc::new(
        ImapProvider::new(config.imap, login).with_smtp(config.smtp),
    ))
}

/// Relaie les changements du moteur de synchro en événements Tauri.
pub struct TauriSink {
    app: AppHandle,
    /// État de chaque compte, relu par le front au démarrage : ce qui est arrivé avant ses écouteurs (synchro lancée, trousseau…) ne doit pas se perdre.
    pub states: SyncStates,
}

impl TauriSink {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            states: SyncStates::default(),
        }
    }
}

/// État de synchro d'un compte, relu par le front au démarrage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    pub syncing: bool,
    /// Erreur de la dernière passe terminée.
    pub error: Option<String>,
    /// Fin de la dernière passe réussie (ms depuis l'époque Unix).
    pub last_synced: Option<f64>,
}

#[derive(Default)]
pub struct SyncStates(Mutex<HashMap<AccountId, SyncState>>);

impl SyncStates {
    /// Une passe qui démarre garde l'erreur et l'heure précédentes ; une passe terminée les remplace.
    pub fn record(&self, account: AccountId, syncing: bool, error: Option<&str>) {
        let mut states = self.0.lock().expect("verrou des états de synchro");
        let state = states.entry(account).or_default();
        state.syncing = syncing;
        if syncing {
            return;
        }
        state.error = error.map(str::to_owned);
        if error.is_none() {
            state.last_synced = Some(now_ms());
        }
    }

    pub fn forget(&self, account: AccountId) {
        self.0
            .lock()
            .expect("verrou des états de synchro")
            .remove(&account);
    }

    pub fn snapshot(&self) -> HashMap<AccountId, SyncState> {
        self.0.lock().expect("verrou des états de synchro").clone()
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

impl EventSink for TauriSink {
    fn mail_changed(&self, account_id: AccountId, thread_ids: Vec<ThreadId>) {
        if let Err(e) = (MailChanged {
            account_id,
            thread_ids,
        })
        .emit(&self.app)
        {
            log::warn!("événement MailChanged non émis : {e}");
        }
    }

    fn sync_status(&self, account_id: AccountId, syncing: bool, error: Option<String>) {
        self.states.record(account_id, syncing, error.as_deref());
        let _ = (SyncStatus {
            account_id,
            syncing,
            error,
        })
        .emit(&self.app);
    }

    fn new_mail(&self, _: AccountId, mails: Vec<thoda_store::NewMail>) {
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move { crate::notify::announce(&app, mails).await });
    }
}

#[cfg(test)]
mod tests {
    use super::SyncStates;

    #[test]
    fn keeps_the_state_of_each_account() {
        let states = SyncStates::default();
        states.record(1, true, None);
        assert!(states.snapshot()[&1].syncing);
        assert_eq!(states.snapshot()[&1].last_synced, None);

        states.record(1, false, Some("trousseau verrouillé"));
        states.record(1, true, None);
        let state = &states.snapshot()[&1];
        assert!(state.syncing);
        assert_eq!(
            state.error.as_deref(),
            Some("trousseau verrouillé"),
            "une passe qui démarre garde l'erreur précédente"
        );

        states.record(1, false, None);
        let state = &states.snapshot()[&1];
        assert!(!state.syncing);
        assert_eq!(state.error, None);
        let synced = state.last_synced.expect("heure de la passe réussie");

        states.record(1, false, Some("hors ligne"));
        assert_eq!(
            states.snapshot()[&1].last_synced,
            Some(synced),
            "un échec garde l'heure de la dernière réussite"
        );

        states.forget(1);
        assert!(states.snapshot().is_empty());
    }
}
