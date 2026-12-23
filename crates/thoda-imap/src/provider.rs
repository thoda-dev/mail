//! [`ImapProvider`] : le trait [`MailProvider`] au-dessus d'un serveur IMAP.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use async_imap::imap_proto::{MailboxDatum, NameAttribute, Response};
use async_imap::types::{Fetch, Flag};
use async_trait::async_trait;
use futures::TryStreamExt;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use thoda_core::{
    Capabilities, FlagChange, FlagUpdate, FolderDelta, FolderRole, IncomingMessage, MailProvider,
    OutgoingMessage, ProviderError, RemoteFolder, SendReport, SyncCursor, WatchHint, tr,
};
use tokio::sync::{Mutex, mpsc};

use crate::config::ServerConfig;
use crate::connect::{Session, command_error, connect};
use crate::folders::{Listed, remote_folders};
use crate::login::Login;
use crate::oauth::OauthProvider;
use crate::parse::{Envelope, parse};
use crate::plan::{plan, uid_set};

/// Taille d'un lot : remplit vite l'écran, reste rapide sur une connexion lente.
const BATCH: usize = 200;
/// Au-delà, seuls les en-têtes sont téléchargés pendant la synchro ; le corps viendra à l'ouverture.
const LARGE_MESSAGE: u32 = 2 * 1024 * 1024;
/// Au-delà, un message n'est pas téléchargé à la demande : il passe entier en mémoire, puis décodé.
const MAX_RAW: u32 = 150 * 1024 * 1024;
/// Une commande qui ne répond plus libère la connexion au lieu de bloquer la synchro.
const OPERATION_TIMEOUT: Duration = Duration::from_secs(300);
/// Les serveurs coupent un IDLE au bout de 30 minutes.
const IDLE_RENEW: Duration = Duration::from_secs(25 * 60);
/// Sans IDLE, le flux de notifications relance une synchro à cet intervalle.
const POLL_WITHOUT_IDLE: Duration = Duration::from_secs(5 * 60);
const RECONNECT_DELAY: Duration = Duration::from_secs(30);
const IDLE_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// Un import interrompu (réseau coupé…) reprend avec un inventaire frais.
const INVENTORY_MAX_AGE: Duration = Duration::from_secs(10 * 60);
/// Au-delà, le serveur ou le réseau (veille, NAT) a pu fermer la connexion sans prévenir.
const REVALIDATE_AFTER: Duration = Duration::from_secs(60);
const NOOP_TIMEOUT: Duration = Duration::from_secs(10);

struct Conn {
    session: Session,
    condstore: bool,
    /// UID MOVE (RFC 6851) ; sinon copie, marquage et effacement.
    can_move: bool,
    /// UID EXPUNGE (RFC 4315) : n'efface que les messages déplacés. Sans lui ni MOVE, rien n'est déplacé.
    uidplus: bool,
    last_used: Instant,
}

pub struct ImapProvider {
    server: ServerConfig,
    /// Serveur d'envoi, avec la même identification.
    smtp: Option<ServerConfig>,
    login: Login,
    conn: Mutex<Option<Conn>>,
    timeout: Duration,
    /// Inactive depuis plus longtemps, la connexion est vérifiée (NOOP) avant d'être réutilisée.
    revalidate_after: Duration,
    max_raw: u32,
    /// Inventaire de chaque dossier en cours d'import, réutilisé d'un lot à l'autre.
    inventories: std::sync::Mutex<HashMap<String, Inventory>>,
}

/// UID d'un dossier relevés au premier lot d'un import. Relister à chaque lot rendrait l'import d'une grosse boîte quadratique.
struct Inventory {
    uidvalidity: i64,
    uids: Vec<u32>,
    /// UIDNEXT au moment du relevé : ce qui arrive ensuite attend la passe suivante.
    uidnext: u32,
    taken: Instant,
}

/// Progression de la synchro d'un dossier, stockée dans [`SyncCursor::token`].
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Plus petit UID récupéré : l'historique en dessous reste à télécharger.
    low: u32,
    /// Tout l'historique est là.
    done: bool,
}

impl ImapProvider {
    pub fn new(server: ServerConfig, login: Login) -> Self {
        Self {
            server,
            smtp: None,
            login,
            conn: Mutex::new(None),
            timeout: OPERATION_TIMEOUT,
            revalidate_after: REVALIDATE_AFTER,
            max_raw: MAX_RAW,
            inventories: std::sync::Mutex::default(),
        }
    }

    pub fn with_smtp(mut self, smtp: Option<ServerConfig>) -> Self {
        self.smtp = smtp;
        self
    }

    /// Gmail et Microsoft rangent eux-mêmes une copie de chaque envoi dans les messages envoyés : en ranger une autre ferait un doublon. Chez Microsoft 365, c'est le réglage par défaut (`MessageCopyForSMTPClientSubmissionEnabled`), qu'un administrateur peut couper : <https://learn.microsoft.com/en-us/exchange/troubleshoot/send-emails/smtp-submission-improvements>.
    ///
    /// Seulement si le message part par leur serveur et depuis la même boîte : un relais externe, ou un autre compte, ne range rien ici.
    fn server_saves_sent(&self) -> bool {
        let Some(smtp) = &self.smtp else { return false };
        let receiving = OauthProvider::for_host(&self.server.host);
        receiving.is_some()
            && receiving == OauthProvider::for_sending_host(&smtp.host)
            && smtp
                .username
                .trim()
                .eq_ignore_ascii_case(self.server.username.trim())
    }

    fn is_gmail(&self) -> bool {
        OauthProvider::for_host(&self.server.host) == Some(OauthProvider::Google)
    }

    /// Range une copie de l'envoi dans Envoyés, sauf si elle y est déjà (serveur qui le fait lui-même).
    async fn save_sent(&self, message_id: &str, raw: &[u8]) -> Result<(), ProviderError> {
        let folders = self.list_folders().await?;
        let Some(sent) = folders.iter().find(|f| f.role == Some(FolderRole::Sent)) else {
            tracing::info!("pas de dossier Envoyés : copie de l'envoi non rangée");
            return Ok(());
        };
        self.with_conn(async |conn| {
            conn.session
                .select(&sent.remote_name)
                .await
                .map_err(command_error)?;
            let found = conn
                .session
                .uid_search(format!("HEADER Message-ID \"<{message_id}>\""))
                .await
                .map_err(command_error)?;
            if found.is_empty() {
                conn.session
                    .append(&sent.remote_name, Some("(\\Seen)"), None, raw)
                    .await
                    .map_err(command_error)?;
            }
            Ok(())
        })
        .await
    }

    /// Range la source d'un brouillon : voir [`MailProvider::save_draft`].
    pub(crate) async fn save_draft_raw(&self, message_id: &str, raw: &[u8]) -> Result<(), ProviderError> {
        let gmail = self.is_gmail();
        self.with_conn(async |conn| {
            let drafts = destination_on(conn, FolderRole::Drafts, gmail).await?;
            // Ses versions précédentes, où qu'elles soient : un autre client a pu ranger ce brouillon dans un autre dossier de brouillons.
            let mut previous = Vec::new();
            for folder in drafts_folders(conn).await? {
                conn.session.select(&folder).await.map_err(command_error)?;
                previous.push((folder.clone(), drafts_with_id(conn, message_id).await?));
            }
            // La nouvelle version d'abord : un échec ensuite laisse deux versions, jamais aucune.
            conn.session
                .append(&drafts.remote_name, Some("(\\Seen \\Draft)"), None, raw)
                .await
                .map_err(command_error)?;
            for (folder, uids) in previous.into_iter().filter(|(_, uids)| !uids.is_empty()) {
                conn.session.select(&folder).await.map_err(command_error)?;
                erase(conn, &uids).await?;
            }
            Ok(())
        })
        .await
    }

    #[cfg(test)]
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_max_raw(mut self, max: u32) -> Self {
        self.max_raw = max;
        self
    }

    #[cfg(test)]
    fn with_revalidate_after(mut self, after: Duration) -> Self {
        self.revalidate_after = after;
        self
    }

