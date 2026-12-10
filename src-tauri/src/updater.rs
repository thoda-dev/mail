//! Mises à jour automatiques signées (tauri-plugin-updater).
//!
//! - Les manifestes sont publiés par la CI dans la release GitHub fixe `updater` :
//!   `stable.json` (versions stables) et `beta.json` (bêtas et stables).
//! - Vérification au lancement puis toutes les 6 h ; la mise à jour est téléchargée
//!   en tâche de fond, puis installée à la fermeture de l'appli ou tout de suite à la demande.
//! - Désactivé en développement.

use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager, State, Url};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;

use crate::events::UpdateStatus;
use crate::prefs::{Prefs, UpdateChannel};
use crate::state::AppState;

const MANIFEST_BASE: &str = "https://github.com/thoda-dev/mail/releases/download/updater";
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 3600);

/// Mise à jour téléchargée, en attente d'installation.
#[derive(Default)]
pub struct PendingUpdate {
    slot: Mutex<Slot<(Update, Vec<u8>)>>,
    /// Une seule vérification à la fois : une vérification manuelle lancée pendant la
    /// vérification automatique attend sa fin, puis retrouve le paquet déjà prêt au lieu
    /// d'en télécharger un second (et de publier des états contradictoires).
    running: tokio::sync::Mutex<()>,
}

/// Emplacement d'une mise à jour téléchargée, lié au canal qui l'a proposée.
///
/// Changer de canal l'invalide, et fait passer la génération à la suivante : un
/// téléchargement lancé avant le changement est alors refusé à son arrivée.
struct Slot<T> {
    generation: u64,
    item: Option<(UpdateChannel, T)>,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            generation: 0,
            item: None,
        }
    }
}

impl<T> Slot<T> {
    /// Mise à jour prête pour ce canal. Celle d'un autre canal est abandonnée.
    fn ready_for(&mut self, channel: UpdateChannel) -> Option<&T> {
        if self.item.as_ref().is_some_and(|(c, _)| *c != channel) {
            self.invalidate();
        }
        self.item.as_ref().map(|(_, item)| item)
    }

    /// Range un téléchargement lancé à la génération `generation`, s'il est toujours d'actualité.
    fn store(&mut self, generation: u64, channel: UpdateChannel, item: T) -> bool {
        if generation != self.generation {
            return false;
        }
        self.item = Some((channel, item));
        true
    }

    fn invalidate(&mut self) {
        self.generation += 1;
        self.item = None;
    }

    fn take(&mut self) -> Option<T> {
        self.item.take().map(|(_, item)| item)
    }
}

fn manifest_url(channel: UpdateChannel) -> Url {
    let file = match channel {
        UpdateChannel::Stable => "stable.json",
        UpdateChannel::Beta => "beta.json",
    };
    Url::parse(&format!("{MANIFEST_BASE}/{file}")).expect("URL de manifeste valide")
}

fn emit(app: &AppHandle, status: UpdateStatus) {
    let _ = status.emit(app);
}

/// Vérifie, télécharge si besoin, et signale chaque étape au front.
///
/// Chaque vérification est liée à une génération : si le canal change pendant qu'elle
/// attend le réseau, elle devient obsolète et ne publie plus rien (ni état, ni erreur).
/// Sinon, une ancienne vérification bêta pourrait annoncer « téléchargement » ou
/// « à jour » après la vérification stable, et effacer sa notification.
async fn check_and_download(app: &AppHandle) -> Result<Option<String>, String> {
    let pending = app.state::<PendingUpdate>();
    let _running = pending.running.lock().await;

    // Génération lue avant le canal : un changement de canal entre les deux rend
    // cette vérification obsolète au lieu de l'associer au mauvais canal.
    let started = current_generation(app);
    let channel = Prefs::load(&app.state::<AppState>().store).await.update_channel;
    let (generation, already) = {
        let mut slot = pending.slot.lock().expect("verrou");
        if slot.generation != started {
            return Ok(None);
        }
        let already = slot.ready_for(channel).map(|(u, _)| u.version.clone());
        (slot.generation, already)
    };
    let publish = |status: UpdateStatus| {
        if current_generation(app) == generation {
            emit(app, status);
        }
    };

    if let Some(version) = already {
        publish(UpdateStatus::Ready {
            version: version.clone(),
        });
        return Ok(Some(version));
    }
    let result = fetch_update(app, channel, generation, &publish).await;
    if let Err(message) = &result {
        publish(UpdateStatus::Failed {
            message: message.clone(),
        });
    }
    result
}

