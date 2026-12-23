//! Connexion et identification : TLS, STARTTLS ou (en local seulement) en clair.

use std::fmt::Debug;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use thoda_core::{ProviderError, tr};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::CryptoProvider;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};

use crate::config::{Security, ServerConfig};
use crate::login::Login;

pub trait ImapIo: AsyncRead + AsyncWrite + Unpin + Send + Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Debug> ImapIo for T {}

pub type Stream = Box<dyn ImapIo>;
pub type Session = async_imap::Session<Stream>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);

fn provider() -> Arc<CryptoProvider> {
    Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider())
}

fn tls_error(e: impl std::fmt::Display) -> ProviderError {
    ProviderError::Other(tr!("configuration TLS : {e}", "TLS configuration: {e}"))
}

/// Vérifie les certificats avec le magasin de l'OS, comme le navigateur (certificats d'entreprise compris).
fn tls_config() -> Result<Arc<ClientConfig>, ProviderError> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(c) = CONFIG.get() {
        return Ok(c.clone());
    }
    use rustls_platform_verifier::BuilderVerifierExt;
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_platform_verifier())
        .map_err(tls_error)?
        .with_no_client_auth();
    Ok(CONFIG.get_or_init(|| Arc::new(config)).clone())
}

/// Empreinte SHA-256 d'un certificat, en hexadécimal.
pub fn fingerprint(der: &[u8]) -> String {
    use std::fmt::Write;
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, der)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// Pour un serveur de cet ordinateur seulement (Proton Bridge et son certificat auto-signé) : le certificat de l'OS d'abord, sinon celui retenu pour le compte. Celui qui a été présenté et refusé est gardé, pour pouvoir le retenir à la demande de l'utilisateur.
#[derive(Debug)]
struct LocalVerifier {
    system: rustls_platform_verifier::Verifier,
    pinned: Option<String>,
    refused: Mutex<Option<String>>,
}

impl ServerCertVerifier for LocalVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, tokio_rustls::rustls::Error> {
        let refused =
            match self
                .system
                .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            {
                Ok(verified) => return Ok(verified),
                Err(e) => e,
            };
        let presented = fingerprint(end_entity);
        if self.pinned.as_deref() == Some(presented.as_str()) {
            return Ok(ServerCertVerified::assertion());
        }
        *self.refused.lock().expect("verrou du certificat refusé") = Some(presented);
        Err(refused)
    }

    // La signature de l'échange prouve que le serveur détient la clé du certificat, retenu ou non.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        self.system.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        self.system.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.system.supported_verify_schemes()
    }
}

/// Chiffre une connexion établie. Vers cet ordinateur, un certificat que l'OS ne reconnaît pas est accepté s'il est celui retenu pour ce serveur ; sinon son empreinte revient dans [`ProviderError::LocalCertificate`].
pub async fn tls(tcp: TcpStream, server: &ServerConfig) -> Result<TlsStream<TcpStream>, ProviderError> {
    let host = &server.host;
    let name = ServerName::try_from(host.to_owned()).map_err(|_| {
        ProviderError::Other(tr!(
            "nom de serveur invalide : {host}",
            "invalid server name: {host}"
        ))
    })?;
    let local = tcp.peer_addr().is_ok_and(|peer| is_local(peer.ip()));
    let (config, verifier) = if local {
        let verifier = Arc::new(LocalVerifier {
            system: rustls_platform_verifier::Verifier::new(provider()).map_err(tls_error)?,
            pinned: server.certificate.clone(),
            refused: Mutex::new(None),
        });
        let config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(tls_error)?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_no_client_auth();
        (Arc::new(config), Some(verifier))
    } else {
        (tls_config()?, None)
    };
    match TlsConnector::from(config).connect(name, tcp).await {
        Ok(stream) => Ok(stream),
        Err(e) => {
            let refused =
                verifier.and_then(|v| v.refused.lock().expect("verrou du certificat refusé").take());
            Err(match refused {
                Some(fingerprint) => ProviderError::LocalCertificate(fingerprint),
                None => ProviderError::Network(tls_message(&e)),
            })
        }
    }
}

async fn tls_wrap(tcp: TcpStream, server: &ServerConfig) -> Result<Stream, ProviderError> {
    Ok(Box::new(tls(tcp, server).await?))
}

