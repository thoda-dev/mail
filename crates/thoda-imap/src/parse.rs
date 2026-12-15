//! Source RFC 822 → [`IncomingMessage`], avec mail-parser.

use std::collections::HashSet;

use mail_parser::MessageParser;
use thoda_core::{Address, Attachment, IncomingMessage};

/// Ce que le serveur dit d'un message, en plus de sa source.
pub struct Envelope {
    pub uid: u32,
    pub is_unread: bool,
    /// INTERNALDATE en secondes Unix, si l'en-tête `Date` manque.
    pub internal_date: Option<i64>,
}

/// Corps d'une source RFC 822 téléchargée à l'ouverture : texte, HTML, pièces jointes.
pub fn body_of(raw: &[u8]) -> (Option<String>, Option<String>, Vec<Attachment>) {
    let envelope = Envelope {
        uid: 0,
        is_unread: false,
        internal_date: None,
    };
    let m = parse(raw, &envelope, false);
    (m.text_plain, m.html, m.attachments)
}

/// Nom et contenu de la pièce jointe de rang `index` d'une source.
pub fn attachment_of(raw: &[u8], index: u32) -> Option<(String, Vec<u8>)> {
    let m = MessageParser::default().parse(raw)?;
    let part = m.attachments().nth(index as usize)?;
    Some((attachment_name(&part, index), part.decoded().into_owned()))
}

fn attachment_name(part: &mail_parser::MessagePart<'_>, index: u32) -> String {
    match part.attachment_name().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => name.to_owned(),
        None if part.is_message() => format!("message-{}.eml", index + 1),
        None => format!("piece-jointe-{}", index + 1),
    }
}

/// Pièces jointes d'un message, sans leur contenu. Seule une image que le corps affiche est marquée intégrée : `shown`, les Content-ID que [`inline_images`] a remplacés. Tout le reste doit pouvoir s'ouvrir.
fn attachments(m: &mail_parser::Message<'_>, shown: &HashSet<String>) -> Vec<Attachment> {
    m.attachments()
        .enumerate()
        .map(|(i, part)| {
            let index = i as u32;
            let content_id = part
                .content_id()
                .map(|c| c.trim().trim_start_matches('<').trim_end_matches('>').to_owned())
                .filter(|c| !c.is_empty());
            let inline = content_id.as_ref().is_some_and(|c| shown.contains(c));
            let mime = match part.content_type() {
                Some(t) => match t.subtype() {
                    Some(sub) => format!("{}/{}", t.ctype(), sub).to_ascii_lowercase(),
                    None => t.ctype().to_ascii_lowercase(),
                },
                None if part.is_message() => "message/rfc822".into(),
                None => "application/octet-stream".into(),
            };
            Attachment {
                index,
                filename: attachment_name(&part, index),
                mime,
                size: part.decoded_len() as u64,
                content_id,
                inline,
            }
        })
        .collect()
}

/// `Message-ID` (sans chevrons) et `Reply-To` d'une source : pour un message synchronisé avant que l'appli relève ce dernier.
pub fn reply_to_of(raw: &[u8]) -> (String, Vec<Address>) {
    let envelope = Envelope {
        uid: 0,
        is_unread: false,
        internal_date: None,
    };
    let m = parse(raw, &envelope, true);
    (m.message_id, m.reply_to)
}

/// Brouillon relu sur le serveur, pour reprendre sa rédaction.
#[derive(Debug, Clone)]
pub struct DraftSource {
    /// Sans chevrons.
    pub message_id: String,
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    /// Message auquel il répond, sans chevrons.
    pub in_reply_to: Option<String>,
    /// Partie texte (le Markdown pour un brouillon de Thoda Mail), ou le HTML ramené au texte.
    pub text: String,
    pub attachments: Vec<thoda_core::OutgoingAttachment>,
}

