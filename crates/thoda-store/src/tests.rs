use thoda_core::{
    Account, AccountKind, Address, FlagUpdate, FolderDelta, FolderId, FolderRole, IncomingMessage, MessageId,
    NewAccount, RemoteFolder, SyncCursor,
};

use crate::{ListFilter, ListMode, ListQuery, QuoteKind, Store, ThreadView};

const ME: &str = "moi@exemple.fr";

async fn setup() -> (Store, Account) {
    let store = Store::open_in_memory().await.unwrap();
    let id = store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: "Travail".into(),
            email: ME.into(),
            display_name: Some("Moi".into()),
            color: "#2563EB".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    let account = store.account(id).await.unwrap();
    (store, account)
}

async fn folder(store: &Store, account: &Account, name: &str, role: Option<FolderRole>) -> FolderId {
    store
        .upsert_folder(
            account.id,
            &RemoteFolder {
                remote_name: name.into(),
                display_name: name.into(),
                role,
            },
        )
        .await
        .unwrap()
        .0
}

fn msg(id: &str, subject: &str, refs: &[&str], date: i64) -> IncomingMessage {
    IncomingMessage {
        remote_id: id.into(),
        message_id: format!("<{id}>"),
        in_reply_to: refs.last().map(|r| format!("<{r}>")),
        references: refs.iter().map(|r| (*r).to_owned()).collect(),
        subject: subject.into(),
        from: Address::new("Julien", "julien@exemple.fr"),
        reply_to: vec![],
        to: vec![Address::new("Moi", ME)],
        cc: vec![],
        date,
        is_unread: false,
        has_attachments: false,
        text_plain: Some(format!("Corps de {id}")),
        html: None,
        attachments: vec![],
    }
}

fn all_threads() -> ListQuery {
    ListQuery {
        mode: ListMode::Threads,
        ..Default::default()
    }
}

#[tokio::test]
async fn threads_by_references() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("a", "Mise en prod", &[], 100),
                msg("b", "Re: Mise en prod", &["a"], 200),
            ],
        )
        .await
        .unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].message_count, 2);
    assert_eq!(rows[0].subject, "Mise en prod");
    assert_eq!(rows[0].date, 200);
}

#[tokio::test]
async fn merges_threads_when_parent_arrives_late() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    // c cite b et a ; b n'est pas encore là, a arrive après c sous un autre objet.
    store
        .ingest(&account, inbox, &[msg("c", "Re: Sujet", &["a", "b"], 300)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("x", "Autre chose", &[], 50)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("a", "Sujet modifié", &[], 100)])
        .await
        .unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 2, "c et a doivent partager un fil, x reste à part");
    assert_eq!(rows[0].message_count, 2);
}

/// Le drawer suit un fil fusionné dans un autre en demandant le fil actuel d'un de ses messages.
#[tokio::test]
async fn a_message_tells_its_thread_after_a_merge() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("p", "Premier", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("q", "Second", &[], 200)])
        .await
        .unwrap();
    let first = thread_of(&store, "Premier").await;
    let second = thread_of(&store, "Second").await;
    let q = store.thread(second).await.unwrap().messages[0].id;
    assert_eq!(store.message_thread(q).await.unwrap(), Some(second));

    // Un message qui cite les deux réunit les fils.
    store
        .ingest(&account, inbox, &[msg("r", "Re: Premier", &["p", "q"], 300)])
        .await
        .unwrap();
    let kept = store.message_thread(q).await.unwrap().unwrap();
    assert!(kept == first || kept == second);
    assert_eq!(store.thread(kept).await.unwrap().messages.len(), 3);
    assert_eq!(store.message_thread(9999).await.unwrap(), None);
}

#[tokio::test]
async fn subject_fallback_only_for_replies() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("f1", "Votre facture est disponible", &[], NOW),
                msg("f2", "Votre facture est disponible", &[], NOW + 100),
                msg("r1", "RE: Votre facture est disponible", &[], NOW + 200),
            ],
        )
        .await
        .unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    // f1 et f2 sont deux mails distincts ; la réponse sans References rejoint le plus récent.
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].message_count, 2);
}

#[tokio::test]
async fn one_message_in_two_folders_and_trash_hidden() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let sent = folder(&store, &account, "Envoyés", Some(FolderRole::Sent)).await;
    let trash = folder(&store, &account, "Corbeille", Some(FolderRole::Trash)).await;

    store
        .ingest(&account, inbox, &[msg("a", "Bonjour", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(&account, sent, &[msg("a", "Bonjour", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(&account, trash, &[msg("t", "Supprimé", &[], 500)])
        .await
        .unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1, "le message de la corbeille n'apparaît pas");
    assert_eq!(
        rows[0].message_count, 1,
        "un même message dans deux dossiers compte une fois"
    );
    assert_eq!(rows[0].folders, vec!["INBOX".to_owned(), "Envoyés".to_owned()]);

    // Le message quitte la boîte de réception : il reste visible via Envoyés.
    store.remove_locations(inbox, &["a".into()]).await.unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows[0].folders, vec!["Envoyés".to_owned()]);

    // Il quitte aussi Envoyés : le ramasse-miettes le supprime.
    store.remove_locations(sent, &["a".into()]).await.unwrap();
    store.gc_orphans(&account).await.unwrap();
    assert!(store.list_rows(&all_threads()).await.unwrap().is_empty());
}

#[tokio::test]
async fn unread_filter_keeps_open_thread() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut unread = msg("u", "Non lu", &[], 200);
    unread.is_unread = true;
    store
        .ingest(&account, inbox, &[msg("r", "Lu", &[], 100), unread])
        .await
        .unwrap();

    let all = store.list_rows(&all_threads()).await.unwrap();
    let read_thread = all.iter().find(|r| r.subject == "Lu").unwrap().thread_id;

    let q = ListQuery {
        filter: ListFilter::Unread,
        ..all_threads()
    };
    let rows = store.list_rows(&q).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].unread);

    let q = ListQuery {
        filter: ListFilter::Unread,
        keep_thread: Some(read_thread),
        ..all_threads()
    };
    assert_eq!(store.list_rows(&q).await.unwrap().len(), 2);
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);
    assert_eq!(
        store.unread_thread_count(Some(&[account.id + 1])).await.unwrap(),
        0
    );
}

