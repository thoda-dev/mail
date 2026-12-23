//! OAuth chez Google et Microsoft : ce que chacun attend, et les jetons d'un compte.
//!
//! Le jeton de renouvellement se garde dans le trousseau, comme un mot de passe. Le jeton d'accès, valable une heure environ, reste en mémoire.

use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use specta::Type;
use thoda_core::{ProviderError, tr};
use tokio::sync::Mutex;

use crate::config::{ImapAccountConfig, Security, ServerConfig};

const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// Un jeton d'accès est renouvelé un peu avant son échéance : il doit encore valoir à l'arrivée.
const EXPIRY_MARGIN: Duration = Duration::from_secs(120);
/// Durée supposée quand le fournisseur n'en donne pas.
const DEFAULT_LIFETIME: u64 = 3600;
/// Identifiant du locataire de tous les comptes Microsoft personnels (Outlook.com, Hotmail…).
const MICROSOFT_PERSONAL_TENANT: &str = "9188040d-6c67-4c5b-b112-36a304b66dad";
const GOOGLE_MAIL_SCOPE: &str = "https://mail.google.com/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum OauthProvider {
    Google,
    Microsoft,
}

impl OauthProvider {
    pub const ALL: [Self; 2] = [Self::Google, Self::Microsoft];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Microsoft => "Microsoft",
        }
    }

    /// Le fournisseur derrière un serveur de réception, y compris pour un domaine perso hébergé chez lui.
    pub fn for_host(host: &str) -> Option<Self> {
        match host.trim().to_ascii_lowercase().as_str() {
            "imap.gmail.com" | "imap.googlemail.com" => Some(Self::Google),
            "outlook.office365.com" | "outlook.office.com" | "imap-mail.outlook.com" => Some(Self::Microsoft),
            _ => None,
        }
    }

    /// Le fournisseur derrière un serveur d'envoi où l'on s'identifie avec son compte. Pas ses relais (`smtp-relay.gmail.com`, `*.mail.protection.outlook.com`), qui ne passent par aucune boîte.
    pub(crate) fn for_sending_host(host: &str) -> Option<Self> {
        match host.trim().to_ascii_lowercase().as_str() {
            "smtp.gmail.com" | "smtp.googlemail.com" => Some(Self::Google),
            "smtp.office365.com" | "smtp-mail.outlook.com" | "outlook.office365.com" => Some(Self::Microsoft),
            _ => None,
        }
    }

    pub(crate) fn authorize_url(self) -> &'static str {
        match self {
            Self::Google => "https://accounts.google.com/o/oauth2/v2/auth",
            Self::Microsoft => "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
        }
    }

    fn token_url(self) -> &'static str {
        match self {
            Self::Google => "https://oauth2.googleapis.com/token",
            Self::Microsoft => "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        }
    }

    pub(crate) fn scopes(self) -> &'static str {
        match self {
            Self::Google => "openid email https://mail.google.com/",
            Self::Microsoft => {
                "openid email profile offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send"
            }
        }
    }

    /// Serveurs d'un compte connecté : imposés par le fournisseur, jamais cherchés, puisqu'ils reçoivent le jeton.
    pub fn servers(self, identity: &Identity) -> ImapAccountConfig {
        let server = |host: &str, port, security| ServerConfig {
            host: host.into(),
            port,
            security,
            username: identity.username.clone(),
            certificate: None,
        };
        let (imap, smtp) = match self {
            Self::Google => (
                server("imap.gmail.com", 993, Security::Tls),
                server("smtp.gmail.com", 465, Security::Tls),
            ),
            Self::Microsoft => (
                server("outlook.office365.com", 993, Security::Tls),
                server(
                    if identity.personal {
                        "smtp-mail.outlook.com"
                    } else {
                        "smtp.office365.com"
                    },
                    587,
                    Security::Starttls,
                ),
            ),
        };
        ImapAccountConfig {
            imap,
            smtp: Some(smtp),
            oauth: Some(self),
        }
    }
}

/// Le compte choisi sur la page du fournisseur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub email: String,
    /// Identifiant attendu par les serveurs : chez Microsoft, il peut différer de l'adresse.
    pub username: String,
    /// Compte Microsoft personnel, par opposition à une organisation.
    personal: bool,
}

#[derive(Deserialize)]
struct Claims {
    email: Option<String>,
    preferred_username: Option<String>,
    tid: Option<String>,
}

impl Identity {
    pub fn new(email: String, username: String) -> Self {
        Self {
            email,
            username,
            personal: false,
        }
    }