fn tls_message(e: &std::io::Error) -> String {
    let text = e.to_string();
    if text.contains("certificate") || text.contains("Certificate") {
        tr!(
            "certificat du serveur refusé ({text})",
            "the server’s certificate was rejected ({text})"
        )
    } else {
        tr!(
            "échec de la connexion sécurisée ({text})",
            "secure connection failed ({text})"
        )
    }
}

/// Ouvre une session identifiée.
pub async fn connect(server: &ServerConfig, login: &Login) -> Result<Session, ProviderError> {
    let secret = login.secret().await?;
    match attempt(server, login, &secret).await {
        Err(ProviderError::Auth) => match login.renewed(&secret).await? {
            Some(fresh) => attempt(server, login, &fresh).await,
            None => Err(ProviderError::Auth),
        },
        other => other,
    }
}

async fn attempt(server: &ServerConfig, login: &Login, secret: &str) -> Result<Session, ProviderError> {
    let opened = async {
        let client = open(server).await?;
        identify(client, server, login, secret).await
    };
    tokio::time::timeout(LOGIN_TIMEOUT, opened)
        .await
        .map_err(|_| ProviderError::Network(tr!("{} ne répond pas", "{} isn’t responding", server.host)))?
}

/// Connexion TCP au serveur. Sans chiffrement, seulement vers cet ordinateur.
pub async fn tcp(server: &ServerConfig) -> Result<TcpStream, ProviderError> {
    let tcp = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((server.host.as_str(), server.port)),
    )
    .await
    .map_err(|_| {
        ProviderError::Network(tr!(
            "{}:{} ne répond pas",
            "{}:{} isn’t responding",
            server.host,
            server.port
        ))
    })?
    .map_err(|e| {
        ProviderError::Network(tr!(
            "{}:{} injoignable ({e})",
            "{}:{} is unreachable ({e})",
            server.host,
            server.port
        ))
    })?;
    let _ = tcp.set_nodelay(true);
    // L'adresse réellement jointe, pas le nom : un nom local qui pointerait ailleurs ne passe pas.
    if server.security == Security::None && !tcp.peer_addr().is_ok_and(|peer| is_local(peer.ip())) {
        // Le message est préfixé par l'hôte à l'ajout du compte.
        return Err(ProviderError::Other(tr!(
            "connexion sans chiffrement refusée hors de cet ordinateur, choisis TLS ou STARTTLS",
            "unencrypted connections are refused outside this computer, choose TLS or STARTTLS"
        )));
    }
    Ok(tcp)
}

/// Connexion jusqu'au message d'accueil (et STARTTLS), sans s'identifier.
async fn open(server: &ServerConfig) -> Result<async_imap::Client<Stream>, ProviderError> {
    let tcp = tcp(server).await?;

    let mut client = match server.security {
        Security::Tls => async_imap::Client::new(tls_wrap(tcp, server).await?),
        Security::None => async_imap::Client::new(Box::new(tcp) as Stream),
        Security::Starttls => {
            let mut plain = async_imap::Client::new(tcp);
            read_greeting(&mut plain).await?;
            plain
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| {
                    ProviderError::Network(tr!("STARTTLS refusé ({e})", "STARTTLS was refused ({e})"))
                })?;
            let stream = tls_wrap(plain.into_inner(), server).await?;
            // Pas de nouveau message d'accueil après STARTTLS.
            return Ok(async_imap::Client::new(stream));
        }
    };
    read_greeting(&mut client).await?;
    Ok(client)
}

/// Une adresse de cet ordinateur : le mot de passe peut y circuler en clair, et un certificat auto-signé (Proton Bridge) y être retenu.
fn is_local(peer: std::net::IpAddr) -> bool {
    peer.is_loopback() || peer.to_canonical().is_loopback()
}

/// Un serveur IMAP répond-il là, avec un certificat valide ? Pour deviner une configuration.
pub async fn probe(server: &ServerConfig) -> bool {
    tokio::time::timeout(Duration::from_secs(8), open(server))
        .await
        .is_ok_and(|r| r.is_ok())
}

