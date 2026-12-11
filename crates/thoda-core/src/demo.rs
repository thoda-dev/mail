//! Fournisseur de démonstration : les fils de la maquette, sans serveur (développement, captures d'écran).

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use futures::stream::{self, BoxStream};

use crate::model::*;
use crate::provider::{MailProvider, ProviderError};

pub struct DemoAccount {
    pub key: &'static str,
    pub label: &'static str,
    pub email: &'static str,
    pub color: &'static str,
    /// Nom du groupe de démonstration (None : sans groupe).
    pub group: Option<&'static str>,
}

pub const GROUPS: &[(&str, Option<u8>)] = &[("Travail", Some(1)), ("Perso", Some(2)), ("Autres", None)];

pub const ACCOUNTS: &[DemoAccount] = &[
    DemoAccount {
        key: "studio",
        label: "Studio",
        email: "thomas@studio.example",
        color: "#2563EB",
        group: Some("Travail"),
    },
    DemoAccount {
        key: "conseil",
        label: "Conseil",
        email: "thomas@conseil.example",
        color: "#0891B2",
        group: Some("Travail"),
    },
    DemoAccount {
        key: "thoda",
        label: "thoda.dev",
        email: "thomas@thoda.example",
        color: "#7C3AED",
        group: Some("Perso"),
    },
    DemoAccount {
        key: "perso",
        label: "Perso",
        email: "thomas@perso.example",
        color: "#EA580C",
        group: Some("Perso"),
    },
    DemoAccount {
        key: "assos",
        label: "Associations",
        email: "thomas@asso.example",
        color: "#16A34A",
        group: Some("Perso"),
    },
    DemoAccount {
        key: "factures",
        label: "Factures",
        email: "factures@perso.example",
        color: "#CA8A04",
        group: Some("Autres"),
    },
    DemoAccount {
        key: "news",
        label: "Newsletters",
        email: "news@perso.example",
        color: "#DB2777",
        group: Some("Autres"),
    },
    DemoAccount {
        key: "poubelle",
        label: "Poubelle",
        email: "poubelle@perso.example",
        color: "#71717A",
        group: Some("Autres"),
    },
];

struct Msg {
    /// None : c'est moi (le titulaire du compte).
    from: Option<(&'static str, &'static str)>,
    minutes_ago: i64,
    body: &'static str,
}

struct Thread {
    id: &'static str,
    account: &'static str,
    subject: &'static str,
    folder: &'static str,
    unread: bool,
    msgs: &'static [Msg],
}

const H: i64 = 60;
const D: i64 = 24 * H;

