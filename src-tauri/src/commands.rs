//! Commandes appelées par le front. Leurs types TypeScript sont générés dans `app/bindings.ts` (tauri-specta).

use std::collections::HashMap;

use tauri::{AppHandle, State};
use tauri_specta::Event;
use thoda_core::demo::{ACCOUNTS, GROUPS};
use thoda_core::{Account, AccountGroup, AccountId, AccountKind, NewAccount};
use thoda_store::{ListQuery, ListRow, MonthCount, SearchHit};

use crate::events::AccountsChanged;
use crate::prefs::Prefs;
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn list_rows(state: State<'_, AppState>, query: ListQuery) -> CmdResult<Vec<ListRow>> {
    state.store.list_rows(&query).await.map_err(err)
}

/// Nombre de lignes de la liste dans sa période, sans sa limite.
#[tauri::command]
pub async fn count_rows(state: State<'_, AppState>, query: ListQuery) -> CmdResult<i64> {
    state.store.count_rows(&query).await.map_err(err)
}

/// Lignes de la liste par mois, toutes périodes confondues.
#[tauri::command]
pub async fn month_counts(state: State<'_, AppState>, query: ListQuery) -> CmdResult<Vec<MonthCount>> {
    state.store.month_counts(&query).await.map_err(err)
}

/// Recherche de la palette, dans tous les comptes : texte libre et opérateurs `de:`, `dans:`, `compte:`.
#[tauri::command]
pub async fn search_messages(state: State<'_, AppState>, query: String) -> CmdResult<Vec<SearchHit>> {
    state.store.search(&query, 50).await.map_err(err)
}

/// Nombre de fils non lus dans les comptes donnés (None : tous).
#[tauri::command]
pub async fn unread_count(state: State<'_, AppState>, accounts: Option<Vec<AccountId>>) -> CmdResult<i64> {
    state
        .store
        .unread_thread_count(accounts.as_deref())
        .await
        .map_err(err)
}

/// Fils non lus de chaque compte, pour le filtre des comptes.
#[tauri::command]
pub async fn unread_by_account(state: State<'_, AppState>) -> CmdResult<HashMap<AccountId, i64>> {
    state.store.unread_by_account().await.map_err(err)
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> CmdResult<Vec<Account>> {
    state.store.accounts().await.map_err(err)
}

#[tauri::command]
pub async fn list_groups(state: State<'_, AppState>) -> CmdResult<Vec<AccountGroup>> {
    state.store.groups().await.map_err(err)
}

#[tauri::command]
pub async fn get_prefs(state: State<'_, AppState>) -> CmdResult<Prefs> {
    Ok(Prefs::load(&state.store).await)
}

#[tauri::command]
pub async fn set_prefs(app: AppHandle, state: State<'_, AppState>, prefs: Prefs) -> CmdResult<()> {
    let previous = Prefs::load(&state.store).await;
    prefs.save(&state.store).await.map_err(err)?;
    if previous.update_channel != prefs.update_channel {
        crate::updater::channel_changed(&app);
    }
    thoda_core::set_lang(prefs.language.resolve());
    Ok(())
}

/// Langue du système, que suit l'appli sauf langue imposée dans les préférences.
#[tauri::command]
pub fn system_language() -> thoda_core::Lang {
    crate::prefs::system_lang()
}

/// Ajoute les comptes de démonstration (les fils de la maquette) et les synchronise.
#[tauri::command]
pub async fn load_demo(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    install_demo(&app, &state).await
}

/// Aussi appelé au lancement quand `THODA_DEMO=1` (captures d'écran, présentation).
pub async fn install_demo(app: &AppHandle, state: &AppState) -> CmdResult<()> {
    let _ids = state.account_ids.lock().await;
    let store = &state.store;
    let existing = store.groups().await.map_err(err)?;
    let mut group_ids = Vec::new();
    for (label, hotkey) in GROUPS {
        let id = match existing.iter().find(|g| g.label == *label) {
            Some(g) => g.id,
            None => {
                // Ne pas voler une touche déjà attribuée à un groupe de l'utilisateur.
                let hotkey = hotkey.filter(|k| existing.iter().all(|g| g.hotkey != Some(*k)));
                store.create_group(label, hotkey).await.map_err(err)?
            }
        };
        group_ids.push((*label, id));
    }

    for demo in ACCOUNTS {
        let id = store
            .create_account(&NewAccount {
                kind: AccountKind::Demo,
                label: demo.label.into(),
                email: demo.email.into(),
                display_name: Some("Thomas".into()),
                color: demo.color.into(),
                config_json: "{}".into(),
            })
            .await
            .map_err(err)?;
        let group = demo
            .group
            .and_then(|g| group_ids.iter().find(|(l, _)| *l == g).map(|(_, id)| *id));
        store.set_account_group(id, group).await.map_err(err)?;
        state.start_sync(store.account(id).await.map_err(err)?);
    }
    AccountsChanged.emit(app).map_err(err)
}

/// Retire les comptes de démonstration et tout leur cache.
#[tauri::command]
pub async fn clear_demo(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    // Aucun compte ne peut être créé avant la fin : sinon il pourrait reprendre un identifiant supprimé, puis être arrêté ci-dessous.
    let _ids = state.account_ids.lock().await;
    let deleted = state
        .store
        .delete_accounts_of_kind(AccountKind::Demo)
        .await
        .map_err(err)?;
    for id in deleted {
        state.engine.stop(id);
        // SQLite peut réattribuer cet identifiant à un prochain compte.
        state.sink.states.forget(id);
    }
    let mut prefs = Prefs::load(&state.store).await;
    if prefs.accounts.is_some() {
        prefs.accounts = None;
        prefs.save(&state.store).await.map_err(err)?;
    }
    AccountsChanged.emit(&app).map_err(err)
}