/// Lit un brouillon. `None` si la source n'est pas un message.
pub fn draft_of(raw: &[u8]) -> Option<DraftSource> {
    let m = MessageParser::default().parse(raw)?;
    let addresses = |list: Option<mail_parser::AddressList<'_>>| -> Vec<Address> {
        list.map(|l| {
            l.mailboxes()
                .filter_map(|mb| Some(Address::new(mb.name().unwrap_or_default(), mb.address()?)))
                .collect()
        })
        .unwrap_or_default()
    };
    // La partie texte, si elle a quelque chose ; sinon le HTML ramené au texte (certains webmails rangent une partie texte vide à côté).
    let text = match m.body_text(0).filter(|text| {
        !text.trim().is_empty()
            && m.text_body()
                .next()
                .is_some_and(|p| !p.is_content_type("text", "html"))
    }) {
        Some(text) => text.into_owned(),
        None => m
            .body_html(0)
            .map(|html| thoda_html::to_text(&html))
            .unwrap_or_default(),
    };
    let attachments = m
        .attachments()
        .enumerate()
        .map(|(i, part)| thoda_core::OutgoingAttachment {
            filename: attachment_name(&part, i as u32),
            mime: part
                .content_type()
                .map(|t| match t.subtype() {
                    Some(sub) => format!("{}/{sub}", t.ctype()),
                    None => t.ctype().to_owned(),
                })
                .unwrap_or_else(|| "application/octet-stream".into()),
            data: part.decoded().into_owned(),
        })
        .collect();
    Some(DraftSource {
        message_id: m.message_id().unwrap_or_default().to_owned(),
        from: addresses(m.from())
            .into_iter()
            .next()
            .unwrap_or_else(|| Address::new("", "")),
        to: addresses(m.to()),
        cc: addresses(m.cc()),
        bcc: addresses(m.bcc()),
        subject: m.subject().unwrap_or_default().to_owned(),
        in_reply_to: m.in_reply_to().and_then(|l| l.last().map(str::to_owned)),
        text,
        attachments,
    })
}

/// Au-delà, une image intégrée reste une référence `cid:` : elle alourdirait trop le cache.
const MAX_INLINE_IMAGE: usize = 2 * 1024 * 1024;

/// Remplace les références `cid:` du HTML par les images intégrées au message, en URL de données : l'iframe ne sait pas les charger autrement. Renvoie aussi les Content-ID remplacés : ces images-là s'affichent.
fn inline_images(m: &mail_parser::Message<'_>, html: String) -> (String, HashSet<String>) {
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
    let html = replace_cid_references(&html, &mut resolve);
    let shown = urls
        .into_iter()
        .filter(|(_, url)| url.is_some())
        .map(|(cid, _)| cid)
        .collect();
    (html, shown)
}

/// Content-ID des images que le corps affiche vraiment : références relevées dans le HTML tel que l'assainissement le laisse (sans commentaires, scripts ni balises retirées), et résolues en image incluse.
fn displayed_images(m: &mail_parser::Message<'_>, html: &str) -> HashSet<String> {
    if !m.parts().any(|p| p.content_id().is_some()) {
        return HashSet::new();
    }
    inline_images(m, thoda_html::sanitize(html, false).html).1
}

/// Une référence en attribut affiche son image si l'assainissement la garde : `src` d'une `<img>`, ou `background` d'une balise conservée (pas `<body>` ni `<html>`, retirées sans que cet attribut soit reporté). Un lien (`href`), `lowsrc`, `dynsrc` ou une balise retirée (`<video>`, `<iframe>`…) n'affichent rien.
fn displays(tag: &str, attribute: &str) -> bool {
    let removed = ["body", "html"].iter().any(|t| tag.eq_ignore_ascii_case(t));
    (attribute.eq_ignore_ascii_case("background") && !removed)
        || (attribute.eq_ignore_ascii_case("src") && tag.eq_ignore_ascii_case("img"))
}

/// `pos` est dans du CSS : à l'intérieur d'une balise (son attribut `style`) ou d'un élément `<style>`, pas dans le texte du message. `lower` : le HTML en minuscules ASCII.
fn in_css(lower: &str, pos: usize) -> bool {
    let before = &lower[..pos];
    let in_tag = before.rfind('<') > before.rfind('>');
    let in_style_element = before.rfind("<style") > before.rfind("</style");
    in_tag || in_style_element
}

