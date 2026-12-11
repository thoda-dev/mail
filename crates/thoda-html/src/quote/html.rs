//! Marqueurs HTML des clients de messagerie : Gmail, Apple Mail, Outlook, Thunderbird, Proton, Yahoo. Le document est découpé en arbre : la citation part de son marqueur et va jusqu'à la fin du message.

use std::rc::Rc;

use html5ever::serialize::{SerializeOpts, TraversalScope, serialize};
use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, parse_document};
use markup5ever_rcdom::{Handle, NodeData, RcDom, SerializableHandle};

use super::text::{header_block, is_attribution, is_attribution_start, is_separator, kind_of};
use super::{QuoteKind, Split, normalize};

/// Classes des blocs cités : ce qui les suit n'appartient pas à la citation.
const QUOTE_CLASSES: &[&str] = &[
    "gmail_quote",
    "gmail_quote_container",
    "protonmail_quote",
    "yahoo_quoted",
    "moz-cite-prefix",
    crate::compose::QUOTE_CLASS,
];
/// Au-delà, ce qui ressemble à une signature n'en est pas une.
const MAX_SIGNATURE_TEXT: usize = 1000;

/// Début de la citation, et si c'est un bloc cité (après lequel du texte nouveau signale une réponse intercalée) ou un en-tête (tout ce qui suit est cité).
struct Cut {
    start: Handle,
    block: bool,
    forward: bool,
}

/// Découpe un message HTML. Le HTML est rendu tel quel s'il ne cite rien et n'a pas de signature reconnue.
pub fn split_html(html: &str) -> Split {
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    let Some(body) = find(&dom.document, &|n| tag(n) == Some("body")) else {
        return unchanged(html);
    };

    let mut signature_below = None;
    let quote = find_quote(&body).and_then(|cut| {
        let mut nodes = following(&cut.start, &body);
        if cut.block {
            // Après un bloc cité, seule une signature peut suivre (placée sous l'historique) ; tout autre texte est une réponse intercalée.
            let rest = &nodes[1..];
            let signature = rest.iter().position(starts_signature);
            let before = signature.map_or(rest, |i| &rest[..i]);
            // Un bloc marqué est la signature à lui seul ; après un `-- `, les blocs suivants en font partie.
            let after = match signature {
                Some(i) if marks_signature(&rest[i]) => &rest[i + 1..],
                _ => &rest[..0],
            };
            if before.iter().any(has_new_text) || after.iter().any(has_new_text) {
                return None;
            }
            if let Some(i) = signature {
                let below = nodes.split_off(1 + i);
                // Un long texte, ou une autre citation, après le délimiteur : c'est une réponse sous la citation, pas une signature.
                if !short_enough(&below) || below.iter().any(contains_quote) {
                    return None;
                }
                signature_below = Some(below);
            }
        }
        Some((cut.forward, nodes))
    });
    if let Some((_, nodes)) = &quote {
        nodes.iter().for_each(detach);
    }
    let signature = signature_below.or_else(|| {
        find_signature(&body)
            .map(|(start, delimited)| {
                // Un bloc marqué comme signature est pris seul ; après un `-- `, la signature va jusqu'à la fin.
                if delimited {
                    following(&start, &body)
                } else {
                    vec![start]
                }
            })
            // Rien de cité après une signature délimitée : sinon ce qui suit est une réponse intercalée, pas la signature.
            .filter(|nodes| !nodes.iter().any(contains_quote))
            .filter(|nodes| short_enough(nodes))
    });
    if let Some(nodes) = &signature {
        nodes.iter().for_each(detach);
    }
    if quote.is_none() && signature.is_none() {
        return unchanged(html);
    }

    // Les feuilles de style du message valent aussi pour ses parties repliées.
    let mut styles = Vec::new();
    collect(&dom.document, &|n| tag(n) == Some("style"), &mut styles);
    let styles = serialize_nodes(&styles);
    Split {
        useful: serialize_children(&dom.document),
        quote: quote.map(|(forward, nodes)| {
            let html = serialize_nodes(&nodes);
            let kind = if forward {
                QuoteKind::Forward
            } else {
                kind_of(&crate::to_text(&html))
            };
            (kind, format!("{styles}{html}"))
        }),
        signature: signature.map(|nodes| format!("{styles}{}", serialize_nodes(&nodes))),
    }
}

