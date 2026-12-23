//! Configuration d'un compte IMAP, enregistrée dans `accounts.config_json`. Jamais de mot de passe : il est dans le trousseau de l'OS.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::oauth::OauthProvider;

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
    /// Empreinte SHA-256 du certificat retenu pour un serveur de cet ordinateur (Proton Bridge) que l'OS ne reconnaît pas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

impl ServerConfig {
    /// La même boîte aux lettres : même hôte, même port et même identifiant. Deux ports d'un même hôte peuvent être deux serveurs (deux instances locales), sauf 143 et 993, les ports standard d'un même serveur IMAP en STARTTLS et en TLS. Dans le doute, c'est une autre boîte : sa copie locale repart de zéro plutôt que de prêter ses UID à d'autres messages.
    pub fn same_mailbox(&self, other: &ServerConfig) -> bool {
        let same_server =
            self.port == other.port || matches!((self.port, other.port), (143, 993) | (993, 143));
        same_server
            && self.host.trim().eq_ignore_ascii_case(other.host.trim())
            && self.username.trim() == other.username.trim()
    }
}

/// Serveurs d'un compte IMAP. Le SMTP, utilisé au jalon 4, est déjà découvert à l'ajout du compte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImapAccountConfig {
    pub imap: ServerConfig,
    pub smtp: Option<ServerConfig>,
    /// Compte connecté sur la page de ce fournisseur : le trousseau garde un jeton de renouvellement au lieu d'un mot de passe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OauthProvider>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_server_or_login_is_another_mailbox() {
        let server = ServerConfig {
            host: "imap.exemple.fr".into(),
            port: 993,
            security: Security::Tls,
            username: "moi@exemple.fr".into(),
            certificate: None,
        };
        let moved = |change: fn(&mut ServerConfig)| {
            let mut other = server.clone();
            change(&mut other);
            server.same_mailbox(&other)
        };
        assert!(moved(|s| s.security = Security::Starttls));
        assert!(
            moved(|s| {
                s.port = 143;
                s.security = Security::Starttls;
            }),
            "STARTTLS et TLS du même serveur"
        );
        assert!(
            !moved(|s| s.port = 1993),
            "un autre port peut être un autre serveur"
        );
        assert!(moved(|s| s.host = " IMAP.exemple.fr ".into()));
        assert!(!moved(|s| s.host = "imap.autre.fr".into()));
        assert!(!moved(|s| s.username = "autre@exemple.fr".into()));
    }
}
