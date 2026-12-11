//! Comptes IMAP : le fournisseur [`ImapProvider`] et la configuration automatique.

mod config;
mod connect;
mod discover;
mod folders;
mod parse;
mod plan;
mod provider;
mod smtp;
mod utf7;

pub use config::{ImapAccountConfig, Security, ServerConfig};
pub use discover::{Discovery, Source, discover};
pub use parse::{attachment_of, body_of, reply_to_of};
pub use provider::{ImapProvider, check_login};

#[cfg(test)]
mod live_tests;
