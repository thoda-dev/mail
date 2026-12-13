//! Fermeture : la rédaction range ses brouillons sur le serveur avant que l'appli ne s'arrête. Une modification faite juste avant de quitter attend encore son enregistrement automatique.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::events::FlushDrafts;

/// Au-delà, l'appli se ferme sans attendre la rédaction (serveur injoignable, interface bloquée).
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Quit {
    asked: AtomicBool,
    ready: AtomicBool,
    /// Augmente à chaque fermeture annulée : le délai d'une demande annulée ne ferme plus l'appli.
    round: AtomicU64,
}

/// Que faire d'une demande de fermeture (fenêtre fermée, ⌘Q).
#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// Les brouillons sont rangés : la fermeture se fait.
    Close,
    /// Elle attend la rédaction ; `first` : c'est la première demande, il faut la prévenir.
    Wait { first: bool },
}

impl Quit {
    fn on_request(&self) -> Decision {
        if self.ready.load(Ordering::SeqCst) {
            return Decision::Close;
        }
        Decision::Wait {
            first: !self.asked.swap(true, Ordering::SeqCst),
        }
    }

    fn mark_ready(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }

    fn round(&self) -> u64 {
        self.round.load(Ordering::SeqCst)
    }

    /// L'utilisateur reste : la prochaine demande prévient de nouveau la rédaction.
    fn cancel(&self) {
        self.round.fetch_add(1, Ordering::SeqCst);
        self.asked.store(false, Ordering::SeqCst);
    }

    /// Le délai de la demande `round` ferme l'appli, si elle n'a pas été annulée depuis.
    fn times_out(&self, round: u64) -> bool {
        self.round() == round
    }
}

/// Une demande de fermeture arrive. Renvoie `true` s'il faut l'empêcher pour l'instant : la rédaction est prévenue, et l'appli se ferme une fois ses brouillons rangés, ou au bout de [`FLUSH_TIMEOUT`].
pub fn hold(app: &AppHandle) -> bool {
    match app.state::<Quit>().on_request() {
        Decision::Close => false,
        Decision::Wait { first } => {
            if first {
                let round = app.state::<Quit>().round();
                let _ = FlushDrafts.emit(app);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(FLUSH_TIMEOUT).await;
                    if app.state::<Quit>().times_out(round) {
                        log::warn!("fermeture sans attendre la rédaction : brouillons non confirmés");
                        close(&app);
                    }
                });
            }
            true
        }
    }
}

fn close(app: &AppHandle) {
    app.state::<Quit>().mark_ready();
    app.exit(0);
}

/// La rédaction a rangé ses brouillons (ou l'utilisateur accepte de les perdre) : l'appli peut se fermer.
#[tauri::command]
pub fn drafts_flushed(app: AppHandle) {
    close(&app);
}

/// Des brouillons n'ont pas pu être rangés : la fermeture attend la réponse de l'utilisateur, sans délai. S'il reste, la prochaine demande les range de nouveau.
#[tauri::command]
pub fn cancel_quit(app: AppHandle) {
    app.state::<Quit>().cancel();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_waits_once_for_the_drafts() {
        let quit = Quit::default();
        assert_eq!(
            quit.on_request(),
            Decision::Wait { first: true },
            "la rédaction est prévenue"
        );
        assert_eq!(
            quit.on_request(),
            Decision::Wait { first: false },
            "une seule fois"
        );
        quit.mark_ready();
        assert_eq!(quit.on_request(), Decision::Close);
    }

    #[test]
    fn a_cancelled_close_stops_its_timeout_and_asks_again_next_time() {
        let quit = Quit::default();
        assert_eq!(quit.on_request(), Decision::Wait { first: true });
        let round = quit.round();
        quit.cancel();
        assert!(!quit.times_out(round), "l'utilisateur a choisi de rester");
        assert_eq!(
            quit.on_request(),
            Decision::Wait { first: true },
            "la rédaction est de nouveau prévenue"
        );
        assert!(quit.times_out(quit.round()));
    }
}
