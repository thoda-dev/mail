//! Noms de dossiers IMAP en UTF-7 modifié (RFC 3501 §5.1.3). Le nom encodé reste l'identifiant du dossier ; seule l'étiquette affichée est décodée.

/// Décode un nom de dossier. Une séquence invalide est gardée telle quelle plutôt que de perdre le dossier.
pub fn decode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let encoded = &after[..end];
        if encoded.is_empty() {
            out.push('&');
        } else if let Some(text) = decode_segment(encoded) {
            out.push_str(&text);
        } else {
            out.push_str(&rest[start..start + 1 + end + 1]);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Base64 modifié (`,` au lieu de `/`, sans `=`) d'une suite d'unités UTF-16 big-endian.
fn decode_segment(encoded: &str) -> Option<String> {
    let mut bits: u32 = 0;
    let mut nbits = 0;
    let mut bytes = Vec::with_capacity(encoded.len() * 3 / 4);
    for c in encoded.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b',' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(v);
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            bytes.push((bits >> nbits) as u8);
            bits &= (1 << nbits) - 1;
        }
    }
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_be_bytes(*p))
        .collect();
    String::from_utf16(&units).ok()
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decodes_accents_and_ampersand() {
        assert_eq!(decode("&AMk-l&AOk-ments envoy&AOk-s"), "Éléments envoyés");
        assert_eq!(decode("Courrier ind&AOk-sirable"), "Courrier indésirable");
        assert_eq!(decode("Projets/&AMk-t&AOk-"), "Projets/Été");
        assert_eq!(decode("R&AOk-sum&AOk- & co"), "Résumé & co");
        assert_eq!(decode("Tom &- Jerry"), "Tom & Jerry");
        assert_eq!(decode("INBOX"), "INBOX");
    }

    #[test]
    fn decodes_characters_outside_the_bmp() {
        assert_eq!(decode("&2D3cwQ-"), "📁");
    }

    #[test]
    fn keeps_invalid_sequences() {
        assert_eq!(decode("a&b"), "a&b");
        assert_eq!(decode("a&!!-b"), "a&!!-b");
    }
}
