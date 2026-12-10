//! Moteur de synchronisation : une tâche par compte, qui interroge son
//! [`MailProvider`], range les deltas dans le [`Store`] et signale les fils
//! modifiés via un [`EventSink`] (des événements Tauri dans l'application).
//!
//! Le front ne fait jamais de polling : il relit le cache quand on le prévient.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::stream::BoxStream;
use thoda_core::{Account, AccountId, MailProvider, ProviderError, ThreadId, WatchHint};
use thoda_store::{Store, StoreError};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Intervalle de synchro de secours, quand le fournisseur ne pousse rien.
const POLL_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// Avec un fournisseur qui pousse (IDLE), la synchro périodique n'est qu'un filet de sécurité.
const PUSH_FALLBACK_INTERVAL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Récepteur des changements, implémenté par l'application (événements Tauri).
pub trait EventSink: Send + Sync + 'static {
    /// Des fils ont changé dans le cache : le front doit relire ce qu'il affiche.
    fn mail_changed(&self, account: AccountId, threads: Vec<ThreadId>);
    /// La synchro d'un compte démarre (`error` vide) ou a échoué.
    fn sync_status(&self, account: AccountId, syncing: bool, error: Option<String>);
}

pub struct SyncEngine {
    store: Store,
    sink: Arc<dyn EventSink>,
    runtime: Handle,
    workers: Mutex<HashMap<AccountId, JoinHandle<()>>>,
}

impl SyncEngine {
    pub fn new(store: Store, sink: Arc<dyn EventSink>, runtime: Handle) -> Self {
        Self {
            store,
            sink,
            runtime,
            workers: Mutex::new(HashMap::new()),
        }
    }

    /// Lance (ou relance) la tâche de synchro d'un compte.
    pub fn start(&self, account: Account, provider: Arc<dyn MailProvider>) {
        let store = self.store.clone();
        let sink = self.sink.clone();
        let id = account.id;
        let interval = if provider.capabilities().push {
            PUSH_FALLBACK_INTERVAL
        } else {
            POLL_INTERVAL
        };
        let handle = self
            .runtime
            .spawn(run_worker(store, sink, account, provider, interval));
        if let Some(previous) = self.workers.lock().expect("verrou des tâches").insert(id, handle) {
            previous.abort();
        }
    }

    pub fn stop(&self, account: AccountId) {
        if let Some(handle) = self.workers.lock().expect("verrou des tâches").remove(&account) {
            handle.abort();
        }
    }

    pub fn stop_all(&self) {
        for (_, handle) in self.workers.lock().expect("verrou des tâches").drain() {
            handle.abort();
        }
    }
}

impl Drop for SyncEngine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

async fn run_worker(
    store: Store,
    sink: Arc<dyn EventSink>,
    account: Account,
    provider: Arc<dyn MailProvider>,
    interval: Duration,
) {
    let mut hints = Some(provider.watch());
    loop {
        sink.sync_status(account.id, true, None);
        let error = match sync_account(&store, provider.as_ref(), &account, sink.as_ref()).await {
            Ok(()) => None,
            Err(e) => {
                tracing::warn!(account = account.id, error = %e, "échec de la synchro");
                Some(e.to_string())
            }
        };
        sink.sync_status(account.id, false, error);

        // Flux fermé à la passe précédente (IDLE coupé…) : on se réabonne, au plus
        // une fois par intervalle, ce qui sert de temporisation.
        if hints.is_none() {
            hints = Some(provider.watch());
        }
        wait_for_change(&mut hints, interval, account.id).await;
    }
}

/// Attend un indice de changement du fournisseur, ou à défaut la fin de l'intervalle.
/// Un flux qui se ferme n'est pas un changement : il est abandonné et l'attente continue.
async fn wait_for_change(
    hints: &mut Option<BoxStream<'static, WatchHint>>,
    interval: Duration,
    account: AccountId,
) {
    let deadline = tokio::time::Instant::now() + interval;
    while let Some(stream) = hints.as_mut() {
        let closed = tokio::select! {
            next = stream.next() => match next {
                Some(_) => return,
                None => true,
            },
            _ = tokio::time::sleep_until(deadline) => return,
        };
        if closed {
            tracing::info!(
                account,
                "flux de notifications fermé : synchro périodique en attendant"
            );
            *hints = None;
        }
    }
    tokio::time::sleep_until(deadline).await;
}

