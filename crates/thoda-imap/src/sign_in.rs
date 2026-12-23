//! Connexion sur la page du fournisseur, dans le navigateur de l'utilisateur (RFC 8252) : l'appli écoute sur cet ordinateur le temps de recevoir la réponse, protégée par PKCE et par un `state` aléatoire.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use thoda_core::{ProviderError, tr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::oauth::{Identity, OauthClient, OauthProvider, OauthTokens};

/// Le temps de choisir un compte et de passer une double authentification.
const BROWSER_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REQUEST: usize = 32 * 1024;

/// Une connexion commencée : [`SignIn::url`] est à ouvrir dans le navigateur, puis [`SignIn::finish`] attend la réponse. L'abandonner ferme l'écoute.
pub struct SignIn {
    client: OauthClient,
    listeners: Vec<TcpListener>,
    url: String,
    redirect_uri: String,
    verifier: String,
    state: String,
}

enum Answer {
    Code(String),
    Refused(String),
}

impl SignIn {
    /// `hint` : l'adresse à reconnecter. Sans elle, le fournisseur fait choisir le compte.
    pub async fn start(client: OauthClient, hint: Option<&str>) -> Result<Self, ProviderError> {
        let unavailable = |e: std::io::Error| {
            ProviderError::Other(tr!(
                "impossible d'attendre la réponse du navigateur ({e})",
                "couldn’t wait for the browser’s response ({e})"
            ))
        };
        let v4 = TcpListener::bind(("127.0.0.1", 0)).await.map_err(unavailable)?;
        let port = v4.local_addr().map_err(unavailable)?.port();
        let mut listeners = vec![v4];
        // Microsoft ignore le port pour `localhost` seulement, que le navigateur peut résoudre en IPv6.
        let host = match client.provider {
            OauthProvider::Google => "127.0.0.1",
            OauthProvider::Microsoft => {
                listeners.extend(TcpListener::bind(("::1", port)).await.ok());
                "localhost"
            }
        };
        let redirect_uri = format!("http://{host}:{port}");
        let (verifier, state) = (random()?, random()?);
        let challenge = URL_SAFE_NO_PAD.encode(aws_lc_rs::digest::digest(
            &aws_lc_rs::digest::SHA256,
            verifier.as_bytes(),
        ));
        let mut params = vec![
            ("client_id", client.id.as_str()),
            ("redirect_uri", &redirect_uri),
            ("response_type", "code"),
            ("scope", client.provider.scopes()),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
        ];
        match client.provider {
            // Sans `consent`, Google ne redonne pas toujours de jeton de renouvellement à un compte déjà autorisé.
            OauthProvider::Google => params.extend([
                ("access_type", "offline"),
                (
                    "prompt",
                    if hint.is_some() {
                        "consent"
                    } else {
                        "select_account consent"
                    },
                ),
            ]),
            OauthProvider::Microsoft if hint.is_none() => params.push(("prompt", "select_account")),
            OauthProvider::Microsoft => {}
        }
        params.extend(hint.map(|h| ("login_hint", h)));
        let url = reqwest::Url::parse_with_params(client.provider.authorize_url(), &params)
            .expect("adresse de connexion valide")
            .into();
        Ok(Self {
            url,
            redirect_uri,
            verifier,
            state,
            listeners,
            client,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Attend la réponse du navigateur, puis l'échange contre les jetons du compte choisi.
    pub async fn finish(self) -> Result<(OauthTokens, Identity), ProviderError> {
        let name = self.client.provider.name();
        let answer = {
            let (tx, mut rx) = mpsc::channel(1);
            let state: Arc<str> = self.state.into();
            let mut listening = JoinSet::new();
            for listener in self.listeners {
                listening.spawn(listen(listener, state.clone(), tx.clone()));
            }
            tokio::time::timeout(BROWSER_TIMEOUT, rx.recv()).await
        };
        match answer {
            Ok(Some(Answer::Code(code))) => {
                self.client
                    .exchange(&code, &self.verifier, &self.redirect_uri)
                    .await
            }
            Ok(Some(Answer::Refused(code))) if code == "access_denied" => Err(ProviderError::Other(tr!(
                "connexion annulée sur la page de {name}",
                "sign-in cancelled on {name}’s page"
            ))),
            Ok(Some(Answer::Refused(code))) => Err(ProviderError::Other(tr!(
                "{name} a refusé la connexion ({code})",
                "{name} refused the sign-in ({code})"
            ))),
            Ok(None) | Err(_) => Err(ProviderError::Other(tr!(
                "aucune réponse du navigateur, recommence",
                "no response from the browser, try again"
            ))),
        }
    }
}

/// 256 bits aléatoires, dans l'alphabet admis par PKCE.
fn random() -> Result<String, ProviderError> {
    let mut bytes = [0; 32];
    aws_lc_rs::rand::fill(&mut bytes)
        .map_err(|_| ProviderError::Other(tr!("générateur aléatoire indisponible", "no random generator")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Chaque connexion a sa tâche : un navigateur en ouvre parfois d'avance, sans rien y envoyer.
async fn listen(listener: TcpListener, state: Arc<str>, tx: mpsc::Sender<Answer>) {
    let mut open = JoinSet::new();
    loop {
        match listener.accept().await {
            Ok((socket, _)) => {
                let (state, tx) = (state.clone(), tx.clone());
                open.spawn(async move {
                    if let Ok(Some(answer)) =
                        tokio::time::timeout(REQUEST_TIMEOUT, serve(socket, &state)).await
                    {
                        let _ = tx.send(answer).await;
                    }
                });
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
        while open.try_join_next().is_some() {}
    }
}

/// Répond à une requête. Ce qui n'est pas la réponse attendue (icône du site, autre programme…) reçoit une 404 et l'attente continue.
async fn serve(mut socket: TcpStream, state: &str) -> Option<Answer> {
    let mut request = Vec::new();
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        if request.len() > MAX_REQUEST || socket.read_buf(&mut request).await.ok()? == 0 {
            return None;
        }
    }
    let answer = std::str::from_utf8(&request)
        .ok()
        .and_then(|r| read_answer(r.lines().next()?, state));
    let (status, body) = match &answer {
        Some(Answer::Code(_)) => (
            "200 OK",
            page(
                &tr!("C'est bon de ce côté", "All done here"),
                &tr!(
                    "Tu peux fermer cet onglet et revenir dans Thoda Mail.",
                    "You can close this tab and go back to Thoda Mail."
                ),
            ),
        ),
        Some(Answer::Refused(_)) => (
            "200 OK",
            page(
                &tr!("Connexion non aboutie", "Sign-in not completed"),
                &tr!(
                    "Ferme cet onglet et reviens dans Thoda Mail pour réessayer.",
                    "Close this tab and go back to Thoda Mail to try again."
                ),
            ),
        ),
        None => ("404 Not Found", String::new()),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // La réponse est déjà là : un onglet fermé trop tôt ne doit pas la perdre.
    let _ = socket.write_all(response.as_bytes()).await;
    let _ = socket.shutdown().await;
    answer
}

fn read_answer(request_line: &str, state: &str) -> Option<Answer> {
    let target = request_line.strip_prefix("GET ")?.split(' ').next()?;
    if !target.starts_with("/?") {
        return None;
    }
    let url = reqwest::Url::parse("http://localhost").ok()?.join(target).ok()?;
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if param("state").as_deref() != Some(state) {
        return None;
    }
    param("code")
        .map(Answer::Code)
        .or_else(|| param("error").map(Answer::Refused))
}

fn page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\"><title>Thoda Mail</title><style>body{{font:16px/1.5 system-ui,sans-serif;display:grid;place-content:center;min-height:90vh;text-align:center}}h1{{font-size:1.4rem;margin:0 0 .5rem}}p{{margin:0;opacity:.7}}</style><h1>{title}</h1><p>{text}</p>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::tests::{client, id_token, token_server};

    async fn get(port: u16, target: &str) -> String {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        socket
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut reply = String::new();
        socket.read_to_string(&mut reply).await.unwrap();
        reply
    }

    fn param(url: &str, name: &str) -> Option<String> {
        reqwest::Url::parse(url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    }

    #[tokio::test]
    async fn the_browser_response_gives_the_account_and_its_tokens() {
        let (token_url, seen) = token_server(vec![(
            200,
            serde_json::json!({
                "access_token": "a1", "expires_in": 3600, "refresh_token": "r1",
                "id_token": id_token(&serde_json::json!({ "preferred_username": "moi@outlook.fr" })),
            }),
        )])
        .await;
        let sign_in = SignIn::start(client(OauthProvider::Microsoft, token_url), None)
            .await
            .unwrap();
        let url = sign_in.url().to_owned();
        assert!(url.starts_with("https://login.microsoftonline.com/common/"));
        assert_eq!(param(&url, "prompt").as_deref(), Some("select_account"));
        let state = param(&url, "state").unwrap();
        let redirect = param(&url, "redirect_uri").unwrap();
        let port = reqwest::Url::parse(&redirect).unwrap().port().unwrap();
        let finished = tokio::spawn(sign_in.finish());

        // Une connexion ouverte d'avance, sans rien envoyer, ne retient pas la suite.
        let _idle = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        assert!(get(port, "/favicon.ico").await.starts_with("HTTP/1.1 404"));
        assert!(
            get(port, "/?code=intrus&state=autre")
                .await
                .starts_with("HTTP/1.1 404"),
            "réponse d'une autre demande"
        );
        assert!(!finished.is_finished());
        let reply = get(port, &format!("/?code=le%2Bcode&state={state}")).await;
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");

        let (tokens, identity) = finished.await.unwrap().unwrap();
        assert_eq!(identity.email, "moi@outlook.fr");
        assert_eq!(tokens.refresh_token().await, "r1");
        assert_eq!(tokens.access_token().await.unwrap(), "a1");

        let form = seen.lock().unwrap()[0].clone();
        assert!(form.contains("code=le%2Bcode"), "{form}");
        assert!(!form.contains("client_secret"), "{form}");
        let verifier = form
            .split('&')
            .find_map(|p| p.strip_prefix("code_verifier="))
            .unwrap();
        let hashed = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, verifier.as_bytes());
        assert_eq!(
            param(&url, "code_challenge"),
            Some(URL_SAFE_NO_PAD.encode(hashed))
        );
    }

    #[tokio::test]
    async fn a_refusal_on_the_page_ends_the_wait() {
        let sign_in = SignIn::start(
            client(OauthProvider::Google, "http://127.0.0.1:1".into()),
            Some("moi@gmail.com"),
        )
        .await
        .unwrap();
        let url = sign_in.url().to_owned();
        assert_eq!(param(&url, "login_hint").as_deref(), Some("moi@gmail.com"));
        let redirect = param(&url, "redirect_uri").unwrap();
        assert!(redirect.starts_with("http://127.0.0.1:"));
        let port = reqwest::Url::parse(&redirect).unwrap().port().unwrap();
        let finished = tokio::spawn(sign_in.finish());
        let state = param(&url, "state").unwrap();
        get(port, &format!("/?error=access_denied&state={state}")).await;
        assert!(matches!(
            finished.await.unwrap(),
            Err(ProviderError::Other(m)) if m.contains("annulée")
        ));
    }
}