const THREADS: &[Thread] = &[
    Thread {
        id: "t1",
        account: "studio",
        subject: "Mise en prod V8 — créneau de jeudi",
        folder: "Inbox",
        unread: true,
        msgs: &[
            Msg {
                from: Some(("Julien Marchand", "julien.marchand@exemple.fr")),
                minutes_ago: 5 * H,
                body: "Salut Thomas,\nOn peut caler la mise en prod jeudi 14h ? Il faudrait prévenir les clients la veille.",
            },
            Msg {
                from: None,
                minutes_ago: 4 * H,
                body: "Jeudi 14h ça me va. Je prépare le message aux clients et la checklist de rollback.\n\n-- \nThomas\nStudio",
            },
            Msg {
                from: Some(("Julien Marchand", "julien.marchand@exemple.fr")),
                minutes_ago: 50,
                body: "Parfait. Je bloque le créneau et je te transfère la liste des établissements concernés.\n\nLe mer. 10 déc. à 10:02, Thomas a écrit :\n> Jeudi 14h ça me va. Je prépare le message aux clients et la checklist de rollback.\n>\n> Le mer. 10 déc. à 09:14, Julien Marchand a écrit :\n>> Salut Thomas,\n>> On peut caler la mise en prod jeudi 14h ? Il faudrait prévenir les clients la veille.",
            },
        ],
    },
    Thread {
        id: "t2",
        account: "thoda",
        subject: "[thoda-dev/shhh] PR #42 : chiffrement des pièces jointes",
        folder: "GitHub",
        unread: true,
        msgs: &[
            Msg {
                from: Some(("GitHub", "notifications@github.com")),
                minutes_ago: 3 * H,
                body: "Une nouvelle pull request a été ouverte : chiffrement côté client des pièces jointes.",
            },
            Msg {
                from: Some(("GitHub", "notifications@github.com")),
                minutes_ago: 70,
                body: "Revue demandée : 2 commentaires sur crypto.ts.",
            },
        ],
    },
    Thread {
        id: "t3",
        account: "studio",
        subject: "Formation des équipes en janvier",
        folder: "Inbox",
        unread: false,
        msgs: &[
            Msg {
                from: Some(("Mme Lefèvre", "direction@residence-exemple.fr")),
                minutes_ago: 3 * D,
                body: "Bonjour, pouvons-nous prévoir la formation la semaine du 12 janvier ?",
            },
            Msg {
                from: None,
                minutes_ago: 2 * D,
                body: "Bonjour, oui, je transmets à l'équipe formation pour fixer les dates.",
            },
            Msg {
                from: Some(("Mme Lefèvre", "direction@residence-exemple.fr")),
                minutes_ago: 4 * H,
                body: "Merci, le mardi matin serait idéal pour nous.\n\n________________________________\nDe : Thomas\nEnvoyé : mardi 9 décembre 16:40\nObjet : RE: Formation des équipes en janvier\n\nBonjour, oui, je transmets à l'équipe formation pour fixer les dates.",
            },
            Msg {
                from: None,
                minutes_ago: 3 * H,
                body: "C'est noté pour le mardi 13 au matin.",
            },
        ],
    },
    Thread {
        id: "t4",
        account: "perso",
        subject: "Votre colis arrive demain",
        folder: "Inbox",
        unread: false,
        msgs: &[Msg {
            from: Some(("Service de livraison", "suivi@livraison-exemple.fr")),
            minutes_ago: 2 * H,
            body: "Votre colis sera livré demain entre 9h et 13h.\nSuivez votre livraison depuis votre espace client.",
        }],
    },
    Thread {
        id: "t5",
        account: "thoda",
        subject: "Votre facture est disponible",
        folder: "Factures",
        unread: true,
        msgs: &[Msg {
            from: Some(("Hébergeur", "facturation@hebergeur-exemple.fr")),
            minutes_ago: D + 2 * H,
            body: "Votre facture du mois est disponible dans votre espace client.",
        }],
    },
    Thread {
        id: "t6",
        account: "poubelle",
        subject: "−30 % sur tout l'outillage ce week-end",
        folder: "Promotions",
        unread: false,
        msgs: &[Msg {
            from: Some(("Jardin & Co", "newsletter@jardin-exemple.fr")),
            minutes_ago: D + 5 * H,
            body: "Ce week-end seulement : −30 % sur tout l'outillage.\nSe désinscrire",
        }],
    },
    Thread {
        id: "t8",
        account: "conseil",
        subject: "Planning des formations du premier trimestre",
        folder: "Inbox",
        unread: true,
        msgs: &[Msg {
            from: Some(("Équipe formation", "formation@exemple.fr")),
            minutes_ago: 6 * H,
            body: "Voici le planning prévisionnel des sessions de janvier à mars, à valider avant vendredi.\n\n---------- Message transféré ----------\nDe : Direction pédagogique\nDate : lun. 8 déc. 17:12\nObjet : Sessions T1\n\nMerci de prévoir deux sessions par établissement, la seconde en février au plus tard.",
        }],
    },
    Thread {
        id: "t9",
        account: "assos",
        subject: "Convocation à l'assemblée générale",
        folder: "Inbox",
        unread: false,
        msgs: &[Msg {
            from: Some(("Le bureau", "bureau@asso-exemple.fr")),
            minutes_ago: 2 * D,
            body: "L'assemblée générale aura lieu le samedi 17 janvier à 10h à la salle des fêtes.",
        }],
    },
    Thread {
        id: "t7",
        account: "perso",
        subject: "Barbecue samedi ?",
        folder: "Inbox",
        unread: false,
        msgs: &[
            Msg {
                from: Some(("Marc", "marc@exemple.fr")),
                minutes_ago: 3 * D + H,
                body: "Ça vous dit un barbecue samedi midi ?",
            },
            Msg {
                from: None,
                minutes_ago: 3 * D,
                body: "Avec plaisir, on apporte le dessert.",
            },
        ],
    },
];