/// Nom de la balise ouverte avant `pos`.
fn tag_before(html: &str, pos: usize) -> &str {
    let Some(open) = html[..pos].rfind('<') else {
        return "";
    };
    let rest = &html[open + 1..pos];
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Remplace chaque référence `cid:` qui affiche une image, valeur d'un attribut d'affichage (entre guillemets ou non) ou `url()` CSS, par ce que `resolve` renvoie pour son Content-ID décodé. Le texte du message et les liens ne sont pas touchés.
pub(crate) fn replace_cid_references(html: &str, resolve: &mut impl FnMut(&str) -> Option<String>) -> String {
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
        let displayed = match opener.chars().next_back() {
            Some('(') => {
                opener[..opener.len() - 1]
                    .trim_end()
                    .to_ascii_lowercase()
                    .ends_with("url")
                    && in_css(&lower, pos)
            }
            Some('=') => {
                let name = opener[..opener.len() - 1].trim_end();
                // Le nom de l'attribut, lettres non ASCII comprises : « ésrc » n'est pas « src ».
                let start = name
                    .char_indices()
                    .rev()
                    .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '-' | '_' | ':')))
                    .map_or(0, |(i, c)| i + c.len_utf8());
                displays(tag_before(html, pos), &name[start..])
            }
            _ => false,
        };
        if !displayed {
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
            reply_to: vec![],
            to: vec![],
            cc: vec![],
            date: envelope.internal_date.unwrap_or_default(),
            is_unread: envelope.is_unread,
            has_attachments: false,
            text_plain: None,
            html: None,
            attachments: vec![],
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

    let (text_plain, html, has_attachments, attachments) = if headers_only {
        // Sans le corps, un multipart/mixed porte presque toujours des pièces jointes.
        let mixed = m.is_content_type("multipart", "mixed");
        (None, None, mixed, vec![])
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
            .and_then(|_| m.body_html(0));
        let (html, shown) = match html {
            Some(t) => {
                let raw = t.into_owned();
                let shown = displayed_images(m, &raw);
                (Some(inline_images(m, raw).0), shown)
            }
            None => (None, HashSet::new()),
        };
        let attachments = attachments(m, &shown);
        let has_attachments = attachments.iter().any(|a| !a.inline);
        (text, html, has_attachments, attachments)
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
        reply_to: addresses(m.reply_to()),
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
        attachments,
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
        assert!(attachments.is_empty());
    }

    #[test]
    fn reply_with_encoded_headers() {
        let raw = concat!(
            "From: =?UTF-8?Q?J=C3=A9r=C3=B4me_Martin?= <jerome@exemple.fr>\r\n",
            "To: Moi <moi@exemple.fr>, autre@exemple.fr\r\n",
            "Cc: \"Équipe\" <equipe@exemple.fr>\r\n",
            "Reply-To: Liste <liste@exemple.fr>\r\n",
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
        assert_eq!(m.reply_to, vec![Address::new("Liste", "liste@exemple.fr")]);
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
        assert_eq!(
            m.attachments,
            vec![Attachment {
                index: 0,
                filename: "devis.pdf".into(),
                mime: "application/pdf".into(),
                size: 9,
                content_id: None,
                inline: false,
            }]
        );
        let (name, data) = attachment_of(raw.as_bytes(), 0).unwrap();
        assert_eq!(name, "devis.pdf");
        assert_eq!(data, b"%PDF-1.4\n");
        assert_eq!(attachment_of(raw.as_bytes(), 1), None);

        let headers_only = parse(raw.as_bytes(), &envelope(), true);
        assert_eq!(headers_only.text_plain, None);
        assert!(headers_only.has_attachments);
    }

    #[test]
    fn an_image_shown_in_the_body_is_not_an_attachment() {
        let raw = concat!(
            "From: a@exemple.fr\r\n",
            "Subject: Logo\r\n",
            "Content-Type: multipart/related; boundary=\"r\"\r\n",
            "\r\n",
            "--r\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<p>Bonjour</p><img src=\"cid:logo@exemple\"><p>Voir cid:photo@exemple</p>\r\n",
            "--r\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <logo@exemple>\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "iVBORw0KGgo=\r\n",
            "--r\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <photo@exemple>\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "iVBORw0KGgo=\r\n",
            "--r--\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        let flags: Vec<(&str, bool)> = m
            .attachments
            .iter()
            .map(|a| (a.mime.as_str(), a.inline))
            .collect();
        assert_eq!(flags, [("image/png", true), ("image/png", false)]);
        assert_eq!(m.attachments[1].filename, "piece-jointe-2");
        assert!(
            m.has_attachments,
            "l'image seulement mentionnée dans le texte en est une"
        );
        assert!(m.html.unwrap().contains("data:image/png"), "le logo s'affiche");
    }

    #[test]
    fn only_references_kept_and_shown_after_sanitizing_count() {
        let mut resolve = |cid: &str| Some(format!("data:{cid}"));
        let html = replace_cid_references(
            concat!(
                r#"<body background="cid:h"><img lowsrc="cid:a"><img dynsrc="cid:b"><video poster="cid:c"></video><iframe src="cid:d"></iframe>"#,
                r#"<IMG alt="x" SRC="cid:e"><td background="cid:f"></td><p style="background:url(cid:g)"></p>"#,
                r#"<p>Photo (cid:i), voir url(cid:j)</p><style>p{background:url( 'cid:k' )}</style>"#,
            ),
            &mut resolve,
        );
        for hidden in ["cid:a", "cid:b", "cid:c", "cid:d", "cid:h", "cid:i", "cid:j"] {
            assert!(
                html.contains(hidden),
                "{hidden} n'est pas affichée : la référence reste"
            );
        }
        for shown in ["data:e", "data:f", "data:g", "data:k"] {
            assert!(html.contains(shown), "{shown} s'affiche");
        }
    }

    #[test]
    fn a_non_ascii_attribute_name_does_not_break_the_parsing() {
        let mut resolve = |_: &str| Some("data:image/png;base64,AA".to_owned());
        let html = replace_cid_references(r#"<img ésrc="cid:logo"><img src="cid:logo">"#, &mut resolve);
        assert_eq!(
            html,
            r#"<img ésrc="cid:logo"><img src="data:image/png;base64,AA">"#
        );
    }

    #[test]
    fn an_image_the_sanitizer_drops_stays_an_attachment() {
        let raw = concat!(
            "From: a@exemple.fr\r\n",
            "Subject: Photo\r\n",
            "Content-Type: multipart/related; boundary=\"r\"\r\n",
            "\r\n",
            "--r\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<p>Bonjour</p><!-- <img src=\"cid:photo@exemple\"> --><script>x='<img src=\"cid:photo@exemple\">'</script>\r\n",
            "--r\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <photo@exemple>\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "iVBORw0KGgo=\r\n",
            "--r--\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        assert!(
            !m.attachments[0].inline,
            "rien ne l'affiche une fois le message assaini"
        );
        assert!(m.has_attachments);
    }

    #[test]
    fn an_image_only_linked_stays_an_attachment() {
        let raw = concat!(
            "From: a@exemple.fr\r\n",
            "Subject: Photo\r\n",
            "Content-Type: multipart/related; boundary=\"r\"\r\n",
            "\r\n",
            "--r\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<a href=\"cid:photo@exemple\">la photo</a><div style=\"background:url(cid:fond@exemple)\"></div>\r\n",
            "--r\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <photo@exemple>\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "iVBORw0KGgo=\r\n",
            "--r\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <fond@exemple>\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "iVBORw0KGgo=\r\n",
            "--r--\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        let html = m.html.unwrap();
        assert!(
            html.contains("href=\"cid:photo@exemple\""),
            "un lien n'affiche rien : il reste tel quel"
        );
        assert!(html.contains("url(data:image/png"), "un fond CSS s'affiche");
        let inline: Vec<bool> = m.attachments.iter().map(|a| a.inline).collect();
        assert_eq!(inline, [false, true]);
    }

    #[test]
    fn an_image_the_body_cannot_show_stays_an_attachment() {
        let raw = concat!(
            "From: a@exemple.fr\r\n",
            "Subject: Logo\r\n",
            "Content-Type: multipart/related; boundary=\"r\"\r\n",
            "\r\n",
            "--r\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<p>Bonjour</p><img src=\"cid:Logo@exemple\">\r\n",
            "--r\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <logo@exemple>\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "iVBORw0KGgo=\r\n",
            "--r--\r\n",
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        assert!(
            m.html.unwrap().contains("cid:Logo@exemple"),
            "référence non résolue : l'image ne s'affiche pas"
        );
        assert!(!m.attachments[0].inline, "elle reste donc à ouvrir");
    }

    #[test]
    fn a_file_linked_but_not_shown_stays_an_attachment() {
        use base64::Engine;
        let big = base64::engine::general_purpose::STANDARD.encode(vec![0u8; MAX_INLINE_IMAGE + 1]);
        let raw = format!(
            "From: a@exemple.fr\r\nSubject: Plan\r\nContent-Type: multipart/related; boundary=\"r\"\r\n\r\n\
             --r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
             <img src=\"cid:grand@x\"><a href=\"cid:devis@x\">Devis</a>\r\n\
             --r\r\nContent-Type: image/png\r\nContent-ID: <grand@x>\r\nContent-Transfer-Encoding: base64\r\n\r\n{big}\r\n\
             --r\r\nContent-Type: application/pdf\r\nContent-ID: <devis@x>\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n\
             --r--\r\n"
        );
        let m = parse(raw.as_bytes(), &envelope(), false);
        let inline: Vec<bool> = m.attachments.iter().map(|a| a.inline).collect();
        assert_eq!(
            inline,
            [false, false],
            "ni l'image trop grande pour le corps, ni le PDF ne s'affichent"
        );
        assert!(m.has_attachments);
    }

    #[test]
    fn garbage_still_gives_a_message() {
        let m = parse(b"", &envelope(), false);
        assert_eq!(m.remote_id, "42");
        assert_eq!(m.date, 1_700_000_000);
    }
}
