//! HTML des messages : assaini (sans script ni image distante par défaut) puis enveloppé dans un document à afficher dans une iframe sandboxée.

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
    /// Images distantes retirées (pixels de suivi compris), à charger sur demande.
    pub blocked_images: usize,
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

/// Retire scripts, formulaires, contenus actifs et gestionnaires d'événements. Sans `remote_images`, les images distantes sont comptées et remplacées par des emplacements à charger un à un (voir [`placeholders`]).
pub fn sanitize(html: &str, remote_images: bool) -> Sanitized {
    let blocked = Arc::new(AtomicUsize::new(0));
    let counter = blocked.clone();
    let html = Builder::default()
        // Les mails reposent sur leurs feuilles de style ; la CSP du document les empêche de charger quoi que ce soit.
        .rm_clean_content_tags(["style"])
        .add_tags(["style", "center", "font"])
        .add_generic_attributes(LAYOUT_ATTRIBUTES)
        .add_tag_attributes("img", ["srcset", "alt"])
        .add_url_schemes(["cid", "data"])
        .attribute_filter(move |_, attribute, value| {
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
        .clean(html)
        .to_string();
    if remote_images {
        return Sanitized {
            html,
            blocked_images: 0,
        };
    }
    let (html, images) = placeholders(&html);
    let in_style_sheets: usize = style_sheets(&html).map(remote_css_urls).sum();
    Sanitized {
        blocked_images: blocked.load(Ordering::Relaxed) + images + in_style_sheets,
        html,
    }
}

/// Remplace chaque `<img>` distante d'un HTML assaini par un emplacement inerte qui garde son adresse : le drawer la charge au clic, sans rien d'autre. Les pixels de suivi disparaissent. Renvoie aussi le nombre d'images retirées.
fn placeholders(html: &str) -> (String, usize) {
    let mut count = 0;
    let rewritten = rewrite_str(
        html,
        RewriteStrSettings::new().append_element_content_handler(element!("img", |el| {
                let src = el.get_attribute("src");
                if src.as_deref().is_some_and(|v| !v.trim().is_empty() && !is_remote(v)) {
                    // Image intégrée (`data:`, `cid:`) : elle reste, seules ses variantes distantes partent.
                    if el.get_attribute("srcset").is_some_and(|set| set.split(',').any(is_remote)) {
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
                if [&width, &height].iter().any(|l| l.as_deref().is_some_and(is_tiny)) {
                    el.remove();
                    return Ok(());
                }
                let url = if url.starts_with("//") { format!("https:{url}") } else { url };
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
                el.replace(
                    &format!(
                        r#"<span class="{classes}" role="button" tabindex="0" title="Image distante bloquée : cliquer pour la charger" data-thoda-src="{url}" data-thoda-alt="{alt}" data-thoda-width="{w}" data-thoda-height="{h}" data-thoda-style="{style}" data-thoda-class="{class}" style="{placeholder_style}">{label}</span>"#,
                        classes = format!("thoda-image {class}").trim_end(),
                        alt = alt.unwrap_or_default(),
                        w = el.get_attribute("width").unwrap_or_default(),
                        h = el.get_attribute("height").unwrap_or_default(),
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

const BASE_CSS: &str = "html{color-scheme:light}body{margin:0;padding:16px;font:14px/1.5 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;color:#18181b;background:#fff;overflow-wrap:anywhere}img{max-width:100%;height:auto}.thoda-image{display:inline-flex;align-items:center;justify-content:center;box-sizing:border-box;max-width:100%;min-width:48px;min-height:32px;padding:4px 8px;overflow:hidden;vertical-align:middle;border:1px dashed #d4d4d8;border-radius:4px;background:repeating-linear-gradient(-45deg,rgba(24,24,27,.08) 0 1px,transparent 1px 7px);color:#71717a;font:12px/1.3 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;text-align:center;word-break:break-all;opacity:.75;cursor:pointer}.thoda-image:hover,.thoda-image:focus-visible{opacity:1;border-color:#a1a1aa;outline:none}.thoda-image[data-thoda-loading]{cursor:progress;opacity:.5}table{max-width:100%}a{color:#4338ca}";

/// Document complet pour l'iframe : aucun script, et rien de distant sans `remote_content`.
pub fn document(body: &str, remote_content: bool) -> String {
    let csp = if remote_content {
        "default-src 'none'; script-src 'none'; style-src 'unsafe-inline' https:; img-src data: cid: https: http:; font-src data: https:"
    } else {
        "default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data: cid:; font-src data:"
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="{csp}"><style>{BASE_CSS}</style></head><body>{body}</body></html>"#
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
        assert_eq!(out.blocked_images, 4, "{}", out.html);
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
    fn blocked_images_become_placeholders_loadable_one_by_one() {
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
            out.html
                .contains(r#"data-thoda-src="https://img.fr/a.png?x=1&amp;y=2""#),
            "{}",
            out.html
        );
        assert!(
            out.html.contains(r#"data-thoda-src="https://img.fr/b.png""#),
            "{}",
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
            out.html
                .contains(r#"data-thoda-style="display:block;width:100%;max-width:600px;height:auto""#),
            "{}",
            out.html
        );
        assert!(out.html.contains(r#"data-thoda-class="hero""#), "{}", out.html);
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
    fn counts_remote_images_in_styles() {
        let html = r#"<style>.hero{background-image:url("https://a.fr/fond.png")} .x{background:url(data:image/png;base64,AA)}</style><div style="background-image: url(https://b.fr/b.png)">x</div><div style="color:red">y</div><p>url(https://c.fr/texte)</p>"#;
        assert_eq!(clean(html).blocked_images, 2);
        assert_eq!(sanitize(html, true).blocked_images, 0);
    }

    #[test]
    fn links_keep_their_target() {
        let out = clean(r#"<a href="https://exemple.fr/page">page</a> <a href="mailto:a@b.fr">écrire</a>"#);
        assert!(out.html.contains(r#"href="https://exemple.fr/page""#));
        assert!(out.html.contains(r#"href="mailto:a@b.fr""#));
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
}
