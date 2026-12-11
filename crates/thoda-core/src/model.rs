use serde::{Deserialize, Serialize};
use specta::Type;

pub type AccountId = i64;
pub type GroupId = i64;
pub type FolderId = i64;
pub type MessageId = i64;
pub type ThreadId = i64;

/// Type de compte. Chaque type correspond à une implémentation de [`crate::MailProvider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Imap,
    Resend,
    /// Données de démonstration (captures d'écran, développement sans serveur).
    Demo,
}

impl AccountKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Imap => "imap",
            Self::Resend => "resend",
            Self::Demo => "demo",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "imap" => Some(Self::Imap),
            "resend" => Some(Self::Resend),
            "demo" => Some(Self::Demo),
            _ => None,
        }
    }
}

/// Mode d'affichage des messages HTML, réglable par compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    Text,
    #[default]
    Clean,
    Full,
}

impl ViewMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Clean => "clean",
            Self::Full => "full",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "text" => Self::Text,
            "full" => Self::Full,
            _ => Self::Clean,
        }
    }
}

/// Rôle d'un dossier (RFC 6154 SPECIAL-USE, ou deviné à partir du nom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum FolderRole {
    Inbox,
    Sent,
    Archive,
    Drafts,
    Trash,
    Junk,
    /// « Tous les messages » de Gmail : doublonne tous les autres dossiers.
    All,
}

impl FolderRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Sent => "sent",
            Self::Archive => "archive",
            Self::Drafts => "drafts",
            Self::Trash => "trash",
            Self::Junk => "junk",
            Self::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "inbox" => Self::Inbox,
            "sent" => Self::Sent,
            "archive" => Self::Archive,
            "drafts" => Self::Drafts,
            "trash" => Self::Trash,
            "junk" => Self::Junk,
            "all" => Self::All,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Address {
    pub name: Option<String>,
    pub email: String,
}

impl Address {
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            email: email.into(),
        }
    }

    /// Nom affichable : le nom s'il existe, sinon la partie locale de l'adresse.
    pub fn display(&self) -> String {
        match &self.name {
            Some(n) if !n.trim().is_empty() => n.trim().to_owned(),
            _ => self.email.split('@').next().unwrap_or(&self.email).to_owned(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountGroup {
    pub id: GroupId,
    pub label: String,
    pub position: i64,
    /// Touche de raccourci 1 à 9, unique.
    pub hotkey: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: AccountId,
    pub kind: AccountKind,
    pub label: String,
    pub email: String,
    pub display_name: Option<String>,
    pub color: String,
    pub group_id: Option<GroupId>,
    pub position: i64,
    pub view_mode: ViewMode,
}

/// Données pour créer un compte. Le secret (mot de passe, clé API) n'y passe jamais : il va dans le trousseau de l'OS.
#[derive(Debug, Clone)]
pub struct NewAccount {
    pub kind: AccountKind,
    pub label: String,
    pub email: String,
    pub display_name: Option<String>,
    pub color: String,
    /// Configuration propre au fournisseur (serveurs IMAP/SMTP, domaine Resend…), en JSON.
    pub config_json: String,
}

/// Dossier tel que le décrit le fournisseur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFolder {
    /// Identifiant côté serveur (nom IMAP complet, ou nom virtuel pour Resend).
    pub remote_name: String,
    pub display_name: String,
    pub role: Option<FolderRole>,
}

/// Point de reprise de la synchro d'un dossier : UID/MODSEQ pour IMAP, jeton opaque pour Resend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncCursor {
    pub uidvalidity: Option<i64>,
    pub uidnext: Option<i64>,
    pub highestmodseq: Option<i64>,
    pub token: Option<String>,
}

/// Message reçu d'un fournisseur, prêt à être rangé dans le cache local.
#[derive(Debug, Clone)]
pub struct IncomingMessage {
    /// Identifiant dans le dossier distant (UID IMAP, identifiant Resend…).
    pub remote_id: String,
    /// En-tête `Message-ID`, sans chevrons.
    pub message_id: String,
    pub in_reply_to: Option<String>,
    /// En-tête `References`, du plus ancien au plus récent, sans chevrons.
    pub references: Vec<String>,
    pub subject: String,
    pub from: Address,
    /// En-tête `Reply-To` : où répondre, quand ce n'est pas l'expéditeur (listes de diffusion, notifications).
    pub reply_to: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// Date en secondes Unix.
    pub date: i64,
    pub is_unread: bool,
    pub has_attachments: bool,
    pub text_plain: Option<String>,
    pub html: Option<String>,
    /// Vide si seuls les en-têtes ont été téléchargés.
    pub attachments: Vec<Attachment>,
}

/// Pièce jointe d'un message reçu, sans son contenu : il est relu dans la source à l'ouverture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    /// Rang parmi les pièces jointes de la source.
    pub index: u32,
    pub filename: String,
    pub mime: String,
    /// Taille décodée, en octets.
    pub size: u64,
    pub content_id: Option<String>,
    /// Image affichée dans le corps HTML (`cid:`) : pas une pièce jointe pour l'utilisateur.
    pub inline: bool,
}

