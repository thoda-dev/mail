//! Rédaction : le Markdown écrit dans l'appli devient la partie texte et la partie HTML d'un message, avec la signature du compte et le message auquel on répond.

use std::sync::LazyLock;

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};
use regex::Regex;

/// Message auquel on répond, cité sous la réponse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    /// « Le … , Julien a écrit : »
    pub attribution: String,
    pub text: String,
}

/// Les deux parties d'un message rédigé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub text: String,
    pub html: String,
}

/// Classe du bloc de signature, reconnue par la détection des signatures.
pub const SIGNATURE_CLASS: &str = "thoda_signature";
/// Classe du bloc cité, reconnue par la détection des citations.
pub const QUOTE_CLASS: &str = "thoda_quote";

/// Style d'une citation, lisible sans feuille de style.
const QUOTE_STYLE: &str = "margin:0 0 0 .8ex;padding-left:1ex;border-left:1px solid #ccc";

/// Assemble un message : le Markdown tel quel en texte (il se lit sans rendu), converti en HTML, puis la signature et la citation.
pub fn compose(markdown: &str, signature_html: Option<&str>, quote: Option<&Quoted>) -> Body {
    let markdown = markdown.trim_end();
    let mut text = name_pasted_images(markdown);
    let mut html = format!("<div dir=\"auto\">{}</div>", markdown_to_html(markdown));

    let signature = signature_html
        .map(|s| crate::sanitize(s, true).html)
        .filter(|s| !crate::to_text(s).trim().is_empty() || s.contains("<img"));
    if let Some(signature) = signature {
        text.push_str("\n\n-- \n");
        text.push_str(crate::to_text(&signature).trim());
        html.push_str(&format!("<br><div class=\"{SIGNATURE_CLASS}\">{signature}</div>"));
    }

    if let Some(quote) = quote {
        text.push_str("\n\n");
        text.push_str(&quote.attribution);
        for line in quote.text.trim_end().lines() {
            text.push_str(if line.is_empty() { "\n>" } else { "\n> " });
            text.push_str(line);
        }
        html.push_str(&format!(
            "<br><div class=\"{QUOTE_CLASS}\"><div>{}</div><blockquote type=\"cite\" style=\"{QUOTE_STYLE}\">{}</blockquote></div>",
            escape(&quote.attribution),
            escape(quote.text.trim_end()).replace('\n', "<br>")
        ));
    }
    text.push('\n');
    Body { text, html }
}