    /// Lit un jeton d'identité. Sa signature n'est pas vérifiée : il arrive directement du fournisseur, en HTTPS (OpenID Connect Core, 3.1.3.7).
    fn from_id_token(token: &str) -> Option<Self> {
        let payload = URL_SAFE_NO_PAD
            .decode(token.split('.').nth(1)?.trim_end_matches('='))
            .ok()?;
        let claims: Claims = serde_json::from_slice(&payload).ok()?;
        let address = |a: Option<String>| a.filter(|a| a.contains('@'));
        let username = address(claims.preferred_username);
        let email = address(claims.email).or_else(|| username.clone())?;
        Some(Self {
            username: username.unwrap_or_else(|| email.clone()),
            email,
            personal: claims.tid.as_deref() == Some(MICROSOFT_PERSONAL_TENANT),
        })
    }
}

/// L'appli telle qu'elle est déclarée chez un fournisseur. Google donne un « secret » même aux applis de bureau, et l'exige : il est livré avec l'appli et n'a rien de confidentiel. Microsoft n'en veut pas.
#[derive(Clone)]
pub struct OauthClient {
    pub(crate) provider: OauthProvider,
    pub(crate) id: String,
    secret: Option<String>,
    token_url: String,
}

/// Réponse du fournisseur à un échange de code ou à un renouvellement.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    scope: Option<String>,
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
}

