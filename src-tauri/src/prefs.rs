//! Préférences de l'interface, persistées dans la table `settings`.

use serde::{Deserialize, Serialize};
use specta::Type;
use thoda_core::AccountId;
use thoda_store::{ListMode, Store};

const KEY: &str = "ui";
pub const DEFAULT_DRAWER_WIDTH: u32 = 560;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    /// Comptes cochés dans le filtre (None : tous).
    pub accounts: Option<Vec<AccountId>>,
    pub unread_only: bool,
    pub mode: ListMode,
    pub drawer_width: u32,
    pub drawer_pinned: bool,
    pub update_channel: UpdateChannel,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            accounts: None,
            unread_only: false,
            mode: ListMode::Threads,
            drawer_width: DEFAULT_DRAWER_WIDTH,
            drawer_pinned: false,
            update_channel: UpdateChannel::Stable,
        }
    }
}

impl Prefs {
    pub async fn load(store: &Store) -> Prefs {
        store.setting(KEY).await.ok().flatten().unwrap_or_default()
    }

    pub async fn save(&self, store: &Store) -> thoda_store::Result<()> {
        store.set_setting(KEY, self).await
    }
}
