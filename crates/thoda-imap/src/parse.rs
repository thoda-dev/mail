//! Source RFC 822 → [`IncomingMessage`], avec mail-parser.

use mail_parser::MessageParser;
use thoda_core::{Address, IncomingMessage};

/// Ce que le serveur dit d'un message, en plus de sa source.
pub struct Envelope {
    pub uid: u32,
    pub is_unread: bool,
    /// INTERNALDATE en secondes Unix, si l'en-tête `Date` manque.
    pub internal_date: Option<i64>,
}

/// Analyse un message. `headers_only` : seuls les en-têtes ont été téléchargés (gros message).
pub fn parse(raw: &[u8], envelope: &Envelope, headers_only: bool) -> IncomingMessage {
    let parsed = MessageParser::default().parse(raw);
    let Some(m) = parsed.as_ref() else {
        return IncomingMessage {
            remote_id: envelope.uid.to_string(),
            message_id: String::new(),
            in_reply_to: None,
            references: vec![],
            subject: String::new(),
            from: Address::new("", ""),
            to: vec![],
            cc: vec![],
            date: envelope.internal_date.unwrap_or_default(),
            is_unread: envelope.is_unread,
            has_attachments: false,
            text_plain: None,
            html: None,
        };
    };

    let from = m
        .from()
        .and_then(|list| list.first())
        .map(|mb| Address::new(mb.name().unwrap_or_default(), mb.address().unwrap_or_default()))
        .unwrap_or_else(|| Address::new("", ""));
    let addresses = |list: Option<mail_parser::AddressList<'_>>| -> Vec<Address> {
        list.map(|l| {
            l.mailboxes()
                .filter_map(|mb| {
                    let email = mb.address()?;
                    Some(Address::new(mb.name().unwrap_or_default(), email))
                })
                .collect()
        })
        .unwrap_or_default()
    };

    let (text_plain, html, has_attachments) = if headers_only {
        // Sans le corps, un multipart/mixed porte presque toujours des pièces jointes.
        let mixed = m.is_content_type("multipart", "mixed");
        (None, None, mixed)
    } else {
        let text = m
            .text_body()
            .next()
            .filter(|p| p.is_content_type("text", "plain") || p.content_type().is_none())
            .and_then(|_| m.body_text(0))
            .map(|t| t.into_owned());
        let html = m
            .html_body()
            .next()
            .filter(|p| p.is_content_type("text", "html"))
            .and_then(|_| m.body_html(0))
            .map(|t| t.into_owned());
        (text, html, m.has_attachments())
    };

    IncomingMessage {
        remote_id: envelope.uid.to_string(),
        message_id: m.message_id().unwrap_or_default().to_owned(),
        in_reply_to: m.in_reply_to().and_then(|l| l.last().map(str::to_owned)),
        references: m
            .references()
            .map(|l| l.iter().map(str::to_owned).collect())
            .unwrap_or_default(),
        subject: m.subject().unwrap_or_default().to_owned(),
        from,
        to: addresses(m.to()),
        cc: addresses(m.cc()),
        date: m
            .date()
            .map(|d| d.to_timestamp())
            .or(envelope.internal_date)
            .unwrap_or_default(),
        is_unread: envelope.is_unread,
        has_attachments,
        text_plain,
        html,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope() -> Envelope {
        Envelope {
            uid: 42,
            is_unread: true,
            internal_date: Some(1_700_000_000),
        }
    }

    #[test]
    fn reply_with_encoded_headers() {
        let raw = concat!(
            "From: =?UTF-8?Q?J=C3=A9r=C3=B4me_Martin?= <jerome@exemple.fr>\r\n",
            "To: Moi <moi@exemple.fr>, autre@exemple.fr\r\n",
            "Cc: \"Équipe\" <equipe@exemple.fr>\r\n",
            "Subject: =?UTF-8?B?UmU6IETDqWNsYXJhdGlvbg==?=\r\n",
            "Date: Tue, 1 Dec 2026 10:00:00 +0100\r\n",
            "Message-ID: <reponse@exemple.fr>\r\n",
            "In-Reply-To: <origine@exemple.fr>\r\n",
            "References: <racine@exemple.fr> <origine@exemple.fr>\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "Merci, c'est noté.\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        assert_eq!(m.remote_id, "42");
        assert_eq!(m.message_id, "reponse@exemple.fr");
        assert_eq!(m.in_reply_to.as_deref(), Some("origine@exemple.fr"));
        assert_eq!(m.references, vec!["racine@exemple.fr", "origine@exemple.fr"]);
        assert_eq!(m.subject, "Re: Déclaration");
        assert_eq!(m.from.name.as_deref(), Some("Jérôme Martin"));
        assert_eq!(m.from.email, "jerome@exemple.fr");
        assert_eq!(m.to.len(), 2);
        assert_eq!(m.cc[0].name.as_deref(), Some("Équipe"));
        assert_eq!(m.date, 1_796_115_600);
        assert!(m.is_unread);
        assert_eq!(m.text_plain.as_deref().map(str::trim), Some("Merci, c'est noté."));
        assert_eq!(m.html, None);
        assert!(!m.has_attachments);
    }

    #[test]
    fn html_only_newsletter_keeps_html_and_no_fake_text() {
        let raw = concat!(
            "From: news@exemple.fr\r\n",
            "Subject: Lettre\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<html><body><p>Bonjour <b>vous</b></p><img src=\"https://suivi.exemple/p.gif\"></body></html>\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        assert!(m.html.as_deref().unwrap().contains("<b>vous</b>"));
        assert_eq!(
            m.text_plain, None,
            "pas de texte inventé : le cache le dérive du HTML"
        );
        assert_eq!(m.date, 1_700_000_000, "sans en-tête Date, INTERNALDATE");
    }

    #[test]
    fn alternative_with_attachment() {
        let raw = concat!(
            "From: a@exemple.fr\r\n",
            "Subject: Devis\r\n",
            "Content-Type: multipart/mixed; boundary=\"m\"\r\n",
            "\r\n",
            "--m\r\n",
            "Content-Type: multipart/alternative; boundary=\"a\"\r\n",
            "\r\n",
            "--a\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "Voici le devis.\r\n",
            "--a\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<p>Voici le devis.</p>\r\n",
            "--a--\r\n",
            "--m\r\n",
            "Content-Type: application/pdf; name=\"devis.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"devis.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "JVBERi0xLjQK\r\n",
            "--m--\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        assert_eq!(m.text_plain.as_deref().map(str::trim), Some("Voici le devis."));
        assert!(m.html.as_deref().unwrap().contains("<p>Voici le devis.</p>"));
        assert!(m.has_attachments);

        let headers_only = parse(raw.as_bytes(), &envelope(), true);
        assert_eq!(headers_only.text_plain, None);
        assert!(headers_only.has_attachments);
    }

    #[test]
    fn garbage_still_gives_a_message() {
        let m = parse(b"", &envelope(), false);
        assert_eq!(m.remote_id, "42");
        assert_eq!(m.date, 1_700_000_000);
    }
}
