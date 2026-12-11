//! Citations : ce qu'un message reprend d'autres messages (historique d'une réponse, message transféré) et sa signature, à replier à l'affichage et à tenir hors de la recherche.
//!
//! Trois couches : les marqueurs HTML des clients de messagerie ([`split_html`]), les heuristiques texte ([`split_text`]), puis la comparaison avec les messages du fil ([`quoted_messages`], [`unmarked_quote`]).

mod html;
#[cfg(test)]
mod tests;
mod text;

pub use html::{split_html, split_html_at};
pub use text::{forward_headers, split_text};

/// Nature de la partie citée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteKind {
    /// Historique d'une réponse.
    Reply,
    /// Message transféré.
    Forward,
}

/// Un message découpé : ce qu'il apporte, ce qu'il cite, sa signature. En texte ou en HTML selon la fonction qui l'a produit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Split {
    pub useful: String,
    pub quote: Option<(QuoteKind, String)>,
    pub signature: Option<String>,
}

/// Découpe d'un message en texte : sa partie texte si elle existe, sinon son HTML, dont les marqueurs sont plus sûrs que le texte qu'on en tire.
pub fn split_message(text_plain: Option<&str>, html: Option<&str>) -> Split {
    if let Some(text) = text_plain {
        return split_text(text);
    }
    let Some(html) = html else {
        return Split::default();
    };
    let split = split_html(html);
    if split.quote.is_none() && split.signature.is_none() {
        return split_text(&crate::to_text(html));
    }
    let text = |html: &str| crate::to_text(html).trim().to_owned();
    Split {
        useful: text(&split.useful),
        quote: split.quote.map(|(kind, quote)| (kind, text(&quote))),
        signature: split.signature.map(|s| text(&s)),
    }
}

/// En deçà, un message est trop court pour être reconnu dans une citation (« Ok », « Merci ! »).
const MIN_COMPARED: usize = 12;
/// En deçà, un message ne sert pas à retrouver une citation sans marqueur : le risque de faux positif est trop grand.
const MIN_UNMARKED: usize = 30;

/// Nombre de messages de `earlier` (corps utiles des messages précédents du fil) que la citation `quote` reprend.
pub fn quoted_messages(quote: &str, earlier: &[&str]) -> usize {
    let quote = normalize(quote);
    earlier
        .iter()
        .map(|text| normalize(text))
        .filter(|text| text.len() >= MIN_COMPARED && quote.contains(text.as_str()))
        .count()
}

/// Citation sans marqueur ni attribution : la fin du message, quand elle reprend exactement un message précédent du fil, avec les en-têtes qui la précèdent.
pub fn unmarked_quote(text: &str, earlier: &[&str]) -> Option<Split> {
    let lines: Vec<&str> = text.lines().collect();
    let normalized: Vec<String> = lines.iter().map(|l| normalize(l)).collect();
    let mut cut: Option<usize> = None;
    for message in earlier {
        let message = normalize(message);
        if message.len() < MIN_UNMARKED {
            continue;
        }
        // Il faut du texte nouveau avant ; la citation commence au début d'une ligne.
        let first_text = normalized.iter().position(|l| !l.is_empty())?;
        for i in first_text + 1..lines.len() {
            if normalized[i].is_empty() || !message.starts_with(normalized[i].as_str()) {
                continue;
            }
            let rest = normalized[i..]
                .iter()
                .filter(|l| !l.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            // Toute la fin doit être citée : un texte nouveau après la portion reconnue reste utile.
            if rest == message {
                cut = Some(cut.map_or(i, |c| c.min(i)));
                break;
            }
        }
    }
    let mut cut = cut?;
    // Les en-têtes ou l'attribution juste avant font partie de la citation.
    while cut > 0 && (lines[cut - 1].trim().is_empty() || text::introduces_quote(lines[cut - 1])) {
        cut -= 1;
    }
    let useful = text::join(&lines[..cut]);
    (!useful.is_empty()).then(|| Split {
        useful,
        quote: Some((QuoteKind::Reply, text::join(&lines[cut..]))),
        signature: None,
    })
}

/// Texte réduit à ses mots, en minuscules, sans les `>` des citations : pour comparer un message à sa citation, quelle que soit la mise en forme.
pub(super) fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.trim_start_matches(|c: char| c == '>' || c.is_whitespace());
        for c in line.chars() {
            if c.is_alphanumeric() {
                out.extend(c.to_lowercase());
            } else if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.truncate(out.trim_end().len());
    out
}
