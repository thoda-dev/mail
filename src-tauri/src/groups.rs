//! Groupes de comptes : leur fenêtre de gestion et leurs raccourcis 1 à 9.

use tauri::{AppHandle, State};
use tauri_specta::Event;
use thoda_core::{AccountId, GroupId};

use crate::events::AccountsChanged;
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

const MAX_LABEL: usize = 40;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Nom d'un groupe, sans les espaces autour : ni vide, ni trop long pour le filtre des comptes.
fn group_label(label: &str) -> CmdResult<String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("Donne un nom au groupe.".into());
    }
    if label.chars().count() > MAX_LABEL {
        return Err(format!("Nom trop long : {MAX_LABEL} caractères au plus."));
    }
    Ok(label.to_owned())
}

fn check_hotkey(hotkey: Option<u8>) -> CmdResult<Option<u8>> {
    match hotkey {
        Some(key) if !(1..=9).contains(&key) => Err("Le raccourci va de 1 à 9.".into()),
        _ => Ok(hotkey),
    }
}

/// Premier raccourci libre, pour qu'un nouveau groupe en ait un d'office.
fn free_hotkey(taken: &[Option<u8>]) -> Option<u8> {
    (1..=9).find(|key| !taken.contains(&Some(*key)))
}

#[tauri::command]
pub async fn create_group(app: AppHandle, state: State<'_, AppState>, label: String) -> CmdResult<GroupId> {
    let label = group_label(&label)?;
    let taken: Vec<_> = state
        .store
        .groups()
        .await
        .map_err(err)?
        .iter()
        .map(|g| g.hotkey)
        .collect();
    let id = state
        .store
        .create_group(&label, free_hotkey(&taken))
        .await
        .map_err(err)?;
    AccountsChanged.emit(&app).map_err(err)?;
    Ok(id)
}

/// Renomme un groupe et lui donne son raccourci (repris au groupe qui l'avait).
#[tauri::command]
pub async fn update_group(
    app: AppHandle,
    state: State<'_, AppState>,
    id: GroupId,
    label: String,
    hotkey: Option<u8>,
) -> CmdResult<()> {
    let label = group_label(&label)?;
    let hotkey = check_hotkey(hotkey)?;
    state.store.update_group(id, &label, hotkey).await.map_err(err)?;
    AccountsChanged.emit(&app).map_err(err)
}

#[tauri::command]
pub async fn reorder_groups(app: AppHandle, state: State<'_, AppState>, ids: Vec<GroupId>) -> CmdResult<()> {
    state.store.reorder_groups(&ids).await.map_err(err)?;
    AccountsChanged.emit(&app).map_err(err)
}

/// Supprime un groupe ; ses comptes restent, sans groupe.
#[tauri::command]
pub async fn delete_group(app: AppHandle, state: State<'_, AppState>, id: GroupId) -> CmdResult<()> {
    state.store.delete_group(id).await.map_err(err)?;
    AccountsChanged.emit(&app).map_err(err)
}

#[tauri::command]
pub async fn set_account_group(
    app: AppHandle,
    state: State<'_, AppState>,
    account: AccountId,
    group: Option<GroupId>,
) -> CmdResult<()> {
    state.store.set_account_group(account, group).await.map_err(err)?;
    AccountsChanged.emit(&app).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_needs_a_short_name() {
        assert_eq!(group_label("  Clients  ").unwrap(), "Clients");
        assert!(group_label("   ").is_err());
        assert!(group_label(&"x".repeat(41)).is_err());
        assert!(
            group_label(&"é".repeat(40)).is_ok(),
            "compté en caractères, pas en octets"
        );
    }

    #[test]
    fn hotkeys_go_from_one_to_nine() {
        assert_eq!(check_hotkey(None).unwrap(), None);
        assert_eq!(check_hotkey(Some(9)).unwrap(), Some(9));
        assert!(check_hotkey(Some(0)).is_err());
        assert!(check_hotkey(Some(10)).is_err());
    }

    #[test]
    fn a_new_group_takes_the_first_free_hotkey() {
        assert_eq!(free_hotkey(&[]), Some(1));
        assert_eq!(free_hotkey(&[Some(1), None, Some(3)]), Some(2));
        let all: Vec<_> = (1..=9).map(Some).collect();
        assert_eq!(free_hotkey(&all), None);
    }
}
