use std::sync::Arc;

use tauri::AppHandle;
use tauri_specta::Event;
use thoda_core::demo::DemoProvider;
use thoda_core::{Account, AccountId, AccountKind, MailProvider, ThreadId};
use thoda_store::Store;
use thoda_sync::{EventSink, SyncEngine};

use crate::events::{MailChanged, SyncStatus};

pub struct AppState {
    pub store: Store,
    pub engine: SyncEngine,
}

impl AppState {
    /// Lance la synchro d'un compte, si son type est déjà pris en charge.
    pub fn start_sync(&self, account: Account) {
        if let Some(provider) = provider_for(&account) {
            self.engine.start(account, provider);
        }
    }
}

/// Fournisseur correspondant à un compte. IMAP arrive au jalon 2, Resend au jalon 6.
fn provider_for(account: &Account) -> Option<Arc<dyn MailProvider>> {
    match account.kind {
        AccountKind::Demo => {
            DemoProvider::for_email(&account.email).map(|p| Arc::new(p) as Arc<dyn MailProvider>)
        }
        AccountKind::Imap | AccountKind::Resend => None,
    }
}

/// Relaie les changements du moteur de synchro en événements Tauri.
pub struct TauriSink(pub AppHandle);

impl EventSink for TauriSink {
    fn mail_changed(&self, account_id: AccountId, thread_ids: Vec<ThreadId>) {
        if let Err(e) = (MailChanged {
            account_id,
            thread_ids,
        })
        .emit(&self.0)
        {
            log::warn!("événement MailChanged non émis : {e}");
        }
    }

    fn sync_status(&self, account_id: AccountId, syncing: bool, error: Option<String>) {
        let _ = (SyncStatus {
            account_id,
            syncing,
            error,
        })
        .emit(&self.0);
    }
}
