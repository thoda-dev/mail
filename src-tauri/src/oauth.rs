//! Connexion d'un compte Google ou Microsoft dans le navigateur : ajout, et reconnexion quand l'autorisation n'est plus valable.

use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;
use thoda_core::{AccountId, AccountKind, tr};
use thoda_imap::{Identity, ImapAccountConfig, Login, OauthClient, OauthProvider, SignIn};
use thoda_store::Store;
use tokio::sync::oneshot;

use crate::accounts::{check_servers, create, locked_account, refuse_duplicate};
use crate::credentials;
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// L'appli telle qu'elle est déclarée chez ce fournisseur, si cette version a été construite avec ses identifiants (voir CONTRIBUTING.md).
pub fn client(provider: OauthProvider) -> Option<OauthClient> {
    let (id, secret) = match provider {
        OauthProvider::Google => (
            setting("THODA_GOOGLE_CLIENT_ID", option_env!("THODA_GOOGLE_CLIENT_ID")),
            setting(
                "THODA_GOOGLE_CLIENT_SECRET",
                option_env!("THODA_GOOGLE_CLIENT_SECRET"),
            ),
        ),
        OauthProvider::Microsoft => (
            setting(
                "THODA_MICROSOFT_CLIENT_ID",
                option_env!("THODA_MICROSOFT_CLIENT_ID"),
            ),
            None,
        ),
    };
    configured(provider, id, secret)
}

/// Google exige aussi son « secret » : sans lui, la connexion échouerait après le passage par le navigateur.
fn configured(provider: OauthProvider, id: Option<String>, secret: Option<String>) -> Option<OauthClient> {
    if provider == OauthProvider::Google && secret.is_none() {
        return None;
    }
    Some(OauthClient::new(provider, id?, secret))
}

/// Valeur fixée à la compilation. En développement, le fichier `.env` du dépôt suffit, sans recompiler.
fn setting(name: &str, built: Option<&str>) -> Option<String> {
    let filled = |v: &str| Some(v.trim().to_owned()).filter(|v| !v.is_empty());
    built.and_then(filled).or_else(|| {
        if !cfg!(debug_assertions) {
            return None;
        }
        let file = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env")).ok()?;
        env_value(&file, name).and_then(filled)
    })
}

fn env_value<'a>(file: &'a str, name: &str) -> Option<&'a str> {
    file.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == name).then(|| value.trim().trim_matches(['"', '\'']))
    })
}

/// La connexion en cours, une seule à la fois : une nouvelle demande abandonne la précédente, restée ouverte dans un onglet.
#[derive(Default)]
pub struct SignIns(Mutex<Option<oneshot::Sender<()>>>);

impl SignIns {
    /// Le récepteur se termine quand la connexion est abandonnée.
    fn begin(&self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        *self.0.lock().expect("verrou de la connexion en cours") = Some(tx);
        rx
    }

    fn cancel(&self) {
        self.0.lock().expect("verrou de la connexion en cours").take();
    }
}

/// Fournisseurs proposés par cette version de l'appli.
#[tauri::command]
pub fn oauth_providers() -> Vec<OauthProvider> {
    OauthProvider::ALL
        .into_iter()
        .filter(|p| client(*p).is_some())
        .collect()
}

/// Abandonne la connexion en cours (fenêtre fermée, bouton Annuler).
#[tauri::command]
pub fn cancel_oauth_sign_in(state: State<'_, AppState>) {
    state.sign_ins.cancel();
}

/// Connecte un compte dans le navigateur, l'enregistre et lance sa synchro. Renvoie son adresse, choisie sur la page du fournisseur.
#[tauri::command]
pub async fn add_oauth_account(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: OauthProvider,
    display_name: Option<String>,
) -> CmdResult<String> {
    let (login, identity, config) = or_cancelled(state.sign_ins.begin(), async {
        let (login, identity) = sign_in(&app, provider, None).await?;
        let existing = state.store.accounts().await.map_err(|e| e.to_string())?;
        refuse_duplicate(&existing, &identity.email)?;
        let mut config = provider.servers(&identity);
        check_servers(&mut config, &login).await?;
        Ok((login, identity, config))
    })
    .await?;
    let _locked = state.account_locks.lock(&identity.email).await;
    create(&app, &state, &identity.email, display_name, &config, &login).await?;
    Ok(identity.email)
}

