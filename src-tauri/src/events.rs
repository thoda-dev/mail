//! Événements envoyés au front. Ils ne transportent que des identifiants :
//! le front relit le cache via les commandes.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;
use thoda_core::{AccountId, ThreadId};

/// Des fils ont changé dans le cache local.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MailChanged {
    pub account_id: AccountId,
    pub thread_ids: Vec<ThreadId>,
}

/// La liste des comptes ou des groupes a changé.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct AccountsChanged;

/// État de la synchro d'un compte.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub account_id: AccountId,
    pub syncing: bool,
    pub error: Option<String>,
}

/// Progression de la mise à jour automatique.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateStatus {
    Checking,
    UpToDate,
    Downloading {
        version: String,
    },
    /// Téléchargée et vérifiée : s'installe au prochain redémarrage, ou tout de suite à la demande.
    Ready {
        version: String,
    },
    Failed {
        message: String,
    },
}
