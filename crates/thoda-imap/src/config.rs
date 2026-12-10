//! Configuration d'un compte IMAP, enregistrée dans `accounts.config_json`. Jamais de mot de passe : il est dans le trousseau de l'OS.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Chiffrement de la connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS dès la connexion (IMAP 993, SMTP 465).
    Tls,
    /// Connexion en clair puis STARTTLS (IMAP 143, SMTP 587).
    Starttls,
    /// Aucun chiffrement : seulement pour un serveur local (Proton Bridge, tests).
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
}

/// Serveurs d'un compte IMAP. Le SMTP, utilisé au jalon 4, est déjà découvert à l'ajout du compte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImapAccountConfig {
    pub imap: ServerConfig,
    pub smtp: Option<ServerConfig>,
}