    /// Lance `op` sur la connexion, ouverte au besoin. Une erreur ou un délai dépassé la referment, pour repartir d'un état propre.
    async fn with_conn<R>(
        &self,
        op: impl for<'c> AsyncFnOnce(&'c mut Conn) -> Result<R, ProviderError>,
    ) -> Result<R, ProviderError> {
        let mut guard = self.conn.lock().await;
        let run = async {
            if let Some(conn) = guard.as_mut()
                && conn.last_used.elapsed() >= self.revalidate_after
                && confirm(&mut conn.session).await.is_err()
            {
                // Fermée par le serveur pendant l'inactivité : on en rouvre une.
                *guard = None;
            }
            if guard.is_none() {
                let mut session = connect(&self.server, &self.login).await?;
                let caps = session.capabilities().await.map_err(command_error)?;
                let condstore = caps.has_str("CONDSTORE") || caps.has_str("QRESYNC");
                *guard = Some(Conn {
                    session,
                    condstore,
                    can_move: caps.has_str("MOVE"),
                    uidplus: caps.has_str("UIDPLUS"),
                    last_used: Instant::now(),
                });
            }
            let conn = guard.as_mut().expect("connexion ouverte juste au-dessus");
            let result = op(conn).await?;
            // async-imap termine une réponse coupée sans erreur : sans cette vérification, un résultat partiel passerait pour complet.
            confirm(&mut conn.session).await?;
            conn.last_used = Instant::now();
            Ok(result)
        };
        let result = match tokio::time::timeout(self.timeout, run).await {
            Ok(r) => r,
            Err(_) => Err(ProviderError::Network(tr!(
                "{} ne répond plus",
                "{} isn’t responding",
                self.server.host
            ))),
        };
        if result.is_err() {
            *guard = None;
            // Un inventaire a pu être relevé sur une réponse coupée.
            self.inventories.lock().expect("verrou des inventaires").clear();
        }
        drain(guard.as_mut());
        result
    }
}

/// La connexion répond encore. `noop()` d'async-imap ne voit pas une connexion fermée : la variante vérifiée, si.
async fn confirm(session: &mut Session) -> Result<(), ProviderError> {
    match tokio::time::timeout(NOOP_TIMEOUT, session.run_command_and_check_ok("NOOP")).await {
        Ok(r) => r.map_err(command_error),
        Err(_) => Err(ProviderError::Network(tr!(
            "le serveur ne répond plus",
            "the server isn’t responding"
        ))),
    }
}

/// Vide les réponses non sollicitées (EXISTS, EXPUNGE…) : la synchro relit de toute façon l'état du dossier.
fn drain(conn: Option<&mut Conn>) {
    if let Some(conn) = conn {
        while conn.session.unsolicited_responses.try_recv().is_ok() {}
    }
}

/// Vérifie l'identification et le serveur, sans rien synchroniser.
pub async fn check_login(server: &ServerConfig, login: &Login) -> Result<(), ProviderError> {
    let mut session = connect(server, login).await?;
    // Déconnexion de politesse : un serveur qui n'y répond pas ne doit pas bloquer l'ajout du compte.
    let _ = tokio::time::timeout(Duration::from_secs(5), session.logout()).await;
    Ok(())
}

fn attribute_name(a: &NameAttribute<'_>) -> String {
    match a {
        NameAttribute::NoInferiors => "noinferiors".into(),
        NameAttribute::NoSelect => "noselect".into(),
        NameAttribute::Marked => "marked".into(),
        NameAttribute::Unmarked => "unmarked".into(),
        NameAttribute::All => "all".into(),
        NameAttribute::Archive => "archive".into(),
        NameAttribute::Drafts => "drafts".into(),
        NameAttribute::Flagged => "flagged".into(),
        NameAttribute::Junk => "junk".into(),
        NameAttribute::Sent => "sent".into(),
        NameAttribute::Trash => "trash".into(),
        NameAttribute::Extension(s) => s.trim_start_matches('\\').to_lowercase(),
        _ => String::new(),
    }
}

fn is_unread(fetch: &Fetch) -> bool {
    !fetch.flags().any(|f| matches!(f, Flag::Seen))
}

fn envelope(fetch: &Fetch) -> Option<Envelope> {
    Some(Envelope {
        uid: fetch.uid?,
        is_unread: is_unread(fetch),
        internal_date: fetch.internal_date().map(|d| d.timestamp()),
    })
}

/// `headers_only` : tout le lot en en-têtes, quelle que soit la taille.
async fn fetch_messages(
    session: &mut Session,
    uids: &[u32],
    headers_only: bool,
) -> Result<Vec<IncomingMessage>, ProviderError> {
    if uids.is_empty() {
        return Ok(vec![]);
    }
    let sizes: Vec<Fetch> = session
        .uid_fetch(uid_set(uids), "(UID RFC822.SIZE)")
        .await
        .map_err(command_error)?
        .try_collect()
        .await
        .map_err(command_error)?;
    let mut small = Vec::new();
    let mut large = Vec::new();
    for f in &sizes {
        if let Some(uid) = f.uid {
            if headers_only || f.size.unwrap_or(0) > LARGE_MESSAGE {
                large.push(uid);
            } else {
                small.push(uid);
            }
        }
    }

    let mut messages = Vec::with_capacity(uids.len());
    for (set, query, headers_only) in [
        (small, "(UID FLAGS INTERNALDATE BODY.PEEK[])", false),
        (large, "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER])", true),
    ] {
        if set.is_empty() {
            continue;
        }
        let fetched: Vec<Fetch> = session
            .uid_fetch(uid_set(&set), query)
            .await
            .map_err(command_error)?
            .try_collect()
            .await
            .map_err(command_error)?;
        for f in &fetched {
            let Some(env) = envelope(f) else { continue };
            let raw = if headers_only { f.header() } else { f.body() };
            if let Some(raw) = raw {
                messages.push(parse(raw, &env, headers_only));
            }
        }
    }
    Ok(messages)
}

/// Flags des messages déjà là : ceux qui ont changé depuis `since` quand le dossier a des MODSEQ, sinon tous.
fn flags_query(condstore: bool, since: Option<i64>, current: Option<i64>) -> String {
    match (condstore, since, current) {
        (true, Some(since), Some(_)) => format!("(UID FLAGS) (CHANGEDSINCE {since})"),
        _ => "(UID FLAGS)".to_owned(),
    }
}

async fn sync_folder_on(
    conn: &mut Conn,
    inventories: &std::sync::Mutex<HashMap<String, Inventory>>,
    folder: &RemoteFolder,
    cursor: &SyncCursor,
) -> Result<FolderDelta, ProviderError> {
    let session = &mut conn.session;
    let mailbox = if conn.condstore {
        session.select_condstore(&folder.remote_name).await
    } else {
        session.examine(&folder.remote_name).await
    }
    .map_err(|e| match e {
        async_imap::error::Error::No(_) => ProviderError::FolderGone(folder.display_name.clone()),
        other => command_error(other),
    })?;

    let validity = i64::from(mailbox.uid_validity.unwrap_or(0));
    let progress: Progress = cursor
        .token
        .as_deref()
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    let fresh = cursor.uidvalidity != Some(validity) || cursor.uidnext.is_none();
    let modseq = mailbox.highest_modseq.map(|m| m as i64);

    // Avec CONDSTORE, tout changement (message, flag, suppression) fait monter HIGHESTMODSEQ : rien n'a bougé.
    if !fresh
        && progress.done
        && modseq.is_some()
        && modseq == cursor.highestmodseq
        && mailbox.uid_next.map(i64::from) == cursor.uidnext
    {
        return Ok(FolderDelta {
            cursor: cursor.clone(),
            ..Default::default()
        });
    }

    // Import en cours : l'inventaire du premier lot suffit, le suivant sera relevé à la passe d'après.
    let cached = if fresh || progress.done {
        None
    } else {
        inventories
            .lock()
            .expect("verrou des inventaires")
            .remove(&folder.remote_name)
            .filter(|i| i.uidvalidity == validity && i.taken.elapsed() < INVENTORY_MAX_AGE)
    };
    let reused = cached.is_some();
    let (listing, server_uidnext, taken) = match cached {
        Some(i) => (i.uids, i.uidnext, i.taken),
        None => {
            // Un brouillon remplacé ou retiré sur un serveur sans UIDPLUS reste marqué supprimé, sans être effacé : il n'en est plus un.
            let wanted = if folder.role == Some(FolderRole::Drafts) {
                "UNDELETED"
            } else {
                "ALL"
            };
            let mut listing: Vec<u32> = if mailbox.exists == 0 {
                vec![]
            } else {
                session
                    .uid_search(wanted)
                    .await
                    .map_err(command_error)?
                    .into_iter()
                    .collect()
            };
            listing.sort_unstable();
            let uidnext = mailbox
                .uid_next
                .unwrap_or_else(|| listing.last().map_or(1, |u| u + 1));
            (listing, uidnext, Instant::now())
        }
    };

    let (uidnext, low) = if fresh {
        (server_uidnext, server_uidnext)
    } else {
        let uidnext = cursor.uidnext.unwrap_or_default() as u32;
        (uidnext, progress.low.min(uidnext))
    };
    let p = plan(&listing, uidnext, low, server_uidnext, BATCH);

    // Pendant un import, les flags des messages déjà là sont relus à la passe suivante.
    let mut flags = Vec::new();
    if !fresh && !reused && low < uidnext && !listing.is_empty() {
        let range = format!("{low}:{}", uidnext - 1);
        let query = flags_query(conn.condstore, cursor.highestmodseq, modseq);
        let fetching: HashSet<u32> = p.fetch.iter().copied().collect();
        let changed: Vec<Fetch> = session
            .uid_fetch(&range, &query)
            .await
            .map_err(command_error)?
            .try_collect()
            .await
            .map_err(command_error)?;
        flags = changed
            .iter()
            .filter_map(|f| {
                let uid = f.uid?;
                (!fetching.contains(&uid)).then(|| FlagUpdate {
                    remote_id: uid.to_string(),
                    is_unread: is_unread(f),
                })
            })
            .collect();
    }

    // « Tous les messages » (Gmail) double les autres dossiers, déjà téléchargés en entier : ici, seuls les messages archivés sont nouveaux, et leur corps viendra à l'ouverture.
    let headers_only = folder.role == Some(FolderRole::All);
    let upserts = fetch_messages(session, &p.fetch, headers_only).await?;

    let present = (!reused).then(|| listing.iter().map(u32::to_string).collect());
    if p.has_more {
        inventories.lock().expect("verrou des inventaires").insert(
            folder.remote_name.clone(),
            Inventory {
                uidvalidity: validity,
                uids: listing,
                uidnext: server_uidnext,
                taken,
            },
        );
    }

    Ok(FolderDelta {
        reset: fresh && cursor.uidvalidity.is_some(),
        present,
        removed: vec![],
        upserts,
        flags,
        has_more: p.has_more,
        cursor: SyncCursor {
            uidvalidity: Some(validity),
            uidnext: Some(i64::from(p.uidnext)),
            // Avec un inventaire réutilisé, ni flags ni suppressions n'ont été relus : le MODSEQ couvert reste l'ancien.
            highestmodseq: if reused { cursor.highestmodseq } else { modseq },
            token: Some(
                serde_json::to_string(&Progress {
                    low: p.low,
                    done: !p.has_more,
                })
                .expect("progression sérialisable"),
            ),
        },
    })
}

