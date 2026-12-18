//! Moteur de synchronisation : une tâche par compte interroge son [`MailProvider`], range les deltas dans le [`Store`] et signale les fils modifiés via un [`EventSink`]. Le front ne fait jamais de polling.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::stream::BoxStream;
use thoda_core::{
    Account, AccountId, FolderRole, MailProvider, MessageId, ProviderError, ThreadId, WatchHint,
};
use thoda_store::{Store, StoreError};
use tokio::runtime::Handle;
use tokio::sync::{Notify, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};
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
    /// Nouveaux mails à annoncer, relevés à la fin d'une passe complète, avant la suivante.
    fn new_mail(&self, account: AccountId, mails: Vec<thoda_store::NewMail>) {
        let _ = (account, mails);
    }
}

/// Démarrage en préparation (mot de passe en cours de lecture…), annulé si le compte est arrêté entre-temps.
pub struct Ticket {
    account: AccountId,
    generation: u64,
}

struct Worker {
    task: JoinHandle<()>,
    provider: Arc<dyn MailProvider>,
    /// Réveille la tâche pour une passe immédiate.
    wake: Arc<Notify>,
}

#[derive(Default)]
struct Workers {
    running: HashMap<AccountId, Worker>,
    /// Augmente à chaque arrêt : un ticket plus ancien ne démarre plus rien.
    generations: HashMap<AccountId, u64>,
    /// Tout est arrêté (fermeture de l'appli) : plus rien ne démarre.
    closed: bool,
    /// Boîte de chaque compte : partagée par les opérations hors synchro ([`Lease`]), prise seule pour la remplacer ([`SyncEngine::replacing`]).
    mailboxes: HashMap<AccountId, Arc<RwLock<()>>>,
    /// Époque à laquelle la boîte de chaque compte a été remplacée pour la dernière fois.
    replaced_at: HashMap<AccountId, u64>,
    /// Augmente à chaque remplacement de boîte, tous comptes confondus.
    epoch: u64,
}

impl Workers {
    fn generation(&self, account: AccountId) -> u64 {
        self.generations.get(&account).copied().unwrap_or_default()
    }

    fn is_current(&self, ticket: &Ticket) -> bool {
        !self.closed && self.generation(ticket.account) == ticket.generation
    }
}

/// Pris par une commande avant de lire quoi que ce soit dans le cache : si la boîte du compte est remplacée entre-temps, ce qu'elle a lu vient de l'ancienne, et le fournisseur de la nouvelle lui est refusé ([`SyncEngine::lease`]).
#[derive(Debug, Clone, Copy)]
pub struct MailboxTicket(u64);

/// Fournisseur refusé à une opération.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseRefused {
    /// Le compte ne se synchronise pas (pas encore démarré, mot de passe illisible…).
    NotRunning,
    /// La boîte du compte a été remplacée depuis le début de l'opération.
    Replaced,
}

impl LeaseRefused {
    /// Le message à montrer, avec celui de l'opération pour un compte qui ne se synchronise pas.
    pub fn message(self, not_running: impl FnOnce() -> String) -> String {
        match self {
            LeaseRefused::NotRunning => not_running(),
            LeaseRefused::Replaced => thoda_core::tr!(
                "Les serveurs de ce compte ont changé pendant l'opération : rien n'a été fait. Réessaie.",
                "This account’s servers changed during the operation: nothing was done. Try again."
            ),
        }
    }
}

/// Garde d'un remplacement de boîte ([`SyncEngine::replacing`]). Relâchée, elle fait passer le compte à une nouvelle époque, puis laisse reprendre les opérations en attente : celles commencées avant sont refusées.
pub struct Replacing<'a> {
    engine: &'a SyncEngine,
    account: AccountId,
    _alone: OwnedRwLockWriteGuard<()>,
}

impl Drop for Replacing<'_> {
    fn drop(&mut self) {
        let mut workers = self.engine.workers();
        workers.epoch += 1;
        let epoch = workers.epoch;
        workers.replaced_at.insert(self.account, epoch);
    }
}

/// Écriture locale dans la copie d'un compte (marquage lu, non lu…) : tant qu'elle est tenue, la boîte du compte ne peut pas être remplacée, et elle est refusée à une opération commencée sur l'ancienne ([`SyncEngine::hold`]).
pub struct Hold {
    _shared: OwnedRwLockReadGuard<()>,
}

/// Le fournisseur d'un compte, prêté à une opération hors synchro (rangement, envoi, lecture d'un corps…). Tant qu'il est tenu, la boîte du compte ne peut pas être remplacée : ce que l'opération écrit dans le cache vient bien de la boîte configurée.
pub struct Lease {
    provider: Arc<dyn MailProvider>,
    _hold: Hold,
}

impl std::ops::Deref for Lease {
    type Target = dyn MailProvider;

    fn deref(&self) -> &Self::Target {
        self.provider.as_ref()
    }
}

impl AsRef<dyn MailProvider> for Lease {
    fn as_ref(&self) -> &(dyn MailProvider + 'static) {
        self.provider.as_ref()
    }
}

pub struct SyncEngine {
    store: Store,
    sink: Arc<dyn EventSink>,
    runtime: Handle,
    workers: Mutex<Workers>,
}

impl SyncEngine {
    pub fn new(store: Store, sink: Arc<dyn EventSink>, runtime: Handle) -> Self {
        Self {
            store,
            sink,
            runtime,
            workers: Mutex::default(),
        }
    }

