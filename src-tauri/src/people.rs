//! Adresses d'envoi des comptes, carnet d'adresses et suggestions de destinataires.

use tauri::{AppHandle, State};
use tauri_specta::Event;
use thoda_core::tr;
use thoda_core::{AccountId, Address};
use thoda_store::{AccountAddress, Contact, ContactId, RecipientSuggestion};

use crate::compose::parse_address;
use crate::events::{AccountsChanged, MailChanged};
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Suggestions montrées sous un champ de destinataires.
const SUGGESTIONS: usize = 8;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Une adresse seule, sans nom : `julien@exemple.fr`.
fn bare_email(input: &str) -> CmdResult<String> {
    parse_address(input)
        .filter(|a| a.name.as_deref().unwrap_or_default().is_empty())
        .map(|a| a.email.to_lowercase())
        .ok_or_else(|| tr!("Adresse invalide : {}", "Invalid address: {}", input.trim()))
}

#[tauri::command]
pub async fn list_account_addresses(state: State<'_, AppState>) -> CmdResult<Vec<AccountAddress>> {
    state.store.account_addresses().await.map_err(err)
}

/// Ajoute une adresse d'envoi à un compte : ce qui en est parti devient à moi.
#[tauri::command]
pub async fn add_account_address(
    app: AppHandle,
    state: State<'_, AppState>,
    account: AccountId,
    email: String,
    name: Option<String>,
) -> CmdResult<()> {
    let email = bare_email(&email)?;
    let (_, touched) = state
        .store
        .add_account_address(account, &email, name.as_deref())
        .await
        .map_err(err)?;
    changed(&app, account, touched)
}

#[tauri::command]
pub async fn rename_account_address(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    name: Option<String>,
) -> CmdResult<()> {
    state
        .store
        .rename_account_address(id, name.as_deref())
        .await
        .map_err(err)?;
    AccountsChanged.emit(&app).map_err(err)
}

#[tauri::command]
pub async fn remove_account_address(app: AppHandle, state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    let (account, touched) = state.store.remove_account_address(id).await.map_err(err)?;
    changed(&app, account, touched)
}

/// Adresses d'où ce compte a envoyé du courrier (dossier Envoyés) sans qu'elles soient encore les siennes.
#[tauri::command]
pub async fn sending_address_suggestions(
    state: State<'_, AppState>,
    account: AccountId,
) -> CmdResult<Vec<Address>> {
    state
        .store
        .sending_address_suggestions(account)
        .await
        .map_err(err)
}

fn changed(
    app: &AppHandle,
    account: AccountId,
    touched: std::collections::BTreeSet<thoda_core::ThreadId>,
) -> CmdResult<()> {
    if !touched.is_empty() {
        MailChanged {
            account_id: account,
            thread_ids: touched.into_iter().collect(),
        }
        .emit(app)
        .map_err(err)?;
    }
    AccountsChanged.emit(app).map_err(err)
}

#[tauri::command]
pub async fn list_contacts(state: State<'_, AppState>) -> CmdResult<Vec<Contact>> {
    state.store.contacts().await.map_err(err)
}

/// Crée (`id` vide) ou met à jour un contact.
#[tauri::command]
pub async fn save_contact(
    state: State<'_, AppState>,
    id: Option<ContactId>,
    name: String,
    emails: Vec<String>,
) -> CmdResult<ContactId> {
    let emails = emails
        .iter()
        .map(|e| bare_email(e))
        .collect::<CmdResult<Vec<_>>>()?;
    state.store.save_contact(id, &name, &emails).await.map_err(err)
}

#[tauri::command]
pub async fn delete_contact(state: State<'_, AppState>, id: ContactId) -> CmdResult<()> {
    state.store.delete_contact(id).await.map_err(err)
}

/// Enregistre une personne vue dans un message (expéditeur ou destinataire).
#[tauri::command]
pub async fn save_contact_address(
    state: State<'_, AppState>,
    name: Option<String>,
    email: String,
) -> CmdResult<ContactId> {
    let email = bare_email(&email)?;
    state
        .store
        .save_contact_address(name.as_deref(), &email)
        .await
        .map_err(err)
}

/// Destinataires proposés pendant la saisie, sans ceux déjà choisis (`chosen`, adresses nues).
#[tauri::command]
pub async fn suggest_recipients(
    state: State<'_, AppState>,
    query: String,
    chosen: Vec<String>,
) -> CmdResult<Vec<RecipientSuggestion>> {
    state
        .store
        .recipient_suggestions(&query, &chosen, SUGGESTIONS)
        .await
        .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bare_address_is_accepted() {
        assert_eq!(bare_email(" Hello@Alex.example ").unwrap(), "hello@alex.example");
        assert!(bare_email("Alex <hello@alex.example>").is_err());
        assert!(bare_email("hello").is_err());
        assert!(bare_email("").is_err());
    }
}