#[async_trait]
impl MailProvider for ImapProvider {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            remote_folders: true,
            remote_flags: true,
            server_saves_sent: self.server_saves_sent(),
            push: true,
        }
    }

    async fn list_folders(&self) -> Result<Vec<RemoteFolder>, ProviderError> {
        self.with_conn(async |conn| Ok(remote_folders(&list_on(conn).await?)))
            .await
    }

    async fn sync_folder(
        &self,
        folder: &RemoteFolder,
        cursor: &SyncCursor,
    ) -> Result<FolderDelta, ProviderError> {
        self.with_conn(async |conn| sync_folder_on(conn, &self.inventories, folder, cursor).await)
            .await
    }

    async fn fetch_raw(
        &self,
        folder: &RemoteFolder,
        remote_id: &str,
        validity: Option<i64>,
    ) -> Result<Vec<u8>, ProviderError> {
        self.with_conn(async |conn| {
            let mailbox = conn
                .session
                .examine(&folder.remote_name)
                .await
                .map_err(command_error)?;
            check_validity(&mailbox, validity, folder)?;
            let sized: Vec<Fetch> = conn
                .session
                .uid_fetch(remote_id, "(UID RFC822.SIZE)")
                .await
                .map_err(command_error)?
                .try_collect()
                .await
                .map_err(command_error)?;
            let size = sized.iter().find_map(|f| f.size).ok_or_else(|| {
                ProviderError::Other(tr!(
                    "message introuvable sur le serveur",
                    "message not found on the server"
                ))
            })?;
            if size > self.max_raw {
                return Err(ProviderError::Other(tr!(
                    "message trop lourd pour être téléchargé ({} Mo)",
                    "message too large to download ({} MB)",
                    size / (1024 * 1024)
                )));
            }
            let fetched: Vec<Fetch> = conn
                .session
                .uid_fetch(remote_id, "(UID BODY.PEEK[])")
                .await
                .map_err(command_error)?
                .try_collect()
                .await
                .map_err(command_error)?;
            fetched
                .iter()
                .find_map(|f| f.body().map(<[u8]>::to_vec))
                .ok_or_else(|| {
                    ProviderError::Other(tr!(
                        "message introuvable sur le serveur",
                        "message not found on the server"
                    ))
                })
        })
        .await
    }

    async fn set_flags(
        &self,
        folder: &RemoteFolder,
        remote_ids: &[String],
        change: FlagChange,
        validity: Option<i64>,
    ) -> Result<(), ProviderError> {
        let uids: Vec<u32> = remote_ids.iter().filter_map(|r| r.parse().ok()).collect();
        if uids.is_empty() {
            return Ok(());
        }
        let set = uid_set(&uids);
        self.with_conn(async |conn| {
            let mailbox = conn
                .session
                .select(&folder.remote_name)
                .await
                .map_err(command_error)?;
            check_validity(&mailbox, validity, folder)?;
            for (value, flag) in [(change.seen, "\\Seen"), (change.flagged, "\\Flagged")] {
                let Some(value) = value else { continue };
                let op = if value { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
                let _: Vec<Fetch> = conn
                    .session
                    .uid_store(&set, format!("{op} ({flag})"))
                    .await
                    .map_err(command_error)?
                    .try_collect()
                    .await
                    .map_err(command_error)?;
            }
            Ok(())
        })
        .await
    }

    async fn move_to(
        &self,
        folder: &RemoteFolder,
        remote_ids: &[String],
        target: FolderRole,
        validity: Option<i64>,
    ) -> Result<RemoteFolder, ProviderError> {
        let uids: Vec<u32> = remote_ids.iter().filter_map(|r| r.parse().ok()).collect();
        let gmail = self.is_gmail();
        self.with_conn(async |conn| {
            // Sans MOVE ni UIDPLUS, il faudrait un EXPUNGE de tout le dossier, qui effacerait aussi ce qu'un autre client a marqué supprimé.
            if folder.role != Some(FolderRole::All) && !conn.can_move && !conn.uidplus {
                return Err(ProviderError::Other(tr!(
                    "ce serveur ne sait pas déplacer un message sans risquer d'en effacer d'autres",
                    "this server can’t move a message without risking deleting others"
                )));
            }
            let destination = destination_on(conn, target, gmail).await?;
            if uids.is_empty() {
                return Ok(destination);
            }
            let mailbox = conn
                .session
                .select(&folder.remote_name)
                .await
                .map_err(command_error)?;
            check_validity(&mailbox, validity, folder)?;
            let set = uid_set(&uids);
            let to = destination.remote_name.as_str();
            if folder.role == Some(FolderRole::All) {
                // Retiré de « Tous les messages », un message serait supprimé chez Gmail : il y reste, et gagne seulement le dossier visé.
                conn.session.uid_copy(&set, to).await.map_err(command_error)?;
            } else if conn.can_move {
                conn.session.uid_mv(&set, to).await.map_err(command_error)?;
            } else {
                copy_then_expunge(conn, folder, &uids, to, validity).await?;
            }
            Ok(destination)
        })
        .await
    }

    async fn send(&self, message: &OutgoingMessage) -> Result<SendReport, ProviderError> {
        let Some(smtp) = &self.smtp else {
            return Err(ProviderError::Other(tr!(
                "aucun serveur d'envoi configuré pour ce compte",
                "no sending server is set up for this account"
            )));
        };
        let mime = crate::smtp::build(message)?;
        crate::smtp::send(smtp, &self.login, &mime).await?;
        // Le message est parti : une copie manquée dans Envoyés ne doit pas le faire renvoyer, mais elle est signalée.
        let mut report = SendReport::default();
        if !self.server_saves_sent() {
            let saved = match crate::smtp::archive(message) {
                Ok(raw) => self.save_sent(&message.message_id, &raw).await,
                Err(e) => Err(e),
            };
            if let Err(e) = saved {
                tracing::warn!(error = %e, "copie de l'envoi non rangée dans Envoyés");
                report.sent_copy_error = Some(e.to_string());
            }
        }
        Ok(report)
    }

    async fn save_draft(&self, message: &OutgoingMessage) -> Result<(), ProviderError> {
        let raw = crate::smtp::draft(message)?;
        self.save_draft_raw(&message.message_id, &raw).await
    }

    async fn delete_draft(&self, message_id: &str) -> Result<(), ProviderError> {
        self.with_conn(async |conn| {
            for folder in drafts_folders(conn).await? {
                conn.session.select(&folder).await.map_err(command_error)?;
                let found = drafts_with_id(conn, message_id).await?;
                erase(conn, &found).await?;
            }
            Ok(())
        })
        .await
    }

    fn watch(&self) -> BoxStream<'static, WatchHint> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(watch_inbox(self.server.clone(), self.login.clone(), tx));
        Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|hint| (hint, rx))
        }))
    }
}

/// Tous les dossiers de brouillons du compte : le sien, et ceux d'autres clients reconnus comme tels.
async fn drafts_folders(conn: &mut Conn) -> Result<Vec<String>, ProviderError> {
    Ok(remote_folders(&list_on(conn).await?)
        .into_iter()
        .filter(|f| f.role == Some(FolderRole::Drafts))
        .map(|f| f.remote_name)
        .collect())
}