/// Markdown en HTML. Un retour à la ligne compte, comme dans tout client mail ; le HTML écrit à la main reste du texte, sauf `<br>` et ce qu'écrit l'éditeur visuel (voir [`Written`]). Une citation (`>`), un message transféré par exemple, reste telle qu'écrite : son Markdown n'est pas interprété. Le message est lu d'un bloc, pour qu'un lien par référence retrouve sa définition de part et d'autre d'une citation.
pub fn markdown_to_html(markdown: &str) -> String {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    // Pile des liens et images ouverts : la fin d'un lien retiré est retirée avec lui.
    let mut kept = Vec::new();
    // Profondeur dans une citation : son contenu, rendu en texte d'après la source, est sauté.
    let mut quoting = 0usize;
    // Blocs alignés ouverts, refermés au plus tard à la fin.
    let mut aligned = 0usize;
    // Bloc HTML reconnu, déjà rendu : ses lignes sont sautées.
    let mut skipping = false;
    let mut events = Vec::new();
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        if skipping {
            skipping = !matches!(event, Event::End(TagEnd::HtmlBlock));
            continue;
        }
        let event = match event {
            Event::Start(Tag::BlockQuote(_)) => {
                if quoting == 0 {
                    events.push(Event::Html(literal_quote(&markdown[range]).into()));
                }
                quoting += 1;
                continue;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                quoting = quoting.saturating_sub(1);
                continue;
            }
            _ if quoting > 0 => continue,
            Event::SoftBreak => Event::HardBreak,
            // Une case à cocher serait retirée par la plupart des lecteurs (Thoda compris) : un symbole garde son état.
            Event::TaskListMarker(checked) => Event::Text(if checked { "☑ " } else { "☐ " }.into()),
            Event::InlineHtml(raw) if line_break(&raw) => Event::HardBreak,
            Event::InlineHtml(ref raw) => match Written::of(raw) {
                Some(Written::Image(img)) => Event::Html(img.into()),
                _ => Event::Text(raw.clone()),
            },
            Event::Start(Tag::HtmlBlock) => {
                let html = match Written::of(&markdown[range]) {
                    Some(Written::Open(align)) => {
                        aligned += 1;
                        format!("<div style=\"text-align:{align}\">")
                    }
                    Some(Written::Close) if aligned > 0 => {
                        aligned -= 1;
                        "</div>".to_owned()
                    }
                    Some(Written::Image(img)) => img,
                    _ => continue,
                };
                skipping = true;
                events.push(Event::Html(html.into()));
                continue;
            }
            Event::Html(raw) => Event::Text(raw),
            Event::Start(Tag::Link { ref dest_url, .. }) | Event::Start(Tag::Image { ref dest_url, .. }) => {
                // `cid:` : une image collée, jointe au message. Un lien vers elle ne mènerait nulle part.
                let pasted =
                    matches!(event, Event::Start(Tag::Image { .. })) && pasted_image(dest_url).is_some();
                let safe = pasted || safe_destination(dest_url);
                kept.push(safe);
                if !safe {
                    continue;
                }
                event
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if !kept.pop().unwrap_or(true) {
                    continue;
                }
                event
            }
            other => other,
        };
        events.push(event);
    }
    events.extend((0..aligned).map(|_| Event::Html("</div>".into())));
    let mut out = String::new();
    html::push_html(&mut out, events.into_iter());
    out
}

/// HTML qu'écrit l'éditeur visuel, seul reconnu à l'identique : un bloc aligné (`<div align="center">`, une ligne vide, son contenu, une ligne vide, `</div>`) et une image collée à sa largeur (`<img src="cid:…" alt="…" width="320">`).
enum Written {
    Open(&'static str),
    Close,
    /// L'image, réécrite.
    Image(String),
}

impl Written {
    fn of(html: &str) -> Option<Written> {
        static OPEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"(?i)^<div align="(left|center|right)">$"#).expect("motif"));
        static CLOSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^</div>$").expect("motif"));
        let html = html.trim();
        if let Some(open) = OPEN.captures(html) {
            return Some(Written::Open(match open[1].to_ascii_lowercase().as_str() {
                "center" => "center",
                "right" => "right",
                _ => "left",
            }));
        }
        if CLOSE.is_match(html) {
            return Some(Written::Close);
        }
        let (name, alt, width) = sized_image(html)?;
        Some(Written::Image(format!(
            "<img src=\"cid:{}\" alt=\"{}\" width=\"{width}\">",
            escape(name),
            escape(&alt)
        )))
    }
}

/// Image collée à sa largeur : son nom, son texte (entités décodées) et sa largeur.
fn sized_image(html: &str) -> Option<(&str, String, &str)> {
    static IMG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)^<img src="cid:([^"\s<>]+)" alt="([^"<>]*)" width="([1-9][0-9]{0,3})"\s*/?>$"#)
            .expect("motif")
    });
    let found = IMG.captures(html.trim())?;
    let (name, alt, width) = (
        found.get(1)?.as_str(),
        found.get(2)?.as_str(),
        found.get(3)?.as_str(),
    );
    let alt = alt
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some((name, alt, width))
}

/// `<br>`, `<br/>`, `<br />` : un retour à la ligne, seule façon d'en écrire un dans une cellule de tableau.
fn line_break(html: &str) -> bool {
    let tag = html.trim().to_ascii_lowercase();
    matches!(tag.as_str(), "<br>" | "<br/>" | "<br />")
}

/// Citation en texte, d'après sa source sans ses `>` : comme la citation d'une réponse.
fn literal_quote(source: &str) -> String {
    let text = source
        .trim_end()
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix('>').unwrap_or(line);
            line.strip_prefix(' ').unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<blockquote type=\"cite\" style=\"{QUOTE_STYLE}\">{}</blockquote>\n",
        escape(&text).replace('\n', "<br>")
    )
}

