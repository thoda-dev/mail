use thoda_core::{
    Account, AccountKind, Address, FolderDelta, FolderId, FolderRole, IncomingMessage, NewAccount,
    RemoteFolder, SyncCursor,
};

use crate::{ListMode, ListQuery, Store};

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
        to: vec![Address::new("Moi", ME)],
        cc: vec![],
        date,
        is_unread: false,
        has_attachments: false,
        text_plain: Some(format!("Corps de {id}")),
        html: None,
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
        unread_only: true,
        ..all_threads()
    };
    let rows = store.list_rows(&q).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].unread);

    let q = ListQuery {
        unread_only: true,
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

    assert_eq!(store.delete_accounts_of_kind(AccountKind::Demo).await.unwrap(), 1);
    let groups: Vec<_> = store.groups().await.unwrap().into_iter().map(|g| g.id).collect();
    assert_eq!(groups, vec![mine]);
    assert_eq!(store.accounts().await.unwrap().len(), 1);
    assert_eq!(store.accounts().await.unwrap()[0].id, account.id);
}

/// Régression : plusieurs comptes qui synchronisent en même temps ne doivent pas
/// échouer en « database is locked » (transactions lecture → écriture en WAL).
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

/// Date réaliste (décembre 2026) : avec des dates proches de 1970, la fenêtre de
/// 30 jours du repli par objet devient négative et masque les bugs.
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

/// Un delta dont l'écriture échoue en cours de route (curseur refusé, verrou…) ne laisse rien
/// derrière lui : la tentative suivante voit encore les suppressions et signale leurs fils.
/// Sinon la suppression, déjà validée, ne renverrait plus rien et l'affichage resterait périmé.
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