/// Refait la connexion d'un compte dont l'autorisation n'est plus valable, ou remplace par elle le mot de passe d'un compte Gmail. Sa copie locale reste : c'est la même boîte.
#[tauri::command]
pub async fn reconnect_oauth_account(
    app: AppHandle,
    state: State<'_, AppState>,
    id: AccountId,
) -> CmdResult<()> {
    let seen = state.store.account(id).await.map_err(|e| e.to_string())?;
    let json = state.store.account_config(id).await.map_err(|e| e.to_string())?;
    let previous: ImapAccountConfig = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let provider = previous
        .oauth
        .or_else(|| OauthProvider::for_host(&previous.imap.host))
        .ok_or_else(|| {
            tr!(
                "Ce compte se connecte avec un mot de passe.",
                "This account signs in with a password."
            )
        })?;
    let (login, config) = or_cancelled(state.sign_ins.begin(), async {
        let (login, identity) = sign_in(&app, provider, Some(&previous.imap.username)).await?;
        if !same_mailbox(&identity, &previous) {
            return Err(tr!(
                "Tu t'es connecté avec {}, mais ce compte est {}. Recommence en choisissant le bon.",
                "You signed in as {}, but this account is {}. Try again and choose the right one.",
                identity.username,
                previous.imap.username
            ));
        }
        let mut config = provider.servers(&identity);
        check_servers(&mut config, &login).await?;
        Ok((login, config))
    })
    .await?;
    let (_locked, account) = locked_account(&state, seen).await?;
    refuse_if_changed(&state.store, id, &previous).await?;
    credentials::store_login(AccountKind::Imap, &account.email, &login).await?;
    let json = serde_json::to_string(&config).map_err(|e| e.to_string())?;
    state
        .store
        .set_account_config(id, &json)
        .await
        .map_err(|e| e.to_string())?;
    state.engine.stop(id);
    state.start_sync(account);
    Ok(())
}

/// Les serveurs ont pu être modifiés pendant le passage par le navigateur : la copie locale est alors peut-être celle d'une autre boîte, que la reconnexion ne doit pas reprendre. L'appelant tient le verrou du compte.
async fn refuse_if_changed(store: &Store, id: AccountId, previous: &ImapAccountConfig) -> CmdResult<()> {
    let json = store.account_config(id).await.map_err(|e| e.to_string())?;
    let current: ImapAccountConfig = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    if current == *previous {
        return Ok(());
    }
    Err(tr!(
        "Les réglages de ce compte ont changé pendant la connexion. Vérifie-les, puis recommence.",
        "This account’s settings changed during the sign-in. Check them, then try again."
    ))
}

/// La boîte dont l'appli garde la copie : celle de l'identifiant IMAP. L'adresse du compte ne compte pas, elle reste la même quand cet identifiant est changé dans les réglages.
fn same_mailbox(identity: &Identity, previous: &ImapAccountConfig) -> bool {
    identity
        .username
        .eq_ignore_ascii_case(previous.imap.username.trim())
}

async fn or_cancelled<T>(
    cancelled: oneshot::Receiver<()>,
    work: impl Future<Output = CmdResult<T>>,
) -> CmdResult<T> {
    tokio::select! {
        result = work => result,
        _ = cancelled => Err(tr!("Connexion abandonnée.", "Sign-in cancelled.")),
    }
}

/// Ouvre la page du fournisseur et attend que l'utilisateur y ait choisi son compte, puis ramène l'appli devant le navigateur.
async fn sign_in(
    app: &AppHandle,
    provider: OauthProvider,
    hint: Option<&str>,
) -> CmdResult<(Login, Identity)> {
    let name = provider.name();
    let client = client(provider).ok_or_else(|| unavailable(provider))?;
    let failed =
        |e: thoda_core::ProviderError| tr!("Connexion à {name} : {e}.", "Signing in to {name}: {e}.");
    let sign_in = SignIn::start(client, hint).await.map_err(failed)?;
    app.opener().open_url(sign_in.url(), None::<&str>).map_err(|e| {
        tr!(
            "Le navigateur ne s'est pas ouvert : {e}.",
            "The browser didn’t open: {e}."
        )
    })?;
    let result = sign_in.finish().await;
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    let (tokens, identity) = result.map_err(failed)?;
    Ok((Login::Oauth(Arc::new(tokens)), identity))
}