#[tokio::test]
async fn lines_mode_marks_my_messages() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let sent = folder(&store, &account, "Envoyés", Some(FolderRole::Sent)).await;
    let mut mine = msg("b", "Re: Question", &["a"], 200);
    mine.from = Address::new("Moi", ME);
    store
        .ingest(&account, inbox, &[msg("a", "Question", &[], 100)])
        .await
        .unwrap();
    store.ingest(&account, sent, &[mine]).await.unwrap();

    let q = ListQuery {
        mode: ListMode::Lines,
        ..Default::default()
    };
    let rows = store.list_rows(&q).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].from_me);
    assert_eq!(rows[0].senders, vec!["moi".to_owned()]);
    assert_eq!(rows[0].folders, vec!["Envoyés".to_owned()]);
    assert_eq!(rows[0].thread_id, rows[1].thread_id);

    let threads = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(threads[0].senders, vec!["Julien".to_owned(), "moi".to_owned()]);
}

#[tokio::test]
async fn full_text_index_ignores_accents_and_case() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut m = msg("a", "Formation des équipes", &[], 100);
    m.text_plain = Some("Planning prévisionnel".into());
    store.ingest(&account, inbox, &[m]).await.unwrap();

    for term in ["equipes", "FORMATION", "previsionnel"] {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?1")
            .bind(term)
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(n, 1, "« {term} » devrait trouver le message");
    }
}

#[tokio::test]
async fn settings_roundtrip() {
    let (store, _) = setup().await;
    assert_eq!(store.setting::<u32>("drawer_width").await.unwrap(), None);
    store.set_setting("drawer_width", &640u32).await.unwrap();
    assert_eq!(store.setting::<u32>("drawer_width").await.unwrap(), Some(640));
}

#[tokio::test]
async fn deleting_demo_accounts_keeps_other_groups() {
    let (store, account) = setup().await;
    let mine = store.create_group("Mon groupe vide", Some(3)).await.unwrap();
    let demo_group = store.create_group("Démo", None).await.unwrap();
    let demo = store
        .create_account(&NewAccount {
            kind: AccountKind::Demo,
            label: "Démo".into(),
            email: "demo@exemple.fr".into(),
            display_name: None,
            color: "#000".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    store.set_account_group(demo, Some(demo_group)).await.unwrap();

    assert_eq!(
        store.delete_accounts_of_kind(AccountKind::Demo).await.unwrap(),
        vec![demo]
    );
    let groups: Vec<_> = store.groups().await.unwrap().into_iter().map(|g| g.id).collect();
    assert_eq!(groups, vec![mine]);
    assert_eq!(store.accounts().await.unwrap().len(), 1);
    assert_eq!(store.accounts().await.unwrap()[0].id, account.id);
}

/// Un lot long (gros import d'un compte) ne doit pas faire échouer en « database is locked » les écritures des autres comptes, même au-delà du délai d'attente de SQLite.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn writers_wait_for_a_long_write_transaction() {
    let path = std::env::temp_dir().join(format!("thoda-test-long-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let store = Store::open_with(&path, std::time::Duration::from_millis(50))
        .await
        .unwrap();
    let account = {
        let id = store
            .create_account(&NewAccount {
                kind: AccountKind::Imap,
                label: "A".into(),
                email: "a@exemple.fr".into(),
                display_name: None,
                color: "#000".into(),
                config_json: "{}".into(),
            })
            .await
            .unwrap();
        store.account(id).await.unwrap()
    };
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;

    let long = store.write_tx().await.unwrap();
    let writer = {
        let store = store.clone();
        let account = account.clone();
        tokio::spawn(async move {
            store.set_setting("cle", &1).await?;
            store
                .ingest(&account, inbox, &[msg("a", "Sujet", &[], 1)])
                .await
                .map(|_| ())
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    long.commit().await.unwrap();
    writer.await.unwrap().unwrap();

    store.close().await;
    let _ = std::fs::remove_file(&path);
}

/// Régression : plusieurs comptes qui synchronisent en même temps ne doivent pas échouer en « database is locked ».
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_ingests_on_a_file_database() {
    let path = std::env::temp_dir().join(format!("thoda-test-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let store = Store::open(&path).await.unwrap();

    let mut tasks = tokio::task::JoinSet::new();
    for n in 0..8 {
        let store = store.clone();
        tasks.spawn(async move {
            let id = store
                .create_account(&NewAccount {
                    kind: AccountKind::Imap,
                    label: format!("Compte {n}"),
                    email: format!("compte{n}@exemple.fr"),
                    display_name: None,
                    color: "#000".into(),
                    config_json: "{}".into(),
                })
                .await
                .unwrap();
            let account = store.account(id).await.unwrap();
            for f in 0..5 {
                let folder = folder(&store, &account, &format!("Dossier {f}"), None).await;
                let messages: Vec<_> = (0..10)
                    .map(|i| msg(&format!("{n}-{f}-{i}"), "Sujet", &[], i))
                    .collect();
                store.ingest(&account, folder, &messages).await.unwrap();
            }
            store.gc_orphans(&account).await.unwrap();
        });
    }
    while let Some(result) = tasks.join_next().await {
        result.unwrap();
    }
    let rows = store
        .list_rows(&ListQuery {
            limit: 1000,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(rows.len(), 400);

    store.close().await;
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

/// Date réaliste : près de 1970, la fenêtre du repli par objet devient négative et masque les bugs.
const NOW: i64 = 1_796_900_000;

#[tokio::test]
async fn subject_fallback_within_a_single_batch() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    // Le message et sa réponse sans References arrivent dans le même lot.
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("o1", "Devis cuisine", &[], NOW),
                msg("o2", "RE: Devis cuisine", &[], NOW + 3600),
            ],
        )
        .await
        .unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1, "la réponse rejoint le fil du lot en cours");
    assert_eq!(rows[0].message_count, 2);
}

#[tokio::test]
async fn subject_fallback_respects_the_window() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("w1", "Devis", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(
            &account,
            inbox,
            &[msg("w2", "Re: Devis", &[], NOW + 40 * 24 * 3600)],
        )
        .await
        .unwrap();
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap().len(),
        2,
        "trop ancien pour être rattaché"
    );
}

#[tokio::test]
async fn extra_spaces_are_not_a_reply_prefix() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("s1", "Votre facture", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("s2", "Votre  facture", &[], NOW + 60)])
        .await
        .unwrap();
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap().len(),
        2,
        "deux envois indépendants, sans préfixe ni parent, restent séparés"
    );
}

#[tokio::test]
async fn subject_fallback_window_applies_in_both_directions() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    // Import non chronologique : le message récent arrive avant une vieille réponse.
    store
        .ingest(&account, inbox, &[msg("n1", "Devis", &[], NOW + 120 * 24 * 3600)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("n2", "Re: Devis", &[], NOW)])
        .await
        .unwrap();
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap().len(),
        2,
        "quatre mois d'écart : pas de rattachement, quel que soit l'ordre d'arrivée"
    );

    // Dans la fenêtre, une réponse plus ancienne que le message connu est bien rattachée.
    store
        .ingest(
            &account,
            inbox,
            &[msg("n3", "Re: Devis", &[], NOW + 115 * 24 * 3600)],
        )
        .await
        .unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].message_count, 2);
}

