//! Découpage de la synchro d'un dossier en lots.
//!
//! Invariant : tous les UID présents dans `[low, uidnext)` ont été récupérés. Les nouveaux messages (au-dessus de `uidnext`) passent d'abord, dans l'ordre, pour que le curseur avance sans trou ; le reste du lot remonte l'historique (sous `low`) du plus récent au plus ancien.

/// UID à récupérer, et curseur une fois le lot rangé.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub fetch: Vec<u32>,
    pub uidnext: u32,
    pub low: u32,
    pub has_more: bool,
}

/// `listing` : UID présents sur le serveur, triés. `server_uidnext` : UIDNEXT annoncé.
pub fn plan(listing: &[u32], uidnext: u32, low: u32, server_uidnext: u32, batch: usize) -> Plan {
    let forward: Vec<u32> = listing.iter().copied().filter(|&u| u >= uidnext).collect();
    let mut fetch: Vec<u32> = forward.iter().copied().take(batch).collect();
    let forward_left = forward.len() > fetch.len();
    let new_uidnext = if forward_left {
        fetch.last().map_or(uidnext, |&u| u + 1)
    } else {
        // Tout est pris : on rejoint le serveur, même si les derniers UID ont été supprimés.
        let after_last = fetch.last().map_or(uidnext, |&u| u + 1);
        server_uidnext.max(after_last).max(uidnext)
    };

    let room = batch - fetch.len();
    let backward: Vec<u32> = listing.iter().rev().copied().filter(|&u| u < low).collect();
    let back: Vec<u32> = backward.iter().copied().take(room).collect();
    let backward_left = backward.len() > back.len();
    let new_low = back.last().copied().unwrap_or(low);
    fetch.extend(back);

    Plan {
        fetch,
        uidnext: new_uidnext,
        low: new_low,
        has_more: forward_left || backward_left,
    }
}

/// Ensemble d'UID au format IMAP, en plages : `1:3,7,9:10`.
pub fn uid_set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let start = sorted[i];
        let mut end = start;
        while i + 1 < sorted.len() && sorted[i + 1] == end + 1 {
            i += 1;
            end = sorted[i];
        }
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}:{end}")
        });
        i += 1;
    }
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_pass_takes_the_newest_messages_first() {
        let listing: Vec<u32> = (1..=10).collect();
        // Premier passage : uidnext = low = UIDNEXT du serveur, tout est « historique ».
        let p = plan(&listing, 11, 11, 11, 4);
        assert_eq!(p.fetch, vec![10, 9, 8, 7]);
        assert_eq!((p.uidnext, p.low, p.has_more), (11, 7, true));

        let p = plan(&listing, 11, 7, 11, 4);
        assert_eq!(p.fetch, vec![6, 5, 4, 3]);
        let p = plan(&listing, 11, 3, 11, 4);
        assert_eq!(p.fetch, vec![2, 1]);
        assert_eq!((p.low, p.has_more), (1, false));

        let p = plan(&listing, 11, 1, 11, 4);
        assert!(p.fetch.is_empty());
        assert!(!p.has_more);
    }

    #[test]
    fn new_mail_comes_before_history_and_in_order() {
        // 1..=4 déjà là, 20..=25 arrivés depuis, historique sous 1 : rien.
        let listing = vec![1, 2, 3, 4, 20, 21, 22, 23, 24, 25];
        let p = plan(&listing, 5, 1, 26, 4);
        assert_eq!(p.fetch, vec![20, 21, 22, 23]);
        assert_eq!(
            (p.uidnext, p.has_more),
            (24, true),
            "le curseur s'arrête juste après le lot"
        );

        let p = plan(&listing, 24, 1, 26, 4);
        assert_eq!(p.fetch, vec![24, 25]);
        assert_eq!((p.uidnext, p.has_more), (26, false));
    }

    #[test]
    fn leftover_room_continues_the_history() {
        let listing = vec![1, 2, 3, 8, 9, 12];
        // Déjà récupérés : [8, 12) ; 12 est nouveau ; il reste 3, 2, 1 sous 8.
        let p = plan(&listing, 12, 8, 13, 3);
        assert_eq!(p.fetch, vec![12, 3, 2]);
        assert_eq!((p.uidnext, p.low, p.has_more), (13, 2, true));
    }

    #[test]
    fn deleted_newest_messages_do_not_block_the_cursor() {
        // UIDNEXT = 30 mais les UID 25..29 ont déjà été supprimés.
        let p = plan(&[1, 2], 3, 1, 30, 10);
        assert!(p.fetch.is_empty());
        assert_eq!(p.uidnext, 30);
    }

    #[test]
    fn formats_ranges() {
        assert_eq!(uid_set(&[3, 1, 2, 7, 9, 10, 10]), "1:3,7,9:10");
        assert_eq!(uid_set(&[5]), "5");
        assert_eq!(uid_set(&[]), "");
    }
}