async fn fetch_update(
    app: &AppHandle,
    channel: UpdateChannel,
    generation: u64,
    publish: &impl Fn(UpdateStatus),
) -> Result<Option<String>, String> {
    publish(UpdateStatus::Checking);
    let updater = app
        .updater_builder()
        .endpoints(vec![manifest_url(channel)])
        .and_then(|b| b.build())
        .map_err(|e| e.to_string())?;

    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        publish(UpdateStatus::UpToDate);
        return Ok(None);
    };
    if current_generation(app) != generation {
        // Canal changé pendant la vérification : inutile de télécharger ce paquet.
        return Ok(None);
    }
    let version = update.version.clone();
    publish(UpdateStatus::Downloading {
        version: version.clone(),
    });
    // download() vérifie la signature avec la clé publique de tauri.conf.json.
    let bytes = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;

    let stored =
        app.state::<PendingUpdate>()
            .slot
            .lock()
            .expect("verrou")
            .store(generation, channel, (update, bytes));
    if !stored {
        // Le canal a changé pendant le téléchargement : ce paquet n'est plus voulu.
        log::info!("mise à jour {version} abandonnée : canal changé pendant le téléchargement");
        return Ok(None);
    }
    publish(UpdateStatus::Ready {
        version: version.clone(),
    });
    Ok(Some(version))
}

fn current_generation(app: &AppHandle) -> u64 {
    app.state::<PendingUpdate>()
        .slot
        .lock()
        .expect("verrou")
        .generation
}

/// Le canal de mise à jour a changé : la mise à jour en attente ou en cours de
/// téléchargement est abandonnée, puis le nouveau canal est consulté.
pub fn channel_changed(app: &AppHandle) {
    app.state::<PendingUpdate>()
        .slot
        .lock()
        .expect("verrou")
        .invalidate();
    emit(app, UpdateStatus::UpToDate);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        check_reporting_errors(&app).await;
    });
}

/// Vérification de fond : l'erreur est déjà publiée (si elle est d'actualité), on la journalise.
async fn check_reporting_errors(app: &AppHandle) -> Option<String> {
    check_and_download(app)
        .await
        .inspect_err(|message| log::warn!("mise à jour : {message}"))
        .ok()
        .flatten()
}

/// Vérifications automatiques (hors développement).
pub fn spawn_periodic_checks(app: AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK_DELAY).await;
        loop {
            check_reporting_errors(&app).await;
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

/// Installe la mise à jour en attente, s'il y en a une. Appelé à la fermeture de l'appli :
/// l'utilisateur vient de quitter, l'installateur Windows ne doit donc pas la relancer.
/// (« Redémarrer maintenant » garde le redémarrage, voir [`restart_to_update`].)
pub fn install_pending(app: &AppHandle) {
    let pending = app.state::<PendingUpdate>().slot.lock().expect("verrou").take();
    if let Some((update, bytes)) = pending {
        let version = update.version.clone();
        if let Err(e) = update.restart_after_install(false).install(bytes) {
            log::error!("installation de la mise à jour {version} : {e}");
        }
    }
}

/// « Rechercher des mises à jour » (palette de commandes). Renvoie la version trouvée.
#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<Option<String>, String> {
    check_and_download(&app).await
}

/// Installe la mise à jour téléchargée et relance l'appli.
#[tauri::command]
pub async fn restart_to_update(app: AppHandle, pending: State<'_, PendingUpdate>) -> Result<(), String> {
    let Some((update, bytes)) = pending.slot.lock().expect("verrou").take() else {
        return Err("aucune mise à jour prête".into());
    };
    update.install(bytes).map_err(|e| e.to_string())?;
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_update_belongs_to_its_channel() {
        let mut slot = Slot::<&str>::default();
        let generation = slot.generation;
        assert!(slot.store(generation, UpdateChannel::Beta, "0.2.0-beta.1"));
        assert_eq!(slot.ready_for(UpdateChannel::Beta), Some(&"0.2.0-beta.1"));

        // Retour au canal stable : la bêta téléchargée n'est plus proposée ni installée.
        assert_eq!(slot.ready_for(UpdateChannel::Stable), None);
        assert_eq!(slot.ready_for(UpdateChannel::Beta), None);
        assert_eq!(slot.take(), None);
    }

    #[test]
    fn download_finished_after_a_channel_change_is_dropped() {
        let mut slot = Slot::<&str>::default();
        let started = slot.generation;
        slot.invalidate(); // changement de canal pendant le téléchargement
        assert!(!slot.store(started, UpdateChannel::Beta, "0.2.0-beta.1"));
        assert_eq!(slot.take(), None);

        // Un téléchargement lancé après le changement est accepté.
        assert!(slot.store(slot.generation, UpdateChannel::Stable, "0.2.0"));
        assert_eq!(slot.take(), Some("0.2.0"));
    }
}