/// Découpe un HTML là où commence `quote`, citation trouvée dans son texte par comparaison avec le fil (sans marqueur). `None` si la fin du HTML n'est pas exactement cette citation.
pub fn split_html_at(html: &str, quote: &str) -> Option<Split> {
    let target = normalize(quote);
    if target.is_empty() {
        return None;
    }
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    let body = find(&dom.document, &|n| tag(n) == Some("body"))?;
    let mut texts = Vec::new();
    walk(&body, &mut |n| match &n.data {
        NodeData::Element { .. } if matches!(tag(n), Some("style" | "script")) => Walk::Skip,
        NodeData::Text { .. } => {
            texts.push(n.clone());
            Walk::Continue
        }
        _ => Walk::Continue,
    });
    for node in texts {
        let NodeData::Text { contents } = &node.data else {
            continue;
        };
        let start = normalize(&contents.borrow());
        if start.is_empty() || !target.starts_with(start.as_str()) {
            continue;
        }
        let cut = block_start(&node, &body);
        let nodes = following(&cut, &body);
        // Une image après la citation (une capture en réponse) n'apparaît pas dans le texte comparé : elle reste utile.
        if normalize(&crate::to_text(&serialize_nodes(&nodes))) != target || nodes.iter().any(contains_visual)
        {
            continue;
        }
        nodes.iter().for_each(detach);
        let mut styles = Vec::new();
        collect(&dom.document, &|n| tag(n) == Some("style"), &mut styles);
        return Some(Split {
            useful: serialize_children(&dom.document),
            quote: Some((
                QuoteKind::Reply,
                format!("{}{}", serialize_nodes(&styles), serialize_nodes(&nodes)),
            )),
            signature: None,
        });
    }
    None
}

fn unchanged(html: &str) -> Split {
    Split {
        useful: html.to_owned(),
        ..Split::default()
    }
}

/// Premier marqueur de citation, dans l'ordre du document.
fn find_quote(body: &Handle) -> Option<Cut> {
    let mut found = None;
    walk(body, &mut |node| {
        if Rc::ptr_eq(node, body) {
            return Walk::Continue;
        }
        let cut = match &node.data {
            NodeData::Element { .. } => element_cut(node),
            NodeData::Text { contents } if is_separator(&contents.borrow()) => Some(Cut {
                start: block_start(node, body),
                block: false,
                forward: false,
            }),
            _ => None,
        };
        match cut {
            Some(cut) => {
                found = Some(cut);
                Walk::Stop
            }
            None => Walk::Continue,
        }
    });
    found
}

fn element_cut(node: &Handle) -> Option<Cut> {
    let name = tag(node)?;
    let cut = |block, forward| {
        Some(Cut {
            start: node.clone(),
            block,
            forward,
        })
    };
    if name == "blockquote" && attr(node, "type").is_some_and(|t| t.eq_ignore_ascii_case("cite")) {
        // Une attribution juste avant fait partie de la citation (Apple Mail la met dedans, d'autres juste avant).
        let start = previous_sibling(node)
            .and_then(|p| attribution_start(&p))
            .unwrap_or_else(|| node.clone());
        return Some(Cut {
            start,
            block: true,
            forward: false,
        });
    }
    if has_class(node, QUOTE_CLASSES) {
        return cut(true, false);
    }
    if has_class(node, &["moz-forward-container"]) {
        return cut(false, true);
    }
    if attr(node, "id").is_some_and(|id| id.ends_with("divRplyFwdMsg") || id.ends_with("appendonsend")) {
        return cut(false, false);
    }
    // Outlook : un bloc qui commence par De / Envoyé / Objet.
    if matches!(name, "div" | "p") {
        let text = text_of(node);
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        if header_block(&lines).is_some() {
            return cut(false, false);
        }
    }
    None
}

/// Début de l'attribution que contient `node`, juste avant un bloc cité : le bloc entier s'il n'a qu'elle, sinon sa dernière ligne, pour que le texte nouveau qui la précède reste utile.
fn attribution_start(node: &Handle) -> Option<Handle> {
    let text = text_of(node);
    if !is_attribution(&text) {
        return None;
    }
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let alone = lines.len() == 1 || (lines.len() == 2 && is_attribution_start(lines[0]));
    if alone {
        return Some(node.clone());
    }
    // Le dernier texte du bloc porte l'attribution.
    let mut last = None;
    walk(node, &mut |n| {
        if let NodeData::Text { contents } = &n.data
            && !contents.borrow().trim().is_empty()
        {
            last = Some(n.clone());
        }
        Walk::Continue
    });
    last.filter(|t| match &t.data {
        NodeData::Text { contents } => is_attribution(&contents.borrow()),
        _ => false,
    })
}

