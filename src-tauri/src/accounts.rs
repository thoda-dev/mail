//! Ajout et suppression de comptes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thoda_core::tr;

use serde::Deserialize;
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;
use thoda_core::{Account, AccountId, AccountKind, NewAccount, ProviderError};
use thoda_imap::{Discovery, ImapAccountConfig, Login, OauthProvider};

use crate::credentials;
use crate::events::{AccountsChanged, MailboxReplaced};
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
    refuse_duplicate(&existing, &email)?;

    let mut config = ImapAccountConfig {
        oauth: None,
        ..account.config
    };
    let login = Login::from(account.password);
    check_servers(&mut config, &login).await?;
    create(&app, &state, &email, account.display_name, &config, &login).await
}

pub fn refuse_duplicate(existing: &[Account], email: &str) -> CmdResult<()> {
    if existing
        .iter()
        .any(|a| a.kind == AccountKind::Imap && a.email.eq_ignore_ascii_case(email))
    {
        return Err(tr!(
            "Ce compte est déjà dans Thoda Mail.",
            "This account is already in Thoda Mail."
        ));
    }
    Ok(())
}

/// Enregistre un compte déjà vérifié et lance sa synchro. L'appelant tient le verrou de son adresse.
pub async fn create(
    app: &AppHandle,
    state: &AppState,
    email: &str,
    display_name: Option<String>,
    config: &ImapAccountConfig,
    login: &Login,
) -> CmdResult<AccountId> {
    let existing = state.store.accounts().await.map_err(|e| e.to_string())?;
    refuse_duplicate(&existing, email)?;
    credentials::store_login(AccountKind::Imap, email, login).await?;
    let used: Vec<&str> = existing.iter().map(|a| a.color.as_str()).collect();
    let ids = state.account_ids.lock().await;
    let created = state
        .store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: label_for(email),
            email: email.to_owned(),
            display_name: display_name.filter(|n| !n.trim().is_empty()),
            color: pick_color(&used).into(),
            config_json: serde_json::to_string(config).map_err(|e| e.to_string())?,
        })
        .await;
    let id = match created {
        Ok(id) => id,
        Err(e) => {
            // Un nouvel essai d'ajout de la même adresse remplacera ce mot de passe orphelin.
            if let Err(cleanup) = credentials::forget(AccountKind::Imap, email).await {
                log::warn!("ajout de compte annulé, mot de passe resté dans le trousseau : {cleanup}");
            }
            return Err(e.to_string());
        }
    };
    state.start_sync(state.store.account(id).await.map_err(|e| e.to_string())?);
    drop(ids);
    AccountsChanged.emit(app).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Serveurs d'un compte IMAP, pour les vérifier ou les corriger.
