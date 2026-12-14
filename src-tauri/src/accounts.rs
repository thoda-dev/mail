//! Ajout et suppression de comptes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thoda_core::tr;

use serde::Deserialize;
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;
use thoda_core::{AccountId, AccountKind, NewAccount, ProviderError};
use thoda_imap::{Discovery, ImapAccountConfig};

use crate::credentials;
use crate::events::AccountsChanged;
use crate::prefs::Prefs;
use crate::state::{AppState, SyncState};

type CmdResult<T> = Result<T, String>;

/// Cherche la configuration des serveurs d'une adresse (autoconfig, ISPDB, DNS, essais).
#[tauri::command]
pub async fn discover_account(email: String) -> Discovery {
    thoda_imap::discover(&email).await
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NewImapAccount {
    pub email: String,
    pub password: String,
    pub display_name: Option<String>,
    pub config: ImapAccountConfig,
}

/// Vérifie l'identification, enregistre le compte (mot de passe dans le trousseau) et lance sa synchro.
#[tauri::command]
pub async fn add_imap_account(
    app: AppHandle,
    state: State<'_, AppState>,
    account: NewImapAccount,
) -> CmdResult<AccountId> {
    let email = account.email.trim().to_owned();
    // Tenu jusqu'à la fin : un ajout ou un retrait de la même adresse en cours croiserait sinon le contrôle de doublon et le trousseau.
    let _locked = state.account_locks.lock(&email).await;
    let existing = state.store.accounts().await.map_err(|e| e.to_string())?;
    if existing
        .iter()
        .any(|a| a.kind == AccountKind::Imap && a.email.eq_ignore_ascii_case(&email))
    {
        return Err(tr!(
            "Ce compte est déjà dans Thoda Mail.",
            "This account is already in Thoda Mail."
        ));
    }

    thoda_imap::check_login(&account.config.imap, &account.password)
        .await
        .map_err(|e| login_message(&e, &account.config.imap.host))?;

    credentials::store(AccountKind::Imap, &email, &account.password).await?;
    let used: Vec<&str> = existing.iter().map(|a| a.color.as_str()).collect();
    let ids = state.account_ids.lock().await;
    let created = state
        .store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: label_for(&email),
            email: email.clone(),
            display_name: account.display_name.filter(|n| !n.trim().is_empty()),
            color: pick_color(&used).into(),
            config_json: serde_json::to_string(&account.config).map_err(|e| e.to_string())?,
        })
        .await;
    let id = match created {
        Ok(id) => id,
        Err(e) => {
            // Un nouvel essai d'ajout de la même adresse remplacera ce mot de passe orphelin.
            if let Err(cleanup) = credentials::forget(AccountKind::Imap, &email).await {
                log::warn!("ajout de compte annulé, mot de passe resté dans le trousseau : {cleanup}");
            }
            return Err(e.to_string());
        }
    };
    state.start_sync(state.store.account(id).await.map_err(|e| e.to_string())?);
    drop(ids);
    AccountsChanged.emit(&app).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Retire un compte, son cache local et son mot de passe. Rien n'est touché sur le serveur.
#[tauri::command]
pub async fn remove_account(app: AppHandle, state: State<'_, AppState>, id: AccountId) -> CmdResult<()> {
    let account = state.store.account(id).await.map_err(|e| e.to_string())?;
    // Jusqu'à l'oubli du mot de passe : un nouvel ajout de cette adresse ne doit pas voir son secret effacé.
    let _locked = state.account_locks.lock(&account.email).await;
    // Relu sous le verrou : retiré entre-temps, ou identifiant réattribué à un autre compte.
    match state.store.account(id).await {
        Ok(current) if current.kind == account.kind && current.email == account.email => {}
        Ok(_) | Err(thoda_store::StoreError::NotFound(_)) => return Ok(()),
        Err(e) => return Err(e.to_string()),
    }
    // Le mot de passe d'abord : s'il ne peut pas être effacé, le compte reste là et le retrait peut être retenté.
    if account.kind != AccountKind::Demo {
        credentials::forget(account.kind, &account.email).await?;
    }
    {
        let _ids = state.account_ids.lock().await;
        state.engine.stop(id);
        state.sink.states.forget(id);
        state.store.delete_account(id).await.map_err(|e| e.to_string())?;
    }
    crate::attachments::forget_account(&app, account.kind, &account.email);

    let mut prefs = Prefs::load(&state.store).await;
    let selection = selection_without(prefs.accounts.clone(), id);
    if selection != prefs.accounts {
        prefs.accounts = selection;
        prefs.save(&state.store).await.map_err(|e| e.to_string())?;
    }
    AccountsChanged.emit(&app).map_err(|e| e.to_string())
}

/// Filtre de comptes après un retrait : revient à « Tous » seulement si le compte retiré était le dernier coché, « Aucun » reste « Aucun ».
fn selection_without(selection: Option<Vec<AccountId>>, id: AccountId) -> Option<Vec<AccountId>> {
    let mut ids = selection?;
    let before = ids.len();
    ids.retain(|a| *a != id);
    if ids.is_empty() && before > 0 {
        None
    } else {
        Some(ids)
    }
}

/// Un verrou par adresse, normalisée comme dans le trousseau : ajout et retrait d'une même adresse ne se croisent pas.
#[derive(Default)]
pub struct AccountLocks(Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>);

impl AccountLocks {
    pub async fn lock(&self, email: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self
            .0
            .lock()
            .unwrap()
            .entry(email.trim().to_lowercase())
            .or_default()
            .clone();
        lock.lock_owned().await
    }
}