/// Premier marqueur de signature de la partie utile : un bloc marqué (`false`) ou le délimiteur `-- ` (`true`).
fn find_signature(body: &Handle) -> Option<(Handle, bool)> {
    let mut found = None;
    walk(body, &mut |node| {
        let start = match &node.data {
            NodeData::Element { .. } => marks_signature(node).then(|| (node.clone(), false)),
            NodeData::Text { contents } if contents.borrow().trim_end() == "--" => {
                Some((block_start(node, body), true))
            }
            _ => None,
        };
        match start {
            Some(start) => {
                found = Some(start);
                Walk::Stop
            }
            None => Walk::Continue,
        }
    });
    found
}

/// Assez court pour une signature.
fn short_enough(nodes: &[Handle]) -> bool {
    let text: String = nodes
        .iter()
        .map(|n| crate::to_text(&serialize_nodes(std::slice::from_ref(n))))
        .collect();
    text.len() <= MAX_SIGNATURE_TEXT
}

/// Bloc marqué comme signature par le client de messagerie.
fn marks_signature(node: &Handle) -> bool {
    has_class(
        node,
        &[
            "gmail_signature",
            "moz-signature",
            crate::compose::SIGNATURE_CLASS,
        ],
    ) || attr(node, "data-smartmail").as_deref() == Some("gmail_signature")
        || attr(node, "id").is_some_and(|id| id == "Signature" || id.ends_with("_Signature"))
}

/// Le nœud commence une signature : bloc marqué, ou texte qui s'ouvre sur le délimiteur `-- `.
fn starts_signature(node: &Handle) -> bool {
    if marks_signature(node) {
        return true;
    }
    let text = match &node.data {
        NodeData::Text { contents } => contents.borrow().to_string(),
        NodeData::Element { .. } => text_of(node),
        _ => return false,
    };
    text.trim_start()
        .lines()
        .next()
        .is_some_and(|first| first.trim_end() == "--")
}

/// Ce qui commence au texte `node` : son bloc s'il en est le premier contenu, sinon le texte lui-même.
fn block_start(node: &Handle, body: &Handle) -> Handle {
    let Some(parent) = parent(node) else {
        return node.clone();
    };
    if Rc::ptr_eq(&parent, body) {
        return node.clone();
    }
    let children = parent.children.borrow();
    let first = children.iter().take_while(|c| !Rc::ptr_eq(c, node)).all(is_blank);
    if first { parent.clone() } else { node.clone() }
}

/// `start` et tout ce qui le suit dans le document, jusqu'à la fin de `root`.
fn following(start: &Handle, root: &Handle) -> Vec<Handle> {
    let mut nodes = vec![start.clone()];
    let mut current = start.clone();
    while let Some(parent) = parent(&current) {
        {
            let children = parent.children.borrow();
            if let Some(i) = children.iter().position(|c| Rc::ptr_eq(c, &current)) {
                nodes.extend(children[i + 1..].iter().cloned());
            }
        }
        if Rc::ptr_eq(&parent, root) {
            break;
        }
        current = parent;
    }
    nodes
}

/// Le nœud est ou contient un marqueur de citation.
fn contains_quote(node: &Handle) -> bool {
    let mut found = false;
    walk(node, &mut |n| {
        if element_cut(n).is_some() {
            found = true;
            Walk::Stop
        } else {
            Walk::Continue
        }
    });
    found
}

/// Du texte ou une image hors de tout bloc cité : une réponse intercalée.
fn has_new_text(node: &Handle) -> bool {
    let mut found = false;
    walk(node, &mut |n| match &n.data {
        NodeData::Element { .. } if element_cut(n).is_some_and(|c| c.block) => Walk::Skip,
        NodeData::Element { .. } if tag(n) == Some("style") => Walk::Skip,
        // Une image (une capture en réponse…) compte comme du texte ; un pixel de suivi, non.
        NodeData::Element { .. } if is_visual(n) => {
            found = true;
            Walk::Stop
        }
        NodeData::Text { contents } if !contents.borrow().trim().is_empty() => {
            found = true;
            Walk::Stop
        }
        _ => Walk::Continue,
    });
    found
}

/// Le nœud est ou contient un contenu visuel.
fn contains_visual(node: &Handle) -> bool {
    let mut found = false;
    walk(node, &mut |n| {
        if is_visual(n) {
            found = true;
            Walk::Stop
        } else {
            Walk::Continue
        }
    });
    found
}

