//! Envoi par SMTP : le message en MIME (`multipart/alternative`, texte et HTML, avec ses images collées en `multipart/related`), puis sa remise au serveur d'envoi.

use std::time::{Duration, UNIX_EPOCH};

use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};

use lettre::Message;
use lettre::message::header::{ContentType, HeaderName, HeaderValue};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, AsyncTokioStream};
use lettre::transport::smtp::extension::ClientId;
use thoda_core::{Address, OutgoingMessage, ProviderError, tr};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::net::TcpStream;

use crate::config::{Security, ServerConfig};
use crate::connect;
use crate::login::Login;

const SMTP_TIMEOUT: Duration = Duration::from_secs(60);
/// Fermeture de politesse : un serveur qui n'y répond pas ne doit retenir ni l'envoi ni la vérification, déjà réussis.
const QUIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Le message prêt à partir. Les destinataires en copie cachée sont dans l'enveloppe, pas dans les en-têtes.
pub fn build(message: &OutgoingMessage) -> Result<Message, ProviderError> {
    mime(message, false)
}

/// La copie rangée dans Envoyés : le même message, avec ses destinataires en copie cachée, que seul l'expéditeur voit.
pub fn archive(message: &OutgoingMessage) -> Result<Vec<u8>, ProviderError> {
    Ok(mime(message, true)?.formatted())
}

/// Un brouillon, rangé comme la copie d'un envoi. Il peut n'avoir encore aucun destinataire : lettre en exige un pour l'enveloppe, qui n'est jamais écrite dans le message.
pub fn draft(message: &OutgoingMessage) -> Result<Vec<u8>, ProviderError> {
    if !message.to.is_empty() || !message.cc.is_empty() || !message.bcc.is_empty() {
        return archive(message);
    }
    let with_envelope = OutgoingMessage {
        bcc: vec![message.from.clone()],
        ..message.clone()
    };
    let formatted = String::from_utf8(mime(&with_envelope, false)?.formatted())
        .map_err(|e| ProviderError::Other(tr!("brouillon illisible : {e}", "unreadable draft: {e}")))?;
    Ok(formatted.into_bytes())
}

fn mime(message: &OutgoingMessage, keep_bcc: bool) -> Result<Message, ProviderError> {
    let invalid = |e: &dyn std::fmt::Display| {
        ProviderError::Other(tr!("adresse invalide : {e}", "invalid address: {e}"))
    };
    let mailbox = |a: &Address| -> Result<Mailbox, ProviderError> {
        let email = a
            .email
            .parse()
            .map_err(|e| invalid(&format!("{} ({e})", a.email)))?;
        Ok(Mailbox::new(
            a.name.clone().filter(|n| !n.trim().is_empty()),
            email,
        ))
    };
    let mut builder = Message::builder()
        .from(mailbox(&message.from)?)
        .subject(&message.subject)
        .date(UNIX_EPOCH + Duration::from_secs(message.date.max(0) as u64))
        .message_id(Some(format!("<{}>", message.message_id)));
    for a in &message.to {
        builder = builder.to(mailbox(a)?);
    }
    for a in &message.cc {
        builder = builder.cc(mailbox(a)?);
    }
    for a in &message.bcc {
        builder = builder.bcc(mailbox(a)?);
    }
    if let Some(parent) = &message.in_reply_to {
        builder = builder.in_reply_to(format!("<{parent}>"));
    }
    if !message.references.is_empty() {
        let refs = message
            .references
            .iter()
            .map(|r| format!("<{r}>"))
            .collect::<Vec<_>>()
            .join(" ");
        builder = builder.references(refs);
    }
    builder = builder.raw_header(HeaderValue::new(
        HeaderName::new_from_ascii_str("User-Agent"),
        "Thoda Mail".into(),
    ));
    let body = MultiPart::alternative()
        .singlepart(
            SinglePart::builder()
                .header(ContentType::TEXT_PLAIN)
                .body(message.text.clone()),
        )
        .singlepart(
            SinglePart::builder()
                .header(ContentType::TEXT_HTML)
                .body(message.html.clone()),
        );
    let content_type = |a: &thoda_core::OutgoingAttachment| {
        ContentType::parse(&a.mime)
            .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("type MIME valide"))
    };
    // Une image collée dans le texte (`cid:` + son nom dans le HTML) l'accompagne, à sa place ; le reste est joint. Les références sont lues comme à la réception : entités et encodage `%` décodés.
    let mut shown = std::collections::HashSet::new();
    crate::parse::replace_cid_references(&message.html, &mut |cid| {
        shown.insert(cid.to_owned());
        None
    });
    let (pasted, attached): (Vec<_>, Vec<_>) = message
        .attachments
        .iter()
        .partition(|a| shown.contains(&a.filename));
    let body = if pasted.is_empty() {
        body
    } else {
        let mut related = MultiPart::related().multipart(body);
        for a in pasted {
            related = related.singlepart(
                Attachment::new_inline_with_name(a.filename.clone(), a.filename.clone())
                    .body(a.data.clone(), content_type(a)),
            );
        }
        related
    };
    let body = if attached.is_empty() {
        body
    } else {
        let mut mixed = MultiPart::mixed().multipart(body);
        for a in attached {
            mixed =
                mixed.singlepart(Attachment::new(a.filename.clone()).body(a.data.clone(), content_type(a)));
        }
        mixed
    };
    if keep_bcc {
        builder = builder.keep_bcc();
    }
    builder
        .multipart(body)
        .map_err(|e| ProviderError::Other(tr!("message incomplet : {e}", "incomplete message: {e}")))
}

