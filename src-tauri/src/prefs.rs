//! Préférences de l'interface, persistées dans la table `settings`.

use serde::{Deserialize, Serialize};
use specta::Type;
use thoda_core::AccountId;
use thoda_store::{ListFilter, ListMode, Store};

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
    pub filter: ListFilter,
    pub mode: ListMode,
    /// Les non lus en tête de liste, séparés des lus (sans effet avec le filtre Non lus).
    pub unread_first: bool,
    pub drawer_width: u32,
    pub drawer_pinned: bool,
    pub update_channel: UpdateChannel,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            accounts: None,
            filter: ListFilter::All,
            mode: ListMode::Threads,
            unread_first: false,
            drawer_width: DEFAULT_DRAWER_WIDTH,
            drawer_pinned: false,
            update_channel: UpdateChannel::Stable,
        }
    }
}

impl Prefs {
    pub async fn load(store: &Store) -> Prefs {
        store
            .setting::<serde_json::Value>(KEY)
            .await
            .ok()
            .flatten()
            .map(Prefs::from_stored)
            .unwrap_or_default()
    }

    /// Préférences enregistrées, y compris par une version antérieure : `unreadOnly` est devenu `filter`.
    fn from_stored(mut stored: serde_json::Value) -> Prefs {
        if let Some(fields) = stored.as_object_mut()
            && let Some(unread_only) = fields.remove("unreadOnly")
            && !fields.contains_key("filter")
            && unread_only == serde_json::Value::Bool(true)
        {
            fields.insert("filter".into(), "unread".into());
        }
        serde_json::from_value(stored).unwrap_or_default()
    }

    pub async fn save(&self, store: &Store) -> thoda_store::Result<()> {
        store.set_setting(KEY, self).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn migrates_the_former_unread_only_switch() {
        assert_eq!(
            Prefs::from_stored(json!({ "unreadOnly": true })).filter,
            ListFilter::Unread
        );
        assert_eq!(
            Prefs::from_stored(json!({ "unreadOnly": false })).filter,
            ListFilter::All
        );
        assert_eq!(
            Prefs::from_stored(json!({ "unreadOnly": true, "filter": "sent" })).filter,
            ListFilter::Sent,
            "le nouveau champ l'emporte"
        );
        let kept = Prefs::from_stored(json!({ "unreadOnly": true, "mode": "lines", "accounts": [2] }));
        assert_eq!(kept.mode, ListMode::Lines);
        assert_eq!(kept.accounts, Some(vec![2]));
        assert_eq!(Prefs::from_stored(json!("illisible")).filter, ListFilter::All);
    }
}
