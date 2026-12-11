//! Dossiers IMAP : rôle (Envoyés, Corbeille…), étiquette affichée, ordre de synchro.

use thoda_core::{FolderRole, RemoteFolder};

use crate::utf7;

/// Un dossier tel que le décrit `LIST`.
#[derive(Debug, Clone)]
pub struct Listed {
    /// Nom sur le fil (UTF-7 modifié), qui sert d'identifiant.
    pub name: String,
    pub delimiter: Option<String>,
    /// Attributs en minuscules, sans la barre oblique inverse : `noselect`, `sent`…
    pub attributes: Vec<String>,
}

/// Dossiers prêts pour le moteur : vues virtuelles écartées, rôles reconnus, boîte de réception en tête.
pub fn remote_folders(listed: &[Listed]) -> Vec<RemoteFolder> {
    let marked: Vec<FolderRole> = listed
        .iter()
        .flat_map(|l| l.attributes.iter().filter_map(|a| special_use(a)))
        .collect();
    let has_special_use = !marked.is_empty();

    // Le premier dossier d'un rôle prend le nom français et servira de destination ; les suivants gardent leur rôle (Corbeille et Spam restent cachés) et leur nom.
    let mut seen = Vec::new();
    let mut folders: Vec<(bool, RemoteFolder)> = listed
        .iter()
        .filter(|l| !l.attributes.iter().any(|a| SKIPPED.contains(&a.as_str())))
        .map(|l| {
            let role = if l.name.eq_ignore_ascii_case("INBOX") {
                Some(FolderRole::Inbox)
            } else if has_special_use {
                // Un rôle que le serveur ne marque nulle part (un dossier d'archives créé par l'appli…) se devine encore d'après le nom.
                l.attributes
                    .iter()
                    .find_map(|a| special_use(a))
                    .or_else(|| role_from_name(&leaf(l)).filter(|r| !marked.contains(r)))
            } else {
                // Serveur sans SPECIAL-USE : on devine d'après le nom.
                role_from_name(&leaf(l))
            };
            let extra = role.is_some_and(|r| seen.contains(&r));
            if let Some(r) = role.filter(|_| !extra) {
                seen.push(r);
            }
            let folder = RemoteFolder {
                remote_name: l.name.clone(),
                display_name: label(l, role.filter(|_| !extra)),
                role,
            };
            (extra, folder)
        })
        .collect();

    folders.sort_by_key(|(extra, f)| (sync_rank(f.role), *extra, f.display_name.to_lowercase()));
    folders.into_iter().map(|(_, f)| f).collect()
}

/// Attributs des dossiers à ne pas synchroniser : sans messages, ou vues virtuelles.
const SKIPPED: &[&str] = &["noselect", "nonexistent", "flagged", "important"];

fn special_use(attribute: &str) -> Option<FolderRole> {
    match attribute {
        "sent" => Some(FolderRole::Sent),
        "drafts" => Some(FolderRole::Drafts),
        "trash" => Some(FolderRole::Trash),
        "junk" => Some(FolderRole::Junk),
        "archive" => Some(FolderRole::Archive),
        "all" => Some(FolderRole::All),
        _ => None,
    }
}

fn role_from_name(leaf: &str) -> Option<FolderRole> {
    let name = leaf.to_lowercase();
    let is = |candidates: &[&str]| candidates.contains(&name.as_str());
    if is(&[
        "sent",
        "sent items",
        "sent messages",
        "sent mail",
        "envoyés",
        "éléments envoyés",
        "messages envoyés",
    ]) {
        Some(FolderRole::Sent)
    } else if is(&["drafts", "draft", "brouillons"]) {
        Some(FolderRole::Drafts)
    } else if is(&[
        "trash",
        "deleted",
        "deleted items",
        "deleted messages",
        "bin",
        "corbeille",
        "éléments supprimés",
    ]) {
        Some(FolderRole::Trash)
    } else if is(&[
        "junk",
        "spam",
        "junk e-mail",
        "junk email",
        "bulk mail",
        "courrier indésirable",
        "indésirables",
    ]) {
        Some(FolderRole::Junk)
    } else if is(&["archive", "archives"]) {
        Some(FolderRole::Archive)
    } else {
        None
    }
}

/// Dernier segment du nom, décodé : « [Gmail]/Envoyés » → « Envoyés ».
fn leaf(l: &Listed) -> String {
    let decoded = utf7::decode(&l.name);
    match l.delimiter.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => decoded.rsplit(d).next().unwrap_or(&decoded).to_owned(),
        None => decoded,
    }
}

/// Étiquette affichée : nom français des dossiers spéciaux, sinon chemin décodé (« Projets / Été ») sans préfixe `INBOX.` ni `[Gmail]`.
fn label(l: &Listed, role: Option<FolderRole>) -> String {
    match role {
        Some(FolderRole::Inbox) => return "Inbox".into(),
        Some(FolderRole::Sent) => return "Envoyés".into(),
        Some(FolderRole::Drafts) => return "Brouillons".into(),
        Some(FolderRole::Trash) => return "Corbeille".into(),
        Some(FolderRole::Junk) => return "Spam".into(),
        Some(FolderRole::Archive) => return "Archives".into(),
        Some(FolderRole::All) => return "Tous les messages".into(),
        None => {}
    }
    let decoded = utf7::decode(&l.name);
    let Some(d) = l.delimiter.as_deref().filter(|d| !d.is_empty()) else {
        return decoded;
    };
    let mut parts: Vec<&str> = decoded.split(d).collect();
    if parts.len() > 1 && (parts[0].eq_ignore_ascii_case("INBOX") || parts[0] == "[Gmail]") {
        parts.remove(0);
    }
    parts.join(" / ")
}