impl OauthClient {
    pub fn new(provider: OauthProvider, id: String, secret: Option<String>) -> Self {
        Self {
            provider,
            id,
            secret,
            token_url: provider.token_url().into(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_token_url(mut self, url: String) -> Self {
        self.token_url = url;
        self
    }

    async fn request(&self, params: &[(&str, &str)]) -> Result<TokenResponse, ProviderError> {
        let name = self.provider.name();
        let unreachable = |e: reqwest::Error| {
            let e = e.without_url();
            ProviderError::Network(tr!("{name} injoignable ({e})", "{name} is unreachable ({e})"))
        };
        // Sans redirection : ces secrets ne partent qu'à l'adresse connue.
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("ThodaMail/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(unreachable)?;
        let mut form = vec![("client_id", self.id.as_str())];
        form.extend(self.secret.as_deref().map(|s| ("client_secret", s)));
        form.extend_from_slice(params);
        let response = http
            .post(&self.token_url)
            .form(&form)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        let body = response.bytes().await.map_err(unreachable)?;
        if status.is_success() {
            // L'erreur de lecture n'est pas reprise : elle pourrait citer un jeton.
            return serde_json::from_slice(&body).map_err(|_| {
                ProviderError::Other(tr!(
                    "réponse illisible de {name}",
                    "unreadable response from {name}"
                ))
            });
        }
        let error = serde_json::from_slice::<TokenError>(&body).map(|e| e.error);
        match error.as_deref() {
            Ok("invalid_grant" | "interaction_required" | "consent_required" | "login_required") => {
                Err(ProviderError::SignInAgain(name))
            }
            Ok(code) if status.is_client_error() => Err(ProviderError::Other(tr!(
                "{name} a refusé la connexion ({code})",
                "{name} refused the sign-in ({code})"
            ))),
            _ => Err(ProviderError::Network(tr!(
                "{name} ne répond pas correctement ({status})",
                "{name} isn’t responding properly ({status})"
            ))),
        }
    }

    /// Échange le code reçu du navigateur contre les jetons du compte.
    pub(crate) async fn exchange(
        self,
        code: &str,
        verifier: &str,
        redirect_uri: &str,
    ) -> Result<(OauthTokens, Identity), ProviderError> {
        let name = self.provider.name();
        let response = self
            .request(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("code_verifier", verifier),
                ("redirect_uri", redirect_uri),
            ])
            .await?;
        // Google laisse décocher l'accès aux messages sur sa page.
        if self.provider == OauthProvider::Google
            && !response
                .scope
                .as_deref()
                .is_some_and(|s| s.split(' ').any(|s| s == GOOGLE_MAIL_SCOPE))
        {
            return Err(ProviderError::Other(tr!(
                "l'accès aux messages n'a pas été accordé : recommence et coche la case Gmail sur la page de Google",
                "access to your mail wasn’t granted: try again and tick the Gmail box on Google’s page"
            )));
        }
        let incomplete = || {
            ProviderError::Other(tr!(
                "réponse incomplète de {name}",
                "incomplete response from {name}"
            ))
        };
        let identity = response
            .id_token
            .as_deref()
            .and_then(Identity::from_id_token)
            .ok_or_else(incomplete)?;
        let refresh = response.refresh_token.clone().ok_or_else(incomplete)?;
        let tokens = OauthTokens {
            client: self,
            state: Mutex::new(State {
                stored: vec![refresh.clone()],
                refresh,
                access: Some(AccessToken::from(response)),
                refused: false,
            }),
            on_rotated: None,
        };
        Ok((tokens, identity))
    }
}

struct AccessToken {
    value: String,
    /// À l'heure du système : `Instant` peut s'arrêter pendant la veille de l'ordinateur, pas l'échéance du jeton.
    expires: SystemTime,
}

impl From<TokenResponse> for AccessToken {
    fn from(response: TokenResponse) -> Self {
        // Borné : une durée absurde ferait déborder l'heure.
        let lifetime = response.expires_in.unwrap_or(DEFAULT_LIFETIME).min(24 * 3600);
        Self {
            value: response.access_token,
            expires: SystemTime::now() + Duration::from_secs(lifetime),
        }
    }
}

struct State {
    refresh: String,
    /// Ce que le trousseau peut contenir : le dernier jeton rangé, puis ceux dont le rangement a échoué ou n'a pas été confirmé.
    stored: Vec<String>,
    access: Option<AccessToken>,
    /// Le fournisseur ne veut plus de ce jeton de renouvellement : seule une nouvelle connexion y changera quelque chose.
    refused: bool,
}

/// Le fournisseur a remplacé le jeton de renouvellement.
pub struct Rotation {
    /// Jetons de cette connexion que `current` peut remplacer. Un autre vient d'une reconnexion, et doit rester.
    pub previous: Vec<String>,
    pub current: String,
}

/// Renvoie `false` si le rangement a échoué et doit être retenté.
type OnRotated = Box<dyn Fn(Rotation) -> BoxFuture<'static, bool> + Send + Sync>;

/// Jetons d'un compte, partagés par toutes ses connexions : un seul renouvellement à la fois.
pub struct OauthTokens {
    client: OauthClient,
    state: Mutex<State>,
    on_rotated: Option<OnRotated>,
}

impl OauthTokens {
    /// `on_rotated` range le nouveau jeton de renouvellement à la place du précédent (Microsoft en donne un à chaque fois). S'il renvoie `false`, il est rappelé au renouvellement suivant.
    pub fn new(
        client: OauthClient,
        refresh_token: String,
        on_rotated: impl Fn(Rotation) -> BoxFuture<'static, bool> + Send + Sync + 'static,
    ) -> Self {
        Self {
            client,
            state: Mutex::new(State {
                stored: vec![refresh_token.clone()],
                refresh: refresh_token,
                access: None,
                refused: false,
            }),
            on_rotated: Some(Box::new(on_rotated)),
        }
    }

    /// Le jeton à garder dans le trousseau.
    pub async fn refresh_token(&self) -> String {
        self.state.lock().await.refresh.clone()
    }

    pub(crate) async fn access_token(&self) -> Result<String, ProviderError> {
        let mut state = self.state.lock().await;
        if let Some(access) = &state.access
            && SystemTime::now() + EXPIRY_MARGIN < access.expires
        {
            return Ok(access.value.clone());
        }
        self.renew(&mut state).await
    }

    /// Un autre jeton d'accès que `refused`, déjà obtenu par une autre connexion ou demandé maintenant.
    pub(crate) async fn renewed(&self, refused: &str) -> Result<String, ProviderError> {
        let mut state = self.state.lock().await;
        if let Some(access) = &state.access
            && access.value != refused
        {
            return Ok(access.value.clone());
        }
        self.renew(&mut state).await
    }

    async fn renew(&self, state: &mut State) -> Result<String, ProviderError> {
        if state.refused {
            return Err(ProviderError::SignInAgain(self.client.provider.name()));
        }
        let response = self
            .client
            .request(&[("grant_type", "refresh_token"), ("refresh_token", &state.refresh)])
            .await;
        let mut response = match response {
            Ok(response) => response,
            Err(e) => {
                state.refused = matches!(e, ProviderError::SignInAgain(_));
                return Err(e);
            }
        };
        let rotated = response.refresh_token.take().filter(|r| *r != state.refresh);
        let access = AccessToken::from(response);
        let value = access.value.clone();
        state.access = Some(access);
        if let Some(current) = rotated {
            // Noté avant l'attente : interrompue, elle laisse le trousseau avec l'un ou l'autre.
            state.stored.push(current.clone());
            state.refresh = current;
        }
        if state.stored.len() > 1
            && let Some(on_rotated) = &self.on_rotated
        {
            let rotation = Rotation {
                previous: state.stored.clone(),
                current: state.refresh.clone(),
            };
            if on_rotated(rotation).await {
                state.stored = vec![state.refresh.clone()];
            }
        }
        Ok(value)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex as StdMutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// Serveur de jetons minimal : une réponse par requête, dans l'ordre. Garde les formulaires reçus.
    pub(crate) async fn token_server(
        replies: Vec<(u16, serde_json::Value)>,
    ) -> (String, Arc<StdMutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let log = seen.clone();
        let mut replies = VecDeque::from(replies);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = Vec::new();
                let body = loop {
                    let mut chunk = [0; 4096];
                    let read = socket.read(&mut chunk).await.unwrap();
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok())
                        .unwrap();
                    if body.len() >= length {
                        break body.to_owned();
                    }
                };
                log.lock().unwrap().push(body);
                let (status, json) = replies.pop_front().expect("requête inattendue");
                let json = json.to_string();
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        (url, seen)
    }

    pub(crate) fn id_token(claims: &serde_json::Value) -> String {
        format!("e30.{}.signature", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    pub(crate) fn client(provider: OauthProvider, url: String) -> OauthClient {
        OauthClient::new(provider, "appli".into(), None).with_token_url(url)
    }

    type Rotations = Arc<StdMutex<Vec<(Vec<String>, String)>>>;

    /// Jetons sans jeton d'accès en mémoire, et les remplacements signalés.
    pub(crate) fn tokens(url: String) -> (OauthTokens, Rotations) {
        let rotations = Arc::new(StdMutex::new(Vec::new()));
        let log = rotations.clone();
        let tokens = OauthTokens::new(client(OauthProvider::Microsoft, url), "r1".into(), move |r| {
            log.lock().unwrap().push((r.previous, r.current));
            Box::pin(async { true })
        });
        (tokens, rotations)
    }

    #[test]
    fn recognises_the_providers_by_their_servers() {
        assert_eq!(
            OauthProvider::for_host(" IMAP.gmail.com"),
            Some(OauthProvider::Google)
        );
        assert_eq!(
            OauthProvider::for_host("outlook.office365.com"),
            Some(OauthProvider::Microsoft)
        );
        assert_eq!(OauthProvider::for_host("imap.gmail.com.exemple.fr"), None);
        for provider in OauthProvider::ALL {
            let config = provider.servers(&Identity {
                email: "moi@exemple.fr".into(),
                username: "moi@exemple.fr".into(),
                personal: false,
            });
            assert_eq!(OauthProvider::for_host(&config.imap.host), Some(provider));
            assert_eq!(
                OauthProvider::for_sending_host(&config.smtp.unwrap().host),
                Some(provider)
            );
        }
    }

    #[test]
    fn reads_the_account_from_the_identity_token() {
        let google =
            Identity::from_id_token(&id_token(&serde_json::json!({ "email": "moi@gmail.com" }))).unwrap();
        assert_eq!(
            (google.email.as_str(), google.username.as_str()),
            ("moi@gmail.com", "moi@gmail.com")
        );

        let work = Identity::from_id_token(&id_token(&serde_json::json!({
            "email": "moi@exemple.fr", "preferred_username": "m.dupre@exemple.onmicrosoft.com", "tid": "autre",
        })))
        .unwrap();
        assert_eq!(work.email, "moi@exemple.fr");
        let servers = OauthProvider::Microsoft.servers(&work);
        assert_eq!(servers.imap.username, "m.dupre@exemple.onmicrosoft.com");
        assert_eq!(servers.smtp.unwrap().host, "smtp.office365.com");

        let personal = Identity::from_id_token(&id_token(&serde_json::json!({
            "preferred_username": "moi@outlook.fr", "tid": MICROSOFT_PERSONAL_TENANT,
        })))
        .unwrap();
        assert_eq!(personal.email, "moi@outlook.fr");
        assert_eq!(
            OauthProvider::Microsoft.servers(&personal).smtp.unwrap().host,
            "smtp-mail.outlook.com"
        );

        assert_eq!(Identity::from_id_token("illisible"), None);
        assert_eq!(
            Identity::from_id_token(&id_token(&serde_json::json!({ "email": "sans arobase" }))),
            None
        );
    }

    #[tokio::test]
    async fn an_access_token_is_reused_until_it_is_about_to_expire() {
        let (url, seen) = token_server(vec![
            (200, serde_json::json!({ "access_token": "a1", "expires_in": 60 })),
            (
                200,
                serde_json::json!({ "access_token": "a2", "expires_in": 3600 }),
            ),
        ])
        .await;
        let (tokens, rotations) = tokens(url);
        assert_eq!(tokens.access_token().await.unwrap(), "a1");
        assert_eq!(
            tokens.access_token().await.unwrap(),
            "a2",
            "a1 expire dans la marge"
        );
        assert_eq!(tokens.access_token().await.unwrap(), "a2");
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert!(rotations.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_replaced_refresh_token_is_handed_over_and_used_next() {
        let (url, seen) = token_server(vec![
            (
                200,
                serde_json::json!({ "access_token": "a1", "expires_in": 3600, "refresh_token": "r2" }),
            ),
            (
                200,
                serde_json::json!({ "access_token": "a2", "expires_in": 3600, "refresh_token": "r2" }),
            ),
        ])
        .await;
        let (tokens, rotations) = tokens(url);
        tokens.access_token().await.unwrap();
        assert_eq!(
            *rotations.lock().unwrap(),
            [(vec!["r1".into(), "r2".into()], "r2".into())]
        );
        assert_eq!(tokens.renewed("a1").await.unwrap(), "a2");
        assert_eq!(
            tokens.renewed("a1").await.unwrap(),
            "a2",
            "déjà remplacé : rien n'est redemandé"
        );
        assert!(seen.lock().unwrap()[1].contains("refresh_token=r2"));
        assert_eq!(rotations.lock().unwrap().len(), 1);
        assert_eq!(tokens.refresh_token().await, "r2");
    }

    /// Trousseau indisponible un moment : le jeton est rangé au renouvellement suivant, même si le fournisseur n'en a pas donné d'autre.
    #[tokio::test]
    async fn a_refresh_token_that_could_not_be_stored_is_retried() {
        let reply = |access: &str, refresh: &str| {
            (
                200,
                serde_json::json!({ "access_token": access, "expires_in": 3600, "refresh_token": refresh }),
            )
        };
        let (url, _) = token_server(vec![
            reply("a1", "r2"),
            reply("a2", "r3"),
            reply("a3", "r3"),
            reply("a4", "r3"),
        ])
        .await;
        let calls = Arc::new(StdMutex::new(Vec::new()));
        let log = calls.clone();
        let tokens = OauthTokens::new(client(OauthProvider::Microsoft, url), "r1".into(), move |r| {
            let mut calls = log.lock().unwrap();
            calls.push((r.previous.join(" "), r.current));
            let stored = calls.len() > 2;
            Box::pin(async move { stored })
        });
        tokens.access_token().await.unwrap();
        for refused in ["a1", "a2", "a3"] {
            tokens.renewed(refused).await.unwrap();
        }
        let expected = [("r1 r2", "r2"), ("r1 r2 r3", "r3"), ("r1 r2 r3", "r3")]
            .map(|(previous, current)| (previous.to_owned(), current.to_owned()));
        assert_eq!(
            *calls.lock().unwrap(),
            expected,
            "une fois rangé, il n'est plus proposé"
        );
    }

    #[tokio::test]
    async fn a_revoked_account_asks_to_sign_in_again_without_insisting() {
        let (url, seen) = token_server(vec![(400, serde_json::json!({ "error": "invalid_grant" }))]).await;
        let (tokens, _) = tokens(url);
        for _ in 0..2 {
            assert!(matches!(
                tokens.access_token().await,
                Err(ProviderError::SignInAgain("Microsoft"))
            ));
        }
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_outage_is_not_a_revocation() {
        let (url, _) = token_server(vec![
            (503, serde_json::json!({})),
            (200, serde_json::json!({ "access_token": "a1" })),
        ])
        .await;
        let (tokens, _) = tokens(url);
        assert!(matches!(
            tokens.access_token().await,
            Err(ProviderError::Network(_))
        ));
        assert_eq!(tokens.access_token().await.unwrap(), "a1");
    }

    #[tokio::test]
    async fn google_without_the_mail_scope_is_refused() {
        let (url, _) = token_server(vec![(
            200,
            serde_json::json!({
                "access_token": "a", "refresh_token": "r", "scope": "openid email",
                "id_token": id_token(&serde_json::json!({ "email": "moi@gmail.com" })),
            }),
        )])
        .await;
        let result = client(OauthProvider::Google, url)
            .exchange("code", "verifier", "http://127.0.0.1:1")
            .await;
        assert!(matches!(result, Err(ProviderError::Other(m)) if m.contains("Gmail")));
    }
}