/// Nom de la pièce jointe d'une image collée (`cid:nom`).
pub fn pasted_image(url: &str) -> Option<&str> {
    url.strip_prefix("cid:").filter(|name| !name.trim().is_empty())
}

/// Le texte d'un message, ses images collées remplacées par leur nom : `[capture]`, et sans les lignes qui alignent un bloc. Le reste du Markdown reste tel quel, comme une citation, que le HTML montre telle qu'écrite.
fn name_pasted_images(markdown: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    let mut aligned = 0usize;
    let mut quoted = 0usize;
    let named = |alt: &str| {
        format!(
            "[{}]",
            if alt.trim().is_empty() {
                "image"
            } else {
                alt.trim()
            }
        )
    };
    // Image collée en cours de remplacement, et profondeur des images imbriquées dans son texte : seule sa propre fin la termine.
    let mut image: Option<(std::ops::Range<usize>, String, usize)> = None;
    for (event, range) in Parser::new_ext(markdown, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quoted += 1,
            Event::End(TagEnd::BlockQuote(_)) => quoted = quoted.saturating_sub(1),
            _ => {}
        }
        if quoted > 0 {
            continue;
        }
        if image.is_none()
            && matches!(event, Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_))
            && range.start >= at
        {
            let source = &markdown[range.clone()];
            // Un alignement n'est qu'un bloc HTML à lui seul, comme au rendu ; une image redimensionnée peut être dans une ligne.
            let block = matches!(event, Event::Start(Tag::HtmlBlock));
            let replaced = match Written::of(source) {
                Some(Written::Open(_)) if block => {
                    aligned += 1;
                    Some(String::new())
                }
                Some(Written::Close) if block && aligned > 0 => {
                    aligned -= 1;
                    Some(String::new())
                }
                Some(Written::Image(_)) => sized_image(source).map(|(_, alt, _)| {
                    let end = if source.ends_with('\n') { "\n" } else { "" };
                    named(&alt) + end
                }),
                _ => None,
            };
            if let Some(text) = replaced {
                out.push_str(&markdown[at..range.start]);
                out.push_str(&text);
                at = range.end;
                // Une ligne d'alignement retirée emporte la ligne vide qui la suit ; le retour à la ligne `\` d'une image n'a plus de raison d'être.
                if text.is_empty() && markdown[at..].starts_with('\n')
                    || !text.is_empty() && markdown[at..].starts_with("\\\n")
                {
                    at += 1;
                }
            }
            continue;
        }
        match event {
            Event::Start(Tag::Image { ref dest_url, .. }) => match image.as_mut() {
                Some((_, _, depth)) => *depth += 1,
                None if pasted_image(dest_url).is_some() => image = Some((range, String::new(), 0)),
                None => {}
            },
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, alt, _)) = image.as_mut() {
                    alt.push_str(&text);
                }
            }
            Event::End(TagEnd::Image) => {
                if let Some((_, _, depth)) = image.as_mut()
                    && *depth > 0
                {
                    *depth -= 1;
                } else if let Some((range, alt, _)) = image.take() {
                    out.push_str(&markdown[at..range.start]);
                    out.push_str(&named(&alt));
                    at = range.end;
                }
            }
            _ => {}
        }
    }
    out.push_str(&markdown[at..]);
    out
}

/// Adresse sans danger dans un lien : web, courriel, téléphone ou ancre. Les autres schémas (`javascript:`, `data:`…) exécuteraient du code ou cacheraient un contenu ; le texte du lien reste.
fn safe_destination(url: &CowStr) -> bool {
    // Les navigateurs ignorent blancs et caractères de contrôle dans un schéma : « java\tscript: » vaut « javascript: ».
    let url: String = url
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
        .collect();
    match url.find([':', '/', '?', '#']) {
        Some(i) if url.as_bytes()[i] == b':' => {
            let scheme = url[..i].to_ascii_lowercase();
            ["http", "https", "mailto", "tel"].contains(&scheme.as_str())
        }
        _ => true,
    }
}