pub fn unavailable(provider: OauthProvider) -> String {
    let name = provider.name();
    tr!(
        "cette version de Thoda Mail a été construite sans la connexion {name}",
        "this build of Thoda Mail doesn’t include {name} sign-in"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_development_settings() {
        let file = "# commentaire\nTHODA_GOOGLE_CLIENT_ID = \"abc=1\"\nTHODA_MICROSOFT_CLIENT_ID=\n";
        assert_eq!(env_value(file, "THODA_GOOGLE_CLIENT_ID"), Some("abc=1"));
        assert_eq!(env_value(file, "THODA_MICROSOFT_CLIENT_ID"), Some(""));
        assert_eq!(env_value(file, "AUTRE"), None);
    }

    fn config(host: &str, username: &str) -> ImapAccountConfig {
        ImapAccountConfig {
            imap: thoda_imap::ServerConfig {
                host: host.into(),
                port: 993,
                security: thoda_imap::Security::Tls,
                username: username.into(),
                certificate: None,
            },
            smtp: None,
            oauth: None,
        }
    }

    /// Un compte ajouté pour a@gmail.com puis réglé sur la boîte de b@gmail.com : seule une connexion à cette boîte peut reprendre sa copie locale.
    #[test]
    fn only_the_synced_mailbox_can_be_reconnected() {
        let previous = config("imap.gmail.com", "b@gmail.com");
        let identity = |username: &str, email: &str| Identity::new(email.into(), username.into());
        assert!(same_mailbox(&identity("B@gmail.com", "B@gmail.com"), &previous));
        assert!(!same_mailbox(&identity("a@gmail.com", "a@gmail.com"), &previous));
        assert!(
            !same_mailbox(&identity("a@exemple.fr", "b@gmail.com"), &previous),
            "l'adresse affichée ne suffit pas"
        );
    }

    #[tokio::test]
    async fn servers_changed_during_the_sign_in_stop_the_reconnection() {
        let previous = config("imap.gmail.com", "moi@gmail.com");
        let store = Store::open_in_memory().await.unwrap();
        let id = store
            .create_account(&thoda_core::NewAccount {
                kind: AccountKind::Imap,
                label: "Gmail".into(),
                email: "moi@gmail.com".into(),
                display_name: None,
                color: "#2563EB".into(),
                config_json: serde_json::to_string(&previous).unwrap(),
            })
            .await
            .unwrap();
        assert!(refuse_if_changed(&store, id, &previous).await.is_ok());

        let other = serde_json::to_string(&config("imap.exemple.fr", "moi@gmail.com")).unwrap();
        store.set_account_config(id, &other).await.unwrap();
        assert!(refuse_if_changed(&store, id, &previous).await.is_err());
    }

    #[test]
    fn google_needs_its_secret_too() {
        let value = || Some("x".to_owned());
        assert!(configured(OauthProvider::Google, value(), None).is_none());
        assert!(configured(OauthProvider::Google, None, value()).is_none());
        assert!(configured(OauthProvider::Google, value(), value()).is_some());
        assert!(configured(OauthProvider::Microsoft, value(), None).is_some());
        assert!(configured(OauthProvider::Microsoft, None, None).is_none());
    }

    #[tokio::test]
    async fn a_new_sign_in_or_a_cancellation_ends_the_previous_one() {
        let sign_ins = SignIns::default();
        let first = sign_ins.begin();
        let second = sign_ins.begin();
        let waiting = || std::future::pending::<CmdResult<()>>();
        assert!(or_cancelled(first, waiting()).await.is_err());
        sign_ins.cancel();
        assert!(or_cancelled(second, waiting()).await.is_err());

        let third = sign_ins.begin();
        assert_eq!(or_cancelled(third, async { Ok(1) }).await, Ok(1));
    }
}