/// UID des messages du dossier sélectionné dont le `Message-ID` est exactement `<message_id>` : HEADER cherche une sous-chaîne, sans tenir compte de la casse.
async fn drafts_with_id(conn: &mut Conn, message_id: &str) -> Result<Vec<u32>, ProviderError> {
    if message_id.is_empty() || message_id.contains(['"', '\\', '\r', '\n']) {
        return Err(ProviderError::Other(tr!(
            "identifiant de brouillon invalide : {message_id}",
            "invalid draft identifier: {message_id}"
        )));
    }
    let found: Vec<u32> = conn
        .session
        .uid_search(format!("UNDELETED HEADER Message-ID \"<{message_id}>\""))
        .await
        .map_err(command_error)?
        .into_iter()
        .collect();
    if found.is_empty() {
        return Ok(found);
    }
    let envelopes: Vec<Fetch> = conn
        .session
        .uid_fetch(uid_set(&found), "(UID ENVELOPE)")
        .await
        .map_err(command_error)?
        .try_collect()
        .await
        .map_err(command_error)?;
    let wanted = format!("<{message_id}>");
    Ok(envelopes
        .iter()
        .filter(|f| {
            f.envelope()
                .and_then(|e| e.message_id.as_ref())
                .is_some_and(|m| String::from_utf8_lossy(m).trim() == wanted)
        })
        .filter_map(|f| f.uid)
        .collect())
}

/// Efface ces messages du dossier sélectionné. Sans UIDPLUS, ils restent marqués supprimés : un EXPUNGE de tout le dossier effacerait aussi ce qu'un autre client y a marqué.
async fn erase(conn: &mut Conn, uids: &[u32]) -> Result<(), ProviderError> {
    if uids.is_empty() {
        return Ok(());
    }
    let set = uid_set(uids);
    store_flag(conn, &set, "+FLAGS.SILENT (\\Deleted)").await?;
    if conn.uidplus {
        let _: Vec<_> = conn
            .session
            .uid_expunge(&set)
            .await
            .map_err(command_error)?
            .try_collect()
            .await
            .map_err(command_error)?;
    }
    Ok(())
}

/// Déplacement sans MOVE (UIDPLUS seul) : copie, puis marquage et effacement de la source. COPY garde les drapeaux : marquée avant, la copie arriverait supprimée elle aussi. Un message déjà copié par un essai précédent, dont l'effacement avait échoué (droits…), n'est pas copié une seconde fois.
async fn copy_then_expunge(
    conn: &mut Conn,
    folder: &RemoteFolder,
    uids: &[u32],
    to: &str,
    validity: Option<i64>,
) -> Result<(), ProviderError> {
    let set = uid_set(uids);
    let fetched: Vec<Fetch> = conn
        .session
        .uid_fetch(&set, "(UID FLAGS ENVELOPE)")
        .await
        .map_err(command_error)?
        .try_collect()
        .await
        .map_err(command_error)?;
    let present: Vec<u32> = fetched.iter().filter_map(|f| f.uid).collect();
    let message_ids: Vec<(u32, String)> = fetched
        .iter()
        .filter_map(|f| {
            let id = f.envelope()?.message_id.as_ref()?;
            Some((f.uid?, String::from_utf8_lossy(id).trim().to_owned()))
        })
        .filter(|(_, id)| !id.is_empty() && !id.contains('"'))
        .collect();
    // Marqué supprimé par un autre client sans être effacé, le message garderait ce drapeau dans sa copie : il est d'abord rétabli.
    let deleted_elsewhere: Vec<u32> = fetched
        .iter()
        .filter(|f| f.flags().any(|flag| matches!(flag, Flag::Deleted)))
        .filter_map(|f| f.uid)
        .collect();
    if !deleted_elsewhere.is_empty() {
        let restored = uid_set(&deleted_elsewhere);
        let _ = store_flag(conn, &restored, "-FLAGS.SILENT (\\Deleted)").await;
        if !deleted_among(conn, &restored).await?.is_empty() {
            restore_deleted(conn, folder, validity, &[], &deleted_elsewhere).await;
            return Err(ProviderError::Other(tr!(
                "ces messages sont marqués supprimés et le serveur ne permet pas de les rétablir",
                "these messages are marked as deleted and the server doesn’t allow restoring them"
            )));
        }
    }
    if let Err(e) = copy_missing(conn, folder, uids, &message_ids, to, validity).await {
        restore_deleted(conn, folder, validity, &[], &deleted_elsewhere).await;
        return Err(e);
    }

    // Un refus du serveur (droits) ne remonte pas toujours de STORE : le marquage est relu.
    let _ = store_flag(conn, &set, "+FLAGS.SILENT (\\Deleted)").await;
    let deleted = deleted_among(conn, &set).await?;
    let mine: Vec<u32> = uids
        .iter()
        .copied()
        .filter(|u| !deleted_elsewhere.contains(u))
        .collect();
    let refused = || {
        ProviderError::Other(tr!(
            "le serveur ne permet pas d'effacer ces messages de leur dossier",
            "the server doesn’t allow deleting these messages from their folder"
        ))
    };
    if present.iter().any(|u| !deleted.contains(u)) {
        // Marqués en partie : la source reste telle quelle, la copie faite sera retrouvée au prochain essai.
        restore_deleted(conn, folder, validity, &mine, &deleted_elsewhere).await;
        return Err(refused());
    }

    // Un refus d'UID EXPUNGE ne remonte pas toujours non plus : ce qui reste est relu, et rendu tel qu'il était.
    let expunged: Result<Vec<_>, _> = match conn.session.uid_expunge(&set).await {
        Ok(stream) => stream.try_collect().await,
        Err(e) => Err(e),
    };
    let remaining = match expunged {
        Ok(_) => conn
            .session
            .uid_search(format!("UID {set}"))
            .await
            .map_err(command_error)?,
        Err(e) => {
            restore_deleted(conn, folder, validity, &mine, &deleted_elsewhere).await;
            return Err(command_error(e));
        }
    };
    if !remaining.is_empty() {
        restore_deleted(conn, folder, validity, &mine, &deleted_elsewhere).await;
        return Err(refused());
    }
    Ok(())
}

async fn store_flag(conn: &mut Conn, set: &str, change: &str) -> Result<(), ProviderError> {
    let _: Vec<Fetch> = conn
        .session
        .uid_store(set, change)
        .await
        .map_err(command_error)?
        .try_collect()
        .await
        .map_err(command_error)?;
    Ok(())
}

/// Ceux de ces messages marqués supprimés, relus sur le serveur.
async fn deleted_among(conn: &mut Conn, set: &str) -> Result<HashSet<u32>, ProviderError> {
    let flagged: Vec<Fetch> = conn
        .session
        .uid_fetch(set, "(UID FLAGS)")
        .await
        .map_err(command_error)?
        .try_collect()
        .await
        .map_err(command_error)?;
    Ok(flagged
        .iter()
        .filter(|f| f.flags().any(|flag| matches!(flag, Flag::Deleted)))
        .filter_map(|f| f.uid)
        .collect())
}

/// Copie vers `to` ceux des messages qui n'y sont pas déjà, laissés par un essai précédent dont l'effacement avait échoué. Le dossier source est sélectionné au retour.
async fn copy_missing(
    conn: &mut Conn,
    folder: &RemoteFolder,
    uids: &[u32],
    message_ids: &[(u32, String)],
    to: &str,
    validity: Option<i64>,
) -> Result<(), ProviderError> {
    let mut already = HashSet::new();
    if !message_ids.is_empty() {
        conn.session.examine(to).await.map_err(command_error)?;
        for (uid, id) in message_ids {
            let found: Vec<u32> = conn
                .session
                .uid_search(format!("UNDELETED HEADER Message-ID \"{id}\""))
                .await
                .map_err(command_error)?
                .into_iter()
                .collect();
            if found.is_empty() {
                continue;
            }
            // HEADER cherche une sous-chaîne, sans tenir compte de la casse : seul un identifiant identique désigne la copie.
            let envelopes: Vec<Fetch> = conn
                .session
                .uid_fetch(uid_set(&found), "(UID ENVELOPE)")
                .await
                .map_err(command_error)?
                .try_collect()
                .await
                .map_err(command_error)?;
            let same = envelopes.iter().any(|f| {
                f.envelope()
                    .and_then(|e| e.message_id.as_ref())
                    .is_some_and(|m| String::from_utf8_lossy(m).trim() == id)
            });
            if same {
                already.insert(*uid);
            }
        }
        let mailbox = conn
            .session
            .select(&folder.remote_name)
            .await
            .map_err(command_error)?;
        check_validity(&mailbox, validity, folder)?;
    }
    let to_copy: Vec<u32> = uids.iter().copied().filter(|u| !already.contains(u)).collect();
    if !to_copy.is_empty() {
        conn.session
            .uid_copy(uid_set(&to_copy), to)
            .await
            .map_err(command_error)?;
    }
    Ok(())
}

