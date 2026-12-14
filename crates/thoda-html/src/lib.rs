//! HTML des messages : assaini (sans script ni image distante par défaut) puis enveloppé dans un document à afficher dans une iframe sandboxée.

pub mod compose;
pub mod quote;

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ammonia::Builder;
use lol_html::html_content::ContentType;
use lol_html::{RewriteStrSettings, element, rewrite_str};

/// HTML assaini d'un message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sanitized {
    pub html: String,
    /// Images distantes remplacées par un emplacement (pixels de suivi compris, retirés).
    pub blocked_images: usize,
    /// Fonds distants bloqués (styles, attribut `background`).
    pub blocked_backgrounds: usize,
}

/// Attributs de mise en page des mails, souvent en HTML 4.
const LAYOUT_ATTRIBUTES: &[&str] = &[
    "style",
    "class",
    "id",
    "align",
    "valign",
    "width",
    "height",
    "bgcolor",
    "border",
    "cellpadding",
    "cellspacing",
    "color",
    "dir",
    "lang",
    "face",
    "size",
    "background",
];

/// Retire scripts, formulaires, contenus actifs et gestionnaires d'événements. Sans `remote_images`, les images distantes sont comptées et remplacées par des emplacements (voir [`placeholders`]).
pub fn sanitize(html: &str, remote_images: bool) -> Sanitized {
    let blocked = Arc::new(AtomicUsize::new(0));
    let counter = blocked.clone();
    let html = with_body_style(html);
    let html = Builder::default()
        // Les mails reposent sur leurs feuilles de style ; la CSP du document les empêche de charger quoi que ce soit.
        .rm_clean_content_tags(["style"])
        // Le titre du document est celui d'un onglet : il ne s'affiche pas.
        .add_clean_content_tags(["title"])
        .add_tags(["style", "center", "font"])
        .add_generic_attributes(LAYOUT_ATTRIBUTES)
        .add_tag_attributes("img", ["srcset", "alt"])
        .add_url_schemes(["cid", "data"])
        .attribute_filter(move |_, attribute, value| {
            // Un lien sans protocole serait résolu depuis l'appli (« tauri://exemple.fr ») : il part en HTTPS.
            if attribute == "href"
                && let Some(rest) = value.trim_start().strip_prefix("//")
            {
                return Some(Cow::Owned(format!("https://{rest}")));
            }
            if remote_images {
                return Some(Cow::Borrowed(value));
            }
            match attribute {
                // Les images des styles restent : la CSP les bloque, il suffit de les compter.
                "style" => {
                    counter.fetch_add(remote_css_urls(value), Ordering::Relaxed);
                }
                "background" if is_remote(value) => {
                    counter.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                _ => {}
            }
            Some(Cow::Borrowed(value))
        })
        .clean(&html)
        .to_string();
    if remote_images {
        return Sanitized {
            html,
            blocked_images: 0,
            blocked_backgrounds: 0,
        };
    }
    let (html, images) = placeholders(&html);
    let in_style_sheets: usize = style_sheets(&html).map(remote_css_urls).sum();
    Sanitized {
        blocked_images: images,
        blocked_backgrounds: blocked.load(Ordering::Relaxed) + in_style_sheets,
        html,
    }
}

/// Reporte la mise en forme de `<body>` (fond, couleur du texte, style), que l'assainissement perdrait avec la balise, sur un bloc qui enveloppe le message.
fn with_body_style(html: &str) -> Cow<'_, str> {
    let found = std::cell::RefCell::new(None);
    let _ = rewrite_str(
        html,
        RewriteStrSettings::new().append_element_content_handler(element!("body", |el| {
            found.borrow_mut().get_or_insert_with(|| {
                let color = |name| el.get_attribute(name).filter(|c| is_color(c));
                [
                    color("bgcolor").map(|c| format!("background-color:{c}")),
                    color("text").map(|c| format!("color:{c}")),
                    el.get_attribute("style")
                        .map(|s| s.trim().trim_end_matches(';').to_owned()),
                ]
                .into_iter()
                .flatten()
                .filter(|d| !d.is_empty())
                .collect::<Vec<_>>()
                .join(";")
            });
            Ok(())
        })),
    );
    match found.into_inner().filter(|style| !style.is_empty()) {
        Some(style) => Cow::Owned(format!(
            r#"<div class="thoda-body" style="{}">{html}</div>"#,
            escape(&style)
        )),
        None => Cow::Borrowed(html),
    }
}

