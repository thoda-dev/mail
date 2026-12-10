//! Domaine de Thoda Mail : modèle de données, trait [`MailProvider`] et threading. Sans Tauri ni SQLite : tout se teste sans base ni réseau.

pub mod model;
pub mod provider;
pub mod threading;

#[cfg(feature = "demo")]
pub mod demo;

pub use model::*;
pub use provider::{MailProvider, ProviderError};