/// Fichier joint à un message envoyé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub mime: String,
    pub data: Vec<u8>,
}

/// Résultat d'une passe de synchro sur un dossier.
#[derive(Debug, Clone, Default)]
pub struct FolderDelta {
    /// Les identifiants distants ont changé de sens (UIDVALIDITY IMAP) : les emplacements locaux du dossier sont oubliés avant d'appliquer le delta.
    pub reset: bool,
    /// Liste complète des identifiants côté serveur, si le fournisseur la connaît : tout emplacement local absent a disparu.
    pub present: Option<Vec<String>>,
    /// Identifiants distants disparus du dossier.
    pub removed: Vec<String>,
    /// Messages nouveaux ou modifiés.
    pub upserts: Vec<IncomingMessage>,
    /// Flags changés sur des messages déjà connus, sans renvoyer tout le message.
    pub flags: Vec<FlagUpdate>,
    /// Lot partiel : le moteur rappelle le fournisseur avec le nouveau curseur, et la boîte s'affiche au fur et à mesure.
    pub has_more: bool,
    pub cursor: SyncCursor,
}

/// État lu / non lu d'un message déjà synchronisé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagUpdate {
    pub remote_id: String,
    pub is_unread: bool,
}

/// Modification de flags à appliquer.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlagChange {
    pub seen: Option<bool>,
    pub flagged: Option<bool>,
}

/// Envoi accepté par le serveur, avec ce qui n'a pas suivi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SendReport {
    /// La copie n'a pas pu être rangée dans Envoyés : le message est parti quand même.
    pub sent_copy_error: Option<String>,
}

/// Message à envoyer (le MIME est construit par le fournisseur).
#[derive(Debug, Clone)]
pub struct OutgoingMessage {
    /// En-tête `Message-ID`, sans chevrons : choisi avant l'envoi, pour retrouver la copie dans Envoyés.
    pub message_id: String,
    /// Date en secondes Unix.
    pub date: i64,
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub text: String,
    pub html: String,
    pub attachments: Vec<OutgoingAttachment>,
}

/// Ce que sait faire un fournisseur : le moteur de synchro s'y adapte.
#[derive(Debug, Clone, Copy)]
pub struct Capabilities {
    /// Dossiers réels côté serveur (faux pour Resend : dossiers virtuels).
    pub remote_folders: bool,
    /// Flags (lu, suivi…) stockés côté serveur. Sinon, l'état est purement local.
    pub remote_flags: bool,
    /// Le serveur range lui-même une copie dans Envoyés (sinon : APPEND).
    pub server_saves_sent: bool,
    /// Notifications poussées (IDLE…). Sinon, le moteur fait du polling.
    pub push: bool,
}

/// Indice de changement envoyé par [`crate::MailProvider::watch`].
#[derive(Debug, Clone)]
pub enum WatchHint {
    /// Un dossier précis a changé.
    Folder(String),
    /// Quelque chose a pu changer : resynchroniser tout le compte.
    Any,
}
