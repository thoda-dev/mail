//! Identification d'un compte : un mot de passe, ou un jeton OAuth renouvelé au besoin.

use std::sync::Arc;

use thoda_core::ProviderError;

use crate::oauth::OauthTokens;

/// Sans `Debug` : son contenu ne doit jamais finir dans un journal.
#[derive(Clone)]
pub enum Login {
    Password(String),
    Oauth(Arc<OauthTokens>),
}

impl Login {
    pub(crate) fn is_oauth(&self) -> bool {
        matches!(self, Self::Oauth(_))
    }

    /// Ce qui s'envoie au serveur : le mot de passe, ou un jeton d'accès encore valable.
    pub(crate) async fn secret(&self) -> Result<String, ProviderError> {
        match self {
            Self::Password(password) => Ok(password.clone()),
            Self::Oauth(tokens) => tokens.access_token().await,
        }
    }

    /// Après un refus du serveur : un autre jeton d'accès, le précédent ayant pu être révoqué avant son échéance. Rien à retenter avec un mot de passe.
    pub(crate) async fn renewed(&self, refused: &str) -> Result<Option<String>, ProviderError> {
        match self {
            Self::Password(_) => Ok(None),
            Self::Oauth(tokens) => tokens.renewed(refused).await.map(Some),
        }
    }
}

impl From<String> for Login {
    fn from(password: String) -> Self {
        Self::Password(password)
    }
}

impl From<&str> for Login {
    fn from(password: &str) -> Self {
        Self::Password(password.to_owned())
    }
}

impl From<Arc<OauthTokens>> for Login {
    fn from(tokens: Arc<OauthTokens>) -> Self {
        Self::Oauth(tokens)
    }
}
