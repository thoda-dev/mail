mod accounts;
mod attachments;
#[cfg(target_os = "macos")]
mod bundle;
mod commands;
mod compose;
mod credentials;
mod drafts;
mod events;
mod filing;
mod forward;
mod groups;
mod notify;
mod oauth;
mod people;
mod prefs;
mod quit;
mod reading;
mod state;
mod updater;

use std::sync::Arc;

use tauri::{Manager, RunEvent};
use tauri_plugin_opener::OpenerExt;
use tauri_specta::{Builder, collect_commands, collect_events};
use thoda_store::Store;
use thoda_sync::SyncEngine;

use crate::state::{AppState, TauriSink};

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::list_rows,
            commands::count_rows,
            commands::month_counts,
            commands::search_messages,
            groups::create_group,
            groups::update_group,
            groups::reorder_groups,
            groups::delete_group,
            groups::set_account_group,
            people::list_account_addresses,
            people::add_account_address,
            people::rename_account_address,
            people::remove_account_address,
            people::sending_address_suggestions,
            people::list_contacts,
            people::save_contact,
            people::delete_contact,
            people::save_contact_address,
            people::suggest_recipients,
            commands::unread_count,
            commands::unread_by_account,
            commands::list_accounts,
            commands::list_groups,
            commands::get_prefs,
            commands::set_prefs,
            commands::system_language,
            commands::load_demo,
            commands::clear_demo,
            accounts::discover_account,
            accounts::add_imap_account,
            accounts::remove_account,
            accounts::account_servers,
            accounts::update_account_servers,
            accounts::sync_states,
            accounts::sync_now,
            oauth::oauth_providers,
            oauth::add_oauth_account,
            oauth::reconnect_oauth_account,
            oauth::cancel_oauth_sign_in,
            reading::open_thread,
            reading::message_thread,
            reading::message_content,
            reading::mark_thread_read,
            reading::set_unread,
            reading::set_view_mode,
            filing::move_messages,
            filing::restore_from_trash,
            forward::forward_draft,
            filing::block_sender,
            filing::unblock_sender,
            filing::blocked_senders,
            compose::reply_draft,
            compose::send_message,
            drafts::save_draft,
            drafts::discard_draft,
            drafts::open_draft,
            quit::drafts_flushed,
            quit::cancel_quit,
            compose::account_signature,
            compose::set_account_signature,
            compose::signature_preview,
            attachments::open_attachment,
            attachments::save_attachment,
            attachments::pick_attachments,
            attachments::paste_image,
            attachments::image_preview,
            updater::check_for_updates,
            updater::restart_to_update,
        ])
        .events(collect_events![
            events::MailChanged,
            events::AccountsChanged,
            events::MailboxReplaced,
            events::SyncStatus,
            events::UpdateStatus,
            events::FlushDrafts,
        ])
        // Identifiants SQLite et dates Unix : très loin de 2^53, sans perte en JS.
        .dangerously_cast_bigints_to_number()
}