/// Fournisseur de démonstration pour un compte de [`ACCOUNTS`].
pub struct DemoProvider {
    account: &'static DemoAccount,
    now: i64,
    /// Envois faits pendant la démonstration, livrés dans Envoyés à la passe suivante.
    sent: std::sync::Mutex<Vec<IncomingMessage>>,
    moves: std::sync::Mutex<Moves>,
}

/// Déplacements faits pendant la démonstration, livrés à la passe suivante de chaque dossier.
#[derive(Default)]
struct Moves {
    /// Dossier actuel d'un message déplacé.
    placed: HashMap<String, String>,
    /// Messages arrivés dans un dossier.
    arrived: Vec<(String, IncomingMessage)>,
    /// Messages partis d'un dossier.
    left: Vec<(String, String)>,
}

impl DemoProvider {
    pub fn new(account_key: &str) -> Option<Self> {
        let account = ACCOUNTS.iter().find(|a| a.key == account_key)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Some(Self {
            account,
            now,
            sent: std::sync::Mutex::default(),
            moves: std::sync::Mutex::default(),
        })
    }

    /// Retrouve le compte de démonstration à partir de son adresse.
    pub fn for_email(email: &str) -> Option<Self> {
        let key = ACCOUNTS.iter().find(|a| a.email == email)?.key;
        Self::new(key)
    }

    fn me(&self) -> Address {
        Address::new("Thomas", self.account.email)
    }

    fn messages_in(&self, folder: &str) -> Vec<IncomingMessage> {
        let mut out = Vec::new();
        for t in THREADS.iter().filter(|t| t.account == self.account.key) {
            let mut refs: Vec<String> = Vec::new();
            for (i, m) in t.msgs.iter().enumerate() {
                let message_id = format!("{}-{}@demo.thoda.dev", t.id, i);
                let target = if m.from.is_none() { "Envoyés" } else { t.folder };
                if target == folder {
                    let from = m.from.map_or_else(|| self.me(), |(n, e)| Address::new(n, e));
                    let to = if m.from.is_none() {
                        t.msgs
                            .iter()
                            .find_map(|x| x.from)
                            .map(|(n, e)| vec![Address::new(n, e)])
                            .unwrap_or_default()
                    } else {
                        vec![self.me()]
                    };
                    let is_last = i == t.msgs.len() - 1;
                    out.push(IncomingMessage {
                        remote_id: message_id.clone(),
                        message_id: message_id.clone(),
                        in_reply_to: refs.last().cloned(),
                        references: refs.clone(),
                        subject: if i == 0 {
                            t.subject.to_owned()
                        } else {
                            format!("Re: {}", t.subject)
                        },
                        from,
                        reply_to: vec![],
                        to,
                        cc: vec![],
                        date: self.now - m.minutes_ago * 60,
                        is_unread: t.unread && is_last && m.from.is_some(),
                        has_attachments: false,
                        text_plain: Some(m.body.to_owned()),
                        html: None,
                        attachments: vec![],
                    });
                }
                refs.push(message_id);
            }
        }
        out
    }

    /// Tous les messages de la démonstration, avec leur dossier d'origine.
    fn originals(&self) -> Vec<(String, IncomingMessage)> {
        self.folders()
            .into_iter()
            .flat_map(|f| {
                self.messages_in(&f.remote_name)
                    .into_iter()
                    .map(move |m| (f.remote_name.clone(), m))
            })
            .collect()
    }

