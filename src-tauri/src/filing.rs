//! Ranger : archiver, remettre dans la boîte de réception, signaler comme spam, supprimer, bloquer un expéditeur.

use std::collections::BTreeMap;
use thoda_core::tr;

use serde::Deserialize;
use specta::Type;
use tauri::State;
use thoda_core::{AccountId, FolderRole, MessageId};

use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Où ranger des messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Destination {
    Archive,
    Inbox,
    Junk,
    Trash,
}

impl Destination {
    fn role(self) -> FolderRole {
        match self {
            Self::Archive => FolderRole::Archive,
            Self::Inbox => FolderRole::Inbox,
            Self::Junk => FolderRole::Junk,
            Self::Trash => FolderRole::Trash,
        }
    }
}

/// Range des messages sur le serveur, puis dans le cache. Mes envois restent dans Envoyés.
#[tauri::command]
pub async fn move_messages(
    state: State<'_, AppState>,
    messages: Vec<MessageId>,
    to: Destination,
) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    let mut by_account: BTreeMap<AccountId, Vec<MessageId>> = BTreeMap::new();
    for id in messages {
        let target = state.store.reply_target(id).await.map_err(|e| e.to_string())?;
        by_account.entry(target.account_id).or_default().push(id);
    }
    let mut moved = 0;
    for (account_id, ids) in by_account {
        let account = state.store.account(account_id).await.map_err(|e| e.to_string())?;
        let provider = state.engine.lease(account_id, ticket).await.map_err(|e| {
            e.message(|| {
                tr!(
                    "Ce compte n'est pas connecté : réessaie dans un instant.",
                    "This account isn’t connected: try again in a moment."
                )
            })
        })?;
        moved += thoda_sync::move_messages(
            &state.store,
            provider.as_ref(),
            &account,
            &*state.sink,
            &ids,
            to.role(),
        )
        .await
        .map_err(|e| tr!("Rangement impossible : {e}", "Couldn’t move the messages: {e}"))?;
    }
    if moved == 0 {
        return Err(match to {
            Destination::Archive => tr!(
                "Rien à archiver : ces messages ne sont pas dans la boîte de réception.",
                "Nothing to archive: these messages aren’t in the Inbox."
            ),
            Destination::Inbox => tr!(
                "Rien à remettre : ces messages ne sont pas dans les archives.",
                "Nothing to move back: these messages aren’t in the Archive."
            ),
            Destination::Junk => tr!(
                "Rien à signaler : ces messages sont déjà dans le spam, ou ce sont tes envois.",
                "Nothing to report: these messages are already in Spam, or they’re your own sent mail."
            ),
            Destination::Trash => tr!(
                "Rien à supprimer : ces messages sont déjà dans la corbeille.",
                "Nothing to delete: these messages are already in the Trash."
            ),
        });
    }
    Ok(())
}

/// Remet dans la boîte de réception des messages supprimés, depuis la corbeille.
#[tauri::command]
pub async fn restore_from_trash(state: State<'_, AppState>, messages: Vec<MessageId>) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    let mut by_account: BTreeMap<AccountId, Vec<MessageId>> = BTreeMap::new();
    for id in messages {
        let target = state.store.reply_target(id).await.map_err(|e| e.to_string())?;
        by_account.entry(target.account_id).or_default().push(id);
    }
    let mut moved = 0;
    for (account_id, ids) in by_account {
        let account = state.store.account(account_id).await.map_err(|e| e.to_string())?;
        let provider = state.engine.lease(account_id, ticket).await.map_err(|e| {
            e.message(|| {
                tr!(
                    "Ce compte n'est pas connecté : réessaie dans un instant.",
                    "This account isn’t connected: try again in a moment."
                )
            })
        })?;
        moved +=
            thoda_sync::restore_from_trash(&state.store, provider.as_ref(), &account, &*state.sink, &ids)
                .await
                .map_err(|e| tr!("Rangement impossible : {e}", "Couldn’t move the messages: {e}"))?;
    }
    if moved == 0 {
        return Err(tr!(
            "Rien à remettre : ces messages ne sont pas dans la corbeille.",
            "Nothing to move back: these messages aren’t in the Trash."
        ));
    }
    Ok(())
}

/// Bloque un expéditeur : ses messages partent dans le spam, dans tous les comptes, maintenant et à chaque synchro.
#[tauri::command]
pub async fn block_sender(state: State<'_, AppState>, address: String) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    let address = address.trim().to_lowercase();
    if !address.contains('@') {
        return Err(tr!("Adresse invalide.", "Invalid address."));
    }
    let accounts = state.store.accounts().await.map_err(|e| e.to_string())?;
    let aliases = state.store.account_addresses().await.map_err(|e| e.to_string())?;
    if accounts.iter().any(|a| a.email.eq_ignore_ascii_case(&address))
        || aliases.iter().any(|a| a.email == address)
    {
        return Err(tr!(
            "C'est l'adresse d'un de tes comptes.",
            "That’s the address of one of your accounts."
        ));
    }
    state
        .store
        .block_sender(&address)
        .await
        .map_err(|e| e.to_string())?;
    for account in accounts {
        // Pas connecté, ou boîte remplacée entre-temps : la prochaine synchro s'en chargera.
        let Ok(provider) = state.engine.lease(account.id, ticket).await else {
            continue;
        };
        // Hors ligne, la prochaine synchro s'en chargera.
        if let Err(e) =
            thoda_sync::sweep_blocked(&state.store, provider.as_ref(), &account, &*state.sink).await
        {
            log::info!("compte {} : expéditeur bloqué rangé plus tard ({e})", account.id);
        }
    }
    Ok(())
}

/// Débloque un expéditeur. Ses messages restent dans le spam.
#[tauri::command]
pub async fn unblock_sender(state: State<'_, AppState>, address: String) -> CmdResult<()> {
    state
        .store
        .unblock_sender(&address)
        .await
        .map_err(|e| e.to_string())
}

/// Expéditeurs bloqués, par ordre alphabétique.
#[tauri::command]
pub async fn blocked_senders(state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    state.store.blocked_senders().await.map_err(|e| e.to_string())
}