/// Rend aux messages d'un déplacement qui n'a pas abouti leur drapeau « supprimé » d'avant : retiré de `unflag`, remis à `flag`, dans le dossier source (resélectionné : l'échec a pu survenir ailleurs). Au mieux : la connexion est peut-être déjà perdue, et si le dossier a changé d'UIDVALIDITY, ces UID désignent d'autres messages.
async fn restore_deleted(
    conn: &mut Conn,
    folder: &RemoteFolder,
    validity: Option<i64>,
    unflag: &[u32],
    flag: &[u32],
) {
    let Ok(mailbox) = conn.session.select(&folder.remote_name).await else {
        return;
    };
    if check_validity(&mailbox, validity, folder).is_err() {
        return;
    }
    if !unflag.is_empty() {
        let _ = store_flag(conn, &uid_set(unflag), "-FLAGS.SILENT (\\Deleted)").await;
    }
    if !flag.is_empty() {
        let _ = store_flag(conn, &uid_set(flag), "+FLAGS.SILENT (\\Deleted)").await;
    }
}

/// Tous les dossiers du compte, tels que le serveur les liste.
async fn list_on(conn: &mut Conn) -> Result<Vec<Listed>, ProviderError> {
    let names: Vec<_> = conn
        .session
        .list(Some(""), Some("*"))
        .await
        .map_err(command_error)?
        .try_collect()
        .await
        .map_err(command_error)?;
    let listed: Vec<Listed> = names
        .iter()
        .map(|n| Listed {
            name: n.name().to_owned(),
            delimiter: n.delimiter().map(str::to_owned),
            attributes: n.attributes().iter().map(attribute_name).collect(),
        })
        .collect();
    // INBOX existe toujours : une liste sans elle est incomplète, et ses dossiers absents seraient retirés du cache.
    if !listed.iter().any(|l| l.name.eq_ignore_ascii_case("INBOX")) {
        return Err(ProviderError::Network(tr!(
            "liste des dossiers incomplète",
            "incomplete folder list"
        )));
    }
    Ok(listed)
}

/// Dossier de rôle `target`, créé s'il manque. Chez Gmail, archiver revient à ne garder le message que dans « Tous les messages ».
async fn destination_on(
    conn: &mut Conn,
    target: FolderRole,
    gmail: bool,
) -> Result<RemoteFolder, ProviderError> {
    let listed = list_on(conn).await?;
    let folders = remote_folders(&listed);
    let with_role = |role: FolderRole| folders.iter().find(|f| f.role == Some(role)).cloned();
    if gmail
        && target == FolderRole::Archive
        && let Some(all) = with_role(FolderRole::All)
    {
        return Ok(all);
    }
    if let Some(found) = with_role(target) {
        return Ok(found);
    }
    let name = match target {
        FolderRole::Archive => "Archive",
        FolderRole::Junk => "Junk",
        FolderRole::Drafts => "Drafts",
        FolderRole::Trash => "Trash",
        other => {
            return Err(ProviderError::Other(tr!(
                "aucun dossier « {} » sur le serveur",
                "no “{}” folder on the server",
                other.as_str()
            )));
        }
    };
    // Certains serveurs (Courier…) ne créent de dossiers que sous INBOX.
    let nested = listed
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case("INBOX"))
        .and_then(|l| l.delimiter.clone())
        .map(|d| format!("INBOX{d}{name}"));
    let mut created = None;
    for candidate in std::iter::once(name.to_owned()).chain(nested) {
        if conn.session.create(&candidate).await.is_ok() {
            let _ = conn.session.subscribe(&candidate).await;
            created = Some(candidate);
            break;
        }
    }
    let created = created.ok_or_else(|| {
        ProviderError::Other(tr!(
            "dossier « {name} » impossible à créer",
            "couldn’t create the “{name}” folder"
        ))
    })?;
    remote_folders(&list_on(conn).await?)
        .into_iter()
        .find(|f| f.remote_name == created)
        .map(|mut f| {
            f.role = Some(target);
            f
        })
        .ok_or_else(|| {
            ProviderError::Other(tr!(
                "dossier « {name} » créé mais introuvable",
                "the “{name}” folder was created but can’t be found"
            ))
        })
}

/// Les UID connus de l'appelant valent-ils encore dans ce dossier ? Sinon, ils désigneraient d'autres messages.
fn check_validity(
    mailbox: &async_imap::types::Mailbox,
    expected: Option<i64>,
    folder: &RemoteFolder,
) -> Result<(), ProviderError> {
    match expected {
        Some(v) if mailbox.uid_validity.map(i64::from) != Some(v) => Err(ProviderError::Other(tr!(
            "les identifiants de {} ont changé : réessaie après la prochaine synchro",
            "the identifiers in {} have changed: try again after the next sync",
            folder.display_name
        ))),
        _ => Ok(()),
    }
}

/// Connexion IDLE dédiée à la boîte de réception. Se reconnecte après une coupure, s'arrête quand le moteur n'écoute plus.
async fn watch_inbox(server: ServerConfig, login: Login, tx: mpsc::Sender<WatchHint>) {
    loop {
        match idle_session(&server, &login, &tx).await {
            Ok(()) => return,
            Err(e) => tracing::info!(host = %server.host, error = %e, "IDLE interrompu, reconnexion"),
        }
        tokio::select! {
            _ = tokio::time::sleep(RECONNECT_DELAY) => {}
            _ = tx.closed() => return,
        }
    }
}

/// `Ok` : le moteur n'écoute plus. `Err` : la connexion est à refaire.
async fn idle_session(
    server: &ServerConfig,
    login: &Login,
    tx: &mpsc::Sender<WatchHint>,
) -> Result<(), ProviderError> {
    let mut session = connect(server, login).await?;
    let caps = bounded(server, session.capabilities()).await?;
    if !caps.has_str("IDLE") {
        drop(session);
        loop {
            tokio::select! {
                _ = tokio::time::sleep(POLL_WITHOUT_IDLE) => {
                    if tx.send(WatchHint::Any).await.is_err() {
                        return Ok(());
                    }
                }
                _ = tx.closed() => return Ok(()),
            }
        }
    }
    bounded(server, session.examine("INBOX")).await?;
    // Ce qui est arrivé avant l'écoute (coupure, veille) n'est pas annoncé par IDLE : on demande une synchro de rattrapage.
    let _ = tx.try_send(WatchHint::Folder("INBOX".into()));
    loop {
        let mut handle = session.idle();
        bounded(server, handle.init()).await?;
        let outcome = {
            let (wait, _stop) = handle.wait_with_timeout(IDLE_RENEW);
            tokio::select! {
                r = wait => Some(r.map_err(command_error)?),
                _ = tx.closed() => None,
            }
        };
        let Some(outcome) = outcome else {
            // Personne n'écoute plus : inutile d'attendre la réponse du serveur.
            return Ok(());
        };
        if let async_imap::extensions::idle::IdleResponse::NewData(data) = &outcome
            && is_change(data.parsed())
        {
            // Un indice déjà en attente suffit.
            let _ = tx.try_send(WatchHint::Folder("INBOX".into()));
        }
        session = tokio::select! {
            r = bounded(server, handle.done()) => r?,
            _ = tx.closed() => return Ok(()),
        };
        while session.unsolicited_responses.try_recv().is_ok() {}
    }
}

/// Une commande sur la connexion IDLE qui ne répond plus fait reconnecter.
async fn bounded<T>(
    server: &ServerConfig,
    command: impl Future<Output = async_imap::error::Result<T>>,
) -> Result<T, ProviderError> {
    match tokio::time::timeout(IDLE_COMMAND_TIMEOUT, command).await {
        Ok(r) => r.map_err(command_error),
        Err(_) => Err(ProviderError::Network(tr!(
            "{} ne répond plus",
            "{} isn’t responding",
            server.host
        ))),
    }
}