#[tokio::test]
async fn body_received_later_completes_the_message() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut headers_only = msg("h1", "Compte rendu", &[], NOW);
    headers_only.text_plain = None;
    store.ingest(&account, inbox, &[headers_only]).await.unwrap();
    assert_eq!(store.list_rows(&all_threads()).await.unwrap()[0].snippet, "");

    let mut full = msg("h1", "Compte rendu", &[], NOW);
    full.text_plain = Some("Réunion déplacée à jeudi".into());
    store.ingest(&account, inbox, &[full]).await.unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].snippet, "Réunion déplacée à jeudi");
    let state: String = sqlx::query_scalar("SELECT fetch_state FROM messages")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(state, "full");
    let hits: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'deplacee'")
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(hits, 1, "le corps reçu tardivement est indexé");
    let indexed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(indexed, 1, "pas de doublon dans l'index");
}

#[tokio::test]
async fn folder_becoming_trash_hides_its_threads() {
    let (store, account) = setup().await;
    let archives = folder(&store, &account, "Archives", None).await;
    let mut unread = msg("t1", "Ancien sujet", &[], NOW);
    unread.is_unread = true;
    store.ingest(&account, archives, &[unread]).await.unwrap();
    assert_eq!(store.list_rows(&all_threads()).await.unwrap().len(), 1);
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);

    // Le serveur annonce désormais ce dossier comme corbeille (SPECIAL-USE \Trash).
    let _ = store
        .upsert_folder(
            account.id,
            &RemoteFolder {
                remote_name: "Archives".into(),
                display_name: "Archives".into(),
                role: Some(FolderRole::Trash),
            },
        )
        .await
        .unwrap();

    assert!(
        store.list_rows(&all_threads()).await.unwrap().is_empty(),
        "mode Fils"
    );
    assert!(
        store
            .list_rows(&ListQuery {
                mode: ListMode::Lines,
                ..Default::default()
            })
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
}

#[tokio::test]
async fn reassigned_location_refreshes_the_previous_thread() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut a = msg("a", "Planning", &[], NOW);
    a.remote_id = "1".into();
    let mut b = msg("b", "Re: Planning", &["a"], NOW + 60);
    b.remote_id = "2".into();
    b.is_unread = true;
    store.ingest(&account, inbox, &[a, b]).await.unwrap();

    // L'UID 2 désigne maintenant un autre message (UIDVALIDITY changée, par exemple).
    let mut c = msg("c", "Autre chose", &[], NOW + 120);
    c.remote_id = "2".into();
    store.ingest(&account, inbox, &[c]).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    let planning = rows.iter().find(|r| r.subject == "Planning").unwrap();
    assert_eq!(planning.message_count, 1, "b a quitté le fil");
    assert!(!planning.unread, "b était le seul non lu");
    assert_eq!(planning.snippet, "Corps de a");
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
}

#[tokio::test]
async fn removing_a_folder_keeps_messages_located_elsewhere() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let projets = folder(&store, &account, "Projets", None).await;
    store
        .ingest(&account, inbox, &[msg("both", "Partout", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, projets, &[msg("both", "Partout", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, projets, &[msg("only", "Seulement là", &[], NOW + 60)])
        .await
        .unwrap();

    let touched = store
        .remove_missing_folders(account.id, &["INBOX".into()])
        .await
        .unwrap();
    assert_eq!(touched.len(), 2);
    store.gc_orphans(&account).await.unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].subject, "Partout");
    assert_eq!(rows[0].folders, vec!["INBOX".to_owned()]);
}

#[tokio::test]
async fn replies_sharing_a_missing_parent_share_a_thread() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    // Le message d'origine « root » n'est pas dans le cache (supprimé, autre compte…).
    store
        .ingest(&account, inbox, &[msg("r1", "Re: Budget 2027", &["root"], NOW)])
        .await
        .unwrap();
    // Objet différent et deux mois plus tard : seul l'ancêtre commun les relie.
    store
        .ingest(
            &account,
            inbox,
            &[msg(
                "r2",
                "Re: Budget (version finale)",
                &["root"],
                NOW + 60 * 24 * 3600,
            )],
        )
        .await
        .unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].message_count, 2);
}

/// Un delta qui échoue en cours de route ne laisse rien : la tentative suivante signale encore les fils des suppressions.
#[tokio::test]
async fn failed_delta_is_rolled_back_whole() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let thread = store
        .ingest(&account, inbox, &[msg("a", "Bonjour", &[], NOW)])
        .await
        .unwrap();

    let delta = FolderDelta {
        upserts: vec![msg("b", "Autre", &[], NOW)],
        removed: vec!["a".into()],
        cursor: SyncCursor {
            token: Some("après".into()),
            ..Default::default()
        },
        ..Default::default()
    };

    sqlx::query(
        "CREATE TRIGGER refuse_cursor BEFORE UPDATE OF sync_token ON folders
         BEGIN SELECT RAISE(ABORT, 'curseur refusé'); END",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    assert!(store.apply_delta(&account, inbox, &delta).await.is_err());

    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1, "ni l'ajout ni la suppression ne sont restés");
    assert_eq!(rows[0].subject, "Bonjour");
    assert_eq!(store.folder_cursor(inbox).await.unwrap().token, None);

    sqlx::query("DROP TRIGGER refuse_cursor")
        .execute(&store.pool)
        .await
        .unwrap();
    let touched = store.apply_delta(&account, inbox, &delta).await.unwrap();
    assert!(
        thread.is_subset(&touched),
        "la nouvelle tentative signale le fil dont le message est parti"
    );
    assert_eq!(
        store.folder_cursor(inbox).await.unwrap().token.as_deref(),
        Some("après")
    );
}

#[tokio::test]
async fn delta_listing_prunes_what_the_server_no_longer_has() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let gone = store
        .ingest(&account, inbox, &[msg("1", "Parti", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("2", "Resté", &[], NOW + 60)])
        .await
        .unwrap();

    let delta = FolderDelta {
        present: Some(vec!["2".into()]),
        ..Default::default()
    };
    let touched = store.apply_delta(&account, inbox, &delta).await.unwrap();
    assert!(gone.is_subset(&touched), "le fil du message parti est signalé");

    store.gc_orphans(&account).await.unwrap();
    let rows = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].subject, "Resté");
}