/// Remet le message au serveur d'envoi.
pub async fn send(server: &ServerConfig, login: &Login, message: &Message) -> Result<(), ProviderError> {
    let mut conn = session(server, login).await?;
    conn.send(message.envelope(), &message.formatted())
        .await
        .map_err(|e| smtp_error(server, &e))?;
    quit(conn).await;
    Ok(())
}

/// Se connecte et s'identifie sans rien envoyer : pour vérifier les réglages d'un compte.
pub async fn check(server: &ServerConfig, login: &Login) -> Result<(), ProviderError> {
    quit(session(server, login).await?).await;
    Ok(())
}

async fn quit(mut conn: AsyncSmtpConnection) {
    let _ = tokio::time::timeout(QUIT_TIMEOUT, conn.quit()).await;
}

/// Session identifiée. La connexion et son chiffrement passent par [`connect`], comme pour l'IMAP : mêmes certificats, même refus du clair hors de cet ordinateur.
async fn session(server: &ServerConfig, login: &Login) -> Result<AsyncSmtpConnection, ProviderError> {
    let secret = login.secret().await?;
    match attempt(server, login, &secret).await {
        Err(ProviderError::Auth) => match login.renewed(&secret).await? {
            Some(fresh) => attempt(server, login, &fresh).await,
            None => Err(ProviderError::Auth),
        },
        other => other,
    }
}

async fn attempt(
    server: &ServerConfig,
    login: &Login,
    secret: &str,
) -> Result<AsyncSmtpConnection, ProviderError> {
    let opened = async {
        let tcp = connect::tcp(server).await?;
        let peer = tcp
            .peer_addr()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let stream: Box<dyn AsyncTokioStream> = match server.security {
            Security::None => Box::new(SmtpStream::new(tcp, peer)),
            Security::Tls => Box::new(SmtpStream::new(connect::tls(tcp, server).await?, peer)),
            Security::Starttls => {
                let (tcp, greeting) = starttls(tcp, server).await?;
                // Après STARTTLS, lettre attend un accueil : celui du serveur, déjà lu, lui est rejoué.
                Box::new(SmtpStream::new(connect::tls(tcp, server).await?, peer).replaying(greeting))
            }
        };
        let mut conn = AsyncSmtpConnection::connect_with_transport(stream, &ClientId::default())
            .await
            .map_err(|e| smtp_error(server, &e))?;
        let mechanisms: &[Mechanism] = if login.is_oauth() {
            &[Mechanism::Xoauth2]
        } else {
            &[Mechanism::Plain, Mechanism::Login]
        };
        conn.auth(
            mechanisms,
            &Credentials::new(server.username.clone(), secret.to_owned()),
        )
        .await
        .map_err(|e| match smtp_error(server, &e) {
            // Un jeton refusé revient comme un défi que lettre ne sait pas lire, au lieu d'un code d'erreur.
            _ if login.is_oauth() && e.is_client() => ProviderError::Auth,
            other => other,
        })?;
        Ok(conn)
    };
    tokio::time::timeout(SMTP_TIMEOUT, opened)
        .await
        .map_err(|_| ProviderError::Network(tr!("{} ne répond plus", "{} isn’t responding", server.host)))?
}