#[tauri::command]
pub async fn account_servers(state: State<'_, AppState>, id: AccountId) -> CmdResult<ImapAccountConfig> {
    let json = state.store.account_config(id).await.map_err(|e| e.to_string())?;
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

/// Corrige les serveurs d'un compte IMAP, et son mot de passe s'il est donné. Rien n'est enregistré si la réception ou l'envoi refuse ces réglages ; la synchro repart ensuite avec eux. Renvoie les réglages enregistrés, certificat local retenu compris.
#[tauri::command]
pub async fn update_account_servers(
    app: AppHandle,
    state: State<'_, AppState>,
    id: AccountId,
    mut config: ImapAccountConfig,
    password: Option<String>,
) -> CmdResult<ImapAccountConfig> {
    let seen = state.store.account(id).await.map_err(|e| e.to_string())?;
    let (_locked, account) = locked_account(&state, seen).await?;
    if account.kind != AccountKind::Imap {
        return Err(tr!(
            "Ce compte n'a pas de serveurs à régler.",
            "This account has no servers to set up."
        ));
    }
    // Peut-être une autre boîte (autre hôte, port ou identifiant) : ses UID n'ont rien à voir avec ceux du cache, même à UIDVALIDITY égal.
    let previous = state.store.account_config(id).await.map_err(|e| e.to_string())?;
    let previous = serde_json::from_str::<ImapAccountConfig>(&previous).ok();
    // Ses serveurs sont ceux du fournisseur, et le trousseau garde un jeton qui ne doit partir que chez lui.
    if previous.as_ref().is_some_and(|p| p.oauth.is_some()) {
        return Err(tr!(
            "Ce compte se connecte sur le site de son fournisseur : ses serveurs ne se règlent pas.",
            "This account signs in through its provider’s website: its servers can’t be changed."
        ));
    }
    config.oauth = None;
    let other_mailbox = previous.is_none_or(|previous| !previous.imap.same_mailbox(&config.imap));
    let new_password = password.filter(|p| !p.is_empty());
    let password = match &new_password {
        Some(p) => p.clone(),
        None => credentials::load(AccountKind::Imap, &account.email).await?,
    };
    check_servers(&mut config, &Login::from(password.as_str())).await?;
    if new_password.is_some() {
        credentials::store(AccountKind::Imap, &account.email, &password).await?;
    }
    let json = serde_json::to_string(&config).map_err(|e| e.to_string())?;
    if !other_mailbox {
        state
            .store
            .set_account_config(id, &json)
            .await
            .map_err(|e| e.to_string())?;
        state.engine.stop(id);
        state.start_sync(account);
        return Ok(config);
    }
    // Les opérations sur l'ancienne boîte (rangement, envoi…) et sa synchro sont terminées avant d'effacer : aucune de leurs écritures ne peut suivre. Celles qui arrivent attendent la nouvelle boîte.
    // Déclarée après le verrou du compte, la garde est relâchée avant lui : la boîte change d'époque avant qu'une pièce jointe en attente de ce verrou revérifie la sienne.
    let _alone = state.engine.replacing(id).await;
    let reset = state.store.reset_account_mail(id, &json).await;
    let announced = match reset {
        Ok(()) => {
            state.sink.states.forget(id);
            crate::attachments::forget_account(&app, account.kind, &account.email);
            // Avant la synchro de la nouvelle boîte : le front ferme la lecture et abandonne la rédaction de l'ancienne avant qu'un de ses identifiants puisse désigner un nouveau message.
            MailboxReplaced { account_id: id }
                .emit(&app)
                .and_then(|()| AccountsChanged.emit(&app))
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    };
    // Relancée dans tous les cas : sur l'ancienne configuration si l'effacement a échoué.
    state.start_sync(account);
    announced?;
    Ok(config)
}

/// Prend le verrou du compte, tenu jusqu'au redémarrage de sa synchro : un retrait attend. Le compte est relu sous ce verrou : il a pu être retiré entre-temps, ou son identifiant réattribué.
pub async fn locked_account(
    state: &AppState,
    seen: Account,
) -> CmdResult<(tokio::sync::OwnedMutexGuard<()>, Account)> {
    let locked = state.account_locks.lock(&seen.email).await;
    match state.store.account(seen.id).await {
        Ok(current) if current.kind == seen.kind && current.email == seen.email => Ok((locked, current)),
        Ok(_) | Err(thoda_store::StoreError::NotFound(_)) => Err(tr!(
            "Ce compte n'est plus dans Thoda Mail.",
            "This account is no longer in Thoda Mail."
        )),
        Err(e) => Err(e.to_string()),
    }
}

/// S'identifie à la réception puis à l'envoi : un compte qui reçoit mais ne peut pas envoyer se voit tout de suite.
///
/// Un serveur de cet ordinateur au certificat inconnu de l'OS (Proton Bridge) : ce certificat est retenu, puisque l'utilisateur vient de demander l'ajout ou l'enregistrement de ces réglages. Il est ensuite exigé à chaque connexion.
pub async fn check_servers(config: &mut ImapAccountConfig, login: &Login) -> CmdResult<()> {
    let oauth = config.oauth;
    let imap = match thoda_imap::check_login(&config.imap, login).await {
        Err(ProviderError::LocalCertificate(fingerprint)) => {
            config.imap.certificate = Some(fingerprint);
            thoda_imap::check_login(&config.imap, login).await
        }
        other => other,
    };
    imap.map_err(|e| match (&e, oauth) {
        (ProviderError::Auth, Some(provider)) => imap_refused(provider),
        _ => login_message(&e, &config.imap.host),
    })?;
    if let Some(smtp) = &mut config.smtp {
        let sent = match thoda_imap::check_smtp(smtp, login).await {
            Err(ProviderError::LocalCertificate(fingerprint)) => {
                smtp.certificate = Some(fingerprint);
                thoda_imap::check_smtp(smtp, login).await
            }
            other => other,
        };
        sent.map_err(|e| match (&e, oauth) {
            (ProviderError::Auth, Some(provider)) => smtp_refused(provider),
            _ => tr!("Envoi : {}", "Sending: {}", login_message(&e, &smtp.host)),
        })?;
    }
    Ok(())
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

/// Le compte est le bon, puisque l'utilisateur vient de s'y connecter : c'est l'accès IMAP qui est coupé.
fn imap_refused(provider: OauthProvider) -> String {
    match provider {
        OauthProvider::Google => tr!(
            "Google refuse l'accès IMAP à ce compte. S'il est géré par une organisation, son administrateur doit l'autoriser.",
            "Google refuses IMAP access to this account. If an organization manages it, its administrator has to allow it."
        ),
        OauthProvider::Microsoft => tr!(
            "Microsoft refuse l'accès IMAP à ce compte. Sur Outlook.com, active-le dans Paramètres > Courrier > Transfert et IMAP, puis réessaie. Pour un compte d'organisation, c'est à l'administrateur de l'autoriser.",
            "Microsoft refuses IMAP access to this account. On Outlook.com, turn it on in Settings > Mail > Forwarding and IMAP, then try again. For a work or school account, the administrator has to allow it."
        ),
    }
}

fn smtp_refused(provider: OauthProvider) -> String {
    let name = provider.name();
    tr!(
        "{name} refuse l'envoi (SMTP) depuis ce compte. S'il est géré par une organisation, son administrateur doit autoriser le SMTP authentifié.",
        "{name} refuses sending (SMTP) from this account. If an organization manages it, its administrator has to allow authenticated SMTP."
    )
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
