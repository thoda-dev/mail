//! Outils de regroupement en fils.
//!
//! Le rattachement principal se fait par `Message-ID`, `In-Reply-To` et
//! `References` (dans le cache local). L'objet normalisé sert de repli.

/// Préfixes de réponse et de transfert, dans plusieurs langues.
const PREFIXES: &[&str] = &[
    "re", "fw", "fwd", "tr", "trans", "aw", "wg", "sv", "vs", "rif", "r", "res", "enc", "antw", "doorst",
    "odp", "ynt",
];

/// Normalise un objet pour la comparaison : retire les préfixes
/// (« Re: », « TR : », « Fwd[2]: »…), les espaces superflus et la casse.
pub fn normalize_subject(subject: &str) -> String {
    let mut s = subject.trim();
    while let Some(rest) = strip_prefix(s) {
        s = rest.trim_start();
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// L'objet commence par un préfixe de réponse ou de transfert (« Re: », « TR : »…).
/// Une simple différence de casse ou d'espaces n'en est pas un.
pub fn has_reply_prefix(subject: &str) -> bool {
    strip_prefix(subject.trim()).is_some()
}

fn strip_prefix(s: &str) -> Option<&str> {
    // Le mot avant ':' doit être un préfixe connu, éventuellement suivi de [n] ou (n).
    let colon = s.find([':', '：'])?;
    let head = s[..colon].trim_end();
    let word = head
        .trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '[' | ']' | '(' | ')'))
        .trim_end();
    if PREFIXES.iter().any(|p| word.eq_ignore_ascii_case(p)) {
        let sep_len = s[colon..].chars().next().map_or(1, char::len_utf8);
        Some(&s[colon + sep_len..])
    } else {
        None
    }
}

/// Nettoie un `Message-ID` : retire chevrons et espaces.
pub fn clean_message_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_reply_and_forward_prefixes() {
        assert_eq!(normalize_subject("Re: Bonjour"), "bonjour");
        assert_eq!(normalize_subject("RE: TR : Fwd: Bonjour"), "bonjour");
        assert_eq!(normalize_subject("Re[2]: Bonjour"), "bonjour");
        assert_eq!(normalize_subject("AW: Planung"), "planung");
        assert_eq!(normalize_subject("  Re :  Mise   en prod "), "mise en prod");
    }

    #[test]
    fn keeps_subjects_without_prefix() {
        assert_eq!(normalize_subject("Rendez-vous: jeudi"), "rendez-vous: jeudi");
        assert_eq!(
            normalize_subject("[thoda-dev/shhh] PR #42"),
            "[thoda-dev/shhh] pr #42"
        );
        assert_eq!(normalize_subject(""), "");
    }

    #[test]
    fn detects_reply_prefixes_only() {
        assert!(has_reply_prefix("Re: Bonjour"));
        assert!(has_reply_prefix("  TR : Bonjour"));
        assert!(!has_reply_prefix("Votre  facture"));
        assert!(!has_reply_prefix("BONJOUR"));
        assert!(!has_reply_prefix("Rendez-vous: jeudi"));
    }

    #[test]
    fn cleans_message_ids() {
        assert_eq!(clean_message_id(" <abc@ex.fr> "), "abc@ex.fr");
    }
}
