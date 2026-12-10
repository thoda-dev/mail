//! Heuristiques texte : lignes `>`, attributions, séparateurs de transfert, blocs d'en-têtes Outlook, signatures.

use std::sync::LazyLock;

use regex::Regex;

use super::{QuoteKind, Split};

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("expression régulière valide")
}

/// « ---------- Forwarded message --------- », « Début du message réexpédié : »…
static FORWARD_SEPARATOR: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^(-{2,}\s*(forwarded message|message transf[ée]r[ée]|weitergeleitete nachricht|mensaje reenviado|messaggio inoltrato|doorgestuurd bericht)\s*-{2,}|(begin forwarded message|d[ée]but du message r[ée]exp[ée]di[ée]|anfang der weitergeleiteten nachricht|inicio del mensaje reenviado)\s*:?)\s*$",
    )
});
/// « -----Original Message----- », « ----- Message d'origine ----- »…
static REPLY_SEPARATOR: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^-{2,}\s*(original message|message d['’]origine|urspr[üu]ngliche nachricht|mensaje original|messaggio originale|oorspronkelijk bericht)\s*-{2,}\s*$",
    )
});
/// Fin d'une attribution : « … a écrit : », « … wrote: »…
static ATTRIBUTION: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)\b(wrote|a\s+[ée]crit|schrieb|escribi[óo]|ha\s+scritto|schreef|escreveu|skrev)\s*:\s*$")
});
/// Début d'une attribution coupée en deux lignes : « On Wed, Dec 10… », « Le mer. 10 déc… ».
static ATTRIBUTION_START: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(on|le|am|el|il|op|em|den)\s"));
static HEADER_FROM: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^[*_]{0,2}(from|de|von|da|van)\s*:[*_]{0,2}\s*\S"));
static HEADER_DATE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^[*_]{0,2}(sent|date|envoy[ée]|gesendet|enviado|inviato|datum|verzonden)\s*:")
});
static HEADER_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^[*_]{0,2}(subject|objet|betreff|asunto|oggetto|onderwerp)\s*:[*_]{0,2}\s*(.*)$")
});
/// Objet d'un message transféré : « Fwd: », « TR: »…
static FORWARD_SUBJECT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(fwd?|tr|fw|wg|enc|rv|doorst)\s*:"));
/// En-tête d'un message transféré : nom, valeur. Seuls les marqueurs de gras (`*From:*`) autour du nom sont retirés, pas la ponctuation de la valeur.
static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^[*_]{0,2}(from|de|von|date|sent|envoy[ée]|gesendet|to|[àa]|pour|an|cc|subject|objet|betreff|reply-to|r[ée]pondre [àa])\s*:[*_]{0,2}\s*(.*?)\s*$",
    )
});
/// Signature ajoutée par une appli mobile.
static MOBILE_SIGNATURE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^(sent from my|envoy[ée] de mon|envoy[ée] depuis|get outlook for|obtenir outlook pour|von meinem .* gesendet|enviado desde mi)",
    )
});

/// Au-delà, ce qui suit `-- ` n'est pas une signature.
const MAX_SIGNATURE_LINES: usize = 12;

/// Découpe un message en texte brut.
pub fn split_text(text: &str) -> Split {
    let lines: Vec<&str> = text.lines().collect();
    let Some(quote) = find_quote(&lines) else {
        let (end, signature) = signature(&lines);
        return Split {
            useful: join(&lines[..end]),
            quote: None,
            signature,
        };
    };
    let quote_end = quote.signature_below.unwrap_or(lines.len());
    let (end, signature) = match quote.signature_below {
        // Signature placée sous l'historique (option de Thunderbird, d'Outlook…).
        Some(delimiter) => (quote.start, Some(join(&lines[delimiter + 1..]))),
        None => signature(&lines[..quote.start]),
    };
    Split {
        useful: join(&lines[..end]),
        quote: Some((quote.kind, quote_text(&lines[quote.start..quote_end]))),
        signature,
    }
}

/// Partie citée d'un message en texte.
struct Found {
    start: usize,
    kind: QuoteKind,
    /// Délimiteur `-- ` d'une signature placée sous l'historique.
    signature_below: Option<usize>,
}

