use async_trait::async_trait;
use futures::stream::BoxStream;

use crate::model::{
    Capabilities, FlagChange, FolderDelta, FolderRole, OutgoingMessage, RemoteFolder, SendReport, SyncCursor,
    WatchHint,
};

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("authentification refusée")]
    Auth,
    #[error("réseau : {0}")]
    Network(String),
    #[error("le dossier « {0} » n'existe plus")]
    FolderGone(String),
    #[error("opération non prise en charge par ce type de compte")]
    Unsupported,
    #[error("{0}")]
    Other(String),
}

/// Abstraction d'un type de compte (IMAP/SMTP, Resend, plus tard Proton, JMAP…).
///
/// Le moteur de synchro ne parle qu'à ce trait. Un fournisseur ne touche jamais au cache : il renvoie des deltas, que le moteur range.
#[async_trait]
pub trait MailProvider: Send + Sync {
    fn capabilities(&self) -> Capabilities;

    async fn list_folders(&self) -> Result<Vec<RemoteFolder>, ProviderError>;

    /// Ce qui a changé dans `folder` depuis `cursor` (curseur par défaut : synchro initiale).
    async fn sync_folder(
        &self,
        folder: &RemoteFolder,
        cursor: &SyncCursor,
    ) -> Result<FolderDelta, ProviderError>;

    /// Source brute (RFC 822) d'un message. `validity` comme pour [`MailProvider::set_flags`] : si le dossier en a changé, l'identifiant désignerait un autre message.
    async fn fetch_raw(
        &self,
        folder: &RemoteFolder,
        remote_id: &str,
        validity: Option<i64>,
    ) -> Result<Vec<u8>, ProviderError>;

    /// Ignoré par les fournisseurs sans flags distants (voir [`Capabilities::remote_flags`]).
    ///
    /// `validity` : génération des identifiants que l'appelant suppose (UIDVALIDITY pour IMAP). Si le dossier en a changé, rien n'est modifié et l'appel échoue : les identifiants désigneraient d'autres messages.
    async fn set_flags(
        &self,
        folder: &RemoteFolder,
        remote_ids: &[String],
        change: FlagChange,
        validity: Option<i64>,
    ) -> Result<(), ProviderError>;

    /// Déplace des messages de `folder` vers le dossier de rôle `target` (créé s'il manque), et le renvoie. `validity` comme pour [`MailProvider::set_flags`].
    async fn move_to(
        &self,
        folder: &RemoteFolder,
        remote_ids: &[String],
        target: FolderRole,
        validity: Option<i64>,
    ) -> Result<RemoteFolder, ProviderError>;

    async fn send(&self, message: &OutgoingMessage) -> Result<SendReport, ProviderError>;

    /// Range le brouillon dans le dossier des brouillons, à la place de ses versions précédentes (même `Message-ID`). Il peut n'avoir encore aucun destinataire. Par défaut : pas de brouillons sur le serveur, ils restent dans l'appli.
    async fn save_draft(&self, message: &OutgoingMessage) -> Result<(), ProviderError> {
        let _ = message;
        Err(ProviderError::Unsupported)
    }

    /// Retire du serveur toutes les versions du brouillon `message_id` (envoyé ou abandonné).
    async fn delete_draft(&self, message_id: &str) -> Result<(), ProviderError> {
        let _ = message_id;
        Err(ProviderError::Unsupported)
    }

    /// Flux d'indices de changement (IDLE pour IMAP). Un flux muet est valide : le moteur synchronise aussi à intervalle régulier.
    fn watch(&self) -> BoxStream<'static, WatchHint>;
}
