//! HTML des messages : assaini (sans script ni image distante par défaut) puis enveloppé dans un document à afficher dans une iframe sandboxée.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ammonia::Builder;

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

/// Retire scripts, formulaires, contenus actifs et gestionnaires d'événements. Sans `remote_images`, les images distantes sont retirées et comptées.
pub fn sanitize(html: &str, remote_images: bool) -> Sanitized {
    let blocked = Arc::new(AtomicUsize::new(0));
    let counter = blocked.clone();
    // Une image dont `src` et `srcset` sont retirés compte une fois : le marqueur ajouté en fin d'`<img>` clôt son décompte.
    let img_blocked = AtomicBool::new(false);
    let html = Builder::default()
        // Les mails reposent sur leurs feuilles de style ; la CSP du document les empêche de charger quoi que ce soit.
        .rm_clean_content_tags(["style"])
        .add_tags(["style", "center", "font"])
        .add_generic_attributes(LAYOUT_ATTRIBUTES)
        .add_tag_attributes("img", ["srcset"])
        .add_url_schemes(["cid", "data"])
        .set_tag_attribute_value("img", END_OF_IMG, "")
        .attribute_filter(move |element, attribute, value| {
            if attribute == END_OF_IMG {
                if img_blocked.swap(false, Ordering::Relaxed) {
                    counter.fetch_add(1, Ordering::Relaxed);
                }
                return None;
            }
            // Les images des styles restent : la CSP les bloque, il suffit de les compter.
            if attribute == "style" && !remote_images {
                counter.fetch_add(remote_css_urls(value), Ordering::Relaxed);
            }
            let remote = match attribute {
                "srcset" => value.split(',').any(is_remote),
                "src" | "background" => is_remote(value),
                _ => false,
            };
            if remote_images || !remote {
                return Some(Cow::Borrowed(value));
            }
            if element == "img" {
                img_blocked.store(true, Ordering::Relaxed);
            } else if attribute == "background" {
                counter.fetch_add(1, Ordering::Relaxed);
            }
            None
        })
        .clean(html)
        .to_string();
    let in_style_sheets = if remote_images {
        0
    } else {
        style_sheets(&html).map(remote_css_urls).sum()
    };
    Sanitized {
        blocked_images: blocked.load(Ordering::Relaxed) + in_style_sheets,
        html,
    }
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

/// Attribut ajouté en dernier à chaque `<img>`, puis retiré : il marque la fin de ses attributs.
const END_OF_IMG: &str = "data-thoda-end";

fn is_remote(value: &str) -> bool {
    let value = value.trim_start().to_ascii_lowercase();
    value.starts_with("http:") || value.starts_with("https:") || value.starts_with("//")
}

/// Texte d'un corps HTML : sans `<head>`, `<style>` ni `<script>`, entités décodées.
pub fn to_text(html: &str) -> String {
    mail_parser::decoders::html::html_to_text(html)
}

const BASE_CSS: &str = "html{color-scheme:light}body{margin:0;padding:16px;font:14px/1.5 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;color:#18181b;background:#fff;overflow-wrap:anywhere}img{max-width:100%;height:auto}table{max-width:100%}a{color:#4338ca}";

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
        assert!(!out.html.contains("pixel.fr"), "{}", out.html);
        assert!(!out.html.contains("img.fr"), "{}", out.html);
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
        for host in ["a.fr", "b.fr", "c.fr", "d.fr"] {
            assert!(!out.html.contains(host), "{host} dans {}", out.html);
        }
        assert!(!out.html.contains("data-thoda"), "{}", out.html);
        assert_eq!(sanitize(html, true).blocked_images, 0);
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
