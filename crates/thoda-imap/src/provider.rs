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
    OutgoingMessage, ProviderError, RemoteFolder, SendReport, SyncCursor, WatchHint,
};
use tokio::sync::{Mutex, mpsc};

use crate::config::ServerConfig;
use crate::connect::{Session, command_error, connect};
use crate::folders::{Listed, remote_folders};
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
    last_used: Instant,
}

pub struct ImapProvider {
    server: ServerConfig,
    /// Serveur d'envoi, avec le même mot de passe.
    smtp: Option<ServerConfig>,
    password: String,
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
    pub fn new(server: ServerConfig, password: String) -> Self {
        Self {
            server,
            smtp: None,
            password,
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

    /// Gmail range lui-même une copie de chaque envoi dans ses Messages envoyés.
    fn server_saves_sent(&self) -> bool {
        let host = self.server.host.to_ascii_lowercase();
        host == "imap.gmail.com" || host == "imap.googlemail.com"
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
                let mut session = connect(&self.server, &self.password).await?;
                let caps = session.capabilities().await.map_err(command_error)?;
                let condstore = caps.has_str("CONDSTORE") || caps.has_str("QRESYNC");
                *guard = Some(Conn {
                    session,
                    condstore,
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
            Err(_) => Err(ProviderError::Network(format!(
                "{} ne répond plus",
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
        Err(_) => Err(ProviderError::Network("le serveur ne répond plus".into())),
    }
}

/// Vide les réponses non sollicitées (EXISTS, EXPUNGE…) : la synchro relit de toute façon l'état du dossier.
fn drain(conn: Option<&mut Conn>) {
    if let Some(conn) = conn {
        while conn.session.unsolicited_responses.try_recv().is_ok() {}
    }
}

/// Vérifie l'adresse, le mot de passe et le serveur, sans rien synchroniser.
pub async fn check_login(server: &ServerConfig, password: &str) -> Result<(), ProviderError> {
    let mut session = connect(server, password).await?;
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
            let mut listing: Vec<u32> = if mailbox.exists == 0 {
                vec![]
            } else {
                session
                    .uid_search("ALL")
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
        self.with_conn(async |conn| {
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
                return Err(ProviderError::Network("liste des dossiers incomplète".into()));
            }
            Ok(remote_folders(&listed))
        })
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
            let size = sized
                .iter()
                .find_map(|f| f.size)
                .ok_or_else(|| ProviderError::Other("message introuvable sur le serveur".into()))?;
            if size > self.max_raw {
                return Err(ProviderError::Other(format!(
                    "message trop lourd pour être téléchargé ({} Mo)",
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
                .ok_or_else(|| ProviderError::Other("message introuvable sur le serveur".into()))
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

    async fn move_to(&self, _: &RemoteFolder, _: &[String], _: FolderRole) -> Result<(), ProviderError> {
        // Jalon 3 (archiver, supprimer depuis la lecture).
        Err(ProviderError::Unsupported)
    }

    async fn send(&self, message: &OutgoingMessage) -> Result<SendReport, ProviderError> {
        let Some(smtp) = &self.smtp else {
            return Err(ProviderError::Other(
                "aucun serveur d'envoi configuré pour ce compte".into(),
            ));
        };
        let mime = crate::smtp::build(message)?;
        crate::smtp::send(smtp, &self.password, &mime).await?;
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

    fn watch(&self) -> BoxStream<'static, WatchHint> {
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(watch_inbox(self.server.clone(), self.password.clone(), tx));
        Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|hint| (hint, rx))
        }))
    }
}

/// Les UID connus de l'appelant valent-ils encore dans ce dossier ? Sinon, ils désigneraient d'autres messages.
fn check_validity(
    mailbox: &async_imap::types::Mailbox,
    expected: Option<i64>,
    folder: &RemoteFolder,
) -> Result<(), ProviderError> {
    match expected {
        Some(v) if mailbox.uid_validity.map(i64::from) != Some(v) => Err(ProviderError::Other(format!(
            "les identifiants de {} ont changé : réessaie après la prochaine synchro",
            folder.display_name
        ))),
        _ => Ok(()),
    }
}

/// Connexion IDLE dédiée à la boîte de réception. Se reconnecte après une coupure, s'arrête quand le moteur n'écoute plus.
async fn watch_inbox(server: ServerConfig, password: String, tx: mpsc::Sender<WatchHint>) {
    loop {
        match idle_session(&server, &password, &tx).await {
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
    password: &str,
    tx: &mpsc::Sender<WatchHint>,
) -> Result<(), ProviderError> {
    let mut session = connect(server, password).await?;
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
        Err(_) => Err(ProviderError::Network(format!("{} ne répond plus", server.host))),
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
        let result =
            tokio::time::timeout(Duration::from_secs(10), super::check_login(&server, "secret")).await;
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
}
