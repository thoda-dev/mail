use async_trait::async_trait;
use futures::stream::BoxStream;

use crate::model::{
    Capabilities, FlagChange, FolderDelta, FolderRole, OutgoingMessage, RemoteFolder, SendReport, SyncCursor,
    WatchHint,
};

#[derive(Debug)]
pub enum ProviderError {
    Auth,
    /// Le fournisseur (Google, Microsoft) ne reconnaît plus l'autorisation donnée à l'appli ; porte son nom.
    SignInAgain(&'static str),
    Network(String),
    FolderGone(String),
    Unsupported,
    /// Certificat d'un serveur de cet ordinateur que ni l'OS ni le compte ne reconnaissent ; porte son empreinte.
    LocalCertificate(String),
    Other(String),
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::tr;
        match self {
            ProviderError::Auth => f.write_str(&tr!("authentification refusée", "authentication failed")),
            ProviderError::SignInAgain(name) => f.write_str(&tr!(
                "{name} demande de te reconnecter : ouvre Gestion des comptes",
                "{name} needs you to sign in again: open Manage accounts"
            )),
            ProviderError::Network(e) => f.write_str(&tr!("réseau : {e}", "network: {e}")),
            ProviderError::FolderGone(name) => f.write_str(&tr!(
                "le dossier « {name} » n'existe plus",
                "the folder “{name}” no longer exists"
            )),
            ProviderError::Unsupported => f.write_str(&tr!(
                "opération non prise en charge par ce type de compte",
                "this operation isn’t supported by this type of account"
            )),
            ProviderError::LocalCertificate(_) => f.write_str(&tr!(
                "certificat du serveur local inconnu : vérifie et enregistre ses réglages dans Gestion des comptes",
                "unknown certificate on the local server: check and save its settings in Manage accounts"
            )),
            ProviderError::Other(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for ProviderError {}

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
