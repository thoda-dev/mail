//! Fermeture : la rédaction range ses brouillons sur le serveur avant que l'appli ne s'arrête. Une modification faite juste avant de quitter attend encore son enregistrement automatique.

use std::sync::atomic::{AtomicBool, Ordering};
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
}

/// Une demande de fermeture arrive. Renvoie `true` s'il faut l'empêcher pour l'instant : la rédaction est prévenue, et l'appli se ferme une fois ses brouillons rangés, ou au bout de [`FLUSH_TIMEOUT`].
pub fn hold(app: &AppHandle) -> bool {
    match app.state::<Quit>().on_request() {
        Decision::Close => false,
        Decision::Wait { first } => {
            if first {
                let _ = FlushDrafts.emit(app);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(FLUSH_TIMEOUT).await;
                    log::warn!("fermeture sans attendre la rédaction : brouillons non confirmés");
                    close(&app);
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

/// La rédaction a rangé ses brouillons : l'appli peut se fermer.
#[tauri::command]
pub fn drafts_flushed(app: AppHandle) {
    close(&app);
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
}
