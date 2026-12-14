//! Notifications système à l'arrivée de nouveaux mails, après chaque passe de synchro.

use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;
use thoda_core::tr;
use thoda_store::NewMail;

use crate::prefs::Prefs;
use crate::state::AppState;

/// Au-delà, une seule notification résume l'arrivée.
const GROUPED: usize = 3;

/// Montre les nouveaux mails relevés par la synchro (qui a déjà avancé le point d'annonce) : rien si les notifications sont coupées ou la fenêtre au premier plan, et réactiver les notifications n'annonce pas l'arriéré.
pub async fn announce(app: &AppHandle, mails: Vec<NewMail>) {
    let state = app.state::<AppState>();
    if mails.is_empty() || !Prefs::load(&state.store).await.notifications {
        return;
    }
    // Fenêtre au premier plan : la liste les montre déjà.
    if app
        .get_webview_window("main")
        .is_some_and(|w| w.is_focused().unwrap_or(false) && w.is_visible().unwrap_or(false))
    {
        return;
    }
    for (title, body) in messages(&mails) {
        if let Err(e) = app.notification().builder().title(title).body(body).show() {
            log::info!("notification non affichée : {e}");
            return;
        }
    }
}

/// Titre et texte de chaque notification : une par mail, ou une seule au-delà de [`GROUPED`].
fn messages(mails: &[NewMail]) -> Vec<(String, String)> {
    if mails.len() > GROUPED {
        let n = mails.len();
        let mut senders: Vec<&str> = Vec::new();
        for mail in mails {
            if !senders.contains(&mail.sender.as_str()) {
                senders.push(&mail.sender);
            }
        }
        return vec![(
            tr!("{n} nouveaux messages", "{n} new messages"),
            senders.join(", "),
        )];
    }
    mails
        .iter()
        .map(|mail| {
            let subject = mail.subject.trim();
            let snippet = mail.snippet.trim();
            let body = match (subject.is_empty(), snippet.is_empty()) {
                (false, false) => format!("{subject}\n{snippet}"),
                (false, true) => subject.to_owned(),
                (true, _) => snippet.to_owned(),
            };
            (mail.sender.clone(), body)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(sender: &str, subject: &str) -> NewMail {
        NewMail {
            thread_id: 1,
            message_id: 1,
            sender: sender.into(),
            subject: subject.into(),
            snippet: "Bonjour".into(),
        }
    }

    #[test]
    fn a_few_mails_each_get_one_and_many_are_grouped() {
        assert_eq!(
            messages(&[mail("Julien", "Devis")]),
            [("Julien".to_owned(), "Devis\nBonjour".to_owned())]
        );
        let many = [
            mail("Julien", "a"),
            mail("Marie", "b"),
            mail("Julien", "c"),
            mail("Claire", "d"),
        ];
        assert_eq!(
            messages(&many),
            [(
                "4 nouveaux messages".to_owned(),
                "Julien, Marie, Claire".to_owned()
            )]
        );
    }
}