/// Régénère `app/bindings.ts` (lancé en dev, et par `cargo test` en CI pour vérifier qu'il est à jour).
pub fn export_bindings() {
    specta_builder()
        .export(
            specta_typescript::Typescript::default(),
            concat!(env!("CARGO_MANIFEST_DIR"), "/../app/bindings.ts"),
        )
        .expect("export des types TypeScript");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();
    #[cfg(debug_assertions)]
    export_bindings();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(if cfg!(debug_assertions) {
                    log::LevelFilter::Debug
                } else {
                    log::LevelFilter::Info
                })
                .level_for("sqlx", log::LevelFilter::Warn)
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;

            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let store = tauri::async_runtime::block_on(Store::open(&data_dir.join("thoda.db")))?;
            // Les messages produits ici (synchro, comptes) suivent la langue de l'interface dès le démarrage.
            thoda_core::set_lang(
                tauri::async_runtime::block_on(prefs::Prefs::load(&store))
                    .language
                    .resolve(),
            );
            log::info!("cache : {}", data_dir.join("thoda.db").display());

            let sink = Arc::new(TauriSink::new(app.handle().clone()));
            let engine = Arc::new(SyncEngine::new(
                store.clone(),
                sink.clone(),
                tauri::async_runtime::handle().inner().clone(),
            ));
            let state = AppState {
                store,
                engine,
                sink,
                account_locks: Default::default(),
                account_ids: Default::default(),
                picked_files: Default::default(),
                sign_ins: Default::default(),
            };
            attachments::drop_legacy_cache(app.handle());
            attachments::drop_draft_files(app.handle());
            let accounts = tauri::async_runtime::block_on(state.store.accounts())?;
            // L'état d'abord : une passe terminée l'utilise aussitôt (notifications).
            app.manage(state);
            let state = app.state::<AppState>();
            for account in accounts {
                state.start_sync(account);
            }
            app.manage(updater::PendingUpdate::default());
            app.manage(quit::Quit::default());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match handle.state::<AppState>().store.refresh_previews().await {
                    // Toute la liste a pu changer : le front la relit.
                    Ok(true) => {
                        let _ = tauri_specta::Event::emit(&events::AccountsChanged, &handle);
                    }
                    Ok(false) => {}
                    Err(e) => log::error!("recalcul des aperçus : {e}"),
                }
            });
            if std::env::var_os("THODA_DEMO").is_some() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = commands::install_demo(&handle, &handle.state::<AppState>()).await {
                        log::error!("données de démonstration : {e}");
                    }
                });
            }
            updater::spawn_periodic_checks(app.handle().clone());
            // Créée ici plutôt que par la configuration : un lien de message n'ouvre jamais de fenêtre dans l'appli, il part au navigateur.
            let main = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .ok_or("fenêtre principale absente de la configuration")?
                .clone();
            let handle = app.handle().clone();
            tauri::WebviewWindowBuilder::from_config(app.handle(), &main)?
                .on_new_window(move |url, _| {
                    if opens_in_browser(&url)
                        && let Err(e) = handle.opener().open_url(url.as_str(), None::<&str>)
                    {
                        log::warn!("lien non ouvert : {e}");
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("démarrage de l'application");

    app.run(|handle, event| match event {
        // Fenêtre fermée ou ⌘Q : les brouillons se rangent d'abord.
        RunEvent::WindowEvent {
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } => {
            if quit::hold(handle) {
                api.prevent_close();
            }
        }
        RunEvent::ExitRequested { api, .. } => {
            if quit::hold(handle) {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            handle.state::<AppState>().engine.stop_all();
            updater::install_pending(handle);
        }
        _ => {}
    });
}

/// Lien d'un message que le navigateur ou la messagerie du système peut ouvrir. Le reste (ancres, `javascript:`, fichiers…) ne mène nulle part.
fn opens_in_browser(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "mailto")
}

#[cfg(test)]
mod tests {
    /// La fenêtre principale est créée dans `setup` : une configuration qui la crée aussi ferait planter l'appli au lancement.
    #[test]
    fn no_configuration_creates_the_main_window() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/");
        for name in [
            "tauri.conf.json",
            "tauri.macos.conf.json",
            "tauri.release.conf.json",
        ] {
            let Ok(text) = std::fs::read_to_string(format!("{dir}{name}")) else {
                continue;
            };
            let config: serde_json::Value = serde_json::from_str(&text).unwrap();
            for window in config["app"]["windows"].as_array().into_iter().flatten() {
                if window["label"] == "main" {
                    assert_eq!(window["create"], false, "{name}");
                }
            }
        }
    }

    #[test]
    fn only_web_and_mail_links_leave_for_the_browser() {
        for url in [
            "https://github.com/thoda-dev/mail/pull/11",
            "http://exemple.fr",
            "mailto:moi@exemple.fr",
        ] {
            assert!(super::opens_in_browser(&url.parse().unwrap()), "{url}");
        }
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "about:srcdoc#haut",
            "tauri://localhost/",
            "data:text/html,x",
        ] {
            assert!(!super::opens_in_browser(&url.parse().unwrap()), "{url}");
        }
    }

    /// Échoue si les types Rust ont changé sans que `app/bindings.ts` soit régénéré.
    #[test]
    fn bindings_are_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../app/bindings.ts");
        let before = std::fs::read_to_string(path).unwrap_or_default();
        super::export_bindings();
        let after = std::fs::read_to_string(path).unwrap();
        assert_eq!(
            before, after,
            "app/bindings.ts n'était pas à jour : il vient d'être régénéré, à commiter"
        );
    }
}