fn is_change(response: &Response<'_>) -> bool {
    matches!(
        response,
        Response::MailboxData(MailboxDatum::Exists(_) | MailboxDatum::Recent(_))
            | Response::Expunge(_)
            | Response::Fetch(..)
            | Response::Vanished { .. }
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use thoda_core::{MailProvider, ProviderError};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::{ImapProvider, flags_query};
    use crate::config::{Security, ServerConfig};

    /// Faux serveur qui accepte l'identification puis ne répond plus à rien.
    async fn silent_after_login() -> ServerConfig {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let login = lines.next_line().await.unwrap().unwrap();
            let tag = login.split(' ').next().unwrap().to_owned();
            write
                .write_all(format!("{tag} OK logged in\r\n").as_bytes())
                .await
                .unwrap();
            while lines.next_line().await.unwrap().is_some() {}
        });
        ServerConfig {
            host: "127.0.0.1".into(),
            port,
            security: Security::None,
            username: "moi".into(),
            certificate: None,
        }
    }

    /// Pendant IDLE, le serveur annonce un message puis ne répond plus à DONE : l'indice arrive quand même, et couper l'écoute libère la connexion.
    #[tokio::test]
    async fn idle_survives_a_server_that_ignores_done() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (closed_tx, closed_rx) = tokio::sync::oneshot::channel();
        let (caught_up_tx, caught_up_rx) = tokio::sync::oneshot::channel::<()>();
        let mut caught_up_rx = Some(caught_up_rx);
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            while let Some(line) = lines.next_line().await.unwrap() {
                let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                let reply = match command.split(' ').next().unwrap_or_default() {
                    "LOGIN" => format!("{tag} OK logged in\r\n"),
                    "CAPABILITY" => format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK done\r\n"),
                    "EXAMINE" => {
                        format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK [READ-ONLY] done\r\n")
                    }
                    "IDLE" => {
                        // Le nouveau message arrive une fois l'indice de rattrapage lu.
                        write.write_all(b"+ idling\r\n").await.unwrap();
                        if let Some(rx) = caught_up_rx.take() {
                            let _ = rx.await;
                        }
                        "* 1 EXISTS\r\n".to_owned()
                    }
                    // DONE et le reste : silence.
                    _ => continue,
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
            let _ = closed_tx.send(());
        });
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        );

        let mut hints = provider.watch();
        let catch_up =
            tokio::time::timeout(Duration::from_secs(5), futures::StreamExt::next(&mut hints)).await;
        assert!(matches!(catch_up, Ok(Some(_))), "{catch_up:?}");
        caught_up_tx.send(()).unwrap();
        let hint = tokio::time::timeout(Duration::from_secs(5), futures::StreamExt::next(&mut hints)).await;
        assert!(
            matches!(hint, Ok(Some(_))),
            "le nouveau message est signalé : {hint:?}"
        );
        drop(hints);
        let closed = tokio::time::timeout(Duration::from_secs(5), closed_rx).await;
        assert!(closed.is_ok(), "la connexion IDLE est libérée");
    }

    /// Sans MOVE ni UIDPLUS, déplacer imposerait un EXPUNGE de tout le dossier, qui effacerait aussi les messages qu'un autre client a marqués supprimés : rien n'est touché.
    #[tokio::test]
    async fn a_server_without_targeted_expunge_is_left_untouched() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = commands.clone();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                seen.lock().unwrap().push(command.to_owned());
                let reply = match command.split(' ').next().unwrap_or_default() {
                    "CAPABILITY" => format!("* CAPABILITY IMAP4rev1\r\n{tag} OK done\r\n"),
                    "LIST" => format!(
                        "* LIST () \"/\" INBOX\r\n* LIST (\\Archive) \"/\" Archive\r\n{tag} OK done\r\n"
                    ),
                    "SELECT" | "EXAMINE" => {
                        format!("* 2 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK done\r\n")
                    }
                    _ => format!("{tag} OK done\r\n"),
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        );
        let inbox = thoda_core::RemoteFolder {
            remote_name: "INBOX".into(),
            display_name: "Inbox".into(),
            role: Some(thoda_core::FolderRole::Inbox),
        };
        let moved = provider
            .move_to(&inbox, &["1".into()], thoda_core::FolderRole::Archive, Some(1))
            .await;
        assert!(moved.is_err(), "{moved:?}");
        let sent = commands.lock().unwrap().join("\n");
        assert!(
            !sent.contains("EXPUNGE") && !sent.contains("COPY") && !sent.contains("STORE"),
            "{sent}"
        );
    }

    #[derive(Default, Clone, Copy)]
    struct Uidplus {
        /// `Message-ID` du message non supprimé que la recherche trouve dans le dossier d'arrivée.
        in_destination: Option<&'static str>,
        /// Le serveur refuse de changer le drapeau `\Deleted`.
        store_refused: bool,
        /// Le dossier d'arrivée ne peut pas être lu.
        examine_refused: bool,
        /// Un autre client a marqué le message supprimé sans l'effacer.
        deleted_elsewhere: bool,
        /// Le serveur refuse l'effacement ciblé.
        expunge_refused: bool,
    }

    /// Faux serveur avec UIDPLUS mais sans MOVE, qui tient le drapeau `\Deleted` du message 1. Renvoie les commandes reçues ; une copie faite alors que la source est marquée supprimée y est notée « COPIE SUPPRIMÉE ».
    async fn uidplus_server(fake: Uidplus) -> (ServerConfig, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let Uidplus {
            in_destination,
            store_refused,
            examine_refused,
            deleted_elsewhere,
            expunge_refused,
        } = fake;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = commands.clone();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut deleted = deleted_elsewhere;
            let mut expunged = false;
            let mut examining = false;
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                seen.lock().unwrap().push(command.to_owned());
                let words: Vec<&str> = command.split(' ').collect();
                let verb = if words.first() == Some(&"UID") {
                    words.get(1).copied().unwrap_or_default()
                } else {
                    words[0]
                };
                let reply = match verb {
                    "CAPABILITY" => format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK done\r\n"),
                    "COPY" => {
                        if deleted {
                            seen.lock().unwrap().push("COPIE SUPPRIMÉE".into());
                        }
                        format!("{tag} OK done\r\n")
                    }
                    "EXPUNGE" if expunge_refused => format!("{tag} NO effacement refusé\r\n"),
                    "EXPUNGE" => {
                        expunged = deleted;
                        format!("{tag} OK done\r\n")
                    }
                    "SEARCH" if command.contains("SEARCH UID") => {
                        let left = if expunged { "" } else { " 1" };
                        format!("* SEARCH{left}\r\n{tag} OK done\r\n")
                    }
                    "STORE" if !store_refused => {
                        deleted = command.contains("+FLAGS");
                        format!("{tag} OK done\r\n")
                    }
                    "LIST" => {
                        format!("* LIST () \"/\" INBOX\r\n* LIST (\\Junk) \"/\" Junk\r\n{tag} OK done\r\n")
                    }
                    "EXAMINE" if examine_refused => format!("{tag} NO accès refusé\r\n"),
                    "SELECT" | "EXAMINE" => {
                        examining = verb == "EXAMINE";
                        format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK done\r\n")
                    }
                    "FETCH" if examining => format!(
                        "* 1 FETCH (UID 4 ENVELOPE (NIL \"Promo\" NIL NIL NIL NIL NIL NIL NIL \"{}\"))\r\n{tag} OK done\r\n",
                        in_destination.unwrap_or_default()
                    ),
                    "FETCH" => {
                        let mut items = vec!["UID 1".to_owned()];
                        if command.contains("FLAGS") {
                            items.push(format!("FLAGS ({})", if deleted { "\\Deleted" } else { "" }));
                        }
                        if command.contains("ENVELOPE") {
                            items.push(
                                "ENVELOPE (NIL \"Promo\" NIL NIL NIL NIL NIL NIL NIL \"<promo@pub.example>\")".into(),
                            );
                        }
                        format!("* 1 FETCH ({})\r\n{tag} OK done\r\n", items.join(" "))
                    }
                    "SEARCH" if in_destination.is_some() => format!("* SEARCH 4\r\n{tag} OK done\r\n"),
                    "SEARCH" => format!("* SEARCH\r\n{tag} OK done\r\n"),
                    "STORE" if store_refused => format!("{tag} NO permission refusée\r\n"),
                    _ => format!("{tag} OK done\r\n"),
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        (
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            commands,
        )
    }

    /// Serveur avec deux dossiers de brouillons : le brouillon `<d4@exemple.fr>` (UID 7) est dans le second. Note les commandes avec le dossier sélectionné.
    async fn two_drafts_folders() -> (ServerConfig, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = commands.clone();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            let mut selected = String::new();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                seen.lock().unwrap().push(format!("{selected}: {command}"));
                let words: Vec<&str> = command.split(' ').collect();
                let verb = if words.first() == Some(&"UID") {
                    words.get(1).copied().unwrap_or_default()
                } else {
                    words[0]
                };
                let here = selected == "Brouillons";
                let reply = match verb {
                    "CAPABILITY" => format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK done\r\n"),
                    "LIST" => format!(
                        "* LIST () \"/\" INBOX\r\n* LIST (\\Drafts) \"/\" Drafts\r\n* LIST (\\Drafts) \"/\" Brouillons\r\n{tag} OK done\r\n"
                    ),
                    "SELECT" | "EXAMINE" => {
                        selected = words.get(1).unwrap_or(&"").trim_matches('"').to_owned();
                        format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK done\r\n")
                    }
                    "SEARCH" if here => format!("* SEARCH 7\r\n{tag} OK done\r\n"),
                    "SEARCH" => format!("* SEARCH\r\n{tag} OK done\r\n"),
                    "FETCH" if here => format!(
                        "* 1 FETCH (UID 7 ENVELOPE (NIL \"Projet\" NIL NIL NIL NIL NIL NIL NIL \"<d4@exemple.fr>\"))\r\n{tag} OK done\r\n"
                    ),
                    _ => format!("{tag} OK done\r\n"),
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        (
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            commands,
        )
    }

    /// Un brouillon rangé dans un second dossier de brouillons (celui d'un autre client) est retiré là où il est.
    #[tokio::test]
    async fn a_draft_is_deleted_from_every_drafts_folder() {
        let (server, commands) = two_drafts_folders().await;
        let provider = ImapProvider::new(server, "secret".into());
        provider.delete_draft("d4@exemple.fr").await.unwrap();
        let seen = commands.lock().unwrap().clone();
        assert!(
            seen.iter()
                .any(|c| c.starts_with("Brouillons: UID STORE 7 +FLAGS")),
            "{seen:#?}"
        );
        assert!(seen.iter().any(|c| c == "Brouillons: UID EXPUNGE 7"), "{seen:#?}");
    }

    fn inbox_folder() -> thoda_core::RemoteFolder {
        thoda_core::RemoteFolder {
            remote_name: "INBOX".into(),
            display_name: "Inbox".into(),
            role: Some(thoda_core::FolderRole::Inbox),
        }
    }

    /// Copié lors d'un essai précédent dont l'effacement avait échoué : le message n'est pas copié une seconde fois, seulement effacé de la source.
    #[tokio::test]
    async fn a_copy_left_by_a_failed_move_is_not_repeated() {
        let (server, commands) = uidplus_server(Uidplus {
            in_destination: Some("<promo@pub.example>"),
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await
            .unwrap();
        let sent = commands.lock().unwrap().join("\n");
        assert!(!sent.contains("COPY"), "{sent}");
        assert!(
            sent.contains("UNDELETED HEADER Message-ID"),
            "une copie déjà marquée supprimée ne compte pas : {sent}"
        );
        assert!(
            sent.contains("UID STORE 1 +FLAGS.SILENT") && sent.contains("UID EXPUNGE 1"),
            "{sent}"
        );
    }

    /// La recherche par en-tête trouve aussi une sous-chaîne, sans tenir compte de la casse : un message à l'identifiant voisin n'est pas pris pour la copie, et la source n'est effacée qu'une fois copiée.
    #[tokio::test]
    async fn a_lookalike_message_id_is_not_taken_for_the_copy() {
        for lookalike in ["<PROMO@pub.example>", "<x@y> (voir <promo@pub.example>)"] {
            let (server, commands) = uidplus_server(Uidplus {
                in_destination: Some(lookalike),
                ..Default::default()
            })
            .await;
            let provider = ImapProvider::new(server, "secret".into());
            provider
                .move_to(
                    &inbox_folder(),
                    &["1".into()],
                    thoda_core::FolderRole::Junk,
                    Some(1),
                )
                .await
                .unwrap();
            let sent = commands.lock().unwrap().clone();
            assert!(
                sent.iter().any(|c| c.starts_with("UID COPY 1")),
                "{lookalike} : {sent:?}"
            );
        }
    }

    /// COPY garde les drapeaux : la copie est faite avant de marquer la source supprimée, sans quoi elle arriverait marquée elle aussi, et un EXPUNGE du dossier d'arrivée l'effacerait.
    #[tokio::test]
    async fn the_copy_is_made_before_the_source_is_flagged() {
        let (server, commands) = uidplus_server(Uidplus::default()).await;
        let provider = ImapProvider::new(server, "secret".into());
        provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await
            .unwrap();
        let sent = commands.lock().unwrap().clone();
        let copy = sent
            .iter()
            .position(|c| c.starts_with("UID COPY"))
            .expect("copié");
        let flag = sent
            .iter()
            .position(|c| c.contains("+FLAGS.SILENT (\\Deleted)"))
            .expect("source marquée");
        let expunge = sent
            .iter()
            .position(|c| c.starts_with("UID EXPUNGE"))
            .expect("effacé");
        assert!(copy < flag && flag < expunge, "{sent:?}");
    }

    /// Sans droit d'effacer dans la source, le déplacement échoue sans rien effacer ; la copie faite sera retrouvée au prochain essai (voir plus haut).
    #[tokio::test]
    async fn nothing_is_expunged_without_the_right_to_delete() {
        let (server, commands) = uidplus_server(Uidplus {
            store_refused: true,
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        let moved = provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await;
        let sent = commands.lock().unwrap().join("\n");
        assert!(moved.is_err(), "{moved:?}\n{sent}");
        assert!(!sent.contains("EXPUNGE"), "{sent}");
    }

    /// Le dossier d'arrivée ne peut pas être lu : rien n'est copié ni marqué supprimé dans la source.
    #[tokio::test]
    async fn a_failed_preparation_leaves_the_source_untouched() {
        let (server, commands) = uidplus_server(Uidplus {
            examine_refused: true,
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        let moved = provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await;
        let sent = commands.lock().unwrap().clone();
        assert!(moved.is_err(), "{sent:?}");
        assert!(
            !sent.iter().any(|c| c.contains("COPY") || c.contains("STORE")),
            "{sent:?}"
        );
    }

    /// Marqué supprimé par un autre client sans être effacé, le message garderait ce drapeau dans sa copie, qu'un EXPUNGE des archives effacerait : il est rétabli avant la copie.
    #[tokio::test]
    async fn a_message_deleted_elsewhere_is_not_copied_as_deleted() {
        let (server, commands) = uidplus_server(Uidplus {
            deleted_elsewhere: true,
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await
            .unwrap();
        let sent = commands.lock().unwrap().clone();
        assert!(sent.iter().any(|c| c.starts_with("UID COPY")), "{sent:?}");
        assert!(!sent.iter().any(|c| c == "COPIE SUPPRIMÉE"), "{sent:?}");
        assert!(sent.iter().any(|c| c.starts_with("UID EXPUNGE")), "{sent:?}");
    }

    /// Le drapeau posé par un autre client ne peut pas être retiré : rien n'est copié ni effacé.
    #[tokio::test]
    async fn a_message_deleted_elsewhere_that_cannot_be_restored_is_not_moved() {
        let (server, commands) = uidplus_server(Uidplus {
            deleted_elsewhere: true,
            store_refused: true,
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        let moved = provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await;
        let sent = commands.lock().unwrap().clone();
        assert!(moved.is_err(), "{sent:?}");
        assert!(
            !sent.iter().any(|c| c.contains("COPY") || c.contains("EXPUNGE")),
            "{sent:?}"
        );
    }

    /// La copie échoue après le rétablissement : le message retrouve le drapeau posé par l'autre client.
    #[tokio::test]
    async fn a_failed_move_gives_back_the_deleted_flag_set_elsewhere() {
        let (server, commands) = uidplus_server(Uidplus {
            deleted_elsewhere: true,
            examine_refused: true,
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        let moved = provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await;
        let sent = commands.lock().unwrap().clone();
        assert!(moved.is_err(), "{sent:?}");
        let last_store = sent
            .iter()
            .rev()
            .find(|c| c.contains("STORE"))
            .expect("drapeau touché");
        assert!(last_store.contains("+FLAGS"), "{sent:?}");
        assert!(!sent.iter().any(|c| c.contains("EXPUNGE")), "{sent:?}");
    }

    /// L'effacement ciblé est refusé après le marquage : la source perd le drapeau posé pour le déplacement, que d'autres clients prendraient pour une suppression.
    #[tokio::test]
    async fn a_refused_expunge_takes_back_the_deleted_flag() {
        let (server, commands) = uidplus_server(Uidplus {
            expunge_refused: true,
            ..Default::default()
        })
        .await;
        let provider = ImapProvider::new(server, "secret".into());
        let moved = provider
            .move_to(
                &inbox_folder(),
                &["1".into()],
                thoda_core::FolderRole::Junk,
                Some(1),
            )
            .await;
        let sent = commands.lock().unwrap().clone();
        assert!(moved.is_err(), "{sent:?}");
        let expunge = sent
            .iter()
            .position(|c| c.starts_with("UID EXPUNGE"))
            .expect("effacement tenté");
        assert!(
            sent[expunge..]
                .iter()
                .any(|c| c.contains("STORE 1 -FLAGS.SILENT (\\Deleted)")),
            "{sent:?}"
        );
    }

    /// Le message est parti même si sa copie ne peut pas être rangée : l'envoi réussit, et le dit.
    #[tokio::test]
    async fn a_sent_copy_that_could_not_be_saved_is_reported() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let (smtp, _) = crate::smtp::tests::fake_smtp("235 ok\r\n").await;
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port: closed,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        )
        .with_smtp(Some(smtp));
        let report = provider.send(&crate::smtp::tests::outgoing()).await.unwrap();
        assert!(report.sent_copy_error.is_some(), "{report:?}");
    }

    #[tokio::test]
    async fn login_check_does_not_wait_forever_for_logout() {
        let server = silent_after_login().await;
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            super::check_login(&server, &"secret".into()),
        )
        .await;
        assert!(matches!(result, Ok(Ok(()))), "{result:?}");
    }

    /// Une connexion muette après l'identification ne doit pas bloquer la synchro.
    #[tokio::test]
    async fn a_server_that_stops_answering_after_login_times_out() {
        let server = silent_after_login().await;
        let provider = ImapProvider::new(server, "secret".into()).with_timeout(Duration::from_millis(300));
        let result = tokio::time::timeout(Duration::from_secs(5), provider.list_folders()).await;
        assert!(matches!(result, Ok(Err(ProviderError::Network(_)))), "{result:?}");
    }

    /// Les messages arrivés pendant une coupure sont déjà là à l'EXAMINE : l'écoute rétablie doit le signaler sans attendre un nouveau changement.
    #[tokio::test]
    async fn listening_again_asks_for_a_catch_up_sync() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            while let Some(line) = lines.next_line().await.unwrap() {
                let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                let reply = match command.split(' ').next().unwrap_or_default() {
                    "LOGIN" => format!("{tag} OK logged in\r\n"),
                    "CAPABILITY" => format!("* CAPABILITY IMAP4rev1 IDLE\r\n{tag} OK done\r\n"),
                    "EXAMINE" => {
                        format!("* 3 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK [READ-ONLY] done\r\n")
                    }
                    "IDLE" => "+ idling\r\n".to_owned(),
                    _ => continue,
                };
                write.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        );

        let mut hints = provider.watch();
        let hint = tokio::time::timeout(Duration::from_secs(5), futures::StreamExt::next(&mut hints)).await;
        assert!(matches!(hint, Ok(Some(_))), "{hint:?}");
    }

    /// Le serveur ferme la connexion restée inactive entre deux passes (délai, veille du Mac) : la passe suivante en rouvre une au lieu d'échouer.
    #[tokio::test]
    async fn reconnects_when_the_server_closed_the_idle_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for connection in 0..2 {
                let (socket, _) = listener.accept().await.unwrap();
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"* OK ready\r\n").await.unwrap();
                // Première connexion : fermée par le serveur peu après la première passe.
                let mut close_at = None;
                loop {
                    let next = match close_at {
                        Some(at) => match tokio::time::timeout_at(at, lines.next_line()).await {
                            Ok(next) => next,
                            Err(_) => break,
                        },
                        None => lines.next_line().await,
                    };
                    let Ok(Some(line)) = next else { break };
                    let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                    let reply = match command.split(' ').next().unwrap_or_default() {
                        "LOGIN" | "NOOP" => format!("{tag} OK done\r\n"),
                        "CAPABILITY" => format!("* CAPABILITY IMAP4rev1\r\n{tag} OK done\r\n"),
                        "LIST" => format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK done\r\n"),
                        _ => format!("{tag} BAD unknown\r\n"),
                    };
                    write.write_all(reply.as_bytes()).await.unwrap();
                    if connection == 0 && command.starts_with("LIST") {
                        close_at = Some(tokio::time::Instant::now() + Duration::from_millis(20));
                    }
                }
            }
        });
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        )
        .with_revalidate_after(Duration::ZERO);

        assert_eq!(provider.list_folders().await.unwrap().len(), 1);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let again = provider.list_folders().await;
        assert!(matches!(&again, Ok(folders) if folders.len() == 1), "{again:?}");
    }

    /// Connexion coupée au milieu d'une réponse : async-imap rend une liste partielle sans erreur. Elle ne doit pas passer pour la liste complète (les dossiers absents seraient retirés du cache).
    #[tokio::test]
    async fn a_connection_cut_mid_response_is_an_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.unwrap();
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                match command.split(' ').next().unwrap_or_default() {
                    "LOGIN" => write
                        .write_all(format!("{tag} OK done\r\n").as_bytes())
                        .await
                        .unwrap(),
                    "CAPABILITY" => write
                        .write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK done\r\n").as_bytes())
                        .await
                        .unwrap(),
                    "LIST" => {
                        write
                            .write_all(b"* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n")
                            .await
                            .unwrap();
                        return;
                    }
                    _ => {}
                }
            }
        });
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        );
        let listed = provider.list_folders().await;
        assert!(matches!(listed, Err(ProviderError::Network(_))), "{listed:?}");
    }

    /// Des UID relevés avant un changement d'UIDVALIDITY désignent d'autres messages : rien n'est marqué ni téléchargé.
    #[tokio::test]
    async fn nothing_is_read_or_flagged_when_uidvalidity_changed() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let stored = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = stored.clone();
        tokio::spawn(async move {
            // Le refus referme la connexion : le second appel en ouvre une autre.
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"* OK ready\r\n").await.unwrap();
                while let Ok(Some(line)) = lines.next_line().await {
                    let (tag, command) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                    let reply = match command.split(' ').next().unwrap_or_default() {
                        "LOGIN" | "NOOP" => format!("{tag} OK done\r\n"),
                        "CAPABILITY" => format!("* CAPABILITY IMAP4rev1\r\n{tag} OK done\r\n"),
                        "SELECT" | "EXAMINE" => {
                            format!("* 3 EXISTS\r\n* OK [UIDVALIDITY 2] ok\r\n{tag} OK done\r\n")
                        }
                        "UID" => {
                            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            format!("{tag} OK done\r\n")
                        }
                        _ => format!("{tag} BAD unknown\r\n"),
                    };
                    write.write_all(reply.as_bytes()).await.unwrap();
                }
            }
        });
        let provider = ImapProvider::new(
            ServerConfig {
                host: "127.0.0.1".into(),
                port,
                security: Security::None,
                username: "moi".into(),
                certificate: None,
            },
            "secret".into(),
        );
        let inbox = thoda_core::RemoteFolder {
            remote_name: "INBOX".into(),
            display_name: "Inbox".into(),
            role: None,
        };
        let seen = thoda_core::FlagChange {
            seen: Some(true),
            flagged: None,
        };

        let stale = provider.set_flags(&inbox, &["7".into()], seen, Some(1)).await;
        assert!(stale.is_err(), "{stale:?}");
        assert_eq!(
            stored.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "aucun STORE envoyé"
        );

        provider
            .set_flags(&inbox, &["7".into()], seen, Some(2))
            .await
            .unwrap();
        assert_eq!(stored.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Même règle pour télécharger un message : aucun FETCH avec un UID périmé.
        assert!(provider.fetch_raw(&inbox, "7", Some(1)).await.is_err());
        assert_eq!(stored.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn flags_query_falls_back_to_all_flags_without_a_usable_modseq() {
        assert_eq!(
            flags_query(true, Some(41), Some(42)),
            "(UID FLAGS) (CHANGEDSINCE 41)"
        );
        assert_eq!(flags_query(false, Some(41), Some(42)), "(UID FLAGS)");
        // CONDSTORE annoncé, mais NOMODSEQ pour ce dossier : rien à comparer.
        assert_eq!(flags_query(true, None, None), "(UID FLAGS)");
        assert_eq!(flags_query(true, Some(41), None), "(UID FLAGS)");
    }

    #[test]
    fn only_the_mailbox_own_sending_server_keeps_a_copy() {
        let server = |host: &str, username: &str| ServerConfig {
            host: host.into(),
            port: 993,
            security: Security::Tls,
            username: username.into(),
            certificate: None,
        };
        let saves = |imap: &str, smtp: Option<(&str, &str)>| {
            ImapProvider::new(server(imap, "moi@exemple.fr"), "secret".into())
                .with_smtp(smtp.map(|(host, username)| server(host, username)))
                .server_saves_sent()
        };
        let me = "Moi@exemple.fr";
        assert!(saves("imap.gmail.com", Some(("smtp.gmail.com", me))));
        assert!(saves("outlook.office365.com", Some(("smtp.office365.com", me))));
        assert!(saves(
            "outlook.office365.com",
            Some(("smtp-mail.outlook.com", me))
        ));
        assert!(!saves("outlook.office365.com", Some(("smtp.relais.example", me))));
        assert!(!saves("imap.gmail.com", Some(("smtp.relais.example", me))));
        assert!(!saves("imap.gmail.com", Some(("smtp.office365.com", me))));
        assert!(!saves("imap.exemple.fr", Some(("smtp.gmail.com", me))));
        assert!(
            !saves(
                "outlook.office365.com",
                Some(("smtp.office365.com", "autre@exemple.fr"))
            ),
            "la copie va dans l'autre boîte"
        );
        assert!(!saves("imap.gmail.com", None));
    }
}
