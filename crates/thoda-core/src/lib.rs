//! Domaine de Thoda Mail : modèle de données, abstraction de fournisseur
//! ([`MailProvider`]) et logique pure (normalisation des objets pour le threading).
//!
//! Ce crate ne dépend ni de Tauri ni de SQLite : tout ce qui s'y trouve se
//! teste sans base ni réseau.

pub mod model;
pub mod provider;
pub mod threading;

#[cfg(feature = "demo")]
pub mod demo;

pub use model::*;
pub use provider::{MailProvider, ProviderError};
