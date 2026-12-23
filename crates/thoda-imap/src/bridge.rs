//! Proton Mail Bridge sur cet ordinateur : ses ports et leur chiffrement, reconnus aux messages d'accueil de ses serveurs. Rien n'est envoyé avant l'accueil, aucun identifiant surtout.

use std::sync::Arc;
use std::time::Duration;

use futures::future::join_all;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};

use crate::config::{ImapAccountConfig, Security, ServerConfig};

const HOST: &str = "127.0.0.1";
/// Ports par défaut de Bridge et les suivants, qu'il prend quand un autre programme occupe les siens.
const IMAP_PORTS: std::ops::RangeInclusive<u16> = 1143..=1152;
const SMTP_PORTS: std::ops::RangeInclusive<u16> = 1025..=1034;
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Accueil du serveur SMTP de Bridge (go-smtp, domaine 127.0.0.1) : distingue Bridge d'un autre serveur local, comme un outil de développement sur le port 1025.
const SMTP_GREETING: &str = "220 127.0.0.1 ESMTP Service Ready";

/// Réglages de Bridge : ses ports réels s'il répond, sinon ses ports par défaut, à vérifier.
pub async fn locate(email: &str) -> ImapAccountConfig {
    locate_on(IMAP_PORTS, SMTP_PORTS, email).await
}

async fn locate_on(
    imap_ports: impl IntoIterator<Item = u16>,
    smtp_ports: impl IntoIterator<Item = u16>,
    email: &str,
) -> ImapAccountConfig {
    let (imap, smtp) = futures::join!(first(imap_ports, is_imap), first(smtp_ports, is_smtp));
    let server = |(port, security): (u16, Security)| ServerConfig {
        host: HOST.into(),
        port,
        security,
        username: email.trim().to_owned(),
        certificate: None,
    };
    ImapAccountConfig {
        imap: server(imap.unwrap_or((1143, Security::Starttls))),
        smtp: Some(server(smtp.unwrap_or((1025, Security::Starttls)))),
        oauth: None,
    }
}

/// Le premier port, dans l'ordre, où Bridge répond. Tous sont essayés en même temps.
async fn first(ports: impl IntoIterator<Item = u16>, recognize: fn(&str) -> bool) -> Option<(u16, Security)> {
    let found = join_all(ports.into_iter().map(|port| async move {
        // En clair, Bridge est en mode STARTTLS ; il ne parle qu'après le chiffrement en mode SSL.
        let (plain, tls) = futures::join!(plain_greeting(port), tls_greeting(port));
        if plain.as_deref().is_some_and(recognize) {
            Some((port, Security::Starttls))
        } else if tls.as_deref().is_some_and(recognize) {
            Some((port, Security::Tls))
        } else {
            None
        }
    }))
    .await;
    found.into_iter().flatten().next()
}

fn is_imap(greeting: &str) -> bool {
    greeting.starts_with("* OK") && greeting.contains("Proton Mail Bridge")
}

fn is_smtp(greeting: &str) -> bool {
    greeting.trim_end() == SMTP_GREETING
}

async fn plain_greeting(port: u16) -> Option<String> {
    tokio::time::timeout(PROBE_TIMEOUT, async {
        let tcp = TcpStream::connect((HOST, port)).await.ok()?;
        first_line(tcp).await
    })
    .await
    .ok()
    .flatten()
}

async fn tls_greeting(port: u16) -> Option<String> {
    tokio::time::timeout(PROBE_TIMEOUT, async {
        let tcp = TcpStream::connect((HOST, port)).await.ok()?;
        let tls = TlsConnector::from(probe_config())
            .connect(ServerName::try_from(HOST).ok()?, tcp)
            .await
            .ok()?;
        first_line(tls).await
    })
    .await
    .ok()
    .flatten()
}

async fn first_line(stream: impl AsyncRead + Unpin) -> Option<String> {
    let mut line = String::new();
    let read = BufReader::new(stream.take(1024))
        .read_line(&mut line)
        .await
        .ok()?;
    (read > 0).then_some(line)
}

/// Pour lire l'accueil seulement : le certificat n'est pas vérifié ici, il l'est à la connexion qui suit, où il doit être reconnu ou retenu par l'utilisateur.
fn probe_config() -> Arc<ClientConfig> {
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("versions TLS par défaut")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(GreetingOnly(provider)))
        .with_no_client_auth();
    Arc::new(config)
}

#[derive(Debug)]
struct GreetingOnly(Arc<CryptoProvider>);

impl ServerCertVerifier for GreetingOnly {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, tokio_rustls::rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    use super::*;

    /// Un serveur local qui envoie son accueil, en clair ou après TLS, puis se tait.
    async fn greeter(greeting: &'static str, tls: bool) -> u16 {
        let listener = TcpListener::bind((HOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = crate::smtp::tests::tls_acceptor();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    if tls {
                        if let Ok(mut stream) = acceptor.accept(socket).await {
                            let _ = stream.write_all(greeting.as_bytes()).await;
                            tokio::time::sleep(Duration::from_secs(5)).await;
                        }
                    } else {
                        let _ = socket.write_all(greeting.as_bytes()).await;
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                });
            }
        });
        port
    }

    /// Un port occupé par un programme muet (Synology Drive sur 1025) : ignoré.
    async fn silent() -> u16 {
        let listener = TcpListener::bind((HOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        port
    }

    #[tokio::test]
    async fn finds_the_ports_and_encryption_bridge_actually_uses() {
        let busy = silent().await;
        let other_smtp = greeter("220 localhost Mailpit ESMTP Service ready\r\n", false).await;
        let imap = greeter(
            "* OK [CAPABILITY AUTH=PLAIN IMAP4rev1 STARTTLS] Proton Mail Bridge 03.27.02 - gluon session ID 6\r\n",
            false,
        )
        .await;
        let smtp = greeter("220 127.0.0.1 ESMTP Service Ready\r\n", true).await;

        let config = locate_on([imap], [busy, other_smtp, smtp], " moi@pm.me ").await;
        assert_eq!(
            (
                config.imap.port,
                config.imap.security,
                config.imap.username.as_str()
            ),
            (imap, Security::Starttls, "moi@pm.me")
        );
        let smtp_found = config.smtp.unwrap();
        assert_eq!((smtp_found.port, smtp_found.security), (smtp, Security::Tls));
    }

    #[tokio::test]
    async fn falls_back_to_the_default_ports() {
        let busy = silent().await;
        let config = locate_on([busy], [busy], "moi@pm.me").await;
        assert_eq!(
            (config.imap.port, config.imap.security),
            (1143, Security::Starttls)
        );
        assert_eq!(config.smtp.map(|s| s.port), Some(1025));
    }
}