/// Une passe complète sur tous les dossiers d'un compte.
/// Les changements sont signalés dossier par dossier, pour un affichage progressif.
pub async fn sync_account(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
) -> Result<(), SyncError> {
    let folders = provider.list_folders().await?;
    // Dossiers supprimés côté serveur : leurs messages quittent la liste.
    let names: Vec<String> = folders.iter().map(|f| f.remote_name.clone()).collect();
    let gone = store.remove_missing_folders(account.id, &names).await?;
    if !gone.is_empty() {
        sink.mail_changed(account.id, gone.into_iter().collect());
    }

    for folder in folders {
        // Un dossier qui change de rôle (devenu corbeille…) change la visibilité de ses fils.
        // Ce changement est déjà enregistré : on le signale avant l'appel réseau, qui peut
        // échouer. Sinon la passe suivante, qui ne voit plus de différence, ne le ferait jamais.
        let (folder_id, renamed) = store.upsert_folder(account.id, &folder).await?;
        if !renamed.is_empty() {
            sink.mail_changed(account.id, renamed.into_iter().collect());
        }
        let cursor = store.folder_cursor(folder_id).await?;
        let delta = provider.sync_folder(&folder, &cursor).await?;

        // Delta et curseur sont validés ensemble : un échec n'enregistre rien, et la passe
        // suivante rejoue le delta et signale ses fils.
        let touched = store.apply_delta(account, folder_id, &delta).await?;
        if !touched.is_empty() {
            sink.mail_changed(account.id, touched.into_iter().collect());
        }
    }
    store.gc_orphans(account).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use thoda_core::demo::{ACCOUNTS, DemoProvider};
    use thoda_core::{AccountKind, NewAccount};
    use thoda_store::{ListMode, ListQuery};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<(AccountId, Vec<ThreadId>)>>);

    impl EventSink for Recorder {
        fn mail_changed(&self, account: AccountId, threads: Vec<ThreadId>) {
            self.0.lock().unwrap().push((account, threads));
        }
        fn sync_status(&self, _: AccountId, _: bool, _: Option<String>) {}
    }

    #[tokio::test]
    async fn demo_sync_fills_the_cache_and_notifies() {
        let store = Store::open_in_memory().await.unwrap();
        let demo = &ACCOUNTS[0];
        let id = store
            .create_account(&NewAccount {
                kind: AccountKind::Demo,
                label: demo.label.into(),
                email: demo.email.into(),
                display_name: Some("Thomas".into()),
                color: demo.color.into(),
                config_json: "{}".into(),
            })
            .await
            .unwrap();
        let account = store.account(id).await.unwrap();
        let provider = DemoProvider::new(demo.key).unwrap();
        let sink = Recorder::default();

        sync_account(&store, &provider, &account, &sink).await.unwrap();

        let rows = store
            .list_rows(&ListQuery {
                mode: ListMode::Threads,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(rows.len(), 2, "le compte Studio a deux fils dans la démo");
        let prod = rows
            .iter()
            .find(|r| r.subject.starts_with("Mise en prod"))
            .unwrap();
        assert_eq!(
            prod.message_count, 3,
            "réponses reçues et envoyées dans le même fil"
        );
        assert_eq!(prod.senders, vec!["Julien Marchand".to_owned(), "moi".to_owned()]);
        assert_eq!(prod.folders, vec!["Inbox".to_owned(), "Envoyés".to_owned()]);
        assert!(prod.unread);
        assert!(!sink.0.lock().unwrap().is_empty());

        // Deuxième passe : rien de neuf, aucun événement.
        sink.0.lock().unwrap().clear();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert!(sink.0.lock().unwrap().is_empty());
        assert_eq!(store.list_rows(&ListQuery::default()).await.unwrap().len(), 2);
    }

    /// Fournisseur sans dossier, dont le flux de notifications se ferme aussitôt
    /// (IDLE coupé, par exemple). Il compte les passes de synchro.
    struct ClosedWatch {
        passes: std::sync::atomic::AtomicUsize,
        watches: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl MailProvider for ClosedWatch {
        fn capabilities(&self) -> thoda_core::Capabilities {
            thoda_core::Capabilities {
                remote_folders: true,
                remote_flags: true,
                server_saves_sent: true,
                push: false,
            }
        }
        async fn list_folders(&self) -> Result<Vec<thoda_core::RemoteFolder>, ProviderError> {
            self.passes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![])
        }
        async fn sync_folder(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &thoda_core::SyncCursor,
        ) -> Result<thoda_core::FolderDelta, ProviderError> {
            Ok(Default::default())
        }
        async fn fetch_raw(&self, _: &thoda_core::RemoteFolder, _: &str) -> Result<Vec<u8>, ProviderError> {
            Err(ProviderError::Unsupported)
        }
        async fn set_flags(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            _: thoda_core::FlagChange,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn move_to(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            _: thoda_core::FolderRole,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn send(&self, _: &thoda_core::OutgoingMessage) -> Result<(), ProviderError> {
            Ok(())
        }
        fn watch(&self) -> futures::stream::BoxStream<'static, thoda_core::WatchHint> {
            self.watches.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(futures::stream::empty())
        }
    }

    #[tokio::test]
    async fn closed_watch_stream_does_not_spin() {
        use std::sync::atomic::Ordering::SeqCst;

        let store = Store::open_in_memory().await.unwrap();
        let id = store
            .create_account(&NewAccount {
                kind: AccountKind::Imap,
                label: "IMAP".into(),
                email: "moi@exemple.fr".into(),
                display_name: None,
                color: "#000".into(),
                config_json: "{}".into(),
            })
            .await
            .unwrap();
        let account = store.account(id).await.unwrap();
        let provider = Arc::new(ClosedWatch {
            passes: 0.into(),
            watches: 0.into(),
        });
        let interval = Duration::from_millis(400);
        let worker = tokio::spawn(run_worker(
            store,
            Arc::new(Recorder::default()),
            account,
            provider.clone(),
            interval,
        ));

        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            provider.passes.load(SeqCst),
            1,
            "un flux fermé ne déclenche pas de nouvelle passe"
        );

        tokio::time::sleep(interval).await;
        assert_eq!(provider.passes.load(SeqCst), 2, "la synchro périodique continue");
        assert_eq!(
            provider.watches.load(SeqCst),
            2,
            "l'abonnement est recréé après la passe suivante"
        );
        worker.abort();
    }

    /// Faux serveur : une liste de dossiers modifiable, chacun contenant un message
    /// non lu livré à la première synchro du dossier.
    struct FakeServer {
        folders: Mutex<Vec<thoda_core::RemoteFolder>>,
        /// Simule une panne réseau pendant la récupération des messages.
        offline: std::sync::atomic::AtomicBool,
    }

    impl FakeServer {
        fn new(folders: &[(&str, Option<thoda_core::FolderRole>)]) -> Self {
            let folders = folders
                .iter()
                .map(|(name, role)| thoda_core::RemoteFolder {
                    remote_name: (*name).into(),
                    display_name: (*name).into(),
                    role: *role,
                })
                .collect();
            Self {
                folders: Mutex::new(folders),
                offline: false.into(),
            }
        }
    }

    #[async_trait::async_trait]
    impl MailProvider for FakeServer {
        fn capabilities(&self) -> thoda_core::Capabilities {
            thoda_core::Capabilities {
                remote_folders: true,
                remote_flags: true,
                server_saves_sent: true,
                push: false,
            }
        }
        async fn list_folders(&self) -> Result<Vec<thoda_core::RemoteFolder>, ProviderError> {
            Ok(self.folders.lock().unwrap().clone())
        }
        async fn sync_folder(
            &self,
            folder: &thoda_core::RemoteFolder,
            cursor: &thoda_core::SyncCursor,
        ) -> Result<thoda_core::FolderDelta, ProviderError> {
            if self.offline.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(ProviderError::Network("connexion perdue".into()));
            }
            let done = thoda_core::SyncCursor {
                token: Some("done".into()),
                ..Default::default()
            };
            if cursor.token.is_some() {
                return Ok(thoda_core::FolderDelta {
                    cursor: done,
                    ..Default::default()
                });
            }
            Ok(thoda_core::FolderDelta {
                upserts: vec![thoda_core::IncomingMessage {
                    remote_id: "1".into(),
                    message_id: format!("{}-1@exemple.fr", folder.remote_name),
                    in_reply_to: None,
                    references: vec![],
                    subject: format!("Message de {}", folder.remote_name),
                    from: thoda_core::Address::new("Julien", "julien@exemple.fr"),
                    to: vec![],
                    cc: vec![],
                    date: 1_796_900_000,
                    is_unread: true,
                    has_attachments: false,
                    text_plain: Some("Bonjour".into()),
                    html: None,
                }],
                removed: vec![],
                cursor: done,
            })
        }
        async fn fetch_raw(&self, _: &thoda_core::RemoteFolder, _: &str) -> Result<Vec<u8>, ProviderError> {
            Err(ProviderError::Unsupported)
        }
        async fn set_flags(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            _: thoda_core::FlagChange,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn move_to(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            _: thoda_core::FolderRole,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn send(&self, _: &thoda_core::OutgoingMessage) -> Result<(), ProviderError> {
            Ok(())
        }
        fn watch(&self) -> futures::stream::BoxStream<'static, thoda_core::WatchHint> {
            Box::pin(futures::stream::pending())
        }
    }

    async fn imap_account(store: &Store) -> Account {
        let id = store
            .create_account(&NewAccount {
                kind: AccountKind::Imap,
                label: "IMAP".into(),
                email: "moi@exemple.fr".into(),
                display_name: None,
                color: "#000".into(),
                config_json: "{}".into(),
            })
            .await
            .unwrap();
        store.account(id).await.unwrap()
    }

    #[tokio::test]
    async fn folder_deleted_on_the_server_leaves_the_list() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("INBOX", Some(thoda_core::FolderRole::Inbox)), ("Projets", None)]);
        let sink = Recorder::default();

        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert_eq!(store.list_rows(&ListQuery::default()).await.unwrap().len(), 2);
        assert_eq!(store.unread_thread_count(None).await.unwrap(), 2);
        sink.0.lock().unwrap().clear();

        // Le dossier « Projets » est supprimé sur le serveur.
        provider
            .folders
            .lock()
            .unwrap()
            .retain(|f| f.remote_name != "Projets");
        sync_account(&store, &provider, &account, &sink).await.unwrap();

        let rows = store.list_rows(&ListQuery::default()).await.unwrap();
        assert_eq!(rows.len(), 1, "le message du dossier supprimé disparaît");
        assert_eq!(rows[0].subject, "Message de INBOX");
        assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);
        assert_eq!(sink.0.lock().unwrap().len(), 1, "le front est prévenu");
    }

    #[tokio::test]
    async fn folder_turning_into_trash_notifies_the_front() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("Archives", None)]);
        let sink = Recorder::default();

        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert_eq!(store.list_rows(&ListQuery::default()).await.unwrap().len(), 1);
        sink.0.lock().unwrap().clear();

        // Aucun nouveau message, seul le rôle du dossier change.
        provider.folders.lock().unwrap()[0].role = Some(thoda_core::FolderRole::Trash);
        sync_account(&store, &provider, &account, &sink).await.unwrap();

        assert!(store.list_rows(&ListQuery::default()).await.unwrap().is_empty());
        assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
        assert_eq!(
            sink.0.lock().unwrap().len(),
            1,
            "le front est prévenu pour relire la liste"
        );
    }

    #[tokio::test]
    async fn folder_change_is_notified_even_if_fetching_fails() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("Archives", None)]);
        let sink = Recorder::default();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        sink.0.lock().unwrap().clear();

        // Le dossier devient la corbeille, puis la récupération des messages échoue.
        provider.folders.lock().unwrap()[0].role = Some(thoda_core::FolderRole::Trash);
        provider.offline.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(sync_account(&store, &provider, &account, &sink).await.is_err());

        assert!(store.list_rows(&ListQuery::default()).await.unwrap().is_empty());
        assert_eq!(
            sink.0.lock().unwrap().len(),
            1,
            "le changement déjà enregistré est signalé"
        );
    }
}