    fn workers(&self) -> std::sync::MutexGuard<'_, Workers> {
        self.workers.lock().expect("verrou des tâches")
    }

    /// Lance (ou relance) la tâche de synchro d'un compte.
    pub fn start(&self, account: Account, provider: Arc<dyn MailProvider>) {
        let mut workers = self.workers();
        self.spawn(&mut workers, account, provider);
    }

    /// À appeler avant une préparation asynchrone, puis [`SyncEngine::start_prepared`].
    pub fn prepare(&self, account: AccountId) -> Ticket {
        let workers = self.workers();
        Ticket {
            account,
            generation: workers.generation(account),
        }
    }

    /// Le compte n'a pas été arrêté depuis [`SyncEngine::prepare`].
    pub fn is_current(&self, ticket: &Ticket) -> bool {
        self.workers().is_current(ticket)
    }

    /// Démarre si le compte n'a pas été arrêté depuis [`SyncEngine::prepare`]. Renvoie `false` sinon.
    pub fn start_prepared(&self, ticket: Ticket, account: Account, provider: Arc<dyn MailProvider>) -> bool {
        let mut workers = self.workers();
        if !workers.is_current(&ticket) || account.id != ticket.account {
            return false;
        }
        self.spawn(&mut workers, account, provider);
        true
    }

    fn spawn(&self, workers: &mut Workers, account: Account, provider: Arc<dyn MailProvider>) {
        if workers.closed {
            return;
        }
        let id = account.id;
        let interval = if provider.capabilities().push {
            PUSH_FALLBACK_INTERVAL
        } else {
            POLL_INTERVAL
        };
        let wake = Arc::new(Notify::new());
        let task = self.runtime.spawn(run_worker(
            self.store.clone(),
            self.sink.clone(),
            account,
            provider.clone(),
            interval,
            wake.clone(),
        ));
        if let Some(previous) = workers.running.insert(id, Worker { task, provider, wake }) {
            previous.task.abort();
        }
    }

    fn mailbox(&self, account: AccountId) -> Arc<RwLock<()>> {
        self.workers().mailboxes.entry(account).or_default().clone()
    }

    /// À prendre au début d'une commande, avant toute lecture du cache.
    pub fn ticket(&self) -> MailboxTicket {
        MailboxTicket(self.workers().epoch)
    }

    /// La boîte du compte n'a pas été remplacée depuis `ticket` : ce que l'opération a lu ou téléchargé vient de la boîte actuelle.
    pub fn mailbox_unchanged(&self, account: AccountId, ticket: MailboxTicket) -> bool {
        self.workers()
            .replaced_at
            .get(&account)
            .is_none_or(|&at| at <= ticket.0)
    }

    /// Fournisseur d'un compte synchronisé, pour lire ou modifier un message hors des passes. Pendant un remplacement de sa boîte, attend la fin de celui-ci ; une opération commencée avant (son `ticket`) est alors refusée, plutôt que de partir sur la nouvelle boîte avec ce qu'elle a lu de l'ancienne.
    pub async fn lease(&self, account: AccountId, ticket: MailboxTicket) -> Result<Lease, LeaseRefused> {
        let hold = self.hold(account, ticket).await?;
        let provider = self.workers().running.get(&account).map(|w| w.provider.clone());
        Ok(Lease {
            provider: provider.ok_or(LeaseRefused::NotRunning)?,
            _hold: hold,
        })
    }

    /// Pour écrire dans la copie locale d'un compte sans son fournisseur (hors ligne compris). Attend la fin d'un remplacement de sa boîte, et refuse alors une opération commencée avant (`ticket`), comme [`SyncEngine::lease`].
    pub async fn hold(&self, account: AccountId, ticket: MailboxTicket) -> Result<Hold, LeaseRefused> {
        let shared = self.mailbox(account).read_owned().await;
        if !self.mailbox_unchanged(account, ticket) {
            return Err(LeaseRefused::Replaced);
        }
        Ok(Hold { _shared: shared })
    }

    /// Remplacement de la boîte d'un compte : attend la fin des opérations qui tiennent son fournisseur, puis l'arrêt complet de sa synchro. Tant que la garde vit, aucune opération ne commence : le cache peut être effacé et la synchro relancée sur la nouvelle boîte.
    pub async fn replacing(&self, account: AccountId) -> Replacing<'_> {
        let alone = self.mailbox(account).write_owned().await;
        self.stop_and_wait(account).await;
        Replacing {
            engine: self,
            account,
            _alone: alone,
        }
    }

    /// Demande une passe tout de suite, ou juste après celle en cours. `false` si le compte n'a pas de tâche.
    pub fn sync_now(&self, account: AccountId) -> bool {
        match self.workers().running.get(&account) {
            Some(worker) => {
                worker.wake.notify_one();
                true
            }
            None => false,
        }
    }

    pub fn is_running(&self, account: AccountId) -> bool {
        self.workers().running.contains_key(&account)
    }

    pub fn stop(&self, account: AccountId) {
        let mut workers = self.workers();
        *workers.generations.entry(account).or_default() += 1;
        if let Some(worker) = workers.running.remove(&account) {
            worker.task.abort();
        }
    }

    /// Arrête le compte et attend la fin de sa tâche : plus aucune écriture de sa part ne peut arriver ensuite.
    pub async fn stop_and_wait(&self, account: AccountId) {
        let task = {
            let mut workers = self.workers();
            *workers.generations.entry(account).or_default() += 1;
            workers.running.remove(&account).map(|w| w.task)
        };
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }

    /// Arrête tout, définitivement : à la fermeture de l'appli.
    pub fn stop_all(&self) {
        let mut workers = self.workers();
        workers.closed = true;
        for (_, worker) in workers.running.drain() {
            worker.task.abort();
        }
    }
}

impl Drop for SyncEngine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Une passe de synchro, puis, si elle est allée au bout, ses nouveaux mails à annoncer : relevés avant la passe suivante, qui pourrait en être au milieu de ses insertions. Renvoie l'erreur de la passe.
async fn sync_pass(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
    now: i64,
) -> Option<String> {
    if let Err(e) = sync_account(store, provider, account, sink).await {
        tracing::warn!(account = account.id, error = %e, "échec de la synchro");
        return Some(e.to_string());
    }
    match store.unannounced_mail(account.id, now).await {
        Ok(mails) if !mails.is_empty() => sink.new_mail(account.id, mails),
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(account = account.id, error = %e, "nouveaux mails illisibles pour les notifications")
        }
    }
    None
}