/// Partie citée et sa nature. `None` si rien n'est cité, ou si du texte nouveau suit un bloc cité (réponse intercalée).
fn find_quote(lines: &[&str]) -> Option<Found> {
    let found = |start, kind| Found {
        start,
        kind,
        signature_below: None,
    };
    for (i, line) in lines.iter().enumerate() {
        let line = line.trim();
        if FORWARD_SEPARATOR.is_match(line) {
            return Some(found(i, QuoteKind::Forward));
        }
        if REPLY_SEPARATOR.is_match(line) {
            return Some(found(i, QuoteKind::Reply));
        }
        if let Some(kind) = header_block(&lines[i..]) {
            // La ligne de soulignés qu'Outlook met avant ses en-têtes.
            let start = previous_text(lines, i)
                .filter(|&p| is_rule(lines[p]))
                .unwrap_or(i);
            return Some(found(start, kind));
        }
        if line.starts_with('>') {
            let signature_below = match after_quote(&lines[i + 1..]) {
                AfterQuote::NewText => return None,
                AfterQuote::Quote => None,
                AfterQuote::Signature(at) => Some(i + 1 + at),
            };
            return Some(Found {
                start: attribution_before(lines, i).unwrap_or(i),
                kind: QuoteKind::Reply,
                signature_below,
            });
        }
    }
    None
}

/// Ce qui suit la première ligne d'un bloc cité.
enum AfterQuote {
    /// Rien d'autre que de la citation jusqu'à la fin.
    Quote,
    /// Du texte nouveau : une réponse intercalée.
    NewText,
    /// Une signature, à cet indice, et rien après elle.
    Signature(usize),
}

fn after_quote(after: &[&str]) -> AfterQuote {
    for (i, line) in after.iter().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('>') {
            continue;
        }
        if FORWARD_SEPARATOR.is_match(line)
            || REPLY_SEPARATOR.is_match(line)
            || header_block(&after[i..]).is_some()
        {
            return AfterQuote::Quote;
        }
        // Une attribution d'un bloc cité plus bas n'est pas du texte nouveau.
        if ATTRIBUTION.is_match(line)
            && after[i + 1..]
                .iter()
                .find(|l| !l.trim().is_empty())
                .is_some_and(|l| l.trim_start().starts_with('>'))
        {
            continue;
        }
        if line == "--" && is_signature(&after[i + 1..]) {
            return AfterQuote::Signature(i);
        }
        return AfterQuote::NewText;
    }
    AfterQuote::Quote
}

/// Ce qui suit un délimiteur `-- ` est une signature : quelques lignes, sans citation.
fn is_signature(after: &[&str]) -> bool {
    let lines: Vec<&str> = after.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    (1..=MAX_SIGNATURE_LINES).contains(&lines.len()) && !lines.iter().any(|l| l.starts_with('>'))
}

/// Bloc d'en-têtes De / Envoyé / Objet en tête de `lines` ; un objet « TR: » ou « Fwd: » en fait un transfert.
pub(super) fn header_block(lines: &[&str]) -> Option<QuoteKind> {
    if !HEADER_FROM.is_match(lines.first()?.trim()) {
        return None;
    }
    let mut dated = false;
    let mut subject = None;
    for line in lines.iter().skip(1).take(8) {
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        dated |= HEADER_DATE.is_match(line);
        if let Some(found) = HEADER_SUBJECT.captures(line) {
            subject = Some(found.get(2).map_or("", |m| m.as_str()).to_owned());
        }
    }
    let subject = subject.filter(|_| dated)?;
    Some(if FORWARD_SUBJECT.is_match(subject.trim()) {
        QuoteKind::Forward
    } else {
        QuoteKind::Reply
    })
}