/// Objet d'une réponse : « Re: » une seule fois.
pub fn reply_subject(subject: &str) -> String {
    let subject = subject.trim();
    let lower = subject.to_lowercase();
    if ["re:", "re :", "réf.", "aw:", "sv:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        subject.to_owned()
    } else {
        format!("Re: {subject}")
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quote::{QuoteKind, split_html, split_text};

    #[test]
    fn markdown_becomes_html_and_stays_as_text() {
        let body = compose("Bonjour,\n\n**Merci** pour _tout_.\n- un\n- deux", None, None);
        assert_eq!(body.text, "Bonjour,\n\n**Merci** pour _tout_.\n- un\n- deux\n");
        assert!(body.html.contains("<strong>Merci</strong>"));
        assert!(body.html.contains("<em>tout</em>"));
        assert!(body.html.contains("<li>un</li>"));
    }

    #[test]
    fn a_quote_is_kept_as_written() {
        let body = compose(
            "**Voir** plus bas.\n\n> ~~100 €~~ [libellé](https://exemple.fr)\n>\n> <b>gras</b>\n\nMerci",
            None,
            None,
        );
        assert!(body.html.contains("<strong>Voir</strong>"), "{}", body.html);
        assert!(
            body.html.contains(
                "~~100 €~~ [libellé](https://exemple.fr)<br><br>&lt;b&gt;gras&lt;/b&gt;</blockquote>"
            ),
            "{}",
            body.html
        );
        assert!(
            !body.html.contains("<del>") && !body.html.contains("<a "),
            "{}",
            body.html
        );
        assert!(body.html.ends_with("<p>Merci</p>\n</div>"), "{}", body.html);
        let fenced = markdown_to_html("```\n> pas une citation\n```");
        assert!(fenced.contains("<code>&gt; pas une citation"), "{fenced}");
    }

    #[test]
    fn a_reference_crosses_a_quote() {
        let html = markdown_to_html(
            "[devis][d] ![logo][l]\n\n> Citation [d]\n\n[d]: https://exemple.fr\n[l]: https://exemple.fr/logo.png",
        );
        assert!(
            html.contains("<a href=\"https://exemple.fr\">devis</a>"),
            "{html}"
        );
        assert!(
            html.contains("<img src=\"https://exemple.fr/logo.png\""),
            "{html}"
        );
        assert!(html.contains(">Citation [d]</blockquote>"), "{html}");
    }

    /// L'éditeur visuel écrit un retour à la ligne dans une cellule de tableau en `<br>` : le seul HTML interprété.
    #[test]
    fn a_line_break_in_a_table_cell_stays_a_line_break() {
        let html = markdown_to_html("| a |\n| --- |\n| x<br>y<BR/>z |\n\nPuis <b>gras</b>");
        assert!(html.contains("<td>x<br />\ny<br />\nz</td>"), "{html}");
        assert!(html.contains("&lt;b&gt;gras&lt;/b&gt;"), "{html}");
    }

    /// L'éditeur visuel aligne un paragraphe avec `<div align>` et fixe la largeur d'une image collée avec `<img width>` : seules ces formes exactes sont interprétées.
    #[test]
    fn aligned_blocks_and_sized_images_render_and_leave_the_text_clean() {
        let markdown = "<div align=\"center\">\n\n![a](cid:x.png) texte\n\n</div>\n\n<img src=\"cid:image-1.png\" alt=\"capture &quot;1&quot;\" width=\"320\">\n\nFin <img src=\"cid:image-2.png\" alt=\"b\" width=\"80\"> ici";
        let html = markdown_to_html(markdown);
        assert!(html.starts_with("<div style=\"text-align:center\">"), "{html}");
        assert!(html.contains("texte</p>\n</div>"), "{html}");
        assert!(
            html.contains("<img src=\"cid:image-1.png\" alt=\"capture &quot;1&quot;\" width=\"320\">"),
            "{html}"
        );
        assert!(
            html.contains("Fin <img src=\"cid:image-2.png\" alt=\"b\" width=\"80\"> ici"),
            "{html}"
        );
        assert_eq!(
            compose(markdown, None, None).text,
            "[a] texte\n\n[capture \"1\"]\n\nFin [b] ici\n"
        );
    }

    #[test]
    fn a_sized_image_opening_a_paragraph_keeps_its_line_break() {
        let markdown = "<img src=\"cid:image-1.png\" alt=\"capture\" width=\"120\">\\\nsuite";
        let html = markdown_to_html(markdown);
        assert_eq!(
            html,
            "<p><img src=\"cid:image-1.png\" alt=\"capture\" width=\"120\"><br />\nsuite</p>\n"
        );
        assert_eq!(compose(markdown, None, None).text, "[capture]\nsuite\n");
        let indented = markdown_to_html(&format!("\n  {markdown}"));
        assert!(
            indented.contains("<img src=\"cid:image-1.png\" alt=\"capture\" width=\"120\"><br />"),
            "{indented}"
        );
    }

    #[test]
    fn the_text_part_keeps_what_the_html_part_shows_literally() {
        for markdown in [
            "See <div align=\"center\">x</div> here",
            "> ![capture](cid:image-1.png)\n> <img src=\"cid:image-2.png\" alt=\"b\" width=\"80\">",
            "> <div align=\"center\">\n>\n> x\n>\n> </div>",
        ] {
            assert_eq!(compose(markdown, None, None).text, format!("{markdown}\n"));
        }
    }

    #[test]
    fn task_markers_survive_a_reader_that_drops_inputs() {
        let html = markdown_to_html("- [x] fait\n- [ ] à faire");
        assert!(!html.contains("<input"), "{html}");
        assert!(html.contains("☑ fait"), "{html}");
        assert!(html.contains("☐ à faire"), "{html}");
    }

    #[test]
    fn other_html_stays_text_and_alignment_stays_balanced() {
        for literal in [
            "<div align=\"middle\">",
            "<img src=\"https://suivi.exemple/p.gif\" alt=\"\" width=\"1\">",
            "<img src=\"cid:a.png\" alt=\"\" width=\"1\" onerror=\"x\">",
            "</div>",
        ] {
            let html = markdown_to_html(literal);
            assert!(
                !html.contains('<') || html.starts_with("&lt;"),
                "{literal} : {html}"
            );
        }
        let html = markdown_to_html("<div align=\"right\">\n\nsans fin");
        assert_eq!(
            html.matches("<div").count(),
            html.matches("</div>").count(),
            "{html}"
        );
        let quoted = markdown_to_html("> <div align=\"center\">\n>\n> x");
        assert!(!quoted.contains("text-align"), "{quoted}");
    }

    #[test]
    fn a_pasted_image_shows_in_place_and_is_named_in_the_text() {
        let body = compose("Avant\n\n![capture](cid:image-1a2b.png)\n\nAprès", None, None);
        assert!(
            body.html
                .contains("<img src=\"cid:image-1a2b.png\" alt=\"capture\""),
            "{}",
            body.html
        );
        assert_eq!(body.text, "Avant\n\n[capture]\n\nAprès\n");
        let nested = compose(
            "![extérieur ![a](cid:a) ![b](cid:b)](cid:extérieur) fin",
            None,
            None,
        );
        assert_eq!(
            nested.text, "[extérieur a b] fin\n",
            "images imbriquées : la plus extérieure seule est nommée"
        );
        let link = markdown_to_html("[lien](cid:image-1a2b.png)");
        assert!(!link.contains("href"), "un lien cid: ne mène nulle part : {link}");
    }

    #[test]
    fn a_line_break_is_kept() {
        assert!(markdown_to_html("Julien\nà demain").contains("Julien<br />"));
    }

    #[test]
    fn handwritten_html_stays_text() {
        let html = markdown_to_html("Je t'<b>aime</b> <script>x</script>");
        assert!(!html.contains("<b>") && !html.contains("<script>"));
        assert!(html.contains("&lt;b&gt;"));
    }

    #[test]
    fn links_are_kept() {
        assert!(
            markdown_to_html("[le site](https://thoda.dev)")
                .contains(r#"<a href="https://thoda.dev">le site</a>"#)
        );
    }

    #[test]
    fn links_that_would_run_code_lose_their_target() {
        for markdown in [
            "[clic](javascript:alert(1))",
            "[clic](<java\tscript:alert(1)>)",
            "[clic](JavaScript:alert(1))",
            "[clic](vbscript:x)",
            "[clic](data:text/html,x)",
            "![img](javascript:alert(1))",
            "<javascript:alert(1)>",
        ] {
            let html = markdown_to_html(markdown);
            assert!(
                !html.contains("<a ") && !html.contains("<img"),
                "{markdown} → {html}"
            );
        }
        let html = markdown_to_html("[clic](javascript:alert(1)) suite");
        assert!(
            html.contains("clic") && html.contains("suite"),
            "le texte reste : {html}"
        );
        for markdown in [
            "[a](mailto:moi@exemple.fr)",
            "[a](tel:+33100000000)",
            "[a](http://exemple.fr)",
            "[a](#haut)",
        ] {
            assert!(markdown_to_html(markdown).contains("<a href="), "{markdown}");
        }
    }

    #[test]
    fn the_signature_follows_the_message() {
        let body = compose("Bonjour", Some("<p><b>Thomas</b><br>thoda.dev</p>"), None);
        assert_eq!(body.text, "Bonjour\n\n-- \nThomas\nthoda.dev\n");
        assert!(body.html.contains("<b>Thomas</b>"));

        let split = split_html(&body.html);
        assert!(
            split.signature.is_some_and(|s| s.contains("Thomas")),
            "notre propre signature est reconnue"
        );
        assert_eq!(
            split_text(&body.text).signature.as_deref(),
            Some("Thomas\nthoda.dev")
        );
    }

    #[test]
    fn the_signature_is_sanitized() {
        let body = compose(
            "Bonjour",
            Some(r#"<p onclick="x()">Thomas</p><script>alert(1)</script>"#),
            None,
        );
        assert!(!body.html.contains("onclick") && !body.html.contains("script"));
    }

    #[test]
    fn an_empty_signature_adds_nothing() {
        assert_eq!(compose("Bonjour", Some("<p> </p>"), None).text, "Bonjour\n");
    }

    #[test]
    fn the_replied_message_is_quoted_below() {
        let quote = Quoted {
            attribution: "Le 10 déc. 2026 à 14:32, Julien <julien@exemple.fr> a écrit :".into(),
            text: "On se voit demain ?\n\nJulien".into(),
        };
        let body = compose("Oui, à 10 h.", Some("<p>Thomas</p>"), Some(&quote));
        assert_eq!(
            body.text,
            "Oui, à 10 h.\n\n-- \nThomas\n\nLe 10 déc. 2026 à 14:32, Julien <julien@exemple.fr> a écrit :\n> On se voit demain ?\n>\n> Julien\n"
        );
        assert!(body.html.contains("julien@exemple.fr&gt;"));

        let split = split_html(&body.html);
        assert_eq!(split.quote.map(|(kind, _)| kind), Some(QuoteKind::Reply));
        assert!(split.useful.contains("Oui, à 10 h.") && !split.useful.contains("demain"));
        let split = split_text(&body.text);
        assert_eq!(split.useful, "Oui, à 10 h.");
        assert!(split.quote.is_some());
    }

    #[test]
    fn the_quote_cannot_inject_markup() {
        let quote = Quoted {
            attribution: "Julien a écrit :".into(),
            text: "<img src=x onerror=alert(1)>".into(),
        };
        assert!(!compose("Ok", None, Some(&quote)).html.contains("<img"));
    }

    #[test]
    fn re_is_added_once() {
        assert_eq!(reply_subject("Planning"), "Re: Planning");
        assert_eq!(reply_subject("Re: Planning"), "Re: Planning");
        assert_eq!(reply_subject("RE : Planning"), "RE : Planning");
        assert_eq!(reply_subject(""), "Re: ");
    }
}