/// Couleur d'un attribut HTML 4 (`#1b2838`, `white`) : rien d'autre ne passe dans le style.
fn is_color(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c == '#' || c.is_ascii_alphanumeric())
}

/// Remplace chaque `<img>` distante d'un HTML assaini par un emplacement inerte de la même taille, qui montre son texte alternatif ou son domaine. Les pixels de suivi disparaissent. Renvoie aussi le nombre d'images retirées.
fn placeholders(html: &str) -> (String, usize) {
    let mut count = 0;
    let rewritten = rewrite_str(
        html,
        RewriteStrSettings::new().append_element_content_handler(element!("img", |el| {
            let src = el.get_attribute("src");
            if src
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty() && !is_remote(v))
            {
                // Image intégrée (`data:`, `cid:`) : elle reste, seules ses variantes distantes partent.
                if el
                    .get_attribute("srcset")
                    .is_some_and(|set| set.split(',').any(is_remote))
                {
                    el.remove_attribute("srcset");
                }
                return Ok(());
            }
            let src = src.filter(|v| is_remote(v));
            let candidate = el.get_attribute("srcset").and_then(|set| {
                set.split(',')
                    .filter_map(|c| c.split_whitespace().next())
                    .find(|u| is_remote(u))
                    .map(str::to_owned)
            });
            let Some(url) = src.or(candidate) else {
                return Ok(());
            };
            count += 1;
            let width = el.get_attribute("width").and_then(|w| css_length(&w));
            let height = el.get_attribute("height").and_then(|h| css_length(&h));
            if [&width, &height]
                .iter()
                .any(|l| l.as_deref().is_some_and(is_tiny))
            {
                el.remove();
                return Ok(());
            }
            let url = if url.starts_with("//") {
                format!("https:{url}")
            } else {
                url
            };
            let style = el.get_attribute("style").unwrap_or_default();
            let class = el.get_attribute("class").unwrap_or_default();
            // Taille des attributs, ou par défaut, puis le style de l'image, qui l'emporte comme sur une image.
            let mut sizes = Vec::new();
            match width {
                Some(w) => sizes.push(format!("width:{w}")),
                None if !declares(&style, "width") => sizes.push("width:160px".into()),
                None => {}
            }
            sizes.push(height.map_or("min-height:96px".into(), |h| format!("height:{h}")));
            let placeholder_style = [sizes.join(";"), style.clone()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(";");
            let alt = el.get_attribute("alt").filter(|a| !a.trim().is_empty());
            let label = alt.clone().unwrap_or_else(|| host(&url).to_owned());
            // Tout ce qui vient du mail est échappé : le fragment ne doit rien pouvoir ajouter au document assaini.
            el.replace(
                &format!(
                    r#"<span class="{classes}" title="{title}" style="{placeholder_style}">{label}</span>"#,
                    title = escape(&thoda_core::tr!("Image distante bloquée", "Remote image blocked")),
                    classes = escape(format!("thoda-image {class}").trim_end()),
                    placeholder_style = escape(&placeholder_style),
                    label = escape(&label),
                ),
                ContentType::Html,
            );
            Ok(())
        })),
    );
    match rewritten {
        Ok(html) => (html, count),
        // Ne devrait pas arriver sur un HTML déjà assaini ; sans emplacements, la CSP bloque encore tout.
        Err(_) => (html.to_owned(), 0),
    }
}

/// Échappe une valeur reprise du mail pour un attribut entre guillemets ou un texte. Les entités déjà présentes (`&amp;`) restent telles quelles : lol_html rend les valeurs sans les décoder.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Longueur CSS d'un attribut `width` / `height` : `300` → `300px`, `50%` gardé tel quel.
fn css_length(value: &str) -> Option<String> {
    let value = value.trim();
    let (number, unit) = match value.strip_suffix('%') {
        Some(n) => (n, "%"),
        None => (value.strip_suffix("px").unwrap_or(value), "px"),
    };
    let number: f32 = number.trim().parse().ok()?;
    (number > 0.0).then(|| format!("{number}{unit}"))
}

/// Le style CSS en ligne `style` fixe la propriété `property` (`width` ne compte pas `max-width`).
fn declares(style: &str, property: &str) -> bool {
    style
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .any(|(name, _)| name.trim().eq_ignore_ascii_case(property))
}

/// Pixel de suivi : 2 px ou moins.
fn is_tiny(length: &str) -> bool {
    length
        .strip_suffix("px")
        .and_then(|n| n.parse::<f32>().ok())
        .is_some_and(|n| n <= 2.0)
}

