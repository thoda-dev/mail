//! Mots de passe des comptes, dans le trousseau de l'OS. Jamais dans la base ni dans les journaux.
//!
//! Les appels au trousseau sont bloquants (et peuvent afficher une demande d'autorisation) : ils passent par un fil dédié.

use thoda_core::AccountKind;
use thoda_core::tr;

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

pub async fn store(kind: AccountKind, email: &str, secret: &str) -> Result<(), String> {
    let (email, secret) = (email.to_owned(), secret.to_owned());
    blocking(move || {
        entry(kind, &email)?.set_password(&secret).map_err(|e| {
            tr!(
                "enregistrement dans le trousseau impossible : {e}",
                "couldn’t save to the Keychain: {e}"
            )
        })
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
    blocking(move || match entry(kind, &email)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(tr!(
            "suppression du trousseau impossible : {e}",
            "couldn’t delete from the Keychain: {e}"
        )),
    })
    .await
}
