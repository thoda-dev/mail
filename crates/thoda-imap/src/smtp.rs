//! Envoi par SMTP : le message en MIME (`multipart/alternative`, texte et HTML, avec ses images collées en `multipart/related`), puis sa remise au serveur d'envoi.

use std::time::{Duration, UNIX_EPOCH};

use lettre::message::header::{ContentType, HeaderName, HeaderValue};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use thoda_core::{Address, OutgoingMessage, ProviderError, tr};

use crate::config::{Security, ServerConfig};

const SMTP_TIMEOUT: Duration = Duration::from_secs(60);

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
pub async fn send(server: &ServerConfig, password: &str, message: &Message) -> Result<(), ProviderError> {
    let tls = || {
        TlsParameters::new(server.host.clone())
            .map_err(|e| ProviderError::Other(tr!("configuration TLS : {e}", "TLS configuration: {e}")))
    };
    let builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&server.host)
        .port(server.port)
        .timeout(Some(SMTP_TIMEOUT))
        .credentials(Credentials::new(server.username.clone(), password.to_owned()));
    let transport = match server.security {
        Security::Tls => builder.tls(Tls::Wrapper(tls()?)),
        Security::Starttls => builder.tls(Tls::Required(tls()?)),
        Security::None => builder,
    }
    .build();
    transport
        .send(message.clone())
        .await
        .map(|_| ())
        .map_err(|e| smtp_error(&server.host, &e))
}

fn smtp_error(host: &str, e: &lettre::transport::smtp::Error) -> ProviderError {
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
    if e.is_timeout() {
        return ProviderError::Network(tr!("{host} ne répond plus", "{host} isn’t responding"));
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
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"220 test\r\n").await.unwrap();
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
                    b"250-test\r\n250 AUTH PLAIN LOGIN\r\n"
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
                write.write_all(reply).await.unwrap();
            }
        });
        let server = ServerConfig {
            host: "127.0.0.1".into(),
            port,
            security: Security::None,
            username: "thomas".into(),
        };
        (server, log)
    }

    #[tokio::test]
    async fn sends_to_every_recipient() {
        let (server, log) = fake_smtp("235 ok\r\n").await;
        send(&server, "secret", &build(&outgoing()).unwrap())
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
    async fn a_refused_password_is_an_auth_error() {
        let (server, _) = fake_smtp("535 bad credentials\r\n").await;
        let result = send(&server, "faux", &build(&outgoing()).unwrap()).await;
        assert!(matches!(result, Err(ProviderError::Auth)), "{result:?}");
    }
}