/// Domaine d'une adresse, montré dans l'emplacement d'une image sans texte alternatif.
fn host(url: &str) -> &str {
    let rest = url.split_once("//").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// Contenu des `<style>` d'un HTML assaini (le texte du message y est échappé : un `<style>` n'y peut être qu'une balise).
fn style_sheets(html: &str) -> impl Iterator<Item = &str> {
    html.split("<style").skip(1).filter_map(|chunk| {
        let body = &chunk[chunk.find('>')? + 1..];
        Some(&body[..body.find("</style>").unwrap_or(body.len())])
    })
}

/// Ressources distantes appelées par `url()` dans du CSS.
fn remote_css_urls(css: &str) -> usize {
    css.to_ascii_lowercase()
        .split("url(")
        .skip(1)
        .filter(|arg| is_remote(arg.trim_start().trim_start_matches(['"', '\''])))
        .count()
}

fn is_remote(value: &str) -> bool {
    let value = value.trim_start().to_ascii_lowercase();
    value.starts_with("http:") || value.starts_with("https:") || value.starts_with("//")
}

/// Texte d'un corps HTML : sans `<head>`, `<style>` ni `<script>`, entités décodées.
pub fn to_text(html: &str) -> String {
    mail_parser::decoders::html::html_to_text(html)
}

const BASE_CSS: &str = "html{color-scheme:light}body{margin:0;padding:16px;font:14px/1.5 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;color:#18181b;background:#fff;overflow-wrap:anywhere}img{max-width:100%;height:auto}.thoda-body{margin:-16px;padding:16px}.thoda-image{display:inline-flex;align-items:center;justify-content:center;box-sizing:border-box;max-width:100%;min-width:48px;min-height:32px;padding:4px 8px;overflow:hidden;vertical-align:middle;border:1px dashed #d4d4d8;border-radius:4px;background:repeating-linear-gradient(-45deg,rgba(24,24,27,.08) 0 1px,transparent 1px 7px);color:#71717a;font:12px/1.3 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;text-align:center;word-break:break-all;opacity:.75}table{max-width:100%}a{color:#4338ca}";

/// Document complet pour l'iframe : aucun script, et rien de distant sans `remote_content`. Ses liens demandent une nouvelle fenêtre, que l'appli envoie au navigateur.
pub fn document(body: &str, remote_content: bool) -> String {
    let csp = if remote_content {
        "default-src 'none'; script-src 'none'; style-src 'unsafe-inline' https:; img-src data: cid: https: http:; font-src data: https:"
    } else {
        "default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data: cid:; font-src data:"
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="{csp}"><base target="_blank"><style>{BASE_CSS}</style></head><body>{body}</body></html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(html: &str) -> Sanitized {
        sanitize(html, false)
    }

    #[test]
    fn removes_scripts_handlers_and_active_content() {
        let out = clean(
            r#"<p onclick="steal()">Bonjour</p><script>steal()</script><iframe src="https://x.fr"></iframe><form action="https://x.fr"><input></form><a href="javascript:steal()">lien</a><object data="x.swf"></object>"#,
        );
        assert!(out.html.contains("Bonjour"));
        for banned in [
            "onclick",
            "<script",
            "steal()",
            "<iframe",
            "<form",
            "<input",
            "javascript:",
            "<object",
        ] {
            assert!(!out.html.contains(banned), "{banned} dans {}", out.html);
        }
    }

    #[test]
    fn the_title_of_the_document_is_not_shown() {
        let out = clean(
            "<html><head><title>Echoes of Aincrad est en promotion</title></head><body><p>Corps</p></body></html>",
        );
        assert!(!out.html.contains("Echoes"), "{}", out.html);
        assert!(out.html.contains("Corps"));
    }

    #[test]
    fn the_background_of_the_body_fills_the_message() {
        let out = clean(
            r##"<html><body bgcolor="#1b2838" text="#c6d4df" style="margin:0;font-family:Arial"><p>Corps</p></body></html>"##,
        );
        assert!(
            out.html.starts_with(r##"<div class="thoda-body" style="background-color:#1b2838;color:#c6d4df;margin:0;font-family:Arial">"##),
            "{}",
            out.html
        );
        assert!(out.html.contains("<p>Corps</p>"));
        let injected =
            clean(r#"<body bgcolor="red;background:url(https://x.fr/t.gif)" style='a:"b'><p>x</p></body>"#);
        assert!(
            !injected.html.contains("x.fr") && !injected.html.contains(r#"a:"b"#),
            "{}",
            injected.html
        );
        assert!(!clean("<p>Sans fond</p>").html.contains("thoda-body"));
    }

    #[test]
    fn keeps_the_layout_of_mails() {
        let out = clean(
            r##"<style>.btn { color: red }</style><table width="600" cellpadding="0" bgcolor="#fff"><tr><td style="padding:8px" class="btn" align="center">Texte</td></tr></table>"##,
        );
        for kept in [
            ".btn { color: red }",
            "width=\"600\"",
            "cellpadding=\"0\"",
            "style=\"padding:8px\"",
            "class=\"btn\"",
            "align=\"center\"",
        ] {
            assert!(out.html.contains(kept), "{kept} absent de {}", out.html);
        }
    }

    #[test]
    fn blocks_remote_images_and_counts_them() {
        let html = r#"<img src="https://pixel.fr/t.gif" width="1"><img src="http://img.fr/a.png" srcset="https://img.fr/a2.png 2x"><img src="data:image/png;base64,AAAA"><img src="cid:logo@x">"#;
        let out = clean(html);
        assert_eq!(out.blocked_images, 2);
        assert_no_remote_source(&out.html);
        assert!(
            !out.html.contains("pixel.fr"),
            "un pixel de suivi disparaît : {}",
            out.html
        );
        assert!(
            out.html.contains("data:image/png"),
            "les images intégrées restent"
        );

        let loaded = sanitize(html, true);
        assert_eq!(loaded.blocked_images, 0);
        assert!(loaded.html.contains("https://pixel.fr/t.gif"));
    }

    #[test]
    fn counts_every_kind_of_remote_image_once_per_element() {
        let html = r#"<img srcset="https://a.fr/1.png 1x"><img srcset="https://b.fr/1.png 1x" src="https://b.fr/0.png"><img srcset="local.png 1x, https://c.fr/2.png 2x"><table background="https://d.fr/fond.png"><tr><td>x</td></tr></table>"#;
        let out = clean(html);
        assert_eq!(
            (out.blocked_images, out.blocked_backgrounds),
            (3, 1),
            "{}",
            out.html
        );
        assert_no_remote_source(&out.html);
        assert!(!out.html.contains("d.fr"), "{}", out.html);
        assert_eq!(sanitize(html, true).blocked_images, 0);
    }

    /// Aucune adresse distante ne reste là où le navigateur la chargerait.
    fn assert_no_remote_source(html: &str) {
        for attribute in [" src=\"http", " srcset=", " background="] {
            assert!(!html.contains(attribute), "{attribute} dans {html}");
        }
    }

    #[test]
    fn blocked_images_become_placeholders() {
        let out = clean(
            r#"<a href="https://exemple.fr"><img src="https://img.fr/a.png?x=1&amp;y=2" width="300" height="120" alt="Logo &quot;Thoda&quot;"></a><img srcset="https://img.fr/b.png 2x"><img src="https://pixel.fr/t.gif" width="1" height="1">"#,
        );
        assert_eq!(out.blocked_images, 3);
        assert_eq!(
            out.html.matches("class=\"thoda-image\"").count(),
            2,
            "{}",
            out.html
        );
        assert!(
            out.html.contains(">img.fr</span>"),
            "sans texte alternatif, le domaine : {}",
            out.html
        );
        assert!(
            out.html.contains("style=\"width:300px;height:120px\""),
            "{}",
            out.html
        );
        assert!(out.html.contains("Logo &quot;Thoda&quot;"), "{}", out.html);
        assert!(
            !out.html.contains("pixel.fr"),
            "un pixel de suivi disparaît : {}",
            out.html
        );
        assert_no_remote_source(&out.html);
        assert!(
            !sanitize(r#"<img src="https://img.fr/a.png">"#, true)
                .html
                .contains("thoda-image")
        );
    }

    #[test]
    fn placeholders_keep_the_size_and_style_of_their_image() {
        let out = clean(
            r#"<img src="https://img.fr/a.png" class="hero" style="display:block;width:100%;max-width:600px;height:auto"><img src="https://img.fr/b.png" width="240">"#,
        );
        assert!(out.html.contains(r#"class="thoda-image hero""#), "{}", out.html);
        assert!(
            out.html
                .contains(r#"style="min-height:96px;display:block;width:100%;max-width:600px;height:auto""#),
            "le style de l'image l'emporte, une hauteur minimale garde l'emplacement visible : {}",
            out.html
        );
        assert!(
            out.html.contains("style=\"width:240px;min-height:96px\""),
            "{}",
            out.html
        );
    }

    #[test]
    fn an_embedded_image_stays_and_only_its_remote_variants_go() {
        let out = clean(
            r#"<img src="data:image/png;base64,AAAA" srcset="https://img.fr/a2.png 2x"><img src="cid:logo@x" srcset="https://img.fr/b2.png 2x">"#,
        );
        assert_eq!(out.blocked_images, 0);
        assert!(!out.html.contains("thoda-image"), "{}", out.html);
        assert!(
            out.html.contains(r#"src="data:image/png;base64,AAAA""#)
                && out.html.contains(r#"src="cid:logo@x""#),
            "{}",
            out.html
        );
        assert_no_remote_source(&out.html);
    }

    #[test]
    fn counts_remote_backgrounds_apart_from_images() {
        let html = r#"<style>.hero{background-image:url("https://a.fr/fond.png")} .x{background:url(data:image/png;base64,AA)}</style><div style="background-image: url(https://b.fr/b.png)">x</div><table background="https://d.fr/t.png"><tr><td>y</td></tr></table><p>url(https://c.fr/texte)</p><img src="https://e.fr/i.png">"#;
        let out = clean(html);
        assert_eq!(
            out.blocked_backgrounds, 3,
            "fonds des styles et de l'attribut background"
        );
        assert_eq!(
            out.blocked_images, 1,
            "seules les images ont un emplacement à charger"
        );
        let loaded = sanitize(html, true);
        assert_eq!((loaded.blocked_images, loaded.blocked_backgrounds), (0, 0));
    }

    #[test]
    fn values_copied_into_a_placeholder_are_escaped() {
        assert_eq!(escape(r#"a"b<c>'d &amp; e"#), "a&quot;b&lt;c&gt;&#39;d &amp; e");
    }

    #[test]
    fn placeholder_values_cannot_inject_markup() {
        let out = clean(
            r#"<img src="https://img.fr/a.png" alt="<img src=x onerror=alert(1)><b>gras</b>" class="a&quot; onclick=&quot;x" style="width:10px"><img src="https://img.fr/b&quot;><script>x()</script>.png">"#,
        );
        assert!(
            !out.html.contains("<img src=x")
                && !out.html.contains("<b>gras")
                && !out.html.contains("<script"),
            "{}",
            out.html
        );
        assert!(!out.html.contains(r#"" onclick"#), "{}", out.html);
        assert!(
            out.html.contains("&lt;b&gt;gras&lt;/b&gt;"),
            "le texte reste lisible : {}",
            out.html
        );
    }

    #[test]
    fn links_keep_their_target() {
        let out = clean(r#"<a href="https://exemple.fr/page">page</a> <a href="mailto:a@b.fr">écrire</a>"#);
        assert!(out.html.contains(r#"href="https://exemple.fr/page""#));
        assert!(out.html.contains(r#"href="mailto:a@b.fr""#));
    }

    /// Résolu depuis l'appli, « //exemple.fr » deviendrait « tauri://exemple.fr » : le lien part en HTTPS.
    #[test]
    fn links_without_scheme_go_to_https() {
        for remote in [false, true] {
            let out = sanitize(
                r#"<a href=" //exemple.fr/page">page</a><a href="page.html">relatif</a>"#,
                remote,
            );
            assert!(
                out.html.contains(r#"href="https://exemple.fr/page""#),
                "{}",
                out.html
            );
            assert!(out.html.contains(r#"href="page.html""#), "{}", out.html);
        }
    }

    #[test]
    fn document_forbids_scripts_and_remote_loads_unless_allowed() {
        let blocked = document("<p>x</p>", false);
        assert!(blocked.contains("Content-Security-Policy"));
        assert!(blocked.contains("script-src 'none'"));
        assert!(!blocked.contains("img-src data: cid: https:"));
        let allowed = document("<p>x</p>", true);
        assert!(allowed.contains("img-src data: cid: https: http:"));
        assert!(allowed.contains("script-src 'none'"));
    }

    /// Sans script dans l'iframe, un lien ne s'ouvre qu'en demandant une nouvelle fenêtre : l'appli l'envoie au navigateur.
    #[test]
    fn document_links_ask_for_a_new_window() {
        for remote in [false, true] {
            assert!(
                document("<a href=\"https://exemple.fr\">x</a>", remote)
                    .contains(r#"<base target="_blank">"#)
            );
        }
    }
}