/// UIDVALIDITY changée : un UID réutilisé ne désigne plus l'ancien message.
#[tokio::test]
async fn delta_reset_forgets_old_identifiers() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut ancien = msg("ancien", "Ancien", &[], NOW);
    ancien.remote_id = "1".into();
    let mut autre = msg("autre", "Autre ancien", &[], NOW + 30);
    autre.remote_id = "2".into();
    // Les UID 1 et 2 désignaient « ancien » et « autre »…
    store.ingest(&account, inbox, &[ancien, autre]).await.unwrap();

    // … l'UID 1 désigne maintenant « nouveau », et l'UID 2 ne doit pas garder « autre ».
    let mut nouveau = msg("nouveau", "Nouveau", &[], NOW + 60);
    nouveau.remote_id = "1".into();
    let delta = FolderDelta {
        reset: true,
        upserts: vec![nouveau],
        ..Default::default()
    };
    store.apply_delta(&account, inbox, &delta).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    let subjects: Vec<_> = rows.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, vec!["Nouveau"]);
}

#[tokio::test]
async fn delta_flags_update_known_messages() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut unread = msg("1", "À lire", &[], NOW);
    unread.is_unread = true;
    let thread = store.ingest(&account, inbox, &[unread]).await.unwrap();
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);

    let delta = FolderDelta {
        flags: vec![
            FlagUpdate {
                remote_id: "1".into(),
                is_unread: false,
            },
            FlagUpdate {
                remote_id: "inconnu".into(),
                is_unread: true,
            },
        ],
        ..Default::default()
    };
    let touched = store.apply_delta(&account, inbox, &delta).await.unwrap();
    assert_eq!(touched, thread);
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
    assert!(!store.list_rows(&all_threads()).await.unwrap()[0].unread);
}

#[tokio::test]
async fn deleting_one_account_removes_its_mail_only() {
    let (store, kept) = setup().await;
    let kept_inbox = folder(&store, &kept, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&kept, kept_inbox, &[msg("k", "Gardé", &[], NOW)])
        .await
        .unwrap();

    let other_id = store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: "Perso".into(),
            email: "perso@exemple.fr".into(),
            display_name: None,
            color: "#000".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    let other = store.account(other_id).await.unwrap();
    let other_inbox = folder(&store, &other, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&other, other_inbox, &[msg("p", "Supprimé", &[], NOW)])
        .await
        .unwrap();

    store.delete_account(other_id).await.unwrap();

    let subjects: Vec<_> = store
        .list_rows(&all_threads())
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.subject)
        .collect();
    assert_eq!(subjects, vec!["Gardé"]);
    let indexed: i64 = sqlx::query_scalar("SELECT count(*) FROM messages_fts")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(indexed, 1, "l'index de recherche ne garde que le compte restant");
    assert!(store.account(other_id).await.is_err());
}

/// Gmail : un message archivé n'existe plus que dans « Tous les messages », qui double aussi tous les autres dossiers.
#[tokio::test]
async fn all_mail_keeps_archived_messages_without_duplicating_badges() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let all = folder(&store, &account, "Tous les messages", Some(FolderRole::All)).await;
    let trash = folder(&store, &account, "Corbeille", Some(FolderRole::Trash)).await;
    store
        .ingest(&account, inbox, &[msg("recu", "Reçu", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, all, &[msg("recu", "Reçu", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, all, &[msg("archive", "Archivé", &[], NOW - 60)])
        .await
        .unwrap();
    store
        .ingest(&account, all, &[msg("jete", "Jeté", &[], NOW - 120)])
        .await
        .unwrap();
    store
        .ingest(&account, trash, &[msg("jete", "Jeté", &[], NOW - 120)])
        .await
        .unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    let summary: Vec<_> = rows
        .iter()
        .map(|r| (r.subject.as_str(), r.folders.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("Reçu", vec!["INBOX".to_owned()]),
            ("Archivé", vec!["Tous les messages".to_owned()])
        ]
    );
}

/// Après un changement d'UIDVALIDITY, un UID réattribué à un message sans Message-ID ne doit pas retrouver l'ancien.
#[tokio::test]
async fn delta_reset_forgets_synthetic_identifiers() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut old = msg("x", "Ancien sans identifiant", &[], NOW);
    old.message_id = String::new();
    old.remote_id = "1".into();
    store.ingest(&account, inbox, &[old]).await.unwrap();

    let mut new = msg("y", "Nouveau sans identifiant", &[], NOW + 60);
    new.message_id = String::new();
    new.remote_id = "1".into();
    let delta = FolderDelta {
        reset: true,
        upserts: vec![new],
        ..Default::default()
    };
    store.apply_delta(&account, inbox, &delta).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let subjects: Vec<_> = store
        .list_rows(&all_threads())
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.subject)
        .collect();
    assert_eq!(subjects, vec!["Nouveau sans identifiant"]);
}

/// « Envoyés » : les fils où j'ai écrit, et en mode Lignes mes seuls messages.
#[tokio::test]
async fn sent_filter_shows_what_i_wrote() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let sent = folder(&store, &account, "Envoyés", Some(FolderRole::Sent)).await;
    let mut reply = msg("r", "Re: Question", &["q"], NOW + 60);
    reply.from = Address::new("Moi", ME);
    store
        .ingest(
            &account,
            inbox,
            &[msg("q", "Question", &[], NOW), msg("x", "Autre", &[], NOW + 120)],
        )
        .await
        .unwrap();
    store.ingest(&account, sent, &[reply]).await.unwrap();

    let threads = store
        .list_rows(&ListQuery {
            filter: ListFilter::Sent,
            ..all_threads()
        })
        .await
        .unwrap();
    let subjects: Vec<_> = threads.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, vec!["Question"]);

    let lines = store
        .list_rows(&ListQuery {
            filter: ListFilter::Sent,
            mode: ListMode::Lines,
            ..Default::default()
        })
        .await
        .unwrap();
    let subjects: Vec<_> = lines.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, vec!["Re: Question"]);
}

#[tokio::test]
async fn unread_counts_per_account() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut a = msg("a", "Un", &[], NOW);
    a.is_unread = true;
    let mut b = msg("b", "Deux", &[], NOW + 60);
    b.is_unread = true;
    store
        .ingest(&account, inbox, &[a, b, msg("c", "Lu", &[], NOW + 120)])
        .await
        .unwrap();

    let counts = store.unread_by_account().await.unwrap();
    assert_eq!(counts.get(&account.id), Some(&2));
    assert_eq!(counts.len(), 1, "un compte sans non lu n'apparaît pas");
}

const NEWSLETTER: &str = "<html><head><style>body { margin:0; } #outlook a { padding:0; }</style></head><body><style>@media only screen { td { width:100% } }</style><p>Nouvelles&nbsp;conditions&#8217;été</p><script>track()</script></body></html>";