async fn run_worker(
    store: Store,
    sink: Arc<dyn EventSink>,
    account: Account,
    provider: Arc<dyn MailProvider>,
    interval: Duration,
    wake: Arc<Notify>,
) {
    let mut hints = Some(provider.watch());
    loop {
        sink.sync_status(account.id, true, None);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let error = sync_pass(&store, provider.as_ref(), &account, sink.as_ref(), now).await;
        sink.sync_status(account.id, false, error);

        // Flux fermé (IDLE coupé…) : on se réabonne, au plus une fois par intervalle.
        if hints.is_none() {
            hints = Some(provider.watch());
        }
        tokio::select! {
            () = wait_for_change(&mut hints, interval, account.id) => {}
            () = wake.notified() => {}
        }
    }
}

/// Attend un indice de changement du fournisseur, ou la fin de l'intervalle. Un flux qui se ferme n'est pas un changement : l'attente continue.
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

/// Envoie au serveur les marquages lu / non lu faits dans l'appli. Ce que le serveur refuse ou ne reçoit pas reste en attente pour la passe suivante, sans bloquer celle-ci. Renvoie le nombre de marquages restés en attente.
pub async fn push_pending_flags(
    store: &Store,
    provider: &dyn MailProvider,
    account: AccountId,
) -> Result<usize, SyncError> {
    let _turn = store.flags_turn(account).await;
    push_flags(store, provider, account).await
}

async fn push_flags(
    store: &Store,
    provider: &dyn MailProvider,
    account: AccountId,
) -> Result<usize, SyncError> {
    let mut sent: Vec<(MessageId, bool)> = Vec::new();
    let mut unsent = std::collections::HashSet::new();
    for batch in store.pending_flags(account).await? {
        let change = thoda_core::FlagChange {
            seen: Some(batch.seen),
            flagged: None,
        };
        match provider
            .set_flags(&batch.folder, &batch.remote_ids, change, batch.validity)
            .await
        {
            // Sans flags côté serveur, il n'y a rien à rattraper.
            Ok(()) | Err(ProviderError::Unsupported) => {
                sent.extend(batch.messages.into_iter().map(|m| (m, batch.seen)));
            }
            Err(e) => {
                tracing::info!(account, folder = %batch.folder.remote_name, error = %e, "marquage laissé en attente");
                unsent.extend(batch.messages);
            }
        }
    }
    // Un message rangé dans plusieurs dossiers ne sort de l'attente que si tous ont été mis à jour.
    for seen in [true, false] {
        let done: Vec<MessageId> = sent
            .iter()
            .filter(|(m, s)| *s == seen && !unsent.contains(m))
            .map(|(m, _)| *m)
            .collect();
        if !done.is_empty() {
            store.clear_pending_flags(&done, seen).await?;
        }
    }
    Ok(unsent.len())
}

/// Une passe complète sur tous les dossiers d'un compte, signalée dossier par dossier.
pub async fn sync_account(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
) -> Result<(), SyncError> {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    // D'abord, pour que le serveur ait l'état de l'appli. Ce qui reste en attente est protégé de la synchro dans le cache.
    push_pending_flags(store, provider, account.id).await?;
    let folders = provider.list_folders().await?;
    // Dossiers supprimés côté serveur : leurs messages quittent la liste.
    let names: Vec<String> = folders.iter().map(|f| f.remote_name.clone()).collect();
    let gone = store.remove_missing_folders(account.id, &names).await?;
    if !gone.is_empty() {
        sink.mail_changed(account.id, gone.into_iter().collect());
    }

    for folder in folders {
        sync_folder(store, provider, account, sink, &folder).await?;
    }
    // Après la passe : les messages d'un expéditeur bloqué arrivés entre-temps sont connus.
    if let Err(e) = sweep_blocked(store, provider, account, sink).await {
        tracing::warn!(account = account.id, error = %e, "expéditeurs bloqués non rangés dans le spam");
    }
    // Tous les dossiers ont été lus : un déplacement d'avant cette passe a trouvé sa place, ou son message a disparu du serveur.
    let transit = store.in_transit(account.id).await?;
    let touched = store.reattach_moved(account.id, &transit, None).await?;
    if !touched.is_empty() {
        sink.mail_changed(account.id, touched.into_iter().collect());
    }
    store.end_transit(account.id, started).await?;
    store.gc_orphans(account).await?;
    Ok(())
}

async fn sync_folder(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
    folder: &thoda_core::RemoteFolder,
) -> Result<thoda_core::FolderId, SyncError> {
    // Changement de rôle déjà enregistré : signalé avant l'appel réseau, qui peut échouer, sinon il ne le serait jamais.
    let (folder_id, renamed) = store.upsert_folder(account.id, folder).await?;
    if !renamed.is_empty() {
        sink.mail_changed(account.id, renamed.into_iter().collect());
    }
    // Un lot à la fois, signalé dès qu'il est rangé. Après un échec, la passe suivante reprend au dernier lot rangé.
    loop {
        let turn = store.flags_turn(account.id).await;
        let cursor = store.folder_cursor(folder_id).await?;
        let delta = provider.sync_folder(folder, &cursor).await?;
        let touched = store.apply_delta(account, folder_id, &delta).await?;
        drop(turn);
        if !touched.is_empty() {
            sink.mail_changed(account.id, touched.into_iter().collect());
        }
        if !delta.has_more {
            return Ok(folder_id);
        }
    }
}