/// Ligne d'attribution (sur une ou deux lignes) juste avant le bloc cité qui commence à `first`.
fn attribution_before(lines: &[&str], first: usize) -> Option<usize> {
    let p = previous_text(lines, first)?;
    if !ATTRIBUTION.is_match(lines[p].trim()) {
        return None;
    }
    let wrapped = p > 0
        && !lines[p - 1].trim().is_empty()
        && ATTRIBUTION_START.is_match(lines[p - 1].trim())
        && !ATTRIBUTION_START.is_match(lines[p].trim());
    Some(if wrapped { p - 1 } else { p })
}

/// La ligne introduit une citation : attribution, séparateur ou en-tête.
pub(super) fn introduces_quote(line: &str) -> bool {
    let line = line.trim();
    ATTRIBUTION.is_match(line)
        || FORWARD_SEPARATOR.is_match(line)
        || REPLY_SEPARATOR.is_match(line)
        || HEADER.is_match(line)
        || is_rule(line)
}

/// Nature d'une citation d'après son début : un transfert s'annonce par son séparateur ou par l'objet de ses en-têtes.
pub(super) fn kind_of(quote: &str) -> QuoteKind {
    let lines: Vec<&str> = quote.lines().filter(|l| !l.trim().is_empty()).take(6).collect();
    for (i, line) in lines.iter().enumerate() {
        if FORWARD_SEPARATOR.is_match(line.trim()) || header_block(&lines[i..]) == Some(QuoteKind::Forward) {
            return QuoteKind::Forward;
        }
    }
    QuoteKind::Reply
}

/// Le texte est un séparateur de citation à lui seul.
pub(super) fn is_separator(text: &str) -> bool {
    let text = text.trim();
    FORWARD_SEPARATOR.is_match(text) || REPLY_SEPARATOR.is_match(text)
}

/// Le texte se termine par une attribution.
pub(super) fn is_attribution(text: &str) -> bool {
    ATTRIBUTION.is_match(text.trim())
}

/// La ligne ouvre une attribution coupée en deux (« On Wed, Dec 10… »).
pub(super) fn is_attribution_start(line: &str) -> bool {
    ATTRIBUTION_START.is_match(line.trim())
}

/// Signature à la fin de la partie utile : après le délimiteur `-- `, ou la ligne d'une appli mobile. Renvoie la fin du texte utile et la signature.
fn signature(lines: &[&str]) -> (usize, Option<String>) {
    if let Some(d) = lines.iter().rposition(|l| l.trim_end() == "--")
        && is_signature(&lines[d + 1..])
    {
        return (d, Some(join(&lines[d + 1..])));
    }
    if let Some(last) = lines.iter().rposition(|l| !l.trim().is_empty())
        && MOBILE_SIGNATURE.is_match(lines[last].trim())
    {
        return (last, Some(lines[last].trim().to_owned()));
    }
    (lines.len(), None)
}

/// En-têtes d'un message transféré (nom, valeur) et son corps.
pub fn forward_headers(quote: &str) -> (Vec<(String, String)>, String) {
    let lines: Vec<&str> = quote.lines().collect();
    let mut i = 0;
    while i < lines.len() && (lines[i].trim().is_empty() || is_separator(lines[i]) || is_rule(lines[i])) {
        i += 1;
    }
    let mut headers = Vec::new();
    while let Some(found) = lines.get(i).and_then(|l| HEADER.captures(l.trim())) {
        let name = found.get(1).map_or("", |m| m.as_str()).to_owned();
        let value = found.get(2).map_or("", |m| m.as_str()).to_owned();
        headers.push((name, value));
        i += 1;
    }
    (headers, join(&lines[i..]))
}

/// Texte de la citation, sans la ligne de soulignés qui précède les en-têtes d'Outlook.
fn quote_text(lines: &[&str]) -> String {
    let start = lines
        .iter()
        .position(|l| !l.trim().is_empty() && !is_rule(l))
        .unwrap_or(lines.len());
    join(&lines[start..])
}

/// Ligne de soulignés d'Outlook.
fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.len() >= 8 && line.chars().all(|c| c == '_')
}

fn previous_text(lines: &[&str], before: usize) -> Option<usize> {
    lines[..before].iter().rposition(|l| !l.trim().is_empty())
}

pub(super) fn join(lines: &[&str]) -> String {
    lines.join("\n").trim().to_owned()
}
