//! Comptes IMAP : le fournisseur [`ImapProvider`] et la configuration automatique.

mod bridge;
mod config;
mod connect;
mod discover;
mod folders;
mod login;
mod oauth;
mod parse;
mod plan;
mod provider;
mod sign_in;
mod smtp;
mod utf7;

pub use config::{ImapAccountConfig, Security, ServerConfig};
pub use discover::{Discovery, Source, discover};
pub use login::Login;
pub use oauth::{Identity, OauthClient, OauthProvider, OauthTokens, Rotation};
pub use parse::{DraftSource, attachment_of, body_of, draft_of, reply_to_of};
pub use provider::{ImapProvider, check_login};
pub use sign_in::SignIn;
pub use smtp::check as check_smtp;

#[cfg(test)]
mod live_tests;