fn sync_rank(role: Option<FolderRole>) -> u8 {
    match role {
        Some(FolderRole::Inbox) => 0,
        Some(FolderRole::Sent) => 1,
        Some(FolderRole::Archive) => 2,
        None => 3,
        Some(FolderRole::Drafts) => 4,
        Some(FolderRole::Junk) => 5,
        Some(FolderRole::Trash) => 6,
        Some(FolderRole::All) => 7,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str, attributes: &[&str]) -> Listed {
        Listed {
            name: name.into(),
            delimiter: Some("/".into()),
            attributes: attributes.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    fn summary(folders: &[RemoteFolder]) -> Vec<(String, Option<FolderRole>)> {
        folders.iter().map(|f| (f.display_name.clone(), f.role)).collect()
    }

    #[test]
    fn gmail_layout() {
        let folders = remote_folders(&[
            listed("[Gmail]", &["noselect", "haschildren"]),
            listed("[Gmail]/All Mail", &["all", "hasnochildren"]),
            listed("[Gmail]/Corbeille", &["trash"]),
            listed("[Gmail]/Important", &["important"]),
            listed("[Gmail]/Messages envoy&AOk-s", &["sent"]),
            listed("[Gmail]/Suivis", &["flagged"]),
            listed("[Gmail]/Spam", &["junk"]),
            listed("[Gmail]/Brouillons", &["drafts"]),
            listed("Factures", &["hasnochildren"]),
            listed("INBOX", &[]),
        ]);
        assert_eq!(
            summary(&folders),
            vec![
                ("Inbox".into(), Some(FolderRole::Inbox)),
                ("Envoyés".into(), Some(FolderRole::Sent)),
                ("Factures".into(), None),
                ("Brouillons".into(), Some(FolderRole::Drafts)),
                ("Spam".into(), Some(FolderRole::Junk)),
                ("Corbeille".into(), Some(FolderRole::Trash)),
                ("Tous les messages".into(), Some(FolderRole::All)),
            ]
        );
        assert_eq!(folders[1].remote_name, "[Gmail]/Messages envoy&AOk-s");
    }

    #[test]
    fn guesses_roles_without_special_use() {
        let mut items = vec![
            listed("INBOX", &[]),
            listed("INBOX.Sent Items", &[]),
            listed("INBOX.Corbeille", &[]),
            listed("INBOX.Projets.&AMk-t&AOk-", &[]),
        ];
        for l in &mut items {
            l.delimiter = Some(".".into());
        }
        assert_eq!(
            summary(&remote_folders(&items)),
            vec![
                ("Inbox".into(), Some(FolderRole::Inbox)),
                ("Envoyés".into(), Some(FolderRole::Sent)),
                ("Projets / Été".into(), None),
                ("Corbeille".into(), Some(FolderRole::Trash)),
            ]
        );
    }

    #[test]
    fn trusts_special_use_over_names_when_present() {
        // « Sent » sans attribut, à côté du vrai dossier \Sent, est un dossier normal.
        let folders = remote_folders(&[
            listed("INBOX", &[]),
            listed("Sent", &[]),
            listed("Envoyés", &["sent"]),
        ]);
        assert_eq!(
            summary(&folders),
            vec![
                ("Inbox".into(), Some(FolderRole::Inbox)),
                ("Envoyés".into(), Some(FolderRole::Sent)),
                ("Sent".into(), None)
            ]
        );
    }

    #[test]
    fn a_role_missing_from_special_use_is_guessed_from_the_name() {
        // Dossier d'archives créé par l'appli sur un serveur qui ne marque que Envoyés et Spam.
        let folders = remote_folders(&[
            listed("INBOX", &[]),
            listed("Sent", &["sent"]),
            listed("Junk", &["junk"]),
            listed("Archive", &[]),
            listed("Spam", &[]),
        ]);
        assert_eq!(
            summary(&folders),
            vec![
                ("Inbox".into(), Some(FolderRole::Inbox)),
                ("Envoyés".into(), Some(FolderRole::Sent)),
                ("Archives".into(), Some(FolderRole::Archive)),
                ("Spam".into(), None),
                ("Spam".into(), Some(FolderRole::Junk)),
            ]
        );
    }

    #[test]
    fn extra_folders_keep_their_role_and_name() {
        // Un second \Trash reste une corbeille (ses messages restent cachés) mais garde son nom pour être distingué.
        let folders = remote_folders(&[
            listed("Trash", &["trash"]),
            listed("Old Trash", &["trash"]),
            listed("Spam", &["junk"]),
            listed("Archive/Spam 2019", &["junk"]),
        ]);
        assert_eq!(
            summary(&folders),
            vec![
                ("Spam".into(), Some(FolderRole::Junk)),
                ("Archive / Spam 2019".into(), Some(FolderRole::Junk)),
                ("Corbeille".into(), Some(FolderRole::Trash)),
                ("Old Trash".into(), Some(FolderRole::Trash)),
            ]
        );
        assert_eq!(folders[2].remote_name, "Trash");
    }
}