/// Déplace des messages vers les archives, la boîte de réception ou le spam : sur le serveur, puis dans le cache. Mes envois restent dans Envoyés. Renvoie le nombre d'emplacements déplacés.
pub async fn move_messages(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
    messages: &[MessageId],
    target: FolderRole,
) -> Result<usize, SyncError> {
    let batches = store.move_sources(messages, target).await?;
    let count = batches.iter().map(|b| b.remote_ids.len()).sum();
    move_batches(store, provider, account, sink, batches, target).await?;
    Ok(count)
}

/// Remet dans la boîte de réception des messages de la corbeille. Renvoie le nombre d'emplacements déplacés.
pub async fn restore_from_trash(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
    messages: &[MessageId],
) -> Result<usize, SyncError> {
    let batches = store.trash_sources(messages).await?;
    let count = batches.iter().map(|b| b.remote_ids.len()).sum();
    move_batches(store, provider, account, sink, batches, FolderRole::Inbox).await?;
    Ok(count)
}

/// Range dans le spam les messages des expéditeurs bloqués.
pub async fn sweep_blocked(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
) -> Result<(), SyncError> {
    let batches = store.blocked_sources(account.id).await?;
    move_batches(store, provider, account, sink, batches, FolderRole::Junk).await
}

async fn move_batches(
    store: &Store,
    provider: &dyn MailProvider,
    account: &Account,
    sink: &dyn EventSink,
    batches: Vec<thoda_store::MoveBatch>,
    target: FolderRole,
) -> Result<(), SyncError> {
    if batches.is_empty() {
        return Ok(());
    }
    let mut destination = None;
    let mut moved = Vec::new();
    for batch in batches {
        // Sous le tour des marquages : un delta relevé avant le déplacement ne remet pas le message dans son ancien dossier.
        let _turn = store.flags_turn(account.id).await;
        // Sans emplacement jusqu'à la lecture du dossier d'arrivée, qui peut échouer : le cache est gardé jusque-là.
        store.mark_in_transit(&batch.messages).await?;
        moved.extend_from_slice(&batch.messages);
        let to = provider
            .move_to(&batch.folder, &batch.remote_ids, target, batch.validity)
            .await?;
        // Copié depuis « Tous les messages » (Gmail), le message y reste.
        if batch.folder.role != Some(FolderRole::All) {
            let touched = store.remove_locations(batch.folder_id, &batch.remote_ids).await?;
            if !touched.is_empty() {
                sink.mail_changed(account.id, touched.into_iter().collect());
            }
        }
        destination = Some(to);
    }
    // Le dossier d'arrivée est relu aussitôt : le message y retrouve sa place, et son cache, sans attendre la passe suivante.
    if let Some(folder) = destination {
        let folder_id = sync_folder(store, provider, account, sink, &folder).await?;
        // Sans `Message-ID`, le message relu à l'arrivée passe pour un autre : il est rattaché à l'original.
        let touched = store.reattach_moved(account.id, &moved, Some(folder_id)).await?;
        if !touched.is_empty() {
            sink.mail_changed(account.id, touched.into_iter().collect());
        }
    }
    store.arrived(&moved).await?;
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

    async fn demo_account(store: &Store) -> (Account, DemoProvider) {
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
        (
            store.account(id).await.unwrap(),
            DemoProvider::new(demo.key).unwrap(),
        )
    }

    fn listed(filter: thoda_store::ListFilter) -> ListQuery {
        ListQuery {
            mode: ListMode::Threads,
            filter,
            ..Default::default()
        }
    }

    /// Archiver sort le fil de la liste sans perdre le cache ; le remettre dans la boîte de réception l'y ramène.
    #[tokio::test]
    async fn an_archived_thread_comes_back_to_the_inbox() {
        use thoda_store::ListFilter;
        let store = Store::open_in_memory().await.unwrap();
        let (account, provider) = demo_account(&store).await;
        let sink = Recorder::default();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let thread = store.list_rows(&listed(ListFilter::All)).await.unwrap()[0].thread_id;
        let messages: Vec<MessageId> = store
            .thread(thread)
            .await
            .unwrap()
            .messages
            .iter()
            .map(|m| m.id)
            .collect();

        sink.0.lock().unwrap().clear();
        move_messages(&store, &provider, &account, &sink, &messages, FolderRole::Archive)
            .await
            .unwrap();
        assert!(!sink.0.lock().unwrap().is_empty(), "le front est prévenu");
        let shown = |rows: Vec<thoda_store::ListRow>| rows.iter().any(|r| r.thread_id == thread);
        assert!(!shown(store.list_rows(&listed(ListFilter::All)).await.unwrap()));
        assert!(shown(
            store.list_rows(&listed(ListFilter::Archived)).await.unwrap()
        ));
        let kept: Vec<MessageId> = store
            .thread(thread)
            .await
            .unwrap()
            .messages
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(kept, messages, "les messages gardent leur cache");

        // Une passe complète ne défait rien.
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert!(shown(
            store.list_rows(&listed(ListFilter::Archived)).await.unwrap()
        ));

        move_messages(&store, &provider, &account, &sink, &messages, FolderRole::Inbox)
            .await
            .unwrap();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert!(shown(store.list_rows(&listed(ListFilter::All)).await.unwrap()));
        assert!(!shown(
            store.list_rows(&listed(ListFilter::Archived)).await.unwrap()
        ));
    }

    /// Démo dont la lecture des archives peut échouer.
    struct FlakyArchive {
        demo: DemoProvider,
        failing: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl MailProvider for FlakyArchive {
        fn capabilities(&self) -> thoda_core::Capabilities {
            self.demo.capabilities()
        }
        async fn list_folders(&self) -> Result<Vec<thoda_core::RemoteFolder>, ProviderError> {
            self.demo.list_folders().await
        }
        async fn sync_folder(
            &self,
            folder: &thoda_core::RemoteFolder,
            cursor: &thoda_core::SyncCursor,
        ) -> Result<thoda_core::FolderDelta, ProviderError> {
            if folder.role == Some(FolderRole::Archive)
                && self.failing.load(std::sync::atomic::Ordering::SeqCst)
            {
                return Err(ProviderError::Network("coupure".into()));
            }
            self.demo.sync_folder(folder, cursor).await
        }
        async fn fetch_raw(
            &self,
            folder: &thoda_core::RemoteFolder,
            remote_id: &str,
            validity: Option<i64>,
        ) -> Result<Vec<u8>, ProviderError> {
            self.demo.fetch_raw(folder, remote_id, validity).await
        }
        async fn set_flags(
            &self,
            folder: &thoda_core::RemoteFolder,
            remote_ids: &[String],
            change: thoda_core::FlagChange,
            validity: Option<i64>,
        ) -> Result<(), ProviderError> {
            self.demo.set_flags(folder, remote_ids, change, validity).await
        }
        async fn move_to(
            &self,
            folder: &thoda_core::RemoteFolder,
            remote_ids: &[String],
            target: FolderRole,
            validity: Option<i64>,
        ) -> Result<thoda_core::RemoteFolder, ProviderError> {
            self.demo.move_to(folder, remote_ids, target, validity).await
        }
        async fn send(
            &self,
            message: &thoda_core::OutgoingMessage,
        ) -> Result<thoda_core::SendReport, ProviderError> {
            self.demo.send(message).await
        }
        fn watch(&self) -> futures::stream::BoxStream<'static, thoda_core::WatchHint> {
            self.demo.watch()
        }
    }

    /// Déplacé sur le serveur, mais le dossier d'arrivée n'a pas pu être lu : le message garde son cache jusqu'à ce qu'il le soit.
    #[tokio::test]
    async fn a_move_that_could_not_be_read_back_keeps_the_cache() {
        use thoda_store::ListFilter;
        let store = Store::open_in_memory().await.unwrap();
        let (account, demo) = demo_account(&store).await;
        let provider = FlakyArchive {
            demo,
            failing: std::sync::atomic::AtomicBool::new(true),
        };
        let sink = Recorder::default();
        // Première passe : les archives, vides, échouent ; le reste est rangé.
        let _ = sync_account(&store, &provider, &account, &sink).await;
        provider.failing.store(false, std::sync::atomic::Ordering::SeqCst);
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let thread = store.list_rows(&listed(ListFilter::All)).await.unwrap()[0].thread_id;
        let received: Vec<MessageId> = store
            .thread(thread)
            .await
            .unwrap()
            .messages
            .iter()
            .filter(|m| !m.from_me)
            .map(|m| m.id)
            .collect();

        provider.failing.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(
            move_messages(&store, &provider, &account, &sink, &received, FolderRole::Archive)
                .await
                .is_err()
        );
        store.gc_orphans(&account).await.unwrap();
        for id in &received {
            assert!(store.message_thread(*id).await.unwrap().is_some(), "cache gardé");
        }

        provider.failing.store(false, std::sync::atomic::Ordering::SeqCst);
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let archived = store.list_rows(&listed(ListFilter::Archived)).await.unwrap();
        assert!(archived.iter().any(|r| r.thread_id == thread));
        let kept: Vec<MessageId> = store
            .thread(thread)
            .await
            .unwrap()
            .messages
            .iter()
            .filter(|m| !m.from_me)
            .map(|m| m.id)
            .collect();
        assert_eq!(kept, received, "mêmes messages, même cache");
    }

    /// Rien à déplacer (mon envoi seul n'est pas dans la boîte de réception) : le rangement le dit, au lieu de passer pour fait.
    #[tokio::test]
    async fn a_move_with_nothing_to_move_says_so() {
        use thoda_store::ListFilter;
        let store = Store::open_in_memory().await.unwrap();
        let (account, provider) = demo_account(&store).await;
        let sink = Recorder::default();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let thread = store.list_rows(&listed(ListFilter::All)).await.unwrap()[0].thread_id;
        let view = store.thread(thread).await.unwrap();
        let mine: Vec<MessageId> = view.messages.iter().filter(|m| m.from_me).map(|m| m.id).collect();
        let all: Vec<MessageId> = view.messages.iter().map(|m| m.id).collect();
        assert_eq!(
            move_messages(&store, &provider, &account, &sink, &mine, FolderRole::Archive)
                .await
                .unwrap(),
            0
        );
        assert!(
            move_messages(&store, &provider, &account, &sink, &all, FolderRole::Archive)
                .await
                .unwrap()
                > 0
        );
    }

    /// Un expéditeur bloqué part dans le spam, maintenant et à chaque passe.
    #[tokio::test]
    async fn a_blocked_sender_goes_to_spam() {
        use thoda_store::ListFilter;
        let store = Store::open_in_memory().await.unwrap();
        let (account, provider) = demo_account(&store).await;
        let sink = Recorder::default();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let thread = store.list_rows(&listed(ListFilter::All)).await.unwrap()[0].thread_id;
        let view = store.thread(thread).await.unwrap();
        let sender = view
            .messages
            .iter()
            .find(|m| !m.from_me)
            .unwrap()
            .from
            .email
            .clone();
        let theirs: Vec<MessageId> = view
            .messages
            .iter()
            .filter(|m| m.from.email == sender)
            .map(|m| m.id)
            .collect();
        let mine = view.messages.iter().filter(|m| m.from_me).count() as i64;

        store.block_sender(&sender).await.unwrap();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert!(
            store
                .move_sources(&theirs, FolderRole::Junk)
                .await
                .unwrap()
                .is_empty(),
            "plus rien hors du spam"
        );
        let row = store
            .list_rows(&listed(ListFilter::All))
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.thread_id == thread);
        // Mes réponses restent dans Envoyés.
        assert_eq!(row.map(|r| r.message_count), Some(mine));
        assert!(store.blocked_sources(account.id).await.unwrap().is_empty());
    }

    /// Fournisseur sans dossier dont le flux de notifications se ferme aussitôt. Compte les passes.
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
        async fn fetch_raw(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &str,
            _: Option<i64>,
        ) -> Result<Vec<u8>, ProviderError> {
            Err(ProviderError::Unsupported)
        }
        async fn set_flags(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            _: thoda_core::FlagChange,
            _: Option<i64>,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn move_to(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            target: thoda_core::FolderRole,
            _: Option<i64>,
        ) -> Result<thoda_core::RemoteFolder, ProviderError> {
            Ok(thoda_core::RemoteFolder {
                remote_name: target.as_str().into(),
                display_name: target.as_str().into(),
                role: Some(target),
            })
        }
        async fn send(
            &self,
            _: &thoda_core::OutgoingMessage,
        ) -> Result<thoda_core::SendReport, ProviderError> {
            Ok(thoda_core::SendReport::default())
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
            Arc::default(),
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

    /// « Synchroniser maintenant » lance une passe sans attendre l'intervalle ; demandé pendant une passe, il en relance une juste après.
    #[tokio::test]
    async fn manual_sync_runs_a_pass_right_away() {
        use std::sync::atomic::Ordering::SeqCst;

        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let engine = SyncEngine::new(store, Arc::new(Recorder::default()), Handle::current());
        let provider = Arc::new(ClosedWatch {
            passes: 0.into(),
            watches: 0.into(),
        });
        engine.start(account.clone(), provider.clone());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(provider.passes.load(SeqCst), 1);

        assert!(engine.lease(account.id, engine.ticket()).await.is_ok());
        assert_eq!(
            engine.lease(account.id + 1, engine.ticket()).await.err(),
            Some(LeaseRefused::NotRunning)
        );
        assert!(engine.sync_now(account.id));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(provider.passes.load(SeqCst), 2);
        assert!(!engine.sync_now(account.id + 1), "compte sans tâche");
        engine.stop_all();
    }

    /// Un remplacement de boîte attend les opérations en cours ; celles qui arrivent pendant attendent sa fin. Commencées avant sa fin, elles sont alors refusées ; commencées après, elles reçoivent le fournisseur de la nouvelle boîte.
    #[tokio::test]
    async fn replacing_a_mailbox_refuses_operations_begun_on_the_old_one() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let engine = Arc::new(SyncEngine::new(
            store,
            Arc::new(Recorder::default()),
            Handle::current(),
        ));
        let provider = || -> Arc<dyn MailProvider> {
            Arc::new(ClosedWatch {
                passes: 0.into(),
                watches: 0.into(),
            })
        };
        engine.start(account.clone(), provider());

        let before = engine.ticket();
        let moving = engine.lease(account.id, before).await.unwrap();
        let replacing = engine.replacing(account.id);
        tokio::pin!(replacing);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut replacing)
                .await
                .is_err(),
            "le remplacement attend l'opération en cours"
        );
        assert!(
            engine.is_running(account.id),
            "la synchro tourne tant qu'il attend"
        );

        drop(moving);
        let alone = replacing.await;
        assert!(!engine.is_running(account.id), "synchro arrêtée et terminée");

        let during = engine.ticket();
        let waiting = |ticket| {
            let engine = engine.clone();
            tokio::spawn(async move { engine.lease(account.id, ticket).await.map(|l| l.provider.clone()) })
        };
        let (stale, begun_during) = (waiting(before), waiting(during));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            !stale.is_finished() && !begun_during.is_finished(),
            "elles attendent la fin du remplacement"
        );

        let new = provider();
        engine.start(account.clone(), new.clone());
        drop(alone);
        assert_eq!(stale.await.unwrap().err(), Some(LeaseRefused::Replaced));
        assert_eq!(begun_during.await.unwrap().err(), Some(LeaseRefused::Replaced));
        assert!(!engine.mailbox_unchanged(account.id, before));
        assert!(
            engine.mailbox_unchanged(account.id + 1, before),
            "les autres comptes ne changent pas"
        );
        let lent = engine.lease(account.id, engine.ticket()).await.unwrap();
        assert!(Arc::ptr_eq(&lent.provider, &new), "celui de la nouvelle boîte");
        drop(lent);

        // Un marquage local, sans fournisseur : refusé s'il a commencé sur l'ancienne boîte, et il retient le remplacement suivant.
        assert!(matches!(
            engine.hold(account.id, before).await,
            Err(LeaseRefused::Replaced)
        ));
        let marking = engine.hold(account.id, engine.ticket()).await.unwrap();
        let replacing = engine.replacing(account.id);
        tokio::pin!(replacing);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut replacing)
                .await
                .is_err(),
            "un marquage en cours retient le remplacement, même sans fournisseur"
        );
        drop(marking);
        drop(replacing.await);
        engine.stop_all();
    }

    /// Faux serveur : des dossiers modifiables, livrant chacun des messages non lus.
    struct FakeServer {
        folders: Mutex<Vec<thoda_core::RemoteFolder>>,
        /// Simule une panne réseau pendant la récupération des messages.
        offline: std::sync::atomic::AtomicBool,
        /// Nombre de lots par dossier, un message par lot.
        batches: std::sync::atomic::AtomicUsize,
        /// Marquages reçus : dossier, identifiants, lu.
        flagged: Mutex<Vec<(String, Vec<String>, bool)>>,
        /// Refuse tout marquage (droits insuffisants, dossier disparu…).
        reject_flags: std::sync::atomic::AtomicBool,
        /// Une fois tout livré, redit que le message 1 est non lu (état lu avant un marquage).
        reports_unread: std::sync::atomic::AtomicBool,
        /// Retient la récupération suivante : signale `entered`, attend `release`.
        hold: std::sync::atomic::AtomicBool,
        entered: Notify,
        release: Notify,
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
                batches: 1.into(),
                flagged: Mutex::default(),
                reject_flags: false.into(),
                reports_unread: false.into(),
                hold: false.into(),
                entered: Notify::new(),
                release: Notify::new(),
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
            // Le jeton compte les lots déjà livrés.
            let delivered: usize = cursor.token.as_deref().map_or(0, |t| t.parse().unwrap());
            let batches = self.batches.load(std::sync::atomic::Ordering::SeqCst);
            if delivered >= batches {
                let flags = if self.reports_unread.load(std::sync::atomic::Ordering::SeqCst) {
                    vec![thoda_core::FlagUpdate {
                        remote_id: "1".into(),
                        is_unread: true,
                    }]
                } else {
                    vec![]
                };
                // Delta lu sur le serveur ; il n'est rangé dans le cache qu'après le retour.
                if self.hold.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    self.entered.notify_one();
                    self.release.notified().await;
                }
                return Ok(thoda_core::FolderDelta {
                    cursor: cursor.clone(),
                    flags,
                    ..Default::default()
                });
            }
            let n = delivered + 1;
            Ok(thoda_core::FolderDelta {
                upserts: vec![thoda_core::IncomingMessage {
                    remote_id: n.to_string(),
                    message_id: format!("{}-{n}@exemple.fr", folder.remote_name),
                    in_reply_to: None,
                    references: vec![],
                    subject: format!("Message {n} de {}", folder.remote_name),
                    from: thoda_core::Address::new("Julien", "julien@exemple.fr"),
                    reply_to: vec![],
                    to: vec![],
                    cc: vec![],
                    date: 1_796_900_000 + n as i64,
                    is_unread: true,
                    has_attachments: false,
                    text_plain: Some("Bonjour".into()),
                    html: None,
                    attachments: vec![],
                }],
                has_more: n < batches,
                cursor: thoda_core::SyncCursor {
                    token: Some(n.to_string()),
                    ..Default::default()
                },
                ..Default::default()
            })
        }
        async fn fetch_raw(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &str,
            _: Option<i64>,
        ) -> Result<Vec<u8>, ProviderError> {
            Err(ProviderError::Unsupported)
        }
        async fn set_flags(
            &self,
            folder: &thoda_core::RemoteFolder,
            ids: &[String],
            change: thoda_core::FlagChange,
            _: Option<i64>,
        ) -> Result<(), ProviderError> {
            if self.offline.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(ProviderError::Network("connexion perdue".into()));
            }
            if self.reject_flags.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(ProviderError::Other("NO permission refusée".into()));
            }
            self.flagged.lock().unwrap().push((
                folder.remote_name.clone(),
                ids.to_vec(),
                change.seen.unwrap_or_default(),
            ));
            Ok(())
        }
        async fn move_to(
            &self,
            _: &thoda_core::RemoteFolder,
            _: &[String],
            target: thoda_core::FolderRole,
            _: Option<i64>,
        ) -> Result<thoda_core::RemoteFolder, ProviderError> {
            Ok(thoda_core::RemoteFolder {
                remote_name: target.as_str().into(),
                display_name: target.as_str().into(),
                role: Some(target),
            })
        }
        async fn send(
            &self,
            _: &thoda_core::OutgoingMessage,
        ) -> Result<thoda_core::SendReport, ProviderError> {
            Ok(thoda_core::SendReport::default())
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

    #[derive(Default)]
    struct Announcer(Mutex<Vec<String>>);

    impl EventSink for Announcer {
        fn mail_changed(&self, _: AccountId, _: Vec<ThreadId>) {}
        fn sync_status(&self, _: AccountId, _: bool, _: Option<String>) {}
        fn new_mail(&self, _: AccountId, mails: Vec<thoda_store::NewMail>) {
            self.0
                .lock()
                .unwrap()
                .extend(mails.into_iter().map(|m| m.subject));
        }
    }

    #[tokio::test]
    async fn a_complete_pass_announces_its_new_mail_before_the_next_one() {
        use std::sync::atomic::Ordering::SeqCst;
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("INBOX", Some(thoda_core::FolderRole::Inbox))]);
        let sink = Announcer::default();
        let now = 1_796_900_000;
        let announced = || std::mem::take(&mut *sink.0.lock().unwrap());

        assert_eq!(sync_pass(&store, &provider, &account, &sink, now).await, None);
        assert!(announced().is_empty(), "la première passe fixe le départ");

        provider.batches.store(2, SeqCst);
        sync_pass(&store, &provider, &account, &sink, now).await;
        assert_eq!(announced(), ["Message 2 de INBOX"]);

        provider.batches.store(3, SeqCst);
        provider.offline.store(true, SeqCst);
        assert!(sync_pass(&store, &provider, &account, &sink, now).await.is_some());
        assert!(announced().is_empty(), "passe interrompue : rien");
        provider.offline.store(false, SeqCst);
        sync_pass(&store, &provider, &account, &sink, now).await;
        assert_eq!(announced(), ["Message 3 de INBOX"]);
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
        assert_eq!(rows[0].subject, "Message 1 de INBOX");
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

    /// Chaque lot est rangé et signalé dès qu'il arrive, jusqu'au dernier.
    #[tokio::test]
    async fn batched_folder_is_fetched_whole_and_shown_progressively() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("INBOX", Some(thoda_core::FolderRole::Inbox))]);
        provider.batches.store(3, std::sync::atomic::Ordering::SeqCst);
        let sink = Recorder::default();

        sync_account(&store, &provider, &account, &sink).await.unwrap();

        let rows = store.list_rows(&ListQuery::default()).await.unwrap();
        assert_eq!(rows.len(), 3, "les trois lots sont rangés en une passe");
        assert_eq!(sink.0.lock().unwrap().len(), 3, "un événement par lot");
    }

    /// À la fermeture de l'appli, un démarrage encore en préparation (trousseau) ne doit plus lancer de tâche.
    #[tokio::test]
    async fn stopping_everything_cancels_starts_in_preparation() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let engine = SyncEngine::new(store, Arc::new(Recorder::default()), Handle::current());

        let ticket = engine.prepare(account.id);
        engine.stop_all();
        let provider = Arc::new(FakeServer::new(&[]));
        assert!(!engine.is_current(&ticket));
        assert!(!engine.start_prepared(ticket, account.clone(), provider.clone()));
        assert!(!engine.is_running(account.id));

        // Ni un démarrage préparé après l'arrêt, ni un démarrage direct.
        let late = engine.prepare(account.id);
        assert!(!engine.start_prepared(late, account.clone(), provider.clone()));
        engine.start(account.clone(), provider);
        assert!(!engine.is_running(account.id));
    }

    /// Un marquage lu que le serveur n'a pas reçu (réseau coupé) reste en attente, puis part à la passe suivante.
    #[tokio::test]
    async fn pending_flags_are_replayed_until_the_server_takes_them() {
        use std::sync::atomic::Ordering::SeqCst;

        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("INBOX", Some(thoda_core::FolderRole::Inbox))]);
        let sink = Recorder::default();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let thread = store.list_rows(&ListQuery::default()).await.unwrap()[0].thread_id;
        store.mark_thread_read(thread).await.unwrap();

        provider.offline.store(true, SeqCst);
        assert_eq!(
            push_pending_flags(&store, &provider, account.id).await.unwrap(),
            1
        );
        assert!(provider.flagged.lock().unwrap().is_empty());
        assert_eq!(store.pending_flags(account.id).await.unwrap().len(), 1);

        provider.offline.store(false, SeqCst);
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert_eq!(
            *provider.flagged.lock().unwrap(),
            vec![("INBOX".to_owned(), vec!["1".to_owned()], true)]
        );
        assert!(store.pending_flags(account.id).await.unwrap().is_empty());
        assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
    }

    /// Un marquage que le serveur refuse reste en attente, sans empêcher la passe de recevoir les nouveaux messages.
    #[tokio::test]
    async fn a_refused_flag_does_not_block_the_sync() {
        use std::sync::atomic::Ordering::SeqCst;

        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = FakeServer::new(&[("INBOX", Some(thoda_core::FolderRole::Inbox))]);
        let sink = Recorder::default();
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        let thread = store.list_rows(&ListQuery::default()).await.unwrap()[0].thread_id;
        store.mark_thread_read(thread).await.unwrap();

        provider.reject_flags.store(true, SeqCst);
        provider.batches.store(2, SeqCst);
        sync_account(&store, &provider, &account, &sink).await.unwrap();
        assert_eq!(
            store.list_rows(&ListQuery::default()).await.unwrap().len(),
            2,
            "le nouveau message arrive"
        );
        assert_eq!(
            store.pending_flags(account.id).await.unwrap().len(),
            1,
            "le marquage reste en attente"
        );
        assert_eq!(
            store.unread_thread_count(None).await.unwrap(),
            1,
            "seul le nouveau message est non lu"
        );
    }

    /// Un marquage fait pendant qu'une passe a déjà lu l'état non lu du serveur : son acquittement attend que ce delta soit rangé, qui ne défait donc pas le marquage.
    #[tokio::test]
    async fn a_flag_is_not_acknowledged_between_fetching_and_storing_a_delta() {
        use std::sync::atomic::Ordering::SeqCst;

        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let provider = Arc::new(FakeServer::new(&[("INBOX", Some(thoda_core::FolderRole::Inbox))]));
        let sink = Arc::new(Recorder::default());
        sync_account(&store, provider.as_ref(), &account, sink.as_ref())
            .await
            .unwrap();

        provider.reports_unread.store(true, SeqCst);
        provider.hold.store(true, SeqCst);
        let pass = tokio::spawn({
            let (store, provider, account, sink) =
                (store.clone(), provider.clone(), account.clone(), sink.clone());
            async move { sync_account(&store, provider.as_ref(), &account, sink.as_ref()).await }
        });
        provider.entered.notified().await;

        let thread = store.list_rows(&ListQuery::default()).await.unwrap()[0].thread_id;
        store.mark_thread_read(thread).await.unwrap();
        let push = tokio::spawn({
            let (store, provider) = (store.clone(), provider.clone());
            async move { push_pending_flags(&store, provider.as_ref(), account.id).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        provider.release.notify_one();
        pass.await.unwrap().unwrap();
        push.await.unwrap().unwrap();

        assert_eq!(
            provider.flagged.lock().unwrap().len(),
            1,
            "le serveur reçoit le marquage"
        );
        assert!(store.pending_flags(account.id).await.unwrap().is_empty());
        assert_eq!(
            store.unread_thread_count(None).await.unwrap(),
            0,
            "le delta antérieur ne rétablit pas le non lu"
        );
    }

    /// Un compte retiré pendant que son démarrage se prépare (lecture du trousseau) ne doit pas démarrer ensuite.
    #[tokio::test]
    async fn stopping_cancels_a_start_still_in_preparation() {
        let store = Store::open_in_memory().await.unwrap();
        let account = imap_account(&store).await;
        let engine = SyncEngine::new(store, Arc::new(Recorder::default()), Handle::current());

        let ticket = engine.prepare(account.id);
        engine.stop(account.id);
        let provider = Arc::new(FakeServer::new(&[]));
        assert!(!engine.start_prepared(ticket, account.clone(), provider.clone()));
        assert!(!engine.is_running(account.id));

        let ticket = engine.prepare(account.id);
        assert!(engine.start_prepared(ticket, account.clone(), provider));
        assert!(engine.is_running(account.id));
    }
}
