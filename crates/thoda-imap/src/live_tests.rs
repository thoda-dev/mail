//! Tests contre un vrai serveur IMAP : le conteneur Dovecot de `tests/dovecot-test.conf`.
//!
//! ```sh
//! podman run -d --rm --name thoda-dovecot -e USER_PASSWORD=pass -p 31143:31143 \
//!   -v "$PWD/crates/thoda-imap/tests/dovecot-test.conf:/etc/dovecot/conf.d/thoda-test.conf:ro" \
//!   docker.io/dovecot/dovecot:latest
//! THODA_TEST_IMAP=127.0.0.1:31143 cargo test -p thoda-imap live
//! ```
//!
//! Sans `THODA_TEST_IMAP`, ces tests ne font rien. Chaque test prend un utilisateur neuf : Dovecot accepte n'importe quel nom avec le mot de passe `pass`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::{StreamExt, TryStreamExt};
use thoda_core::{FolderRole, MailProvider, RemoteFolder, SyncCursor};

use crate::config::{Security, ServerConfig};
use crate::connect::{Session, connect};
use crate::provider::ImapProvider;

const PASSWORD: &str = "pass";

fn server() -> Option<ServerConfig> {
    let target = std::env::var("THODA_TEST_IMAP").ok()?;
    let (host, port) = target.rsplit_once(':')?;
    // Les tests tournent en parallèle : l'horloge seule peut donner deux fois le même nom.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    Some(ServerConfig {
        host: host.into(),
        port: port.parse().ok()?,
        security: Security::None,
        username: format!("test{nanos}x{n}"),
        certificate: None,
    })
}

fn mail(n: usize, subject: &str) -> String {
    format!(
        "From: Julien <julien@exemple.fr>\r\nTo: moi@exemple.fr\r\nSubject: {subject}\r\n\
         Message-ID: <m{n}@exemple.fr>\r\nDate: Tue, 1 Dec 2026 10:{:02}:00 +0100\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nCorps {n}\r\n",
        n % 60
    )
}

async fn append(session: &mut Session, mailbox: &str, count: usize) {
    for n in 1..=count {
        session
            .append(mailbox, None, None, mail(n, &format!("Message {n}")))
            .await
            .unwrap();
    }
}

async fn inbox(provider: &ImapProvider) -> RemoteFolder {
    provider
        .list_folders()
        .await
        .unwrap()
        .into_iter()
        .find(|f| f.role == Some(FolderRole::Inbox))
        .unwrap()
}

#[tokio::test]
async fn live_folders_and_incremental_sync() {
    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    admin.create("Projets/&AMk-t&AOk-").await.unwrap();
    append(&mut admin, "INBOX", 3).await;

    let provider = ImapProvider::new(server.clone(), PASSWORD.into());
    let folders = provider.list_folders().await.unwrap();
    let names: Vec<_> = folders
        .iter()
        .map(|f| (f.display_name.as_str(), f.role))
        .collect();
    assert_eq!(names[0], ("Inbox", Some(FolderRole::Inbox)));
    assert!(names.contains(&("Envoyés", Some(FolderRole::Sent))));
    assert!(names.contains(&("Corbeille", Some(FolderRole::Trash))));
    assert!(names.contains(&("Projets / Été", None)));

    let inbox = inbox(&provider).await;
    let first = provider
        .sync_folder(&inbox, &SyncCursor::default())
        .await
        .unwrap();
    assert_eq!(first.upserts.len(), 3);
    assert!(!first.has_more && !first.reset);
    assert!(first.upserts.iter().all(|m| m.is_unread));
    let third = first.upserts.iter().find(|m| m.remote_id == "3").unwrap();
    assert_eq!(third.subject, "Message 3");
    assert_eq!(third.text_plain.as_deref().map(str::trim), Some("Corps 3"));

    // Rien de neuf.
    let idle = provider.sync_folder(&inbox, &first.cursor).await.unwrap();
    assert!(idle.upserts.is_empty() && idle.flags.is_empty());

    // Lu sur un autre appareil, un nouveau message, un message supprimé.
    admin.select("INBOX").await.unwrap();
    let _: Vec<_> = admin
        .uid_store("1", "+FLAGS (\\Seen)")
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let _: Vec<_> = admin
        .uid_store("2", "+FLAGS (\\Deleted)")
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let _: Vec<_> = admin.expunge().await.unwrap().try_collect().await.unwrap();
    admin
        .append("INBOX", None, None, mail(4, "Message 4"))
        .await
        .unwrap();

    let next = provider.sync_folder(&inbox, &idle.cursor).await.unwrap();
    let subjects: Vec<_> = next.upserts.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, vec!["Message 4"]);
    assert_eq!(next.flags.len(), 1);
    assert_eq!(
        (next.flags[0].remote_id.as_str(), next.flags[0].is_unread),
        ("1", false)
    );
    assert_eq!(
        next.present.as_deref(),
        Some(&["1".to_owned(), "3".into(), "4".into()][..])
    );
}