/// Contenu visuel : image, dessin, vidéo. Une image de 2 px ou moins est un pixel de suivi.
fn is_visual(node: &Handle) -> bool {
    match tag(node) {
        Some("svg" | "video" | "picture" | "canvas" | "object" | "embed") => true,
        Some("img") => !["width", "height"].iter().any(|side| {
            attr(node, side)
                .and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok())
                .is_some_and(|n| n <= 2.0)
        }),
        _ => false,
    }
}

enum Walk {
    Continue,
    Skip,
    Stop,
}

/// Parcours dans l'ordre du document. Renvoie `false` si le parcours a été arrêté.
fn walk(node: &Handle, visit: &mut impl FnMut(&Handle) -> Walk) -> bool {
    match visit(node) {
        Walk::Stop => return false,
        Walk::Skip => return true,
        Walk::Continue => {}
    }
    let children = node.children.borrow().clone();
    children.iter().all(|child| walk(child, visit))
}

fn find(root: &Handle, test: &impl Fn(&Handle) -> bool) -> Option<Handle> {
    let mut found = None;
    walk(root, &mut |n| {
        if test(n) {
            found = Some(n.clone());
            Walk::Stop
        } else {
            Walk::Continue
        }
    });
    found
}

fn collect(root: &Handle, test: &impl Fn(&Handle) -> bool, into: &mut Vec<Handle>) {
    walk(root, &mut |n| {
        if test(n) {
            into.push(n.clone());
            Walk::Skip
        } else {
            Walk::Continue
        }
    });
}

/// Texte d'un élément, une ligne par bloc et par `<br>`.
fn text_of(node: &Handle) -> String {
    fn push(node: &Handle, out: &mut String) {
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, .. } => {
                let name = name.local.as_ref();
                if name == "br" {
                    out.push('\n');
                    return;
                }
                if matches!(name, "style" | "script" | "head" | "title") {
                    return;
                }
                let block = matches!(
                    name,
                    "div"
                        | "p"
                        | "blockquote"
                        | "tr"
                        | "li"
                        | "table"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "pre"
                        | "hr"
                );
                if block {
                    out.push('\n');
                }
                for child in node.children.borrow().iter() {
                    push(child, out);
                }
                if block {
                    out.push('\n');
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    push(node, &mut out);
    out
}

fn tag(node: &Handle) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.as_ref()),
        _ => None,
    }
}

fn attr(node: &Handle, name: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &node.data else {
        return None;
    };
    attrs
        .borrow()
        .iter()
        .find(|a| &*a.name.local == name)
        .map(|a| a.value.to_string())
}

fn has_class(node: &Handle, classes: &[&str]) -> bool {
    attr(node, "class").is_some_and(|value| value.split_whitespace().any(|c| classes.contains(&c)))
}

fn parent(node: &Handle) -> Option<Handle> {
    let weak = node.parent.take();
    let parent = weak.as_ref().and_then(|w| w.upgrade());
    node.parent.set(weak);
    parent
}

fn previous_sibling(node: &Handle) -> Option<Handle> {
    let parent = parent(node)?;
    let children = parent.children.borrow();
    let i = children.iter().position(|c| Rc::ptr_eq(c, node))?;
    children[..i].iter().rev().find(|c| !is_blank(c)).cloned()
}

/// Espace ou saut de ligne seul : ne compte pas comme contenu.
fn is_blank(node: &Handle) -> bool {
    match &node.data {
        NodeData::Text { contents } => contents.borrow().trim().is_empty(),
        NodeData::Element { .. } => tag(node) == Some("br"),
        NodeData::Comment { .. } => true,
        _ => false,
    }
}

fn detach(node: &Handle) {
    if let Some(parent) = parent(node) {
        parent.children.borrow_mut().retain(|c| !Rc::ptr_eq(c, node));
    }
    node.parent.set(None);
}

fn serialize_nodes(nodes: &[Handle]) -> String {
    let mut out = Vec::new();
    for node in nodes {
        let opts = SerializeOpts {
            traversal_scope: TraversalScope::IncludeNode,
            ..SerializeOpts::default()
        };
        let _ = serialize(&mut out, &SerializableHandle::from(node.clone()), opts);
    }
    String::from_utf8(out).unwrap_or_default()
}

fn serialize_children(node: &Handle) -> String {
    let mut out = Vec::new();
    let _ = serialize(
        &mut out,
        &SerializableHandle::from(node.clone()),
        SerializeOpts::default(),
    );
    String::from_utf8(out).unwrap_or_default()
}