/// Accueil, EHLO puis STARTTLS, en clair. Renvoie la connexion prête à chiffrer et l'accueil du serveur.
async fn starttls(tcp: TcpStream, server: &ServerConfig) -> Result<(TcpStream, Vec<u8>), ProviderError> {
    let not_smtp = || {
        ProviderError::Network(tr!(
            "{}:{} ne répond pas comme un serveur d'envoi, vérifie le port",
            "{}:{} doesn’t answer like a sending server, check the port",
            server.host,
            server.port
        ))
    };
    let mut reader = BufReader::new(tcp);
    let (code, greeting) = reply(&mut reader).await.ok_or_else(not_smtp)?;
    if code != "220" {
        return Err(not_smtp());
    }
    reader
        .get_mut()
        .write_all(b"EHLO localhost\r\n")
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))?;
    let (code, capabilities) = reply(&mut reader).await.ok_or_else(not_smtp)?;
    if code != "250" {
        return Err(not_smtp());
    }
    if !String::from_utf8_lossy(&capabilities).lines().any(|l| {
        l.get(4..)
            .is_some_and(|c| c.trim().eq_ignore_ascii_case("STARTTLS"))
    }) {
        return Err(ProviderError::Network(tr!(
            "{}:{} ne propose pas STARTTLS, choisis TLS",
            "{}:{} doesn’t offer STARTTLS, choose TLS",
            server.host,
            server.port
        )));
    }
    reader
        .get_mut()
        .write_all(b"STARTTLS\r\n")
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))?;
    let (code, text) = reply(&mut reader).await.ok_or_else(not_smtp)?;
    if code != "220" {
        return Err(ProviderError::Network(tr!(
            "STARTTLS refusé ({})",
            "STARTTLS was refused ({})",
            String::from_utf8_lossy(&text).trim()
        )));
    }
    // Rien ne doit arriver avant le chiffrement : ce serait injecté dans la session chiffrée.
    if !reader.buffer().is_empty() {
        return Err(not_smtp());
    }
    Ok((reader.into_inner(), greeting))
}

/// Une réponse SMTP entière (lignes `250-…` jusqu'à `250 …`) : son code et ses lignes. `None` si ce n'est pas du SMTP.
async fn reply(reader: &mut BufReader<TcpStream>) -> Option<(String, Vec<u8>)> {
    let mut all = Vec::new();
    loop {
        let mut line = Vec::new();
        let read = reader.read_until(b'\n', &mut line).await.ok()?;
        if read == 0 || line.len() < 4 || all.len() > 64 * 1024 {
            return None;
        }
        all.extend_from_slice(&line);
        let code = std::str::from_utf8(&line[..3]).ok()?;
        if !code.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        match line[3] {
            b'-' => continue,
            b' ' | b'\r' | b'\n' => return Some((code.to_owned(), all)),
            _ => return None,
        }
    }
}