#[tokio::test]
async fn live_big_mailbox_arrives_in_batches() {
    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    append(&mut admin, "INBOX", 230).await;

    let provider = ImapProvider::new(server, PASSWORD.into());
    let inbox = inbox(&provider).await;
    let first = provider
        .sync_folder(&inbox, &SyncCursor::default())
        .await
        .unwrap();
    assert_eq!(first.upserts.len(), 200);
    assert!(first.has_more);
    assert_eq!(first.present.as_ref().map(Vec::len), Some(230));

    // Arrivé pendant l'import : pris à la passe suivante, pas perdu. Idem pour un message du premier lot lu ailleurs.
    admin
        .append("INBOX", None, None, mail(999, "Arrivé pendant l'import"))
        .await
        .unwrap();
    admin.select("INBOX").await.unwrap();
    let _: Vec<_> = admin
        .uid_store("230", "+FLAGS (\\Seen)")
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();

    let second = provider.sync_folder(&inbox, &first.cursor).await.unwrap();
    assert_eq!(second.upserts.len(), 30);
    assert!(!second.has_more);
    assert_eq!(
        second.present, None,
        "l'inventaire du premier lot sert pour tout l'import"
    );

    let third = provider.sync_folder(&inbox, &second.cursor).await.unwrap();
    let subjects: Vec<_> = third.upserts.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, vec!["Arrivé pendant l'import"]);
    assert!(
        third.flags.iter().any(|f| f.remote_id == "230" && !f.is_unread),
        "le changement de flag pendant l'import n'est pas perdu : {:?}",
        third.flags
    );
    // Le premier lot a pris les 200 plus récents ; le second, le reste de l'historique.
    assert!(
        first
            .upserts
            .iter()
            .all(|m| m.remote_id.parse::<u32>().unwrap() > 30)
    );
    assert!(
        second
            .upserts
            .iter()
            .all(|m| m.remote_id.parse::<u32>().unwrap() <= 30)
    );
}

#[tokio::test]
async fn live_idle_announces_new_mail() {
    let Some(server) = server() else { return };
    let provider = ImapProvider::new(server.clone(), PASSWORD.into());
    let mut hints = provider.watch();
    // Le temps que la connexion IDLE s'installe.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    append(&mut admin, "INBOX", 1).await;
    let hint = tokio::time::timeout(Duration::from_secs(10), hints.next()).await;
    assert!(matches!(hint, Ok(Some(_))), "IDLE a signalé le nouveau message");
}