/// Aperçu d'un message HTML : ni CSS, ni script, ni adresse d'image, entités décodées.
#[tokio::test]
async fn previews_skip_markup_and_links() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut html = msg("html", "Lettre", &[], 1);
    html.text_plain = None;
    html.html = Some(NEWSLETTER.into());
    let mut links = msg("liens", "Formation", &[], 2);
    links.text_plain = Some("[https://assets.exemple.fr/image.png]\nFormation <https://exemple.fr/inscription> Data Science https://exemple.fr/x".into());
    store.ingest(&account, inbox, &[html, links]).await.unwrap();

    let rows = store.list_rows(&all_threads()).await.unwrap();
    let snippet = |subject: &str| {
        rows.iter()
            .find(|r| r.subject == subject)
            .unwrap()
            .snippet
            .clone()
    };
    assert_eq!(snippet("Lettre"), "Nouvelles conditions’été");
    assert_eq!(snippet("Formation"), "Formation Data Science");
}

/// Les aperçus déjà en cache sont recalculés une fois avec la nouvelle conversion.
#[tokio::test]
async fn refreshes_previews_cached_before_the_fix() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut html = msg("html", "Lettre", &[], 1);
    html.text_plain = None;
    html.html = Some(NEWSLETTER.into());
    store.ingest(&account, inbox, &[html]).await.unwrap();
    sqlx::query("UPDATE messages SET snippet = 'body { margin:0; }'")
        .execute(&store.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE threads SET snippet = 'body { margin:0; }'")
        .execute(&store.pool)
        .await
        .unwrap();

    assert!(store.refresh_previews().await.unwrap());
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap()[0].snippet,
        "Nouvelles conditions’été"
    );
    let indexed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'margin'")
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(indexed, 0, "le CSS n'est plus indexé");
    assert!(!store.refresh_previews().await.unwrap(), "une seule fois");
}

/// Le rattachement d'un message aux fils passe par l'index des références, pas par tous les messages du compte.
#[tokio::test]
async fn sibling_lookup_uses_the_references_index() {
    let (store, _) = setup().await;
    let plan: Vec<String> = sqlx::query(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN {}",
        crate::ingest::SIBLINGS
    )))
    .bind(1)
    .bind("[\"a@b\"]")
    .fetch_all(&store.pool)
    .await
    .unwrap()
    .iter()
    .map(|r| sqlx::Row::get::<String, _>(r, "detail"))
    .collect();
    assert!(
        plan.iter().any(|step| step.contains("message_refs_ref")),
        "{plan:?}"
    );
}

async fn thread_of(store: &Store, subject: &str) -> thoda_core::ThreadId {
    store
        .list_rows(&all_threads())
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.subject == subject)
        .unwrap()
        .thread_id
}

/// La conversation s'affiche du plus ancien au plus récent, mes messages repérés, avec leurs dossiers.
#[tokio::test]
async fn thread_lists_its_messages_oldest_first() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let sent = folder(&store, &account, "Envoyés", Some(FolderRole::Sent)).await;
    let mut reply = msg("r1", "Re: Planning", &["p1"], NOW);
    reply.from = Address::new("Moi", ME);
    store.ingest(&account, sent, &[reply]).await.unwrap();
    store
        .ingest(&account, inbox, &[msg("p1", "Planning", &[], NOW - 3600)])
        .await
        .unwrap();

    let thread = store.thread(thread_of(&store, "Planning").await).await.unwrap();
    assert_eq!(thread.account_id, account.id);
    let summary: Vec<_> = thread
        .messages
        .iter()
        .map(|m| (m.from.email.as_str(), m.from_me, m.folders.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("julien@exemple.fr", false, vec!["INBOX".to_owned()]),
            (ME, true, vec!["Envoyés".to_owned()]),
        ]
    );
    assert_eq!(thread.messages[0].to[0].email, ME);
    assert_eq!(thread.messages[0].snippet, "Corps de p1");
}

fn pending_summary(pending: Vec<crate::PendingFlags>) -> Vec<(String, bool, Vec<String>)> {
    let mut summary: Vec<_> = pending
        .into_iter()
        .map(|p| {
            let mut ids = p.remote_ids;
            ids.sort();
            (p.folder.remote_name, p.seen, ids)
        })
        .collect();
    summary.sort();
    summary
}

/// Ouvrir un fil le marque lu, et laisse au serveur des marquages en attente, emplacement par emplacement.
#[tokio::test]
async fn marking_a_thread_read_queues_the_server_flags() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archives", Some(FolderRole::Archive)).await;
    let mut first = msg("p1", "Planning", &[], NOW - 3600);
    first.is_unread = true;
    let mut second = msg("p2", "Re: Planning", &["p1"], NOW);
    second.is_unread = true;
    store
        .ingest(&account, inbox, &[first.clone(), second])
        .await
        .unwrap();
    first.remote_id = "77".into();
    store.ingest(&account, archive, &[first]).await.unwrap();
    let thread = thread_of(&store, "Planning").await;

    assert!(store.mark_thread_read(thread).await.unwrap());
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);
    assert!(
        store
            .thread(thread)
            .await
            .unwrap()
            .messages
            .iter()
            .all(|m| !m.unread)
    );
    assert!(
        !store.mark_thread_read(thread).await.unwrap(),
        "rien de plus à marquer"
    );

    let pending = store.pending_flags(account.id).await.unwrap();
    let messages: Vec<_> = pending.iter().flat_map(|p| p.messages.clone()).collect();
    assert_eq!(
        pending_summary(pending),
        vec![
            ("Archives".to_owned(), true, vec!["77".to_owned()]),
            ("INBOX".to_owned(), true, vec!["p1".to_owned(), "p2".to_owned()]),
        ]
    );
    store.clear_pending_flags(&messages, true).await.unwrap();
    assert!(store.pending_flags(account.id).await.unwrap().is_empty());
}

/// Tant que le serveur n'a pas reçu le marquage, la synchro ne remet pas le message en non lu.
#[tokio::test]
async fn sync_does_not_undo_a_flag_still_pending() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut unread = msg("p1", "Planning", &[], NOW);
    unread.is_unread = true;
    store.ingest(&account, inbox, &[unread.clone()]).await.unwrap();
    let thread = thread_of(&store, "Planning").await;
    store.mark_thread_read(thread).await.unwrap();

    // Le serveur, pas encore au courant, dit toujours « non lu ».
    let stale = FolderDelta {
        flags: vec![FlagUpdate {
            remote_id: "p1".into(),
            is_unread: true,
        }],
        ..Default::default()
    };
    store.apply_delta(&account, inbox, &stale).await.unwrap();
    store.ingest(&account, inbox, &[unread]).await.unwrap();
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 0);

    // Une fois le marquage reçu par le serveur, ce qu'il dit fait foi.
    let messages: Vec<_> = store
        .pending_flags(account.id)
        .await
        .unwrap()
        .into_iter()
        .flat_map(|p| p.messages)
        .collect();
    store.clear_pending_flags(&messages, true).await.unwrap();
    store.apply_delta(&account, inbox, &stale).await.unwrap();
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);
}