/// Synchronise tout de suite les comptes donnés (tous si `None`). Un compte dont la synchro n'a pas pu démarrer (trousseau…) est relancé.
#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>, accounts: Option<Vec<AccountId>>) -> CmdResult<()> {
    for account in state.store.accounts().await.map_err(|e| e.to_string())? {
        if accounts.as_ref().is_some_and(|ids| !ids.contains(&account.id)) {
            continue;
        }
        if !state.engine.sync_now(account.id) {
            state.start_sync(account);
        }
    }
    Ok(())
}

/// État de synchro de chaque compte depuis le lancement.
#[tauri::command]
pub async fn sync_states(state: State<'_, AppState>) -> CmdResult<HashMap<AccountId, SyncState>> {
    Ok(state.sink.states.snapshot())
}

fn login_message(e: &ProviderError, host: &str) -> String {
    match e {
        ProviderError::Auth => tr!(
            "Le serveur a refusé l'adresse ou le mot de passe. Gmail, iCloud, Yahoo et Fastmail demandent un mot de passe d'application, à créer dans les réglages de sécurité du compte.",
            "The server rejected the address or password. Gmail, iCloud, Yahoo and Fastmail require an app-specific password, which you can create in the account’s security settings."
        ),
        ProviderError::Network(m) => tr!(
            "Connexion impossible à {host} : {m}.",
            "Couldn’t connect to {host}: {m}."
        ),
        other => tr!("{host} : {other}.", "{host}: {other}."),
    }
}

/// Nom court affiché dans la liste : celui du fournisseur, sinon le domaine.
fn label_for(email: &str) -> String {
    let domain = email.rsplit_once('@').map_or("", |(_, d)| d).to_lowercase();
    let known = [
        (&["gmail.com", "googlemail.com"][..], "Gmail"),
        (&["icloud.com", "me.com", "mac.com"], "iCloud"),
        (
            &[
                "outlook.com",
                "outlook.fr",
                "hotmail.com",
                "hotmail.fr",
                "live.com",
                "live.fr",
            ],
            "Outlook",
        ),
        (&["proton.me", "protonmail.com", "pm.me"], "Proton"),
        (&["fastmail.com", "fastmail.fm"], "Fastmail"),
        (&["free.fr"], "Free"),
        (&["orange.fr", "wanadoo.fr"], "Orange"),
        (&["laposte.net"], "La Poste"),
        (&["sfr.fr"], "SFR"),
    ];
    if let Some((_, label)) = known
        .iter()
        .find(|(domains, _)| domains.contains(&domain.as_str()))
    {
        return (*label).into();
    }
    if domain.starts_with("yahoo.") {
        return "Yahoo".into();
    }
    let first = domain.split('.').next().unwrap_or_default();
    let mut chars = first.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => email.to_owned(),
    }
}

const PALETTE: &[&str] = &[
    "#2563EB", "#0891B2", "#7C3AED", "#EA580C", "#16A34A", "#CA8A04", "#DB2777", "#DC2626", "#0D9488",
    "#4F46E5",
];

/// Première couleur pas encore prise.
fn pick_color(used: &[&str]) -> &'static str {
    PALETTE
        .iter()
        .find(|c| !used.iter().any(|u| u.eq_ignore_ascii_case(c)))
        .copied()
        .unwrap_or(PALETTE[used.len() % PALETTE.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_operation_at_a_time_per_address() {
        use std::time::Duration;
        let locks = AccountLocks::default();
        let held = locks.lock("Alice@Exemple.fr").await;
        let same = tokio::time::timeout(Duration::from_millis(50), locks.lock(" alice@exemple.fr")).await;
        assert!(
            same.is_err(),
            "même adresse, autre casse : attend la fin de la première"
        );
        let other = tokio::time::timeout(Duration::from_millis(50), locks.lock("bob@exemple.fr")).await;
        assert!(other.is_ok());
        drop(held);
        let after = tokio::time::timeout(Duration::from_millis(50), locks.lock("alice@exemple.fr")).await;
        assert!(after.is_ok());
    }

    #[test]
    fn removing_an_account_keeps_an_explicit_selection() {
        assert_eq!(selection_without(None, 2), None);
        assert_eq!(selection_without(Some(vec![1, 2]), 2), Some(vec![1]));
        // Le seul compte coché disparaît : retour à « Tous ».
        assert_eq!(selection_without(Some(vec![2]), 2), None);
        // « Aucun » reste « Aucun ».
        assert_eq!(selection_without(Some(vec![]), 2), Some(vec![]));
        assert_eq!(selection_without(Some(vec![1]), 2), Some(vec![1]));
    }

    #[test]
    fn labels_from_the_provider_or_the_domain() {
        assert_eq!(label_for("moi@gmail.com"), "Gmail");
        assert_eq!(label_for("moi@yahoo.fr"), "Yahoo");
        assert_eq!(label_for("contact@thoda.dev"), "Thoda");
        assert_eq!(label_for("a@Free.FR"), "Free");
    }

    #[test]
    fn colors_avoid_those_already_used() {
        assert_eq!(pick_color(&[]), "#2563EB");
        assert_eq!(pick_color(&["#2563eb", "#0891B2"]), "#7C3AED");
        let all: Vec<&str> = PALETTE.to_vec();
        assert_eq!(pick_color(&all), PALETTE[0]);
    }
}
