//! Mots de passe des comptes et jetons OAuth, dans le trousseau de l'OS. Jamais dans la base ni dans les journaux.
//!
//! Les appels au trousseau sont bloquants (et peuvent afficher une demande d'autorisation) : ils passent par un fil dédié.

use std::sync::Mutex;

use thoda_core::AccountKind;
use thoda_core::tr;
use thoda_imap::{Login, Rotation};

const SERVICE: &str = "dev.thoda.mail";

/// Une entrée par compte, repérée par son type et son adresse.
fn entry(kind: AccountKind, email: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &format!("{}:{}", kind.as_str(), email.to_lowercase()))
        .map_err(|e| tr!("trousseau indisponible : {e}", "Keychain unavailable: {e}"))
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| tr!("trousseau : {e}", "Keychain: {e}"))?
}

/// Une écriture à la fois : un jeton remplacé pendant un retrait ou une reconnexion ne doit pas réapparaître.
static WRITES: Mutex<()> = Mutex::new(());

fn writing() -> std::sync::MutexGuard<'static, ()> {
    WRITES.lock().unwrap_or_else(|e| e.into_inner())
}

fn not_saved(e: keyring::Error) -> String {
    tr!(
        "enregistrement dans le trousseau impossible : {e}",
        "couldn’t save to the Keychain: {e}"
    )
}

/// Le mot de passe du compte, ou son jeton de renouvellement.
pub async fn store_login(kind: AccountKind, email: &str, login: &Login) -> Result<(), String> {
    match login {
        Login::Password(password) => store(kind, email, password).await,
        Login::Oauth(tokens) => {
            let (email, token) = (email.to_owned(), tokens.refresh_token().await);
            blocking(move || {
                let _turn = writing();
                write_token(&entry(kind, &email)?, &token)
            })
            .await
        }
    }
}

/// En octets : Windows limite un secret à 2 560 octets et y range un mot de passe en UTF-16, trop grand pour les jetons de Microsoft.
fn write_token(entry: &keyring::Entry, token: &str) -> Result<(), String> {
    entry.set_secret(token.as_bytes()).map_err(not_saved)
}

pub async fn load_token(kind: AccountKind, email: &str) -> Result<String, String> {
    let email = email.to_owned();
    blocking(move || {
        let missing = || {
            tr!(
                "autorisation absente du trousseau : reconnecte le compte dans Gestion des comptes",
                "authorization missing from the Keychain: sign in again in Manage accounts"
            )
        };
        match entry(kind, &email)?.get_secret() {
            Ok(token) => String::from_utf8(token).map_err(|_| missing()),
            Err(keyring::Error::NoEntry) => Err(missing()),
            Err(e) => Err(tr!(
                "lecture du trousseau impossible : {e}",
                "couldn’t read the Keychain: {e}"
            )),
        }
    })
    .await
}

/// Range le nouveau jeton à la place d'un précédent, seulement s'il y en a encore un : le compte a pu être retiré ou reconnecté entre-temps.
pub async fn replace_token(kind: AccountKind, email: &str, rotation: Rotation) -> Result<(), String> {
    let email = email.to_owned();
    blocking(move || {
        let _turn = writing();
        let entry = entry(kind, &email)?;
        match entry.get_secret() {
            Ok(stored) if rotation.previous.iter().any(|p| p.as_bytes() == stored) => {
                write_token(&entry, &rotation.current)
            }
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(not_saved(e)),
        }
    })
    .await
}

pub async fn store(kind: AccountKind, email: &str, secret: &str) -> Result<(), String> {
    let (email, secret) = (email.to_owned(), secret.to_owned());
    blocking(move || {
        let _turn = writing();
        entry(kind, &email)?.set_password(&secret).map_err(not_saved)
    })
    .await
}

pub async fn load(kind: AccountKind, email: &str) -> Result<String, String> {
    let email = email.to_owned();
    blocking(move || {
        entry(kind, &email)?.get_password().map_err(|e| match e {
            keyring::Error::NoEntry => {
                tr!(
                    "mot de passe absent du trousseau : supprime et ajoute de nouveau le compte",
                    "password missing from the Keychain: remove the account and add it again"
                )
            }
            other => tr!(
                "lecture du trousseau impossible : {other}",
                "couldn’t read the Keychain: {other}"
            ),
        })
    })
    .await
}

/// Sans erreur si l'entrée n'existe déjà plus.
pub async fn forget(kind: AccountKind, email: &str) -> Result<(), String> {
    let email = email.to_owned();
    blocking(move || {
        let _turn = writing();
        match entry(kind, &email)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(tr!(
                "suppression du trousseau impossible : {e}",
                "couldn’t delete from the Keychain: {e}"
            )),
        }
    })
    .await
}