/// Un message synchronisé sans son corps (gros message) le reçoit à l'ouverture : aperçu et recherche suivent.
#[tokio::test]
async fn a_body_fetched_on_open_completes_the_message() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut big = msg("g1", "Rapport annuel", &[], NOW);
    big.text_plain = None;
    big.remote_id = "42".into();
    store.ingest(&account, inbox, &[big]).await.unwrap();
    let thread = thread_of(&store, "Rapport annuel").await;
    let id = store.thread(thread).await.unwrap().messages[0].id;

    assert!(!store.message_body(id).await.unwrap().fetched);
    let source = store.message_location(id).await.unwrap().unwrap();
    assert_eq!(
        (source.folder.remote_name.as_str(), source.remote_id.as_str()),
        ("INBOX", "42")
    );

    store
        .save_fetched_body(id, &source, None, Some("<p>Chiffres <b>clés</b></p>".into()), &[])
        .await
        .unwrap();
    let body = store.message_body(id).await.unwrap();
    assert!(body.fetched);
    assert_eq!(body.html.as_deref(), Some("<p>Chiffres <b>clés</b></p>"));
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap()[0].snippet,
        "Chiffres clés"
    );
    let indexed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'chiffres'")
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(indexed, 1);
}

/// Un corps téléchargé pour un message supprimé entre-temps (compte retiré) ne va pas au message qui a repris son identifiant.
#[tokio::test]
async fn a_downloaded_body_is_not_saved_on_a_message_that_reused_the_id() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut big = msg("g1", "Rapport annuel", &[], NOW);
    big.text_plain = None;
    big.remote_id = "42".into();
    store.ingest(&account, inbox, &[big]).await.unwrap();
    let id = store
        .thread(thread_of(&store, "Rapport annuel").await)
        .await
        .unwrap()
        .messages[0]
        .id;
    let source = store.message_location(id).await.unwrap().unwrap();

    // Pendant le téléchargement, le compte est retiré puis un autre arrive, avec un message au même emplacement.
    store.delete_account(account.id).await.unwrap();
    let other = store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: "Perso".into(),
            email: "autre@exemple.fr".into(),
            display_name: None,
            color: "#16A34A".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    let other = store.account(other).await.unwrap();
    let inbox = folder(&store, &other, "INBOX", Some(FolderRole::Inbox)).await;
    let mut newcomer = msg("n1", "Nouveau", &[], NOW);
    newcomer.remote_id = "42".into();
    store.ingest(&other, inbox, &[newcomer]).await.unwrap();
    let reused = store
        .thread(thread_of(&store, "Nouveau").await)
        .await
        .unwrap()
        .messages[0]
        .id;
    assert_eq!(reused, id, "l'identifiant est bien repris");

    assert!(
        store
            .save_fetched_body(id, &source, None, Some("<p>Ancien</p>".into()), &[])
            .await
            .is_err()
    );
    let body = store.message_body(reused).await.unwrap();
    assert_eq!(body.text_plain.as_deref(), Some("Corps de n1"));
    assert_eq!(body.html, None);
}

/// Les corps rangés avant l'intégration des images `cid:` redeviennent à télécharger, en gardant leur contenu en attendant.
#[tokio::test]
async fn bodies_with_embedded_image_references_are_fetched_again() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut logo = msg("c1", "Avec logo", &[], NOW);
    logo.html = Some(r#"<p>Bonjour</p><img src="cid:logo@exemple">"#.into());
    let plain = msg("c2", "Sans image", &[], NOW);
    store.ingest(&account, inbox, &[logo, plain]).await.unwrap();
    let logo = store
        .thread(thread_of(&store, "Avec logo").await)
        .await
        .unwrap()
        .messages[0]
        .id;
    let plain = store
        .thread(thread_of(&store, "Sans image").await)
        .await
        .unwrap()
        .messages[0]
        .id;

    sqlx::raw_sql(include_str!("../migrations/0004_refetch_embedded_images.sql"))
        .execute(&store.pool)
        .await
        .unwrap();
    let body = store.message_body(logo).await.unwrap();
    assert!(!body.fetched);
    assert!(body.html.unwrap().contains("Bonjour"));
    assert!(store.message_body(plain).await.unwrap().fetched);
}

#[tokio::test]
async fn view_mode_is_set_per_account() {
    let (store, account) = setup().await;
    store
        .set_view_mode(account.id, thoda_core::ViewMode::Text)
        .await
        .unwrap();
    assert_eq!(
        store.account(account.id).await.unwrap().view_mode,
        thoda_core::ViewMode::Text
    );
}

fn matches(store: &Store, word: &str) -> impl std::future::Future<Output = i64> {
    let query = format!("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH '{word}'");
    let pool = store.pool.clone();
    async move {
        sqlx::query_scalar(sqlx::AssertSqlSafe(query))
            .fetch_one(&pool)
            .await
            .unwrap()
    }
}

async fn message_of(store: &Store, subject: &str) -> MessageId {
    let thread = thread_of(store, subject).await;
    store
        .thread(thread)
        .await
        .unwrap()
        .messages
        .into_iter()
        .last()
        .unwrap()
        .id
}

/// La recherche et les aperçus ignorent les citations et les signatures.
#[tokio::test]
async fn quotes_stay_out_of_search_and_previews() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut reply = msg("r", "Re: Bascule", &[], NOW);
    reply.text_plain = Some(
        "Parfait, je bloque le créneau.\n\n-- \nJulien Zigomar\n\nLe mer. 10 déc., Thomas a écrit :\n> Phrase citée avec zorglub.\n".into(),
    );
    store.ingest(&account, inbox, &[reply]).await.unwrap();

    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap()[0].snippet,
        "Parfait, je bloque le créneau."
    );
    assert_eq!(
        matches(&store, "zorglub").await,
        0,
        "citation hors de la recherche"
    );
    assert_eq!(
        matches(&store, "zigomar").await,
        0,
        "signature hors de la recherche"
    );
    assert_eq!(matches(&store, "créneau").await, 1);

    let body = store
        .message_body(message_of(&store, "Re: Bascule").await)
        .await
        .unwrap();
    assert_eq!(
        body.useful_text.as_deref(),
        Some("Parfait, je bloque le créneau.")
    );
    assert_eq!(body.signature_text.as_deref(), Some("Julien Zigomar"));
    let quote = body.quote.unwrap();
    assert_eq!(quote.kind, QuoteKind::Reply);
    assert!(quote.text.contains("zorglub"));
}