/// Connexion confiée à lettre, qui ne limite pas l'attente d'une réponse : une lecture ou une écriture sans progrès pendant [`SMTP_TIMEOUT`] échoue. Garde aussi l'accueil déjà lu, à rejouer après STARTTLS.
#[derive(Debug)]
struct SmtpStream<S> {
    inner: S,
    peer: SocketAddr,
    replay: Vec<u8>,
    /// Échéance de l'opération en attente, remise à zéro à chaque progrès.
    stalled: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<S> SmtpStream<S> {
    fn new(inner: S, peer: SocketAddr) -> Self {
        Self {
            inner,
            peer,
            replay: Vec::new(),
            stalled: None,
        }
    }

    /// Le résultat de l'opération, ou une erreur `TimedOut` si elle attend depuis trop longtemps.
    fn within_deadline<T>(
        &mut self,
        cx: &mut Context<'_>,
        polled: Poll<std::io::Result<T>>,
    ) -> Poll<std::io::Result<T>> {
        if polled.is_ready() {
            self.stalled = None;
            return polled;
        }
        let deadline = self
            .stalled
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(SMTP_TIMEOUT)));
        if deadline.as_mut().poll(cx).is_ready() {
            self.stalled = None;
            return Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()));
        }
        Poll::Pending
    }

    fn replaying(mut self, bytes: Vec<u8>) -> Self {
        self.replay = bytes;
        self
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for SmtpStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if !self.replay.is_empty() {
            let n = self.replay.len().min(buf.remaining());
            buf.put_slice(&self.replay[..n]);
            self.replay.drain(..n);
            return Poll::Ready(Ok(()));
        }
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        self.within_deadline(cx, polled)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for SmtpStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.within_deadline(cx, polled)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let polled = Pin::new(&mut self.inner).poll_flush(cx);
        self.within_deadline(cx, polled)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl<S: AsyncRead + AsyncWrite + Send + Sync + Unpin + std::fmt::Debug> AsyncTokioStream for SmtpStream<S> {
    fn peer_addr(&self) -> std::io::Result<SocketAddr> {
        Ok(self.peer)
    }
}

fn smtp_error(server: &ServerConfig, e: &lettre::transport::smtp::Error) -> ProviderError {
    let (host, port) = (&server.host, server.port);
    let code = e.status().map(|c| c.to_string());
    if matches!(code.as_deref(), Some("535" | "534" | "530")) {
        return ProviderError::Auth;
    }
    if e.is_permanent() {
        return ProviderError::Other(tr!(
            "le serveur d'envoi a refusé le message ({e})",
            "the sending server rejected the message ({e})"
        ));
    }
    let stalled = std::error::Error::source(e)
        .and_then(|source| source.downcast_ref::<std::io::Error>())
        .is_some_and(|io| io.kind() == std::io::ErrorKind::TimedOut);
    if e.is_timeout() || stalled {
        return ProviderError::Network(tr!("{host} ne répond plus", "{host} isn’t responding"));
    }
    // Réponse illisible ou connexion coupée d'emblée : un autre programme occupe souvent ce port (Proton Bridge en prend alors un autre).
    if e.is_response() {
        return ProviderError::Network(tr!(
            "{host}:{port} ne répond pas comme un serveur d'envoi, vérifie le port",
            "{host}:{port} doesn’t answer like a sending server, check the port"
        ));
    }
    ProviderError::Network(tr!("envoi impossible ({e})", "couldn’t send ({e})"))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    use super::*;

    pub(crate) fn outgoing() -> OutgoingMessage {
        OutgoingMessage {
            message_id: "abc@exemple.fr".into(),
            date: 1_765_000_000,
            from: Address::new("Thomas Dupré", "thomas@exemple.fr"),
            to: vec![Address::new("Julien", "julien@exemple.fr")],
            cc: vec![Address::new("", "marie@exemple.fr")],
            bcc: vec![Address::new("", "cache@exemple.fr")],
            subject: "Re: Mise en prod jeudi".into(),
            in_reply_to: Some("b@exemple.fr".into()),
            references: vec!["a@exemple.fr".into(), "b@exemple.fr".into()],
            text: "**Oui**, à 10 h.\n".into(),
            html: "<div dir=\"auto\"><p><strong>Oui</strong>, à 10 h.</p></div>".into(),
            attachments: vec![],
        }
    }

    /// Un brouillon garde tout, copie cachée comprise, et peut n'avoir encore aucun destinataire.
    #[test]
    fn a_draft_keeps_everything_even_without_recipients() {
        let raw = String::from_utf8(draft(&outgoing()).unwrap()).unwrap();
        assert!(raw.contains("Bcc: cache@exemple.fr"), "{raw}");
        assert!(raw.contains("Message-ID: <abc@exemple.fr>"), "{raw}");
        let empty = OutgoingMessage {
            to: vec![],
            cc: vec![],
            bcc: vec![],
            ..outgoing()
        };
        let raw = String::from_utf8(draft(&empty).unwrap()).unwrap();
        assert!(raw.contains("Subject: Re: Mise en prod jeudi"), "{raw}");
        assert!(!raw.contains("\nTo:") && !raw.contains("Bcc:"), "{raw}");
    }

    /// Un brouillon relu donne ce qui a été écrit : expéditeur, destinataires (copie cachée comprise), objet, réponse, texte et pièces jointes.
    #[test]
    fn a_draft_reads_back_as_written() {
        let mut message = outgoing();
        message.attachments = vec![thoda_core::OutgoingAttachment {
            filename: "Devis été.pdf".into(),
            mime: "application/pdf".into(),
            data: b"%PDF-1.4\n".to_vec(),
        }];
        let read = crate::parse::draft_of(&draft(&message).unwrap()).unwrap();
        assert_eq!(read.message_id, "abc@exemple.fr");
        assert_eq!(read.from, message.from);
        assert_eq!(
            (read.to, read.cc, read.bcc),
            (message.to, message.cc, message.bcc)
        );
        assert_eq!(read.subject, message.subject);
        assert_eq!(read.in_reply_to.as_deref(), Some("b@exemple.fr"));
        assert_eq!(read.text.trim_end(), "**Oui**, à 10 h.");
        assert_eq!(read.attachments.len(), 1);
        assert_eq!(read.attachments[0].filename, "Devis été.pdf");
        assert_eq!(read.attachments[0].mime, "application/pdf");
        assert_eq!(read.attachments[0].data, b"%PDF-1.4\n");
    }

    /// Un brouillon d'un autre client sans partie texte : son HTML est ramené au texte.
    #[test]
    fn an_html_only_draft_reads_back_as_text() {
        let raw = "From: moi@exemple.fr\r\nSubject: Projet\r\nMessage-ID: <x@exemple.fr>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Bonjour <b>Julien</b></p><p>À demain</p>\r\n";
        let read = crate::parse::draft_of(raw.as_bytes()).unwrap();
        assert!(read.text.contains("Bonjour Julien"), "{}", read.text);
        assert!(read.text.contains("À demain"), "{}", read.text);
        assert!(read.to.is_empty() && read.attachments.is_empty());
        assert!(crate::parse::draft_of(b"").is_none());
    }

    /// Un webmail qui range une partie texte vide à côté du HTML : le texte vient du HTML.
    #[test]
    fn a_draft_with_an_empty_text_part_reads_its_html() {
        let raw = "From: moi@exemple.fr\r\nSubject: Projet\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n \r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Bonjour Julien</p>\r\n--b--\r\n";
        let read = crate::parse::draft_of(raw.as_bytes()).unwrap();
        assert_eq!(read.text.trim(), "Bonjour Julien");
    }

    fn formatted(message: &Message) -> String {
        String::from_utf8(message.formatted()).unwrap()
    }

    #[test]
    fn the_reply_carries_its_thread_headers() {
        let raw = formatted(&build(&outgoing()).unwrap());
        assert!(raw.contains("Message-ID: <abc@exemple.fr>"), "{raw}");
        assert!(raw.contains("In-Reply-To: <b@exemple.fr>"), "{raw}");
        assert!(raw.contains("References: <a@exemple.fr> <b@exemple.fr>"), "{raw}");
        assert!(raw.contains("To: Julien <julien@exemple.fr>"), "{raw}");
        assert!(raw.contains("Cc: marie@exemple.fr"), "{raw}");
        assert!(raw.contains("multipart/alternative"), "{raw}");
    }

    #[test]
    fn the_copy_kept_in_sent_remembers_blind_copies() {
        let archived = String::from_utf8(archive(&outgoing()).unwrap()).unwrap();
        assert!(archived.contains("Bcc: cache@exemple.fr"), "{archived}");
        assert!(archived.contains("Message-ID: <abc@exemple.fr>"));
    }

    #[test]
    fn blind_copies_stay_out_of_the_headers() {
        let message = build(&outgoing()).unwrap();
        assert!(!formatted(&message).contains("cache@exemple.fr"));
        let recipients: Vec<String> = message.envelope().to().iter().map(ToString::to_string).collect();
        assert_eq!(
            recipients,
            ["julien@exemple.fr", "marie@exemple.fr", "cache@exemple.fr"]
        );
    }

    #[test]
    fn the_message_reads_back_as_sent() {
        let raw = build(&outgoing()).unwrap().formatted();
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        assert_eq!(parsed.subject(), Some("Re: Mise en prod jeudi"));
        assert_eq!(
            parsed.from().unwrap().first().unwrap().name(),
            Some("Thomas Dupré")
        );
        assert_eq!(parsed.body_text(0).unwrap().trim_end(), "**Oui**, à 10 h.");
        assert!(parsed.body_html(0).unwrap().contains("<strong>Oui</strong>"));
        assert_eq!(parsed.date().unwrap().to_timestamp(), 1_765_000_000);
    }

    #[test]
    fn attachments_follow_the_text() {
        let mut message = outgoing();
        message.attachments = vec![thoda_core::OutgoingAttachment {
            filename: "Devis été.pdf".into(),
            mime: "application/pdf".into(),
            data: b"%PDF-1.4\n".to_vec(),
        }];
        let raw = build(&message).unwrap().formatted();
        assert!(String::from_utf8_lossy(&raw).contains("multipart/mixed"));
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        assert_eq!(parsed.body_text(0).unwrap().trim_end(), "**Oui**, à 10 h.");
        let part = parsed.attachments().next().unwrap();
        assert_eq!(part.attachment_name(), Some("Devis été.pdf"));
        assert!(part.is_content_type("application", "pdf"));
        assert_eq!(part.decoded().as_ref(), b"%PDF-1.4\n");
    }

    #[test]
    fn a_pasted_image_named_with_html_characters_still_goes_inline() {
        let mut message = outgoing();
        message.html = "<p><img src=\"cid:a&amp;b.png\" alt=\"capture\"></p>".into();
        message.attachments = vec![thoda_core::OutgoingAttachment {
            filename: "a&b.png".into(),
            mime: "image/png".into(),
            data: b"\x89PNG".to_vec(),
        }];
        let raw = draft(&message).unwrap();
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        let image = parsed.attachments().next().unwrap();
        assert_eq!(image.content_id(), Some("a&b.png"));
    }

    #[test]
    fn a_pasted_image_with_a_percent_encoded_name_still_goes_inline() {
        let mut message = outgoing();
        message.html = "<p><img src=\"cid:image%201.png\" alt=\"capture\"></p>".into();
        message.attachments = vec![thoda_core::OutgoingAttachment {
            filename: "image 1.png".into(),
            mime: "image/png".into(),
            data: b"\x89PNG".to_vec(),
        }];
        let raw = draft(&message).unwrap();
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        let image = parsed.attachments().next().unwrap();
        assert_eq!(image.content_id(), Some("image 1.png"));
    }

    #[test]
    fn a_pasted_image_goes_inline_next_to_the_html() {
        let mut message = outgoing();
        message.html =
            "<div dir=\"auto\"><p>Avant</p><p><img src=\"cid:image-1a2b.png\" alt=\"capture\" /></p></div>"
                .into();
        message.attachments = vec![
            thoda_core::OutgoingAttachment {
                filename: "image-1a2b.png".into(),
                mime: "image/png".into(),
                data: b"\x89PNG".to_vec(),
            },
            thoda_core::OutgoingAttachment {
                filename: "devis.pdf".into(),
                mime: "application/pdf".into(),
                data: b"%PDF-1.4\n".to_vec(),
            },
        ];
        let raw = draft(&message).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("multipart/related"), "{text}");
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        let image = parsed
            .attachments()
            .find(|p| p.is_content_type("image", "png"))
            .unwrap();
        assert_eq!(image.content_id(), Some("image-1a2b.png"));
        assert_eq!(image.decoded().as_ref(), b"\x89PNG");
        let (_, _, listed) = crate::body_of(&raw);
        let shown: Vec<_> = listed.iter().map(|a| (a.filename.as_str(), a.inline)).collect();
        assert_eq!(shown, [("image-1a2b.png", true), ("devis.pdf", false)]);

        let resumed = crate::draft_of(&raw).unwrap();
        let names: Vec<_> = resumed.attachments.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(
            names,
            ["image-1a2b.png", "devis.pdf"],
            "le nom garde le lien avec le texte"
        );
    }

    #[test]
    fn an_invalid_address_is_refused() {
        let mut message = outgoing();
        message.to = vec![Address::new("", "julien")];
        assert!(matches!(build(&message), Err(ProviderError::Other(e)) if e.contains("julien")));
    }

    /// Serveur SMTP minimal : accepte tout et garde l'enveloppe et le message reçus.
    pub(crate) async fn fake_smtp(auth_reply: &'static str) -> (ServerConfig, Arc<Mutex<Vec<String>>>) {
        fake_smtp_with(auth_reply, Security::None).await
    }

    /// Le même, chiffré avec un certificat auto-signé pour 127.0.0.1, comme celui de Proton Bridge. Accepte plusieurs connexions.
    pub(crate) async fn fake_smtp_with(
        auth_reply: &'static str,
        security: Security,
    ) -> (ServerConfig, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let acceptor = tls_acceptor();
        let seen = log.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (acceptor, seen) = (acceptor.clone(), seen.clone());
                tokio::spawn(async move {
                    match security {
                        Security::None => serve(socket, true, seen, auth_reply).await,
                        Security::Tls => {
                            if let Ok(tls) = acceptor.accept(socket).await {
                                serve(tls, true, seen, auth_reply).await;
                            }
                        }
                        Security::Starttls => {
                            socket.write_all(b"220 test\r\n").await.unwrap();
                            let mut lines = BufReader::new(&mut socket);
                            let mut line = String::new();
                            lines.read_line(&mut line).await.unwrap();
                            assert!(line.starts_with("EHLO"), "{line}");
                            lines
                                .get_mut()
                                .write_all(b"250-test\r\n250 STARTTLS\r\n")
                                .await
                                .unwrap();
                            line.clear();
                            lines.read_line(&mut line).await.unwrap();
                            assert_eq!(line, "STARTTLS\r\n");
                            lines.get_mut().write_all(b"220 go\r\n").await.unwrap();
                            if let Ok(tls) = acceptor.accept(socket).await {
                                serve(tls, false, seen, auth_reply).await;
                            }
                        }
                    }
                });
            }
        });
        let server = ServerConfig {
            host: "127.0.0.1".into(),
            port,
            security,
            username: "thomas".into(),
            certificate: None,
        };
        (server, log)
    }

    /// Côté serveur, le certificat auto-signé pour 127.0.0.1 des tests.
    pub(crate) fn tls_acceptor() -> tokio_rustls::TlsAcceptor {
        use tokio_rustls::rustls::pki_types::pem::PemObject;
        use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

        let cert = CertificateDer::from_pem_slice(include_bytes!("../tests/local-cert.pem")).unwrap();
        let key = PrivateKeyDer::from_pem_slice(include_bytes!("../tests/local-key.pem")).unwrap();
        let config = tokio_rustls::rustls::ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
        tokio_rustls::TlsAcceptor::from(Arc::new(config))
    }

    async fn serve<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        socket: S,
        greet: bool,
        seen: Arc<Mutex<Vec<String>>>,
        auth_reply: &'static str,
    ) {
        let (read, mut write) = tokio::io::split(socket);
        let mut lines = BufReader::new(read).lines();
        if greet {
            write.write_all(b"220 test\r\n").await.unwrap();
        }
        let mut in_data = false;
        while let Ok(Some(line)) = lines.next_line().await {
            seen.lock().unwrap().push(line.clone());
            let reply: &[u8] = if in_data {
                if line != "." {
                    continue;
                }
                in_data = false;
                b"250 queued\r\n"
            } else if line.starts_with("EHLO") {
                b"250-test\r\n250 AUTH PLAIN LOGIN XOAUTH2\r\n"
            } else if line.starts_with("AUTH") {
                auth_reply.as_bytes()
            } else if line == "DATA" {
                in_data = true;
                b"354 go\r\n"
            } else if line == "QUIT" {
                b"221 bye\r\n"
            } else {
                b"250 ok\r\n"
            };
            if write.write_all(reply).await.is_err() {
                return;
            }
        }
    }

    /// Un certificat local que l'OS ne connaît pas : refusé avec son empreinte, puis accepté une fois retenu, et seulement lui.
    #[tokio::test]
    async fn a_local_self_signed_certificate_is_accepted_once_pinned() {
        for security in [Security::Tls, Security::Starttls] {
            let (mut server, log) = fake_smtp_with("235 ok\r\n", security).await;
            let Err(ProviderError::LocalCertificate(fingerprint)) = check(&server, &"secret".into()).await
            else {
                panic!("certificat inconnu attendu ({security:?})")
            };
            assert!(
                !log.lock().unwrap().iter().any(|l| l.starts_with("AUTH")),
                "mot de passe envoyé avant confiance"
            );

            server.certificate = Some("00".repeat(32));
            assert!(matches!(
                check(&server, &"secret".into()).await,
                Err(ProviderError::LocalCertificate(f)) if f == fingerprint
            ));

            server.certificate = Some(fingerprint);
            check(&server, &"secret".into()).await.unwrap();
            send(&server, &"secret".into(), &build(&outgoing()).unwrap())
                .await
                .unwrap();
            let log = log.lock().unwrap();
            assert!(log.iter().any(|l| l.starts_with("AUTH")), "{log:?}");
            assert!(log.iter().any(|l| l == "Message-ID: <abc@exemple.fr>"), "{log:?}");
        }
    }

    /// Un serveur qui ne répond pas à QUIT : la vérification, réussie, n'attend pas indéfiniment.
    #[tokio::test]
    async fn a_server_silent_after_login_does_not_hold_the_check() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"220 test\r\n").await.unwrap();
            while let Ok(Some(line)) = lines.next_line().await {
                let reply: &[u8] = if line.starts_with("EHLO") {
                    b"250-test\r\n250 AUTH PLAIN\r\n"
                } else if line.starts_with("AUTH") {
                    b"235 ok\r\n"
                } else {
                    continue;
                };
                write.write_all(reply).await.unwrap();
            }
        });
        let server = ServerConfig {
            host: "127.0.0.1".into(),
            port,
            security: Security::None,
            username: "thomas".into(),
            certificate: None,
        };
        let started = std::time::Instant::now();
        tokio::time::timeout(QUIT_TIMEOUT * 2, check(&server, &"secret".into()))
            .await
            .expect("vérification bloquée par QUIT")
            .unwrap();
        assert!(started.elapsed() < QUIT_TIMEOUT * 2);
    }

    /// Une réponse qui n'arrive jamais (après DATA, par exemple) : la lecture échoue au bout du délai au lieu d'attendre toujours.
    #[tokio::test(start_paused = true)]
    async fn a_stalled_read_times_out() {
        use tokio::io::AsyncReadExt;
        let (ours, _theirs) = tokio::io::duplex(64);
        let mut stream = SmtpStream::new(ours, "127.0.0.1:25".parse().unwrap());
        let mut buf = [0; 8];
        let error = stream.read(&mut buf).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    /// Un serveur qui annonce STARTTLS sans le proposer : l'erreur dit de choisir TLS.
    #[tokio::test]
    async fn starttls_needs_the_server_to_offer_it() {
        let (mut server, _) = fake_smtp("235 ok\r\n").await;
        server.security = Security::Starttls;
        let result = check(&server, &"secret".into()).await;
        assert!(
            matches!(&result, Err(ProviderError::Network(m)) if m.contains("TLS")),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn sends_to_every_recipient() {
        let (server, log) = fake_smtp("235 ok\r\n").await;
        send(&server, &"secret".into(), &build(&outgoing()).unwrap())
            .await
            .unwrap();
        let log = log.lock().unwrap();
        assert!(
            log.iter().any(|l| l == "MAIL FROM:<thomas@exemple.fr>"),
            "{log:?}"
        );
        for to in ["julien@exemple.fr", "marie@exemple.fr", "cache@exemple.fr"] {
            assert!(log.iter().any(|l| *l == format!("RCPT TO:<{to}>")), "{log:?}");
        }
        assert!(log.iter().any(|l| l == "Message-ID: <abc@exemple.fr>"), "{log:?}");
    }

    #[tokio::test]
    async fn checks_the_login_without_sending() {
        let (server, log) = fake_smtp("235 ok\r\n").await;
        check(&server, &"secret".into()).await.unwrap();
        let log = log.lock().unwrap();
        assert!(log.iter().any(|l| l.starts_with("AUTH")), "{log:?}");
        assert!(!log.iter().any(|l| l == "DATA"), "{log:?}");
    }

    /// Un autre programme sur le port (ici, qui ferme sans rien dire) : le message le dit, pas « incomplete response ».
    #[tokio::test]
    async fn a_port_held_by_something_else_is_named() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"hello").await.unwrap();
        });
        let server = ServerConfig {
            host: "127.0.0.1".into(),
            port,
            security: Security::None,
            username: "thomas".into(),
            certificate: None,
        };
        let result = check(&server, &"secret".into()).await;
        assert!(
            matches!(&result, Err(ProviderError::Network(m)) if m.contains(&format!("127.0.0.1:{port}")) && m.contains("port")),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn a_refused_password_is_an_auth_error() {
        let (server, _) = fake_smtp("535 bad credentials\r\n").await;
        let result = send(&server, &"faux".into(), &build(&outgoing()).unwrap()).await;
        assert!(matches!(result, Err(ProviderError::Auth)), "{result:?}");
    }

    /// Google refuse un jeton par un défi (334), pas par un code d'erreur : c'est bien l'identification qui échoue, après un essai avec un autre jeton.
    #[tokio::test]
    async fn a_refused_access_token_is_an_auth_error() {
        let (server, log) = fake_smtp("334 eyJzdGF0dXMiOiI0MDEifQ==\r\n").await;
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
        assert!(matches!(check(&server, &login).await, Err(ProviderError::Auth)));
        let attempts = log
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.starts_with("AUTH XOAUTH2 "))
            .count();
        assert_eq!(attempts, 2);
    }
}