async fn read_greeting<T: ImapIo>(client: &mut async_imap::Client<T>) -> Result<(), ProviderError> {
    match client.read_response().await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(ProviderError::Network(tr!(
            "connexion fermée par le serveur",
            "connection closed by the server"
        ))),
        Err(e) => Err(ProviderError::Network(e.to_string())),
    }
}

/// Mécanisme XOAUTH2. En cas de refus, le serveur détaille l'erreur dans un second défi et attend une réponse vide avant de conclure.
struct Xoauth2(Option<String>);

impl async_imap::Authenticator for Xoauth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        self.0.take().unwrap_or_default()
    }
}

async fn identify(
    client: async_imap::Client<Stream>,
    server: &ServerConfig,
    login: &Login,
    secret: &str,
) -> Result<Session, ProviderError> {
    let identified = if login.is_oauth() {
        let response = format!("user={}\x01auth=Bearer {secret}\x01\x01", server.username);
        client.authenticate("XOAUTH2", Xoauth2(Some(response))).await
    } else {
        client.login(&server.username, secret).await
    };
    identified.map_err(|(e, _)| match e {
        async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_) => ProviderError::Auth,
        other => ProviderError::Network(other.to_string()),
    })
}

pub fn command_error(e: async_imap::error::Error) -> ProviderError {
    use async_imap::error::Error;
    match e {
        // Message de rustls peu parlant (« peer closed connection without sending TLS close_notify »).
        Error::Io(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => ProviderError::Network(tr!(
            "connexion coupée par le serveur",
            "connection dropped by the server"
        )),
        Error::Io(e) => ProviderError::Network(e.to_string()),
        Error::ConnectionLost => ProviderError::Network(tr!("connexion perdue", "connection lost")),
        other => ProviderError::Other(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_a_connection_closed_by_the_server() {
        let eof = std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "peer closed connection without sending TLS close_notify",
        );
        assert!(matches!(
            command_error(async_imap::error::Error::Io(eof)),
            ProviderError::Network(m) if m == "connexion coupée par le serveur"
        ));
    }

    #[test]
    fn plaintext_only_to_this_machine() {
        assert!(is_local("127.0.0.1".parse().unwrap()));
        assert!(is_local("::1".parse().unwrap()));
        assert!(!is_local("192.168.1.20".parse().unwrap()));
        assert!(!is_local("93.184.216.34".parse().unwrap()));
        assert!(!is_local("2001:db8::1".parse().unwrap()));
    }

    /// Un jeton révoqué avant son échéance est refusé en deux temps ; le suivant est essayé aussitôt.
    #[tokio::test]
    async fn a_refused_access_token_is_replaced_once() {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = ServerConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            security: Security::None,
            username: "moi@outlook.fr".into(),
            certificate: None,
        };
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"* OK ready\r\n").await.unwrap();
                let command = lines.next_line().await.unwrap().unwrap();
                let tag = command.strip_suffix(" AUTHENTICATE XOAUTH2").unwrap();
                write.write_all(b"+ \r\n").await.unwrap();
                let response = lines.next_line().await.unwrap().unwrap();
                let response = String::from_utf8(STANDARD.decode(response).unwrap()).unwrap();
                let accepted = response.contains("Bearer a2");
                log.lock().unwrap().push(response);
                if !accepted {
                    write.write_all(b"+ eyJzdGF0dXMiOiI0MDEifQ==\r\n").await.unwrap();
                    assert_eq!(lines.next_line().await.unwrap().unwrap(), "");
                    write
                        .write_all(format!("{tag} NO AUTHENTICATE failed.\r\n").as_bytes())
                        .await
                        .unwrap();
                    continue;
                }
                write
                    .write_all(format!("{tag} OK done\r\n").as_bytes())
                    .await
                    .unwrap();
            }
        });

        let (url, _) = crate::oauth::tests::token_server(vec![
            (
                200,
                serde_json::json!({ "access_token": "a1", "expires_in": 3600 }),
            ),
            (
                200,
                serde_json::json!({ "access_token": "a2", "expires_in": 3600 }),
            ),
        ])
        .await;
        let login = Login::from(Arc::new(crate::oauth::tests::tokens(url).0));
        connect(&server, &login).await.unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            [
                "user=moi@outlook.fr\x01auth=Bearer a1\x01\x01",
                "user=moi@outlook.fr\x01auth=Bearer a2\x01\x01"
            ]
        );
    }
}
