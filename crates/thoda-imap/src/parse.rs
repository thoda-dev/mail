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

/// Corps d'une source RFC 822 téléchargée à l'ouverture : texte, HTML, présence de pièces jointes.
pub fn body_of(raw: &[u8]) -> (Option<String>, Option<String>, bool) {
    let envelope = Envelope {
        uid: 0,
        is_unread: false,
        internal_date: None,
    };
    let m = parse(raw, &envelope, false);
    (m.text_plain, m.html, m.has_attachments)
}

/// Au-delà, une image intégrée reste une référence `cid:` : elle alourdirait trop le cache.
const MAX_INLINE_IMAGE: usize = 2 * 1024 * 1024;

/// Remplace les références `cid:` du HTML par les images intégrées au message, en URL de données : l'iframe ne sait pas les charger autrement.
fn inline_images(m: &mail_parser::Message<'_>, html: String) -> String {
    use base64::Engine;
    use std::collections::HashMap;

    let mut urls: HashMap<String, Option<String>> = HashMap::new();
    let mut resolve = |cid: &str| {
        urls.entry(cid.to_owned())
            .or_insert_with(|| {
                let part = m.parts().find(|part| {
                    part.content_id()
                        .map(|c| c.trim().trim_start_matches('<').trim_end_matches('>'))
                        == Some(cid)
                })?;
                let content_type = part
                    .content_type()
                    .filter(|t| t.ctype().eq_ignore_ascii_case("image"))?;
                let data = part.decoded();
                (data.len() <= MAX_INLINE_IMAGE).then(|| {
                    format!(
                        "data:image/{};base64,{}",
                        content_type.subtype().unwrap_or("png"),
                        base64::engine::general_purpose::STANDARD.encode(&data)
                    )
                })
            })
            .clone()
    };
    replace_cid_references(&html, &mut resolve)
}

/// Remplace chaque référence `cid:` placée en valeur d'attribut (entre guillemets ou non) ou dans un `url()` CSS, par ce que `resolve` renvoie pour son Content-ID décodé. Le texte du message n'est pas touché.
fn replace_cid_references(html: &str, resolve: &mut impl FnMut(&str) -> Option<String>) -> String {
    // Minuscules ASCII : mêmes positions que dans `html`.
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut copied = 0;
    let mut from = 0;
    while let Some(pos) = lower[from..].find("cid:").map(|p| p + from) {
        from = pos + 4;
        let before = html[..pos].trim_end();
        let quote = before.chars().next_back().filter(|c| matches!(c, '"' | '\''));
        let opener = match quote {
            Some(q) => before[..before.len() - q.len_utf8()].trim_end(),
            None => before,
        };
        if !matches!(opener.chars().next_back(), Some('=' | '(')) {
            continue;
        }
        let rest = &html[from..];
        let end = match quote {
            Some(q) => rest.find(q),
            None => rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | ')' | '"' | '\'')),
        }
        .unwrap_or(rest.len());
        let Some(url) = resolve(&decode_cid(&rest[..end])) else {
            continue;
        };
        out.push_str(&html[copied..pos]);
        out.push_str(&url);
        copied = from + end;
        from = copied;
    }
    out.push_str(&html[copied..]);
    out
}

/// Content-ID d'une URI `cid:` écrite dans du HTML : entités puis encodage `%` (RFC 2392) décodés.
fn decode_cid(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        text.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').and_then(|semi| {
            let entity = &rest[1..semi];
            let c = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "commat" => Some('@'),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .map(|hex| u32::from_str_radix(hex, 16))
                    .or_else(|| entity.strip_prefix('#').map(str::parse))
                    .and_then(Result::ok)
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, semi + 1))
        });
        match decoded {
            Some((c, len)) => {
                text.push(c);
                rest = &rest[len..];
            }
            None => {
                text.push('&');
                rest = &rest[1..];
            }
        }
    }
    text.push_str(rest);
    percent_encoding::percent_decode_str(&text)
        .decode_utf8_lossy()
        .into_owned()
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
            .map(|t| inline_images(m, t.into_owned()));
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

    /// Les images intégrées (`cid:`) n'ont pas d'adresse que l'iframe sache charger : elles sont incluses dans le HTML.
    #[test]
    fn inlines_embedded_images() {
        let raw = "From: a@b.fr\r\nSubject: x\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Logo <img src=\"cid:logo@x\"> <img src=\"cid:logo@xyz\"> <img src=\"cid:absent@x\"></p>\r\n--b\r\nContent-Type: image/png\r\nContent-Transfer-Encoding: base64\r\nContent-ID: <logo@x>\r\n\r\niVBORw0KGgo=\r\n--b--\r\n";
        let (_, html, _) = body_of(raw.as_bytes());
        let html = html.unwrap();
        assert!(
            html.contains(r#"src="data:image/png;base64,iVBORw0KGgo=""#),
            "{html}"
        );
        assert!(!html.contains(r#""cid:logo@x""#));
        assert!(
            html.contains("cid:absent@x"),
            "une référence sans partie reste telle quelle"
        );
        assert!(
            html.contains("cid:logo@xyz"),
            "une autre image au nom proche n'est pas touchée"
        );
    }

    #[test]
    fn inlines_embedded_images_whatever_the_quoting_or_encoding() {
        let raw = "From: a@b.fr\r\nSubject: x\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<img src=cid:logo@x><img src='cid:logo%40x'><img src=\"cid:logo&#64;x\"><div style=\"background:url(cid:logo@x)\">a</div><p>cid:logo@x</p>\r\n--b\r\nContent-Type: image/png\r\nContent-Transfer-Encoding: base64\r\nContent-ID: <logo@x>\r\n\r\niVBORw0KGgo=\r\n--b--\r\n";
        let (_, html, _) = body_of(raw.as_bytes());
        let html = html.unwrap();
        let data = "data:image/png;base64,iVBORw0KGgo=";
        assert_eq!(html.matches(data).count(), 4, "{html}");
        assert!(
            html.contains("<p>cid:logo@x</p>"),
            "le texte du message n'est pas touché : {html}"
        );
    }

    #[test]
    fn body_of_a_downloaded_source() {
        let raw =
            "From: a@b.fr\r\nSubject: x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Bonjour</p>";
        let (text, html, attachments) = body_of(raw.as_bytes());
        assert_eq!(text, None);
        assert_eq!(html.as_deref(), Some("<p>Bonjour</p>"));
        assert!(!attachments);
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