/// Une citation reconnue dans les messages précédents du fil est marquée comme telle, même quand ils arrivent après elle (synchro de l'historique).
#[tokio::test]
async fn quotes_already_in_the_thread_are_recognized_in_any_order() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut question = msg("q", "Bascule", &[], NOW);
    question.text_plain = Some("Salut Thomas, on peut caler la bascule jeudi ?".into());
    let mut answer = msg("a", "Re: Bascule", &["q"], NOW + 60);
    answer.text_plain = Some(
        "Jeudi 14h ça me va.\n\nLe mer. 10 déc., Julien a écrit :\n> Salut Thomas, on peut caler\n> la bascule jeudi ?\n".into(),
    );
    store.ingest(&account, inbox, &[answer]).await.unwrap();
    let id = message_of(&store, "Re: Bascule").await;
    assert_eq!(store.message_body(id).await.unwrap().quote.unwrap().in_thread, 0);

    let summary = |thread: ThreadView| thread.messages.into_iter().find(|m| m.id == id).unwrap();
    let thread = thread_of(&store, "Re: Bascule").await;
    assert_eq!(
        summary(store.thread(thread).await.unwrap()).quote_in_thread,
        Some(0)
    );

    store.ingest(&account, inbox, &[question]).await.unwrap();
    assert_eq!(store.message_body(id).await.unwrap().quote.unwrap().in_thread, 1);
    // Le fil relu par le drawer porte le nouveau compte.
    let thread = store.message_thread(id).await.unwrap().unwrap();
    assert_eq!(
        summary(store.thread(thread).await.unwrap()).quote_in_thread,
        Some(1)
    );
}

/// Une citation sans marqueur est retrouvée par comparaison avec le message auquel elle répond.
#[tokio::test]
async fn unmarked_quotes_are_found_through_the_thread() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut question = msg("q", "Formation", &[], NOW);
    question.text_plain =
        Some("Bonjour, pouvez-vous me confirmer la date de la formation des équipes ?".into());
    let mut answer = msg("a", "Re: Formation", &["q"], NOW + 60);
    answer.text_plain = Some(
        "C'est confirmé pour le 14.\n\nBonjour, pouvez-vous me confirmer la date de la formation des équipes ?".into(),
    );
    store.ingest(&account, inbox, &[question, answer]).await.unwrap();

    let body = store
        .message_body(message_of(&store, "Formation").await)
        .await
        .unwrap();
    assert_eq!(body.useful_text.as_deref(), Some("C'est confirmé pour le 14."));
    assert_eq!(body.quote.unwrap().in_thread, 1);
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap()[0].snippet,
        "C'est confirmé pour le 14."
    );
}

/// Une citation n'est « déjà dans le fil » que si le message qu'elle reprend y est encore affiché (pas en Corbeille ni en Spam).
#[tokio::test]
async fn quotes_are_compared_with_visible_messages_only() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let trash = folder(&store, &account, "Corbeille", Some(FolderRole::Trash)).await;
    let mut question = msg("q", "Bascule", &[], NOW);
    question.text_plain = Some("Salut Thomas, on peut caler la bascule jeudi ?".into());
    let mut answer = msg("a", "Re: Bascule", &["q"], NOW + 60);
    answer.text_plain = Some(
        "Jeudi 14h ça me va.\n\nLe mer. 10 déc., Julien a écrit :\n> Salut Thomas, on peut caler la bascule jeudi ?\n".into(),
    );
    store.ingest(&account, trash, &[question]).await.unwrap();
    store.ingest(&account, inbox, &[answer]).await.unwrap();
    let id = message_of(&store, "Re: Bascule").await;
    assert_eq!(store.message_body(id).await.unwrap().quote.unwrap().in_thread, 0);
}

#[tokio::test]
async fn what_a_reply_needs_to_know() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut asked = msg("b", "Re: Mise en prod", &["a"], 200);
    asked.reply_to = vec![Address::new("Liste", "liste@exemple.fr")];
    asked.cc = vec![Address::new("Marie", "marie@exemple.fr")];
    asked.text_plain = Some("On livre jeudi ?\n\n> Le planning\n".into());
    store
        .ingest(&account, inbox, &[msg("a", "Mise en prod", &[], 100), asked])
        .await
        .unwrap();
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    let id = store.thread(thread).await.unwrap().messages[1].id;

    let target = store.reply_target(id).await.unwrap();
    assert_eq!(target.account_id, account.id);
    assert_eq!(target.thread_id, thread);
    assert_eq!(target.message_id, "b");
    assert_eq!(target.references, vec!["a"]);
    assert_eq!(target.subject, "Re: Mise en prod");
    assert_eq!(target.from.email, "julien@exemple.fr");
    assert_eq!(
        target.reply_to,
        Some(vec![Address::new("Liste", "liste@exemple.fr")])
    );
    assert_eq!(target.cc, vec![Address::new("Marie", "marie@exemple.fr")]);
    assert!(!target.from_me);
    assert_eq!(
        target.text.as_deref(),
        Some("On livre jeudi ?"),
        "sans la citation"
    );
}

#[tokio::test]
async fn a_reply_to_noted_later_fills_an_old_message() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Mise en prod", &[], 100)])
        .await
        .unwrap();
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    let id = store.thread(thread).await.unwrap().messages[0].id;
    sqlx::query("UPDATE messages SET reply_to_json = NULL")
        .execute(&store.pool)
        .await
        .unwrap();
    assert_eq!(
        store.reply_target(id).await.unwrap().reply_to,
        None,
        "pas encore relevé"
    );

    let mut again = msg("a", "Mise en prod", &[], 100);
    again.reply_to = vec![Address::new("", "liste@exemple.fr")];
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    store.ingest(&account, archive, &[again]).await.unwrap();
    assert_eq!(
        store.reply_target(id).await.unwrap().reply_to,
        Some(vec![Address::new("", "liste@exemple.fr")]),
        "relevé au passage suivant"
    );

    store.set_reply_to(id, &[]).await.unwrap();
    assert_eq!(store.reply_target(id).await.unwrap().reply_to, Some(vec![]));
}