    /// Messages de `folder`, déplacements compris.
    fn placed_in(&self, folder: &str) -> Vec<IncomingMessage> {
        let moves = self.moves.lock().expect("verrou des déplacements");
        self.originals()
            .into_iter()
            .filter(|(origin, m)| moves.placed.get(&m.remote_id).unwrap_or(origin) == folder)
            .map(|(_, m)| m)
            .collect()
    }

    fn folders(&self) -> Vec<RemoteFolder> {
        let mut names: Vec<&str> = vec!["Inbox", "Envoyés", "Archives", "Spam"];
        for t in THREADS.iter().filter(|t| t.account == self.account.key) {
            if !names.contains(&t.folder) {
                names.push(t.folder);
            }
        }
        names
            .into_iter()
            .map(|n| RemoteFolder {
                remote_name: n.to_owned(),
                display_name: n.to_owned(),
                role: match n {
                    "Inbox" => Some(FolderRole::Inbox),
                    "Envoyés" => Some(FolderRole::Sent),
                    "Archives" => Some(FolderRole::Archive),
                    "Spam" => Some(FolderRole::Junk),
                    _ => None,
                },
            })
            .collect()
    }
}

#[async_trait]
impl MailProvider for DemoProvider {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            remote_folders: true,
            remote_flags: false,
            server_saves_sent: true,
            push: false,
        }
    }

    async fn list_folders(&self) -> Result<Vec<RemoteFolder>, ProviderError> {
        Ok(self.folders())
    }

    async fn sync_folder(
        &self,
        folder: &RemoteFolder,
        cursor: &SyncCursor,
    ) -> Result<FolderDelta, ProviderError> {
        // Données figées : tout est livré à la première passe, puis seulement les envois et les déplacements.
        if cursor.token.is_some() {
            let mut upserts = if folder.role == Some(FolderRole::Sent) {
                std::mem::take(&mut *self.sent.lock().expect("verrou des envois"))
            } else {
                vec![]
            };
            let mut moves = self.moves.lock().expect("verrou des déplacements");
            let (here, elsewhere) = std::mem::take(&mut moves.arrived)
                .into_iter()
                .partition(|(name, _)| *name == folder.remote_name);
            moves.arrived = elsewhere;
            upserts.extend(here.into_iter().map(|(_, m)| m));
            let (gone, elsewhere): (Vec<_>, Vec<_>) = std::mem::take(&mut moves.left)
                .into_iter()
                .partition(|(name, _)| *name == folder.remote_name);
            moves.left = elsewhere;
            return Ok(FolderDelta {
                upserts,
                removed: gone.into_iter().map(|(_, id)| id).collect(),
                cursor: cursor.clone(),
                ..Default::default()
            });
        }
        Ok(FolderDelta {
            upserts: self.placed_in(&folder.remote_name),
            cursor: SyncCursor {
                token: Some("done".into()),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    async fn fetch_raw(&self, _: &RemoteFolder, _: &str, _: Option<i64>) -> Result<Vec<u8>, ProviderError> {
        Err(ProviderError::Unsupported)
    }

    async fn set_flags(
        &self,
        _: &RemoteFolder,
        _: &[String],
        _: FlagChange,
        _: Option<i64>,
    ) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn move_to(
        &self,
        folder: &RemoteFolder,
        remote_ids: &[String],
        target: FolderRole,
        _: Option<i64>,
    ) -> Result<RemoteFolder, ProviderError> {
        let destination = self
            .folders()
            .into_iter()
            .find(|f| f.role == Some(target))
            .ok_or(ProviderError::Unsupported)?;
        let messages = self.placed_in(&folder.remote_name);
        let mut moves = self.moves.lock().expect("verrou des déplacements");
        for id in remote_ids {
            let Some(message) = messages.iter().find(|m| &m.remote_id == id) else {
                continue;
            };
            moves.placed.insert(id.clone(), destination.remote_name.clone());
            moves.left.push((folder.remote_name.clone(), id.clone()));
            moves
                .arrived
                .push((destination.remote_name.clone(), message.clone()));
        }
        Ok(destination)
    }

    async fn send(&self, message: &OutgoingMessage) -> Result<SendReport, ProviderError> {
        // Les envois de démonstration n'ont pas de source à relire : une pièce jointe ne pourrait plus s'ouvrir.
        if !message.attachments.is_empty() {
            return Err(ProviderError::Other(
                "les comptes de démonstration n'envoient pas de pièces jointes".into(),
            ));
        }
        let mut references = message.references.clone();
        if let Some(parent) = &message.in_reply_to
            && !references.contains(parent)
        {
            references.push(parent.clone());
        }
        self.sent
            .lock()
            .expect("verrou des envois")
            .push(IncomingMessage {
                remote_id: message.message_id.clone(),
                message_id: message.message_id.clone(),
                in_reply_to: message.in_reply_to.clone(),
                references,
                subject: message.subject.clone(),
                from: message.from.clone(),
                reply_to: vec![],
                to: message.to.clone(),
                cc: message.cc.clone(),
                date: message.date,
                is_unread: false,
                has_attachments: false,
                text_plain: Some(message.text.clone()),
                html: Some(message.html.clone()),
                attachments: vec![],
            });
        Ok(SendReport::default())
    }

    fn watch(&self) -> BoxStream<'static, WatchHint> {
        Box::pin(stream::pending())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_sent_in_the_demo_arrives_in_sent() {
        futures::executor::block_on(async {
            let provider = DemoProvider::new(ACCOUNTS[0].key).unwrap();
            let sent = provider
                .folders()
                .into_iter()
                .find(|f| f.role == Some(FolderRole::Sent))
                .unwrap();
            let synced = SyncCursor {
                token: Some("done".into()),
                ..Default::default()
            };
            provider
                .send(&OutgoingMessage {
                    message_id: "x@demo".into(),
                    date: 1,
                    from: provider.me(),
                    to: vec![Address::new("Julien", "julien@exemple.fr")],
                    cc: vec![],
                    bcc: vec![],
                    subject: "Re: Devis".into(),
                    in_reply_to: Some("q@demo".into()),
                    references: vec!["r@demo".into()],
                    text: "Ok".into(),
                    html: "<p>Ok</p>".into(),
                    attachments: vec![],
                })
                .await
                .unwrap();
            let delta = provider.sync_folder(&sent, &synced).await.unwrap();
            assert_eq!(delta.upserts.len(), 1);
            assert_eq!(delta.upserts[0].references, vec!["r@demo", "q@demo"]);
            assert!(
                provider
                    .sync_folder(&sent, &synced)
                    .await
                    .unwrap()
                    .upserts
                    .is_empty(),
                "livré une fois"
            );
        });
    }

    #[test]
    fn the_demo_refuses_attachments_it_could_not_open_again() {
        futures::executor::block_on(async {
            let provider = DemoProvider::new(ACCOUNTS[0].key).unwrap();
            let sent = provider
                .folders()
                .into_iter()
                .find(|f| f.role == Some(FolderRole::Sent))
                .unwrap();
            let result = provider
                .send(&OutgoingMessage {
                    message_id: "x@demo".into(),
                    date: 1,
                    from: provider.me(),
                    to: vec![Address::new("Julien", "julien@exemple.fr")],
                    cc: vec![],
                    bcc: vec![],
                    subject: "Devis".into(),
                    in_reply_to: None,
                    references: vec![],
                    text: "Ci-joint".into(),
                    html: "<p>Ci-joint</p>".into(),
                    attachments: vec![OutgoingAttachment {
                        filename: "devis.pdf".into(),
                        mime: "application/pdf".into(),
                        data: b"%PDF".to_vec(),
                    }],
                })
                .await;
            assert!(matches!(result, Err(ProviderError::Other(_))), "{result:?}");
            let synced = SyncCursor {
                token: Some("done".into()),
                ..Default::default()
            };
            assert!(
                provider
                    .sync_folder(&sent, &synced)
                    .await
                    .unwrap()
                    .upserts
                    .is_empty()
            );
        });
    }
}