/// Moteur de synchro, fournisseur IMAP et cache SQLite ensemble.
#[tokio::test]
async fn live_account_sync_end_to_end() {
    use thoda_core::{AccountKind, NewAccount};
    use thoda_store::{ListMode, ListQuery, Store};

    struct Silent;
    impl thoda_sync::EventSink for Silent {
        fn mail_changed(&self, _: thoda_core::AccountId, _: Vec<thoda_core::ThreadId>) {}
        fn sync_status(&self, _: thoda_core::AccountId, _: bool, _: Option<String>) {}
    }

    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    // Un fil : la question dans la boîte de réception, ma réponse dans Envoyés.
    admin
        .append(
            "INBOX",
            None,
            None,
            "From: Julien <julien@exemple.fr>\r\nTo: moi@exemple.fr\r\nSubject: Devis\r\n\
             Message-ID: <q@exemple.fr>\r\nDate: Tue, 1 Dec 2026 10:00:00 +0100\r\n\r\nCombien ?\r\n",
        )
        .await
        .unwrap();
    admin
        .append(
            "Sent",
            Some("(\\Seen)"),
            None,
            "From: Moi <moi@exemple.fr>\r\nTo: julien@exemple.fr\r\nSubject: Re: Devis\r\n\
             Message-ID: <r@exemple.fr>\r\nIn-Reply-To: <q@exemple.fr>\r\nReferences: <q@exemple.fr>\r\n\
             Date: Tue, 1 Dec 2026 11:00:00 +0100\r\n\r\n1200 euros.\r\n",
        )
        .await
        .unwrap();

    let store = Store::open_in_memory().await.unwrap();
    let id = store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: "Test".into(),
            email: "moi@exemple.fr".into(),
            display_name: None,
            color: "#000".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    let account = store.account(id).await.unwrap();
    let provider = ImapProvider::new(server, PASSWORD.into());

    thoda_sync::sync_account(&store, &provider, &account, &Silent)
        .await
        .unwrap();
    let threads = store
        .list_rows(&ListQuery {
            mode: ListMode::Threads,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(threads.len(), 1, "question et réponse forment un fil");
    assert_eq!(threads[0].message_count, 2);
    assert_eq!(threads[0].folders, vec!["Inbox".to_owned(), "Envoyés".to_owned()]);
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);

    // Lu sur le téléphone : la passe suivante le reporte.
    admin.select("INBOX").await.unwrap();
    let _: Vec<_> = admin
        .uid_store("1", "+FLAGS (\\Seen)")
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    thoda_sync::sync_account(&store, &provider, &account, &Silent)
        .await
        .unwrap();
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
}

/// Un envoi est rangé une fois dans Envoyés, lu, même quand la copie y est déjà.
#[tokio::test]
async fn live_a_sent_message_is_kept_once_in_sent() {
    use crate::smtp::tests::{fake_smtp, outgoing};

    let Some(server) = server() else { return };
    let message = outgoing();
    for _ in 0..2 {
        let (smtp, _) = fake_smtp("235 ok\r\n").await;
        let provider = ImapProvider::new(server.clone(), PASSWORD.into()).with_smtp(Some(smtp));
        provider.send(&message).await.unwrap();
    }

    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    admin.select("Sent").await.unwrap();
    let all = admin.uid_search("ALL").await.unwrap();
    assert_eq!(all.len(), 1, "une seule copie");
    let seen = admin
        .uid_search("SEEN HEADER Message-ID \"<abc@exemple.fr>\"")
        .await
        .unwrap();
    assert_eq!(seen.len(), 1, "la copie est marquée lue");
    let with_bcc = admin.uid_search("HEADER Bcc \"cache@exemple.fr\"").await.unwrap();
    assert_eq!(with_bcc.len(), 1, "la copie garde la copie cachée");
}

/// Un message plus lourd que la limite n'est pas téléchargé : il remplirait la mémoire.
#[tokio::test]
async fn live_a_message_too_heavy_is_not_downloaded() {
    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    append(&mut admin, "INBOX", 1).await;
    let provider = ImapProvider::new(server.clone(), PASSWORD.into());
    let inbox = inbox(&provider).await;
    assert!(provider.fetch_raw(&inbox, "1", None).await.is_ok());

    let limited = ImapProvider::new(server, PASSWORD.into()).with_max_raw(64);
    let refused = limited.fetch_raw(&inbox, "1", None).await.unwrap_err();
    assert!(refused.to_string().contains("trop lourd"), "{refused}");
}

async fn count(admin: &mut Session, mailbox: &str) -> u32 {
    admin.select(mailbox).await.unwrap().exists
}

/// Archiver crée le dossier des archives s'il manque ; désarchiver et signaler comme spam déplacent aussi.
#[tokio::test]
async fn live_messages_move_between_inbox_archive_and_junk() {
    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    append(&mut admin, "INBOX", 2).await;
    let provider = ImapProvider::new(server.clone(), PASSWORD.into());
    let inbox = inbox(&provider).await;
    let has_archive = |folders: &[RemoteFolder]| folders.iter().any(|f| f.role == Some(FolderRole::Archive));
    assert!(!has_archive(&provider.list_folders().await.unwrap()));

    let archive = provider
        .move_to(&inbox, &["1".into()], FolderRole::Archive, None)
        .await
        .unwrap();
    assert_eq!(archive.role, Some(FolderRole::Archive));
    assert!(has_archive(&provider.list_folders().await.unwrap()));
    assert_eq!(count(&mut admin, "INBOX").await, 1);
    assert_eq!(count(&mut admin, &archive.remote_name).await, 1);

    let junk = provider
        .move_to(&inbox, &["2".into()], FolderRole::Junk, None)
        .await
        .unwrap();
    assert_eq!(junk.role, Some(FolderRole::Junk));
    assert_eq!(count(&mut admin, "INBOX").await, 0);
    assert_eq!(count(&mut admin, &junk.remote_name).await, 1);

    let back = provider
        .move_to(&archive, &["1".into()], FolderRole::Inbox, None)
        .await
        .unwrap();
    assert_eq!(back.role, Some(FolderRole::Inbox));
    assert_eq!(count(&mut admin, "INBOX").await, 1);
    assert_eq!(count(&mut admin, &archive.remote_name).await, 0);

    let trash = provider
        .move_to(&inbox, &["3".into()], FolderRole::Trash, None)
        .await
        .unwrap();
    assert_eq!(trash.role, Some(FolderRole::Trash));
    assert_eq!(count(&mut admin, "INBOX").await, 0);
    assert_eq!(count(&mut admin, &trash.remote_name).await, 1);
}

fn draft(id: &str, body: &str) -> String {
    format!(
        "From: moi@exemple.fr\r\nSubject: Brouillon\r\nMessage-ID: <{id}>\r\n\
         Date: Tue, 1 Dec 2026 10:00:00 +0100\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
}

/// Un brouillon enregistré remplace sa version précédente, et part du serveur une fois supprimé. Un autre brouillon dont l'identifiant contient le sien n'est pas touché.
#[tokio::test]
async fn live_a_draft_is_replaced_then_deleted() {
    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    admin
        .append("Drafts", None, None, draft("xd1@exemple.fr", "autre"))
        .await
        .unwrap();
    let provider = ImapProvider::new(server.clone(), PASSWORD.into());

    provider
        .save_draft_raw("d1@exemple.fr", draft("d1@exemple.fr", "v1").as_bytes())
        .await
        .unwrap();
    provider
        .save_draft_raw("d1@exemple.fr", draft("d1@exemple.fr", "v2").as_bytes())
        .await
        .unwrap();
    admin.select("Drafts").await.unwrap();
    // HEADER et BODY de Dovecot trouvent aussi des chaînes voisines : le contenu fait foi.
    assert_eq!(
        admin.uid_search("UNDELETED").await.unwrap().len(),
        2,
        "une version, plus l'autre brouillon"
    );
    assert!(
        admin
            .uid_search("UNDELETED BODY \"v1\"")
            .await
            .unwrap()
            .is_empty(),
        "l'ancienne version est partie"
    );
    let latest = admin.uid_search("UNDELETED BODY \"v2\"").await.unwrap();
    assert_eq!(latest.len(), 1, "la dernière version est là");
    assert!(
        admin.uid_search("DRAFT SEEN").await.unwrap().is_superset(&latest),
        "marquée brouillon et lue"
    );
    assert_eq!(
        admin.uid_search("ALL").await.unwrap().len(),
        2,
        "l'ancienne version est effacée, pas seulement marquée"
    );

    provider.delete_draft("d1@exemple.fr").await.unwrap();
    admin.select("Drafts").await.unwrap();
    assert_eq!(
        admin.uid_search("ALL").await.unwrap().len(),
        1,
        "seul l'autre reste"
    );
    provider.delete_draft("d1@exemple.fr").await.unwrap();
}

/// Un brouillon de l'appli fait l'aller-retour : rangé, synchronisé depuis Brouillons, relu tel qu'écrit, copie cachée comprise.
#[tokio::test]
async fn live_a_draft_comes_back_as_written() {
    use crate::smtp::tests::outgoing;

    let Some(server) = server() else { return };
    let provider = ImapProvider::new(server.clone(), PASSWORD.into());
    let message = outgoing();
    provider.save_draft(&message).await.unwrap();

    let drafts = provider
        .list_folders()
        .await
        .unwrap()
        .into_iter()
        .find(|f| f.role == Some(FolderRole::Drafts))
        .unwrap();
    let delta = provider
        .sync_folder(&drafts, &SyncCursor::default())
        .await
        .unwrap();
    assert_eq!(delta.upserts.len(), 1);
    let synced = &delta.upserts[0];
    assert_eq!(synced.message_id, "abc@exemple.fr");
    assert!(!synced.is_unread, "un brouillon est lu");

    let raw = provider
        .fetch_raw(&drafts, &synced.remote_id, None)
        .await
        .unwrap();
    let read = crate::parse::draft_of(&raw).unwrap();
    assert_eq!((read.to, read.bcc), (message.to, message.bcc));
    assert_eq!(read.text.trim_end(), message.text.trim_end());

    provider.delete_draft("abc@exemple.fr").await.unwrap();
    let after = provider
        .sync_folder(&drafts, &SyncCursor::default())
        .await
        .unwrap();
    assert!(after.upserts.is_empty(), "parti du serveur");
}

/// Sans UIDPLUS, un brouillon retiré reste marqué supprimé sur le serveur : la synchro des brouillons l'ignore, sans rien effacer.
#[tokio::test]
async fn live_a_draft_marked_deleted_is_not_synced() {
    let Some(server) = server() else { return };
    let mut admin = connect(&server, &PASSWORD.into()).await.unwrap();
    admin
        .append("Drafts", None, None, draft("garde@exemple.fr", "garde"))
        .await
        .unwrap();
    admin
        .append("Drafts", None, None, draft("parti@exemple.fr", "parti"))
        .await
        .unwrap();
    admin.select("Drafts").await.unwrap();
    let _: Vec<_> = admin
        .uid_store("2", "+FLAGS.SILENT (\\Deleted)")
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();

    let provider = ImapProvider::new(server.clone(), PASSWORD.into());
    let drafts = provider
        .list_folders()
        .await
        .unwrap()
        .into_iter()
        .find(|f| f.role == Some(FolderRole::Drafts))
        .unwrap();
    let delta = provider
        .sync_folder(&drafts, &SyncCursor::default())
        .await
        .unwrap();
    assert_eq!(delta.present, Some(vec!["1".to_owned()]));
    let ids: Vec<_> = delta.upserts.iter().map(|m| m.message_id.as_str()).collect();
    assert_eq!(ids, ["garde@exemple.fr"]);
    admin.select("Drafts").await.unwrap();
    assert_eq!(
        admin.uid_search("ALL").await.unwrap().len(),
        2,
        "rien n'est effacé"
    );
}