#[tokio::test]
async fn each_account_keeps_its_signature() {
    let (store, account) = setup().await;
    assert_eq!(store.signature(account.id).await.unwrap(), None);
    store.set_signature(account.id, "<p>Thomas</p>").await.unwrap();
    assert_eq!(
        store.signature(account.id).await.unwrap().as_deref(),
        Some("<p>Thomas</p>")
    );
    store.set_signature(account.id, "  ").await.unwrap();
    assert_eq!(
        store.signature(account.id).await.unwrap(),
        None,
        "une signature vide est retirée"
    );
}

fn attachment(index: u32, filename: &str, inline: bool) -> thoda_core::Attachment {
    thoda_core::Attachment {
        index,
        filename: filename.into(),
        mime: "application/pdf".into(),
        size: 1200,
        content_id: None,
        inline,
    }
}

#[tokio::test]
async fn attachments_are_listed_without_the_images_of_the_body() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut m = msg("a", "Devis", &[], 100);
    m.has_attachments = true;
    m.attachments = vec![attachment(0, "logo.png", true), attachment(1, "devis.pdf", false)];
    store.ingest(&account, inbox, &[m]).await.unwrap();
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    let id = store.thread(thread).await.unwrap().messages[0].id;

    let listed = store.attachments(id).await.unwrap();
    assert_eq!(listed, vec![attachment(1, "devis.pdf", false)]);
}

#[tokio::test]
async fn a_downloaded_body_brings_its_attachments() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut big = msg("a", "Rapport", &[], 100);
    big.text_plain = None;
    big.has_attachments = true;
    store.ingest(&account, inbox, &[big]).await.unwrap();
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    let id = store.thread(thread).await.unwrap().messages[0].id;
    assert!(
        store.attachments(id).await.unwrap().is_empty(),
        "inconnues tant que le corps n'est pas là"
    );

    let source = store.message_location(id).await.unwrap().unwrap();
    store
        .save_fetched_body(
            id,
            &source,
            Some("Ci-joint".into()),
            None,
            &[attachment(0, "rapport.pdf", false)],
        )
        .await
        .unwrap();
    assert_eq!(store.attachments(id).await.unwrap()[0].filename, "rapport.pdf");
    assert!(store.thread(thread).await.unwrap().messages[0].has_attachments);

    // Seules des images du corps : pas de trombone.
    store
        .save_fetched_body(
            id,
            &source,
            Some("Ci-joint".into()),
            None,
            &[attachment(0, "logo.png", true)],
        )
        .await
        .unwrap();
    assert!(store.attachments(id).await.unwrap().is_empty());
    assert!(!store.thread(thread).await.unwrap().messages[0].has_attachments);
}

#[tokio::test]
async fn the_list_shows_which_rows_have_attachments() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let trash = folder(&store, &account, "Trash", Some(FolderRole::Trash)).await;
    let mut with_file = msg("b", "Re: Devis", &["a"], 200);
    with_file.has_attachments = true;
    let mut trashed = msg("t", "Vieux devis", &[], 50);
    trashed.has_attachments = true;
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("a", "Devis", &[], 100),
                with_file,
                msg("c", "Autre", &[], 300),
            ],
        )
        .await
        .unwrap();
    store.ingest(&account, trash, &[trashed]).await.unwrap();

    let threads = store.list_rows(&all_threads()).await.unwrap();
    let flags: Vec<(&str, bool)> = threads
        .iter()
        .map(|r| (r.subject.as_str(), r.has_attachments))
        .collect();
    assert_eq!(
        flags,
        [("Autre", false), ("Devis", true)],
        "un message du fil suffit"
    );

    let lines = store
        .list_rows(&ListQuery {
            mode: ListMode::Lines,
            ..all_threads()
        })
        .await
        .unwrap();
    let flags: Vec<(&str, bool)> = lines
        .iter()
        .map(|r| (r.subject.as_str(), r.has_attachments))
        .collect();
    assert_eq!(flags, [("Autre", false), ("Re: Devis", true), ("Devis", false)]);
}

#[tokio::test]
async fn files_wrongly_counted_as_shown_come_back_as_attachments() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut m = msg("a", "Plan", &[], 100);
    let big_image = thoda_core::Attachment {
        mime: "image/png".into(),
        size: 3 * 1024 * 1024,
        ..attachment(0, "plan.png", true)
    };
    let logo = thoda_core::Attachment {
        mime: "image/png".into(),
        ..attachment(1, "logo.png", true)
    };
    m.attachments = vec![big_image, logo, attachment(2, "devis.pdf", true)];
    store.ingest(&account, inbox, &[m]).await.unwrap();
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    let id = store.thread(thread).await.unwrap().messages[0].id;
    assert!(store.attachments(id).await.unwrap().is_empty());

    sqlx::raw_sql(include_str!("../migrations/0007_attachments_not_shown.sql"))
        .execute(&store.pool)
        .await
        .unwrap();
    let names: Vec<String> = store
        .attachments(id)
        .await
        .unwrap()
        .into_iter()
        .map(|a| a.filename)
        .collect();
    assert_eq!(
        names,
        ["plan.png", "devis.pdf"],
        "le petit logo reste dans le corps"
    );
    assert!(store.thread(thread).await.unwrap().messages[0].has_attachments);
}

#[tokio::test]
async fn a_downloaded_source_is_checked_against_the_message() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let mut anonymous = msg("x", "Sans identifiant", &[], 200);
    anonymous.message_id = String::new();
    anonymous.remote_id = "17".into();
    store
        .ingest(&account, inbox, &[msg("a", "Devis", &[], 100), anonymous])
        .await
        .unwrap();
    let ids: Vec<(String, MessageId)> = {
        let mut out = Vec::new();
        for row in store.list_rows(&all_threads()).await.unwrap() {
            out.push((
                row.subject.clone(),
                store.thread(row.thread_id).await.unwrap().messages[0].id,
            ));
        }
        out
    };
    let id_of = |subject: &str| ids.iter().find(|(s, _)| s == subject).unwrap().1;

    let named = store.message_location(id_of("Devis")).await.unwrap().unwrap();
    assert!(named.matches("<a>"));
    assert!(named.matches("a"));
    assert!(!named.matches("b"));
    assert!(
        !named.matches(""),
        "une source sans identifiant n'est pas ce message"
    );

    let synthetic = store
        .message_location(id_of("Sans identifiant"))
        .await
        .unwrap()
        .unwrap();
    assert!(
        synthetic.matches(""),
        "sans Message-ID, l'emplacement et l'UIDVALIDITY font foi"
    );
    assert!(!synthetic.matches("a"));

    assert_eq!(named.identity(), "a");
    let mut renumbered = synthetic.clone();
    renumbered.validity = Some(99);
    assert_ne!(
        synthetic.identity(),
        renumbered.identity(),
        "après un changement d'UIDVALIDITY, le même UID désigne un autre message"
    );
}
