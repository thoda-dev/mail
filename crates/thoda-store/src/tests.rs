use thoda_core::{
    Account, AccountKind, Address, FlagUpdate, FolderDelta, FolderId, FolderRole, IncomingMessage, MessageId,
    NewAccount, RemoteFolder, SyncCursor,
};

use crate::{ListFilter, ListMode, ListQuery, MonthCount, QuoteKind, Store, StoreError, ThreadView};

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

/// « Non lus d'abord » : les non lus en tête, chacun des deux groupes par date ; le fil ouvert (`keep_thread`) reste en tête une fois lu.
// Le 15 à midi UTC : le même mois local, quel que soit le fuseau des tests.
const OCT_15: i64 = 1_792_065_600;
const NOV_15: i64 = 1_794_744_000;
const NOV_20: i64 = 1_795_176_000;
const DEC_15: i64 = 1_797_336_000;

#[tokio::test]
async fn a_period_bounds_the_list_and_its_counts() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("oct", "Octobre", &[], OCT_15),
                msg("nov", "Novembre", &[], NOV_15),
                msg("nov-re", "Re: Novembre", &["nov"], NOV_20),
                msg("nov-2", "Autre de novembre", &[], NOV_20),
                msg("dec", "Décembre", &[], DEC_15),
            ],
        )
        .await
        .unwrap();
    // Du 1er novembre au 1er décembre, en UTC : seule la borne de début est incluse.
    let november = ListQuery {
        since: Some(1_793_491_200),
        until: Some(1_796_083_200),
        ..all_threads()
    };
    assert_eq!(
        subjects(&store.list_rows(&november).await.unwrap()),
        ["Autre de novembre", "Novembre"]
    );
    assert_eq!(store.count_rows(&november).await.unwrap(), 2);
    let lines = ListQuery {
        mode: ListMode::Lines,
        ..november.clone()
    };
    assert_eq!(store.list_rows(&lines).await.unwrap().len(), 3);
    assert_eq!(store.count_rows(&lines).await.unwrap(), 3);
    assert_eq!(
        store.count_rows(&all_threads()).await.unwrap(),
        4,
        "sans période ni limite"
    );
    let limited = ListQuery {
        limit: 1,
        ..all_threads()
    };
    assert_eq!(
        store.count_rows(&limited).await.unwrap(),
        4,
        "la limite ne compte pas"
    );

    // Un fil compte dans le mois de son dernier message ; la période de la requête est ignorée.
    let month = |year, month, count| MonthCount { year, month, count };
    assert_eq!(
        store.month_counts(&november).await.unwrap(),
        [month(2026, 12, 1), month(2026, 11, 2), month(2026, 10, 1)]
    );
    assert_eq!(
        store.month_counts(&lines).await.unwrap(),
        [month(2026, 12, 1), month(2026, 11, 3), month(2026, 10, 1)]
    );
}

#[tokio::test]
async fn unread_first_puts_unread_mail_on_top() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let unread = |id: &str, date: i64| IncomingMessage {
        is_unread: true,
        ..msg(id, id, &[], date)
    };
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("lu-recent", "lu-recent", &[], 400),
                unread("non-lu-ancien", 100),
                msg("lu-ancien", "lu-ancien", &[], 50),
                unread("non-lu", 300),
            ],
        )
        .await
        .unwrap();
    let subjects = |rows: Vec<crate::ListRow>| rows.into_iter().map(|r| r.subject).collect::<Vec<_>>();

    assert_eq!(
        subjects(store.list_rows(&all_threads()).await.unwrap()),
        ["lu-recent", "non-lu", "non-lu-ancien", "lu-ancien"],
        "par date sans l'option"
    );
    let grouped = ListQuery {
        unread_first: true,
        ..all_threads()
    };
    assert_eq!(
        subjects(store.list_rows(&grouped).await.unwrap()),
        ["non-lu", "non-lu-ancien", "lu-recent", "lu-ancien"]
    );
    let lines = ListQuery {
        mode: ListMode::Lines,
        ..grouped.clone()
    };
    assert_eq!(
        subjects(store.list_rows(&lines).await.unwrap()),
        ["non-lu", "non-lu-ancien", "lu-recent", "lu-ancien"]
    );

    let opened = store.list_rows(&grouped).await.unwrap()[1].thread_id;
    store.mark_thread_read(opened).await.unwrap();
    let keep = ListQuery {
        keep_thread: Some(opened),
        ..grouped.clone()
    };
    assert_eq!(
        subjects(store.list_rows(&keep).await.unwrap()),
        ["non-lu", "non-lu-ancien", "lu-recent", "lu-ancien"],
        "lu pendant sa lecture, il garde sa place"
    );
    assert_eq!(
        subjects(store.list_rows(&grouped).await.unwrap()),
        ["non-lu", "lu-recent", "non-lu-ancien", "lu-ancien"]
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

    let summary = |rows: Vec<crate::ListRow>| -> Vec<(String, Vec<String>)> {
        rows.into_iter().map(|r| (r.subject, r.folders)).collect()
    };
    assert_eq!(
        summary(store.list_rows(&all_threads()).await.unwrap()),
        vec![("Reçu".to_owned(), vec!["INBOX".to_owned()])]
    );
    let archived = ListQuery {
        filter: ListFilter::Archived,
        ..all_threads()
    };
    assert_eq!(
        summary(store.list_rows(&archived).await.unwrap()),
        vec![("Archivé".to_owned(), vec!["Tous les messages".to_owned()])]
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

/// Un cache d'avant les brouillons comptait ceux-ci dans ses fils : ils sont recalculés une fois, même sans corps téléchargé.
#[tokio::test]
async fn threads_cached_before_drafts_are_recounted() {
    let (store, account) = setup().await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    let draft = IncomingMessage {
        text_plain: None,
        ..sent_by("n", "Projet", ME, &[], 300)
    };
    store.ingest(&account, drafts, &[draft]).await.unwrap();
    store.set_setting("preview_version", &8_u32).await.unwrap();
    sqlx::query("UPDATE threads SET message_count = 1, last_date = 300")
        .execute(&store.pool)
        .await
        .unwrap();
    assert_eq!(
        store.list_rows(&all_threads()).await.unwrap().len(),
        1,
        "l'ancien décompte"
    );

    assert!(store.refresh_previews().await.unwrap());
    assert!(store.list_rows(&all_threads()).await.unwrap().is_empty());
    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(listed[0].message_count, 0, "un nouveau message, pas une réponse");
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

/// Un fil remis en non lu : son dernier message reçu (pas le mien) redevient non lu, sur le serveur aussi. Un message seul se marque lu ou non lu.
#[tokio::test]
async fn marking_unread_keeps_the_thread_for_later() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    store
        .ingest(
            &account,
            inbox,
            &[
                msg("p1", "Planning", &[], NOW - 7200),
                msg("p2", "Re: Planning", &["p1"], NOW - 3600),
            ],
        )
        .await
        .unwrap();
    let mut mine = sent_by("p3", "Re: Planning", ME, &[], NOW);
    mine.references = vec!["p2".into()];
    store.ingest(&account, sent, &[mine]).await.unwrap();
    let thread = thread_of(&store, "Planning").await;
    let unread = |view: ThreadView| -> Vec<bool> { view.messages.iter().map(|m| m.unread).collect() };

    let touched = store.mark_thread_unread(thread, None).await.unwrap();
    assert_eq!(touched, std::collections::BTreeSet::from([thread]));
    assert_eq!(
        unread(store.thread(thread).await.unwrap()),
        [false, true, false],
        "le dernier reçu, pas ma réponse"
    );
    assert_eq!(store.unread_thread_count(None).await.unwrap(), 1);
    assert_eq!(
        pending_summary(store.pending_flags(account.id).await.unwrap()),
        vec![("INBOX".to_owned(), false, vec!["p2".to_owned()])]
    );

    let first = store.thread(thread).await.unwrap().messages[0].id;
    store.mark_messages(&[first], true).await.unwrap();
    assert_eq!(unread(store.thread(thread).await.unwrap()), [true, true, false]);
    store.mark_messages(&[first], false).await.unwrap();
    assert_eq!(unread(store.thread(thread).await.unwrap()), [false, true, false]);
    assert!(
        store.mark_messages(&[first], false).await.unwrap().is_empty(),
        "rien à changer"
    );
}

/// Seuls les mails arrivés après le premier appel sont annoncés, une fois : ni le contenu initial, ni un ancien mail rapatrié plus tard, ni mes envois, le spam, les expéditeurs bloqués ou le déjà lu.
#[tokio::test]
async fn only_new_unread_inbox_mail_is_announced_once() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    let unread = |id: &str, subject: &str, date: i64| IncomingMessage {
        is_unread: true,
        ..msg(id, subject, &[], date)
    };
    store
        .ingest(&account, inbox, &[unread("old", "Déjà là", NOW - 3600)])
        .await
        .unwrap();
    assert!(
        store.unannounced_mail(account.id, NOW).await.unwrap().is_empty(),
        "le premier appel fixe le départ"
    );

    store.block_sender("pub@exemple.fr").await.unwrap();
    let mut blocked = unread("b", "Promo", NOW + 60);
    blocked.from = Address::new("Pub", "pub@exemple.fr");
    let mut mine = unread("m", "Mon envoi", NOW + 60);
    mine.from = Address::new("Moi", ME);
    store
        .ingest(
            &account,
            inbox,
            &[
                unread("n", "Nouveau", NOW + 60),
                msg("r", "Déjà lu ailleurs", &[], NOW + 60),
                unread("backfill", "Ancien rapatrié", NOW - 86_400),
                blocked,
                mine,
            ],
        )
        .await
        .unwrap();
    store
        .ingest(&account, junk, &[unread("s", "Spam", NOW + 60)])
        .await
        .unwrap();

    let announced = store.unannounced_mail(account.id, NOW + 120).await.unwrap();
    assert_eq!(
        announced.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(),
        ["Nouveau"]
    );
    assert!(
        store
            .unannounced_mail(account.id, NOW + 180)
            .await
            .unwrap()
            .is_empty(),
        "une seule fois"
    );
}

/// Un message trouvé par la recherche dans le spam ou la corbeille se marque lu ou non lu, sur le serveur aussi.
#[tokio::test]
async fn a_message_found_in_the_spam_or_trash_can_be_marked() {
    let (store, account) = setup().await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    let trash = folder(&store, &account, "Trash", Some(FolderRole::Trash)).await;
    store
        .ingest(&account, junk, &[msg("s", "Spam", &[], NOW)])
        .await
        .unwrap();
    store
        .ingest(&account, trash, &[msg("t", "Supprimé", &[], NOW)])
        .await
        .unwrap();
    let s = message_with(&store, "Spam").await;
    let t = message_with(&store, "Supprimé").await;

    let touched = store.mark_messages(&[s, t], true).await.unwrap();
    assert_eq!(touched.len(), 2);
    assert_eq!(
        pending_summary(store.pending_flags(account.id).await.unwrap()),
        vec![
            ("Junk".to_owned(), false, vec!["s".to_owned()]),
            ("Trash".to_owned(), false, vec!["t".to_owned()]),
        ]
    );
}

/// Un message révélé par la recherche dans le spam se marque avec son fil quand on le demande ; l'ouverture seule ne le marque pas.
#[tokio::test]
async fn marking_the_thread_includes_the_message_the_search_revealed() {
    let (store, account) = setup().await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    let unread = IncomingMessage {
        is_unread: true,
        ..msg("s", "Spam", &[], NOW)
    };
    store.ingest(&account, junk, &[unread]).await.unwrap();
    let s = message_with(&store, "Spam").await;
    let thread = store.message_thread(s).await.unwrap().unwrap();
    let is_unread = |view: ThreadView| view.messages[0].unread;

    assert!(
        !store.mark_thread_read(thread).await.unwrap(),
        "à l'ouverture : rien"
    );
    assert!(is_unread(store.thread_revealing(thread, Some(s)).await.unwrap()));

    assert!(store.mark_thread_read_revealing(thread, Some(s)).await.unwrap());
    assert!(!is_unread(store.thread_revealing(thread, Some(s)).await.unwrap()));

    let touched = store.mark_thread_unread(thread, Some(s)).await.unwrap();
    assert_eq!(touched, std::collections::BTreeSet::from([thread]));
    assert!(is_unread(store.thread_revealing(thread, Some(s)).await.unwrap()));
}

/// Un compte retiré emporte son point de départ des annonces : un compte ajouté ensuite, même s'il reprend son identifiant, repart de zéro.
#[tokio::test]
async fn a_removed_account_forgets_what_it_announced() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Ancien", &[], NOW)])
        .await
        .unwrap();
    store.unannounced_mail(account.id, NOW).await.unwrap();
    store.delete_account(account.id).await.unwrap();
    assert!(
        store
            .setting::<serde_json::Value>(&format!("notified:{}", account.id))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store.unannounced_mail(account.id, NOW).await.unwrap().is_empty(),
        "compte disparu : rien n'est retenu"
    );
    assert!(
        store
            .setting::<serde_json::Value>(&format!("notified:{}", account.id))
            .await
            .unwrap()
            .is_none(),
        "ni recréé pour lui"
    );
}

/// Un identifiant de message libéré puis repris par SQLite ne fait pas manquer l'annonce du mail qui le reprend.
#[tokio::test]
async fn a_reused_message_id_is_still_announced() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let unread = |id: &str, subject: &str, date: i64| IncomingMessage {
        is_unread: true,
        ..msg(id, subject, &[], date)
    };
    store
        .ingest(
            &account,
            inbox,
            &[unread("a", "Premier", NOW), unread("b", "Second", NOW)],
        )
        .await
        .unwrap();
    store.unannounced_mail(account.id, NOW).await.unwrap();
    let b = message_with(&store, "Second").await;
    sqlx::query("DELETE FROM messages WHERE id = ?1")
        .bind(b)
        .execute(&store.pool)
        .await
        .unwrap();

    store
        .ingest(&account, inbox, &[unread("c", "Nouveau", NOW + 60)])
        .await
        .unwrap();
    assert_eq!(
        message_with(&store, "Nouveau").await,
        b,
        "SQLite reprend l'identifiant"
    );
    let announced = store.unannounced_mail(account.id, NOW + 120).await.unwrap();
    assert_eq!(
        announced.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(),
        ["Nouveau"]
    );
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

fn subjects(rows: &[crate::ListRow]) -> Vec<String> {
    let mut out: Vec<String> = rows.iter().map(|r| r.subject.clone()).collect();
    out.sort();
    out
}

/// Archivé : plus dans la boîte de réception, rangé dans les archives (ou, chez Gmail, seulement dans « Tous les messages »).
#[tokio::test]
async fn archived_threads_have_their_own_filter() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    let all = folder(&store, &account, "All", Some(FolderRole::All)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Reçu", &[], 100)])
        .await
        .unwrap();
    let mut b = msg("b", "Archivé", &[], 200);
    b.is_unread = true;
    store.ingest(&account, archive, &[b]).await.unwrap();
    let mut c = msg("c", "Envoyé seul", &[], 300);
    c.from = Address::new("Moi", ME);
    store.ingest(&account, sent, &[c.clone()]).await.unwrap();
    store
        .ingest(&account, all, &[c, msg("d", "Gmail archivé", &[], 400)])
        .await
        .unwrap();
    // Gmail : archivé, un message garde ses libellés.
    let label = folder(&store, &account, "Projets", None).await;
    for f in [label, all] {
        store
            .ingest(&account, f, &[msg("l", "Libellé archivé", &[], 450)])
            .await
            .unwrap();
    }
    store
        .ingest(&account, archive, &[msg("e1", "Repris", &[], 500)])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("e2", "Re: Repris", &["e1"], 600)])
        .await
        .unwrap();

    let shown = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(subjects(&shown), ["Envoyé seul", "Repris", "Reçu"]);
    let archived = ListQuery {
        filter: ListFilter::Archived,
        ..all_threads()
    };
    assert_eq!(
        subjects(&store.list_rows(&archived).await.unwrap()),
        ["Archivé", "Gmail archivé", "Libellé archivé"]
    );
    let lines = ListQuery {
        mode: ListMode::Lines,
        ..archived.clone()
    };
    assert_eq!(
        subjects(&store.list_rows(&lines).await.unwrap()),
        ["Archivé", "Gmail archivé", "Libellé archivé", "Repris"]
    );
    let thread_of_subject = |rows: &[crate::ListRow], subject: &str| {
        rows.iter().find(|r| r.subject == subject).unwrap().thread_id
    };
    let archived_rows = store.list_rows(&archived).await.unwrap();
    let view = store
        .thread(thread_of_subject(&archived_rows, "Archivé"))
        .await
        .unwrap();
    assert!(view.archived && view.messages[0].archived);
    assert!(!view.in_inbox && !view.messages[0].in_inbox);
    // Ni dans la boîte de réception ni archivé : rien à archiver ni à remettre.
    let view = store
        .thread(thread_of_subject(&shown, "Envoyé seul"))
        .await
        .unwrap();
    assert!(!view.archived && !view.in_inbox);
    let view = store.thread(thread_of_subject(&shown, "Repris")).await.unwrap();
    assert!(
        !view.archived,
        "une réponse est revenue dans la boîte de réception"
    );
    assert_eq!(
        view.messages.iter().map(|m| m.archived).collect::<Vec<_>>(),
        [true, false]
    );
    assert!(view.in_inbox);
    assert_eq!(
        view.messages.iter().map(|m| m.in_inbox).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(
        store.unread_thread_count(None).await.unwrap(),
        0,
        "un archivé non lu ne compte pas"
    );
    assert!(store.unread_by_account().await.unwrap().is_empty());
}

async fn message_with(store: &Store, subject: &str) -> MessageId {
    sqlx::query_scalar("SELECT id FROM messages WHERE subject = ?1")
        .bind(subject)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

/// Archiver quitte la boîte de réception ; désarchiver quitte les archives ; le spam quitte tout sauf Envoyés ; supprimer quitte tout.
#[tokio::test]
async fn moves_leave_the_right_folders() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let projets = folder(&store, &account, "Projets", None).await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    let all = folder(&store, &account, "All", Some(FolderRole::All)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Reçu", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(
            &account,
            all,
            &[
                msg("a", "Reçu", &[], 100),
                msg("g", "Gmail archivé", &[], 150),
                msg("l", "Libellé archivé", &[], 160),
            ],
        )
        .await
        .unwrap();
    store
        .ingest(&account, archive, &[msg("b", "Archivé", &[], 200)])
        .await
        .unwrap();
    store
        .ingest(
            &account,
            projets,
            &[
                msg("p", "Classé", &[], 300),
                msg("l", "Libellé archivé", &[], 160),
            ],
        )
        .await
        .unwrap();
    let mut mine = msg("m", "Re: Reçu", &["a"], 400);
    mine.from = Address::new("Moi", ME);
    store.ingest(&account, sent, &[mine]).await.unwrap();

    let names = |batches: Vec<crate::MoveBatch>| -> Vec<(String, Vec<String>)> {
        batches
            .into_iter()
            .map(|b| (b.folder.remote_name, b.remote_ids))
            .collect()
    };
    let (a, b, g, p, m) = (
        message_with(&store, "Reçu").await,
        message_with(&store, "Archivé").await,
        message_with(&store, "Gmail archivé").await,
        message_with(&store, "Classé").await,
        message_with(&store, "Re: Reçu").await,
    );
    let l = message_with(&store, "Libellé archivé").await;
    assert_eq!(
        names(store.move_sources(&[a, m], FolderRole::Archive).await.unwrap()),
        [("INBOX".to_owned(), vec!["a".to_owned()])]
    );
    assert_eq!(
        names(store.move_sources(&[b, g, l], FolderRole::Inbox).await.unwrap()),
        [
            ("Archive".to_owned(), vec!["b".to_owned()]),
            ("All".to_owned(), vec!["g".to_owned(), "l".to_owned()])
        ]
    );
    assert_eq!(
        names(store.move_sources(&[a, p, m], FolderRole::Junk).await.unwrap()),
        [
            ("INBOX".to_owned(), vec!["a".to_owned()]),
            ("Projets".to_owned(), vec!["p".to_owned()])
        ]
    );
    assert_eq!(
        names(
            store
                .move_sources(&[a, b, g, p, m], FolderRole::Trash)
                .await
                .unwrap()
        ),
        [
            ("INBOX".to_owned(), vec!["a".to_owned()]),
            ("Archive".to_owned(), vec!["b".to_owned()]),
            ("Projets".to_owned(), vec!["p".to_owned()]),
            ("Sent".to_owned(), vec!["m".to_owned()]),
            ("All".to_owned(), vec!["g".to_owned()])
        ],
        "supprimer quitte tous les dossiers, mes envois compris"
    );
}

/// Un message supprimé se remet dans la boîte de réception depuis la corbeille.
#[tokio::test]
async fn a_deleted_message_comes_back_from_the_trash() {
    let (store, account) = setup().await;
    let trash = folder(&store, &account, "Trash", Some(FolderRole::Trash)).await;
    store
        .ingest(&account, trash, &[msg("t", "Supprimé", &[], 100)])
        .await
        .unwrap();
    let t = message_with(&store, "Supprimé").await;
    let batches = store.trash_sources(&[t]).await.unwrap();
    assert_eq!(
        batches
            .iter()
            .map(|b| b.folder.remote_name.as_str())
            .collect::<Vec<_>>(),
        ["Trash"]
    );
    assert!(
        store
            .move_sources(&[t], FolderRole::Trash)
            .await
            .unwrap()
            .is_empty(),
        "déjà dans la corbeille"
    );
    let thread = store.message_thread(t).await.unwrap().unwrap();
    let shown = store.thread_revealing(thread, Some(t)).await.unwrap();
    assert!(
        shown.messages[0].in_trash,
        "trouvé par la recherche, il se sait dans la corbeille"
    );
}

/// Signaler un fil comme spam n'emporte que les messages reçus : ma réponse reste où elle est, même classée hors d'Envoyés.
#[tokio::test]
async fn reporting_a_thread_as_spam_leaves_my_messages() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let projets = folder(&store, &account, "Projets", None).await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Reçu", &[], 100)])
        .await
        .unwrap();
    let mut mine = msg("m", "Re: Reçu", &["a"], 400);
    mine.from = Address::new("Moi", ME);
    store
        .ingest(&account, sent, std::slice::from_ref(&mine))
        .await
        .unwrap();
    store.ingest(&account, projets, &[mine]).await.unwrap();

    let (a, m) = (
        message_with(&store, "Reçu").await,
        message_with(&store, "Re: Reçu").await,
    );
    let batches = store.move_sources(&[a, m], FolderRole::Junk).await.unwrap();
    let moved: Vec<_> = batches
        .iter()
        .map(|b| (b.folder.remote_name.as_str(), b.messages.clone()))
        .collect();
    assert_eq!(moved, [("INBOX", vec![a])]);
}

/// Chez Gmail, un message signalé peut rester un temps dans « Tous les messages » en plus du spam, ou de la corbeille : remettre son fil dans la boîte de réception ne l'en sort pas.
#[tokio::test]
async fn restoring_a_thread_leaves_its_spam_and_trash() {
    let (store, account) = setup().await;
    let all = folder(&store, &account, "All", Some(FolderRole::All)).await;
    let junk = folder(&store, &account, "Spam", Some(FolderRole::Junk)).await;
    let trash = folder(&store, &account, "Trash", Some(FolderRole::Trash)).await;
    store
        .ingest(
            &account,
            all,
            &[
                msg("a", "Archivé", &[], 100),
                msg("s", "Re: Archivé", &["a"], 200),
                msg("t", "Re: Re: Archivé", &["s"], 300),
            ],
        )
        .await
        .unwrap();
    store
        .ingest(&account, junk, &[msg("s", "Re: Archivé", &["a"], 200)])
        .await
        .unwrap();
    store
        .ingest(&account, trash, &[msg("t", "Re: Re: Archivé", &["s"], 300)])
        .await
        .unwrap();

    let ids = [
        message_with(&store, "Archivé").await,
        message_with(&store, "Re: Archivé").await,
        message_with(&store, "Re: Re: Archivé").await,
    ];
    let batches = store.move_sources(&ids, FolderRole::Inbox).await.unwrap();
    let moved: Vec<_> = batches.iter().map(|b| b.remote_ids.clone()).collect();
    assert_eq!(moved, [vec!["a".to_owned()]]);
}

#[tokio::test]
async fn blocked_senders_are_swept_from_every_folder_but_junk() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    let mut spam = msg("s", "Promo", &[], 100);
    spam.from = Address::new("Pub", "Promo@Pub.example");
    let mut old = msg("o", "Ancienne promo", &[], 50);
    old.from = Address::new("Pub", "promo@pub.example");
    store
        .ingest(&account, inbox, &[spam, msg("a", "Reçu", &[], 200)])
        .await
        .unwrap();
    store.ingest(&account, junk, &[old]).await.unwrap();

    assert!(store.blocked_sources(account.id).await.unwrap().is_empty());
    store.block_sender(" promo@PUB.example ").await.unwrap();
    assert_eq!(store.blocked_senders().await.unwrap(), ["promo@pub.example"]);
    let batches = store.blocked_sources(account.id).await.unwrap();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].folder.remote_name, "INBOX");
    assert_eq!(batches[0].remote_ids, ["s"]);

    store.unblock_sender("Promo@pub.example").await.unwrap();
    assert!(store.blocked_senders().await.unwrap().is_empty());
}

/// Un expéditeur bloqué peut avoir des milliers de messages : ils partent par lots bornés, chacun déplacé dans le délai d'une opération, pour que le balayage progresse même si le suivant échoue.
#[tokio::test]
async fn moves_are_split_into_bounded_batches() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let total = crate::MAX_MOVE_BATCH * 2 + 1;
    let spam: Vec<_> = (0..total)
        .map(|i| {
            let mut m = msg(&format!("s{i}"), &format!("Promo {i}"), &[], 100 + i as i64);
            m.from = Address::new("Pub", "promo@pub.example");
            m
        })
        .collect();
    store.ingest(&account, inbox, &spam).await.unwrap();
    store.block_sender("promo@pub.example").await.unwrap();

    let batches = store.blocked_sources(account.id).await.unwrap();
    assert_eq!(batches.len(), 3);
    assert!(
        batches
            .iter()
            .all(|b| b.remote_ids.len() <= crate::MAX_MOVE_BATCH && b.remote_ids.len() == b.messages.len())
    );
    assert_eq!(batches.iter().map(|b| b.remote_ids.len()).sum::<usize>(), total);

    let ids: Vec<MessageId> = batches.iter().flat_map(|b| b.messages.clone()).collect();
    let moving = store.move_sources(&ids, FolderRole::Junk).await.unwrap();
    assert_eq!(moving.len(), 3);
}

/// Un message déplacé n'a plus d'emplacement jusqu'à la lecture du dossier d'arrivée, qui peut échouer : le nettoyage le garde, avec son cache, jusqu'à la fin d'une passe complète commencée après le déplacement.
#[tokio::test]
async fn messages_in_transit_survive_cleaning() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Reçu", &[], 100)])
        .await
        .unwrap();
    let id = message_with(&store, "Reçu").await;
    store.mark_in_transit(&[id]).await.unwrap();
    store.remove_locations(inbox, &["a".into()]).await.unwrap();

    store.gc_orphans(&account).await.unwrap();
    assert!(
        store.message_thread(id).await.unwrap().is_some(),
        "gardé pendant le déplacement"
    );
    // Une passe commencée avant le déplacement n'a pas forcément lu le dossier d'arrivée.
    store.end_transit(account.id, 0).await.unwrap();
    store.gc_orphans(&account).await.unwrap();
    assert!(store.message_thread(id).await.unwrap().is_some());

    store.end_transit(account.id, i64::MAX).await.unwrap();
    store.gc_orphans(&account).await.unwrap();
    assert!(
        store.message_thread(id).await.unwrap().is_none(),
        "disparu partout après une passe complète"
    );
}

/// Juste après un signalement chez Gmail, le message est encore dans « Tous les messages » en plus du spam : il est masqué, et mon envoi du même fil reste visible, non archivé.
#[tokio::test]
async fn a_message_hidden_in_spam_does_not_archive_its_thread() {
    let (store, account) = setup().await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    let all = folder(&store, &account, "All", Some(FolderRole::All)).await;
    let junk = folder(&store, &account, "Spam", Some(FolderRole::Junk)).await;
    let mut mine = msg("m", "Re: Promo", &["s"], 200);
    mine.from = Address::new("Moi", ME);
    for f in [sent, all] {
        store.ingest(&account, f, &[mine.clone()]).await.unwrap();
    }
    for f in [all, junk] {
        store
            .ingest(&account, f, &[msg("s", "Promo", &[], 100)])
            .await
            .unwrap();
    }
    let archived = ListQuery {
        filter: ListFilter::Archived,
        ..all_threads()
    };
    assert_eq!(
        subjects(&store.list_rows(&all_threads()).await.unwrap()),
        ["Re: Promo"]
    );
    assert!(store.list_rows(&archived).await.unwrap().is_empty());
}

/// Sans `Message-ID`, un message est reconnu par son emplacement, qui change en le déplaçant : sa copie lue à l'arrivée est rattachée au message d'origine, qui garde son identifiant, son cache et ses marquages en attente.
#[tokio::test]
async fn a_moved_message_without_message_id_keeps_its_identity() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let mut bare = msg("7", "Sans identifiant", &[], 100);
    bare.message_id = String::new();
    let mut twin = bare.clone();
    twin.remote_id = "8".into();
    twin.date = 200;
    store
        .ingest(&account, inbox, &[bare.clone(), twin])
        .await
        .unwrap();
    let ids: Vec<MessageId> = sqlx::query_scalar("SELECT id FROM messages ORDER BY date")
        .fetch_all(&store.pool)
        .await
        .unwrap();
    let (moved, other) = (ids[0], ids[1]);
    store.mark_in_transit(&[moved]).await.unwrap();
    store.remove_locations(inbox, &["7".into()]).await.unwrap();

    let mut arrived = bare;
    arrived.remote_id = "1".into();
    store.ingest(&account, archive, &[arrived]).await.unwrap();
    store
        .reattach_moved(account.id, &[moved], Some(archive))
        .await
        .unwrap();
    store.arrived(&[moved]).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let left: Vec<MessageId> = sqlx::query_scalar("SELECT id FROM messages ORDER BY date")
        .fetch_all(&store.pool)
        .await
        .unwrap();
    assert_eq!(left, [moved, other], "pas de doublon, le message d'origine reste");
    let source = store.message_location(moved).await.unwrap().unwrap();
    assert_eq!(
        (source.folder.remote_name.as_str(), source.remote_id.as_str()),
        ("Archive", "1")
    );
    // La passe suivante du dossier d'arrivée retrouve le même message.
    let mut again = msg("1", "Sans identifiant", &[], 100);
    again.message_id = String::new();
    store.ingest(&account, archive, &[again]).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}

/// Le dossier d'arrivée n'a pas pu être lu juste après le déplacement : la passe complète suivante cherche la copie partout.
#[tokio::test]
async fn a_moved_message_without_message_id_is_found_by_the_next_pass() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let mut bare = msg("7", "Sans identifiant", &[], 100);
    bare.message_id = String::new();
    store.ingest(&account, inbox, &[bare.clone()]).await.unwrap();
    let moved = message_with(&store, "Sans identifiant").await;
    store.mark_in_transit(&[moved]).await.unwrap();
    store.remove_locations(inbox, &["7".into()]).await.unwrap();
    bare.remote_id = "1".into();
    store.ingest(&account, archive, &[bare]).await.unwrap();

    let transit = store.in_transit(account.id).await.unwrap();
    assert_eq!(transit, [moved]);
    store.reattach_moved(account.id, &transit, None).await.unwrap();
    store.end_transit(account.id, i64::MAX).await.unwrap();
    store.gc_orphans(&account).await.unwrap();
    assert_eq!(message_with(&store, "Sans identifiant").await, moved);
}

/// Un message identique (même expéditeur, objet, date), sans `Message-ID`, était déjà dans les archives : seule la copie arrivée avec le déplacement est rattachée, et en cas de doute rien ne l'est.
#[tokio::test]
async fn only_the_copy_brought_by_the_move_is_reattached() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let bare = |remote: &str, body: &str| {
        let mut m = msg(remote, "Relance", &[], 100);
        m.message_id = String::new();
        m.text_plain = Some(body.into());
        m
    };
    store
        .ingest(&account, archive, &[bare("1", "ancienne relance")])
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[bare("7", "nouvelle relance")])
        .await
        .unwrap();
    let id_of = async |folder: FolderId, remote: &str| -> MessageId {
        sqlx::query_scalar("SELECT message_id FROM message_locations WHERE folder_id = ?1 AND remote_id = ?2")
            .bind(folder)
            .bind(remote)
            .fetch_one(&store.pool)
            .await
            .unwrap()
    };
    let (old, moved) = (id_of(archive, "1").await, id_of(inbox, "7").await);
    store.mark_in_transit(&[moved]).await.unwrap();
    store.remove_locations(inbox, &["7".into()]).await.unwrap();
    store
        .ingest(&account, archive, &[bare("2", "nouvelle relance")])
        .await
        .unwrap();

    let touched = store
        .reattach_moved(account.id, &[moved], Some(archive))
        .await
        .unwrap();
    assert!(
        !touched.is_empty(),
        "les fils touchés sont rendus, pour prévenir l'interface"
    );
    assert_eq!(
        id_of(archive, "1").await,
        old,
        "le message déjà archivé n'est pas touché"
    );
    assert_eq!(
        id_of(archive, "2").await,
        moved,
        "la copie arrivée revient au message déplacé"
    );

    // Deux copies arrivées en même temps : impossible de savoir laquelle est la bonne.
    store.mark_in_transit(&[moved]).await.unwrap();
    store.remove_locations(archive, &["2".into()]).await.unwrap();
    store
        .ingest(
            &account,
            inbox,
            &[bare("8", "nouvelle relance"), bare("9", "autre relance")],
        )
        .await
        .unwrap();
    assert!(
        store
            .reattach_moved(account.id, &[moved], Some(inbox))
            .await
            .unwrap()
            .is_empty()
    );
    assert_ne!(id_of(inbox, "8").await, moved);
    assert_ne!(id_of(inbox, "9").await, moved);
}

/// Ranger, bloquer et suivre les déplacements attendent une longue écriture (un import dans un autre compte) au lieu d'échouer sur « database is locked ».
#[tokio::test]
async fn filing_writes_wait_for_a_long_write_transaction() {
    let path = std::env::temp_dir().join(format!("thoda-test-filing-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let store = Store::open_with(&path, std::time::Duration::from_millis(50))
        .await
        .unwrap();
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
    let account = store.account(id).await.unwrap();
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Sujet", &[], 1)])
        .await
        .unwrap();
    let message = message_with(&store, "Sujet").await;

    let long = store.write_tx().await.unwrap();
    let writer = {
        let store = store.clone();
        tokio::spawn(async move {
            store.mark_in_transit(&[message]).await?;
            store.arrived(&[message]).await?;
            store.end_transit(id, 0).await?;
            store.block_sender("pub@exemple.fr").await?;
            store.unblock_sender("pub@exemple.fr").await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    long.commit().await.unwrap();
    writer.await.unwrap().unwrap();

    store.close().await;
    let _ = std::fs::remove_file(&path);
}

/// Gmail : remis dans la boîte de réception, un message archivé y est copié et reste dans « Tous les messages ». Sans `Message-ID`, sa copie est rattachée à l'original, qui n'est plus archivé.
#[tokio::test]
async fn a_message_copied_out_of_all_mail_keeps_its_identity() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let all = folder(&store, &account, "All", Some(FolderRole::All)).await;
    let mut bare = msg("3", "Sans identifiant", &[], 100);
    bare.message_id = String::new();
    store.ingest(&account, all, &[bare.clone()]).await.unwrap();
    let original = message_with(&store, "Sans identifiant").await;
    store.mark_in_transit(&[original]).await.unwrap();

    bare.remote_id = "9".into();
    store.ingest(&account, inbox, &[bare]).await.unwrap();
    let touched = store
        .reattach_moved(account.id, &[original], Some(inbox))
        .await
        .unwrap();
    assert!(!touched.is_empty());
    store.arrived(&[original]).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let ids: Vec<MessageId> = sqlx::query_scalar("SELECT id FROM messages")
        .fetch_all(&store.pool)
        .await
        .unwrap();
    assert_eq!(ids, [original], "pas de doublon");
    let thread = store.message_thread(original).await.unwrap().unwrap();
    let view = store.thread(thread).await.unwrap();
    assert!(!view.archived && view.in_inbox);

    // La boîte de réception relue en entier retrouve l'original par l'emplacement rattaché.
    let mut again = msg("9", "Sans identifiant", &[], 100);
    again.message_id = String::new();
    store.ingest(&account, inbox, &[again]).await.unwrap();
    let ids: Vec<MessageId> = sqlx::query_scalar("SELECT id FROM messages")
        .fetch_all(&store.pool)
        .await
        .unwrap();
    assert_eq!(ids, [original], "relu, il reste le même message");
}

/// Une migration déjà appliquée à une base ne change plus : sqlx compare son empreinte à chaque ouverture, et une base qui l'a appliquée avant la modification refuserait de s'ouvrir. Toute évolution passe par une nouvelle migration ; ajouter ici celles qui ont été appliquées quelque part.
#[test]
fn applied_migrations_never_change() {
    const APPLIED: [(i64, &str); 11] = [
        (1, "5210cb5ccf676a6dcbd6d1e55761839b"),
        (2, "30e0d1abd2672c61cdc30d8007f8d1ce"),
        (3, "67fec694fdd66426ec56b99a566d76e4"),
        (4, "b2a27c40b142f7ed9fda60f23cd4b596"),
        (5, "24486d589b1e2077ad84f361ad573868"),
        (6, "7296b23072326ff27845640ab084c3e2"),
        (7, "abf65332e51fe6344e619e05640c8f03"),
        (8, "a5f6d8642e71d444eb7d561857250bea"),
        (9, "6bb3b1c4c39b0acdc31b24a3f9b45b13"),
        (10, "71574b0c8dc7d22fe5fa09cc7f15909d"),
        (11, "4e129685b15f32cdc9edad1138b0555c"),
    ];
    for (version, prefix) in APPLIED {
        let migration = crate::MIGRATOR
            .migrations
            .iter()
            .find(|m| m.version == version)
            .unwrap_or_else(|| panic!("migration {version} disparue"));
        let checksum: String = migration.checksum.iter().map(|b| format!("{b:02x}")).collect();
        assert!(
            checksum.starts_with(prefix),
            "migration {version} ({}) modifiée après avoir été appliquée",
            migration.description
        );
    }
}

/// Boîte de réception, archives, spam et un dossier personnel, sur deux comptes.
async fn search_fixture() -> (Store, Account, Account) {
    let (store, account) = setup().await;
    let perso_id = store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: "Perso".into(),
            email: "moi@perso.fr".into(),
            display_name: None,
            color: "#16A34A".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    let perso = store.account(perso_id).await.unwrap();
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    let projets = folder(&store, &account, "Projets", None).await;
    let perso_inbox = folder(&store, &perso, "INBOX", Some(FolderRole::Inbox)).await;

    let mut facture = msg("f1", "Facture d'électricité", &[], 100);
    facture.text_plain = Some("Votre facture du mois est disponible.".into());
    let mut relance = msg("f2", "Re: Facture d'électricité", &["f1"], 300);
    relance.text_plain = Some("Petite relance pour la facture.".into());
    let mut prod = msg("p1", "Mise en prod", &[], 200);
    prod.from = Address::new("Claire", "claire@equipe.fr");
    prod.text_plain = Some("La mise en production est prévue jeudi.".into());
    let mut promo = msg("s1", "Facture gratuite", &[], 400);
    promo.from = Address::new("Pub", "promo@pub.example");
    let mut voyage = msg("v1", "Billets de train", &[], 250);
    voyage.from = Address::new("SNCF", "billets@sncf.fr");
    voyage.text_plain = Some("Votre facture de voyage.".into());

    store.ingest(&account, inbox, &[facture, prod]).await.unwrap();
    store.ingest(&account, archive, &[relance]).await.unwrap();
    store.ingest(&account, junk, &[promo]).await.unwrap();
    store
        .ingest(&account, projets, &[msg("x1", "Cahier des charges", &[], 50)])
        .await
        .unwrap();
    store.ingest(&perso, perso_inbox, &[voyage]).await.unwrap();
    (store, account, perso)
}

async fn found(store: &Store, query: &str) -> Vec<String> {
    store
        .search(query, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|h| h.subject)
        .collect()
}

/// Le texte libre cherche dans l'objet, l'expéditeur et le corps, sans tenir compte des accents ni de la fin des mots ; un fil ne sort qu'une fois, par son message le plus récent.
#[tokio::test]
async fn free_text_finds_each_thread_once() {
    let (store, _, _) = search_fixture().await;
    assert_eq!(
        found(&store, "facture").await,
        ["Re: Facture d'électricité", "Billets de train"],
        "le spam reste caché, le fil sort une fois"
    );
    assert_eq!(found(&store, "electricite").await, ["Re: Facture d'électricité"]);
    assert_eq!(found(&store, "produc").await, ["Mise en prod"]);
    assert_eq!(found(&store, "claire").await, ["Mise en prod"]);
    assert_eq!(found(&store, "\"prévue jeudi\"").await, ["Mise en prod"]);
    assert!(found(&store, "").await.is_empty());
    assert!(found(&store, "introuvable").await.is_empty());
}

#[tokio::test]
async fn operators_narrow_the_search() {
    let (store, _, _) = search_fixture().await;
    assert_eq!(found(&store, "de:claire").await, ["Mise en prod"]);
    assert_eq!(found(&store, "de:sncf.fr facture").await, ["Billets de train"]);
    assert_eq!(found(&store, "facture compte:perso").await, ["Billets de train"]);
    assert_eq!(
        found(&store, "compte:travail facture").await,
        ["Re: Facture d'électricité"]
    );
    assert_eq!(
        found(&store, "dans:archives").await,
        ["Re: Facture d'électricité"]
    );
    assert_eq!(found(&store, "dans:projets").await, ["Cahier des charges"]);
    assert_eq!(
        found(&store, "dans:réception facture").await,
        ["Billets de train", "Facture d'électricité"]
    );
    assert_eq!(
        found(&store, "dans:spam").await,
        ["Facture gratuite"],
        "le spam se cherche quand on le demande"
    );
}

/// Les brouillons restent hors des résultats ordinaires, et se cherchent quand on les demande.
#[tokio::test]
async fn drafts_are_searched_when_asked() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Facture de mars", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(
            &account,
            drafts,
            &[sent_by("d", "Facture à envoyer", ME, &[], 200)],
        )
        .await
        .unwrap();

    assert_eq!(found(&store, "facture").await, ["Facture de mars"]);
    assert_eq!(
        found(&store, "dans:brouillons facture").await,
        ["Facture à envoyer"]
    );
}

/// Chez Gmail, un message archivé n'est plus que dans « Tous les messages » : `dans:archives` le trouve.
#[tokio::test]
async fn gmail_archives_are_searched_in_all_mail() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let all = folder(&store, &account, "[Gmail]/All Mail", Some(FolderRole::All)).await;
    store
        .ingest(
            &account,
            all,
            &[msg("a", "Archivé", &[], 100), msg("b", "Reçu", &[], 200)],
        )
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("b", "Reçu", &[], 200)])
        .await
        .unwrap();
    assert_eq!(found(&store, "dans:archives").await, ["Archivé"]);
}

/// La saisie part telle quelle dans l'index : sa syntaxe (`AND`, `*`, parenthèses, deux-points…) ne doit pas faire échouer la recherche.
#[tokio::test]
async fn any_typed_text_is_a_valid_search() {
    let (store, _, _) = search_fixture().await;
    for typed in [
        "AND",
        "OR NOT",
        "(facture",
        "fact*",
        "^prod",
        "- : \"",
        "sujet:prod",
        "NEAR(a b)",
        "l'électricité",
    ] {
        assert!(store.search(typed, 50).await.is_ok(), "{typed}");
    }
    assert_eq!(
        found(&store, "l'électricité").await,
        ["Re: Facture d'électricité"]
    );
}

/// Un raccourci appartient à un seul groupe : le donner à un groupe le retire à l'autre. Supprimer un groupe laisse ses comptes sans groupe.
#[tokio::test]
async fn groups_are_renamed_reordered_and_deleted() {
    let (store, account) = setup().await;
    let work = store.create_group("Travail", Some(1)).await.unwrap();
    let home = store.create_group("Perso", None).await.unwrap();
    let other = store.create_group("Autres", Some(3)).await.unwrap();
    store.set_account_group(account.id, Some(work)).await.unwrap();

    store.update_group(home, "Maison", Some(1)).await.unwrap();
    let hotkeys = |groups: Vec<thoda_core::AccountGroup>| -> Vec<(String, Option<u8>)> {
        groups.into_iter().map(|g| (g.label, g.hotkey)).collect()
    };
    assert_eq!(
        hotkeys(store.groups().await.unwrap()),
        [
            ("Travail".to_owned(), None),
            ("Maison".to_owned(), Some(1)),
            ("Autres".to_owned(), Some(3))
        ]
    );

    store.reorder_groups(&[other, work, home]).await.unwrap();
    let order: Vec<_> = store.groups().await.unwrap().into_iter().map(|g| g.id).collect();
    assert_eq!(order, [other, work, home]);

    store.delete_group(work).await.unwrap();
    assert_eq!(store.groups().await.unwrap().len(), 2);
    assert_eq!(store.account(account.id).await.unwrap().group_id, None);
}

/// Trouvé par `dans:spam`, un message masqué s'ouvre quand même : le fil le montre quand on le demande, et seulement lui.
#[tokio::test]
async fn a_hidden_message_found_by_search_can_be_read() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Promo", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(
            &account,
            junk,
            &[
                msg("b", "Re: Promo", &["a"], 200),
                msg("c", "Re: Re: Promo", &["b"], 300),
            ],
        )
        .await
        .unwrap();
    let hidden = message_with(&store, "Re: Promo").await;
    let thread = store.message_thread(hidden).await.unwrap().unwrap();

    let ids = |view: ThreadView| -> Vec<i64> { view.messages.iter().map(|m| m.id).collect() };
    let visible = message_with(&store, "Promo").await;
    assert_eq!(ids(store.thread(thread).await.unwrap()), [visible]);
    assert_eq!(
        ids(store.thread_revealing(thread, Some(hidden)).await.unwrap()),
        [visible, hidden]
    );
}

/// SQLite ne met en minuscules que l'ASCII : `Élodie`, un compte `Équipe` et un dossier `Été` se trouvent quand même, avec ou sans accents.
#[tokio::test]
async fn accented_capitals_are_found_by_operators() {
    let (store, _) = setup().await;
    let id = store
        .create_account(&NewAccount {
            kind: AccountKind::Imap,
            label: "Équipe".into(),
            email: "equipe@exemple.fr".into(),
            display_name: None,
            color: "#16A34A".into(),
            config_json: "{}".into(),
        })
        .await
        .unwrap();
    let team = store.account(id).await.unwrap();
    let summer = folder(&store, &team, "Été 2026", None).await;
    let mut note = msg("e1", "Planning", &[], 100);
    note.from = Address::new("Élodie Œuvray", "elodie@exemple.fr");
    store.ingest(&team, summer, &[note]).await.unwrap();

    for query in [
        "de:Élodie",
        "de:élodie",
        "de:elodie",
        "de:\"Élodie Œuvray\"",
        "compte:Équipe",
        "compte:equipe",
        "dans:Été",
        "dans:ete",
    ] {
        assert_eq!(found(&store, query).await, ["Planning"], "{query}");
    }
    assert!(found(&store, "de:claire").await.is_empty());
}

/// `dans:archives` suit le filtre Archivés : un message encore dans la boîte de réception, ou masqué par le spam, n'en est pas, même s'il a aussi un emplacement dans les archives.
#[tokio::test]
async fn archive_search_follows_the_archived_filter() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let archive = folder(&store, &account, "Archive", Some(FolderRole::Archive)).await;
    let junk = folder(&store, &account, "Junk", Some(FolderRole::Junk)).await;
    store
        .ingest(
            &account,
            archive,
            &[
                msg("a", "Archivé", &[], 100),
                msg("i", "Encore reçu", &[], 200),
                msg("s", "Spam archivé", &[], 300),
            ],
        )
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("i", "Encore reçu", &[], 200)])
        .await
        .unwrap();
    store
        .ingest(&account, junk, &[msg("s", "Spam archivé", &[], 300)])
        .await
        .unwrap();
    assert_eq!(found(&store, "dans:archives").await, ["Archivé"]);
}

/// Deux groupes créés en même temps prennent chacun une touche libre, sans conflit.
#[tokio::test]
async fn groups_created_together_get_distinct_hotkeys() {
    let (store, _) = setup().await;
    store.create_group("Existant", Some(1)).await.unwrap();
    let (a, b) = tokio::join!(store.add_group("A"), store.add_group("B"));
    let (a, b) = (a.unwrap(), b.unwrap());
    let keys: std::collections::HashMap<_, _> = store
        .groups()
        .await
        .unwrap()
        .into_iter()
        .map(|g| (g.id, g.hotkey))
        .collect();
    let mut taken = vec![keys[&a], keys[&b]];
    taken.sort();
    assert_eq!(taken, [Some(2), Some(3)]);
}

fn sent_by(id: &str, subject: &str, from: &str, to: &[(&str, &str)], date: i64) -> IncomingMessage {
    let mut m = msg(id, subject, &[], date);
    m.from = Address::new("Alex", from);
    m.to = to
        .iter()
        .map(|(name, email)| Address::new(*name, *email))
        .collect();
    m
}

/// Un brouillon n'est pas un message de son fil : ni dans la liste, ni dans le fil, ni dans Envoyés ou la recherche. Le filtre Brouillons le montre, et le fil auquel il répond le signale.
#[tokio::test]
async fn drafts_stay_out_of_threads_and_have_their_own_filter() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Question", &[], 100)])
        .await
        .unwrap();
    let reply = IncomingMessage {
        in_reply_to: Some("<a>".into()),
        references: vec!["a".into()],
        ..sent_by("r", "Re: Question", ME, &[("Julien", "julien@exemple.fr")], 200)
    };
    let fresh = sent_by("n", "Projet", ME, &[], 300);
    store.ingest(&account, drafts, &[reply, fresh]).await.unwrap();

    let threads = store.list_rows(&all_threads()).await.unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!((threads[0].message_count, threads[0].date), (1, 100));
    assert_eq!(threads[0].senders, ["Julien"]);
    let lines = ListQuery {
        mode: ListMode::Lines,
        ..Default::default()
    };
    assert_eq!(store.list_rows(&lines).await.unwrap().len(), 1);
    let sent = ListQuery {
        filter: ListFilter::Sent,
        ..all_threads()
    };
    assert!(
        store.list_rows(&sent).await.unwrap().is_empty(),
        "un brouillon n'est pas envoyé"
    );
    assert!(store.search("Projet", 10).await.unwrap().is_empty());

    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    let summary: Vec<_> = listed
        .iter()
        .map(|r| (r.subject.as_str(), r.senders.clone()))
        .collect();
    assert_eq!(
        summary,
        [("Projet", vec![]), ("Re: Question", vec!["Julien".to_owned()])]
    );
    assert!(
        listed
            .iter()
            .all(|r| r.message_id.is_some() && r.from_me && !r.unread)
    );
    assert_eq!(
        listed.iter().map(|r| r.message_count).collect::<Vec<_>>(),
        [0, 1],
        "un nouveau message, une réponse"
    );
    assert_eq!(
        listed[0].draft_id.as_deref(),
        Some("n"),
        "reconnu par son Message-ID"
    );

    let view = store.thread(threads[0].thread_id).await.unwrap();
    assert_eq!(view.messages.len(), 1);
    assert_eq!(
        view.draft.as_ref().map(|d| d.message),
        listed[1].message_id,
        "le fil signale sa réponse en brouillon"
    );

    // Repris, le brouillon retrouve le message auquel il répond ; jamais un brouillon, ni un autre compte.
    assert_eq!(
        store.message_by_header(account.id, "a").await.unwrap(),
        Some(view.messages[0].id)
    );
    assert_eq!(store.message_by_header(account.id, "n").await.unwrap(), None);
    assert_eq!(store.message_by_header(account.id + 1, "a").await.unwrap(), None);
}

/// Un brouillon réenregistré garde son `Message-ID` mais change de contenu : sa nouvelle version remplace l'ancienne dans le cache, rattachement compris.
#[tokio::test]
async fn the_only_remaining_version_of_a_draft_stays_even_with_an_earlier_date() {
    let (store, account) = setup().await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    let first = IncomingMessage {
        remote_id: "1".into(),
        ..sent_by("d", "Projet", ME, &[], 300)
    };
    store.ingest(&account, drafts, &[first]).await.unwrap();
    // Réenregistré par un client dont l'horloge retarde : l'ancien identifiant a disparu, le nouveau arrive avec une date antérieure.
    let delta = FolderDelta {
        present: Some(vec!["2".into()]),
        upserts: vec![IncomingMessage {
            remote_id: "2".into(),
            ..sent_by("d", "Projet v2", ME, &[], 200)
        }],
        ..Default::default()
    };
    store.apply_delta(&account, drafts, &delta).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|r| (r.subject.as_str(), r.date))
            .collect::<Vec<_>>(),
        [("Projet v2", 200)]
    );
}

#[tokio::test]
async fn a_draft_with_an_earlier_date_is_read_again_once_the_previous_one_is_gone() {
    let (store, account) = setup().await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    let first = IncomingMessage {
        remote_id: "1".into(),
        ..sent_by("d", "Projet", ME, &[], 300)
    };
    store.ingest(&account, drafts, &[first]).await.unwrap();
    // La nouvelle version arrive avant le retrait de l'ancienne, avec une date antérieure (horloge d'un autre client).
    let second = IncomingMessage {
        remote_id: "2".into(),
        ..sent_by("d", "Projet v2", ME, &[("Julien", "julien@exemple.fr")], 200)
    };
    store
        .ingest(&account, drafts, std::slice::from_ref(&second))
        .await
        .unwrap();
    let removal = FolderDelta {
        present: Some(vec!["2".into()]),
        cursor: SyncCursor {
            uidvalidity: Some(1),
            uidnext: Some(3),
            ..Default::default()
        },
        ..Default::default()
    };
    store.apply_delta(&account, drafts, &removal).await.unwrap();
    store.gc_orphans(&account).await.unwrap();
    assert_eq!(
        store.folder_cursor(drafts).await.unwrap().uidnext,
        Some(2),
        "la version restante est relue à la prochaine synchro"
    );

    let next = FolderDelta {
        present: Some(vec!["2".into()]),
        upserts: vec![second],
        cursor: removal.cursor.clone(),
        ..Default::default()
    };
    store.apply_delta(&account, drafts, &next).await.unwrap();
    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|r| (r.subject.as_str(), r.senders.clone()))
            .collect::<Vec<_>>(),
        [("Projet v2", vec!["Julien".to_owned()])],
        "son contenu, plus celui de la version partie"
    );
}

#[tokio::test]
async fn a_replaced_draft_comes_back_if_its_newer_version_goes() {
    let (store, account) = setup().await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    let first = IncomingMessage {
        remote_id: "1".into(),
        ..sent_by("d", "Projet", ME, &[], 200)
    };
    store
        .ingest(&account, drafts, std::slice::from_ref(&first))
        .await
        .unwrap();
    // Nouvelle version, l'ancienne toujours sur le serveur (son retrait a échoué).
    let second = IncomingMessage {
        remote_id: "2".into(),
        ..sent_by("d", "Projet v2", ME, &[], 300)
    };
    store.ingest(&account, drafts, &[second]).await.unwrap();
    let shown = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(shown[0].subject, "Projet v2");
    let source = store
        .message_location(shown[0].message_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(source.remote_id, "2", "la reprise relit la version affichée");

    // La nouvelle version part : l'ancienne, toujours là, est relue.
    let removal = FolderDelta {
        present: Some(vec!["1".into()]),
        cursor: SyncCursor {
            uidvalidity: Some(1),
            uidnext: Some(3),
            ..Default::default()
        },
        ..Default::default()
    };
    store.apply_delta(&account, drafts, &removal).await.unwrap();
    assert_eq!(store.folder_cursor(drafts).await.unwrap().uidnext, Some(1));
    let next = FolderDelta {
        present: Some(vec!["1".into()]),
        upserts: vec![first],
        cursor: removal.cursor.clone(),
        ..Default::default()
    };
    store.apply_delta(&account, drafts, &next).await.unwrap();
    store.gc_orphans(&account).await.unwrap();
    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(
        listed.iter().map(|r| r.subject.as_str()).collect::<Vec<_>>(),
        ["Projet"]
    );
}

#[tokio::test]
async fn an_older_copy_in_another_drafts_folder_does_not_replace_the_newer_version() {
    let (store, account) = setup().await;
    let other = folder(&store, &account, "Brouillons", Some(FolderRole::Drafts)).await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    let newer = IncomingMessage {
        remote_id: "5".into(),
        text_plain: Some("Version deux".into()),
        ..sent_by("d", "Projet v2", ME, &[], 300)
    };
    store.ingest(&account, drafts, &[newer]).await.unwrap();
    // Copie plus ancienne restée dans l'autre dossier (nettoyage raté), synchronisée après.
    let older = IncomingMessage {
        remote_id: "1".into(),
        ..sent_by("d", "Projet", ME, &[], 200)
    };
    store.ingest(&account, other, &[older]).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|r| (r.subject.as_str(), r.date))
            .collect::<Vec<_>>(),
        [("Projet v2", 300)],
        "la version récente garde son contenu et son emplacement, la copie ancienne s'y ajoute"
    );
    let located: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM message_locations WHERE folder_id = ?1 AND remote_id = '5'")
            .bind(drafts)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(located, 1);
    let source = store
        .message_location(listed[0].message_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (source.folder_id, source.remote_id.as_str()),
        (drafts, "5"),
        "reprendre le brouillon relit la version affichée"
    );
}

#[tokio::test]
async fn a_saved_again_draft_replaces_its_previous_version() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Question", &[], 100)])
        .await
        .unwrap();
    let first = IncomingMessage {
        remote_id: "1".into(),
        ..sent_by("d", "Projet", ME, &[], 200)
    };
    store
        .ingest(&account, drafts, std::slice::from_ref(&first))
        .await
        .unwrap();
    // Même version relue (drapeaux) : rien ne change.
    store.ingest(&account, drafts, &[first]).await.unwrap();

    let second = IncomingMessage {
        remote_id: "2".into(),
        in_reply_to: Some("<a>".into()),
        references: vec!["a".into()],
        text_plain: Some("Version deux".into()),
        ..sent_by("d", "Re: Question", ME, &[("Julien", "julien@exemple.fr")], 300)
    };
    // Comme la synchro : l'ancien identifiant a disparu du dossier, le nouveau arrive dans le même lot.
    let delta = FolderDelta {
        present: Some(vec!["2".into()]),
        upserts: vec![second],
        ..Default::default()
    };
    store.apply_delta(&account, drafts, &delta).await.unwrap();
    store.gc_orphans(&account).await.unwrap();

    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (
            listed[0].subject.as_str(),
            listed[0].senders.clone(),
            listed[0].date,
            listed[0].message_count
        ),
        ("Re: Question", vec!["Julien".to_owned()], 300, 1),
        "la dernière version, rattachée au fil auquel elle répond"
    );
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    let draft = store.thread(thread).await.unwrap().draft.unwrap();
    assert_eq!(
        (Some(draft.message), draft.draft_id.as_str()),
        (listed[0].message_id, "d")
    );
}

/// Un brouillon sans `In-Reply-To` n'est pas une réponse, même rattaché à un fil par son objet « Re: » : il se reprend comme un nouveau message, pas dans la zone de réponse du fil.
#[tokio::test]
async fn a_draft_without_in_reply_to_is_not_a_reply() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    let drafts = folder(&store, &account, "Drafts", Some(FolderRole::Drafts)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Question", &[], 100)])
        .await
        .unwrap();
    store
        .ingest(
            &account,
            drafts,
            &[sent_by(
                "d",
                "Re: Question",
                ME,
                &[("Paul", "paul@exemple.fr")],
                200,
            )],
        )
        .await
        .unwrap();
    let listed = store
        .list_rows(&ListQuery {
            filter: ListFilter::Drafts,
            ..all_threads()
        })
        .await
        .unwrap();
    assert_eq!(listed[0].message_count, 0, "un nouveau message");
    let thread = store.list_rows(&all_threads()).await.unwrap()[0].thread_id;
    assert_eq!(store.thread(thread).await.unwrap().draft, None);
}

async fn sent_subjects(store: &Store) -> Vec<String> {
    let query = ListQuery {
        filter: ListFilter::Sent,
        mode: ListMode::Lines,
        ..Default::default()
    };
    store
        .list_rows(&query)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.subject)
        .collect()
}

/// Ce qui part d'une adresse d'envoi est à moi : les messages déjà en cache comme ceux qui arrivent ensuite. La retirer les rend à leur expéditeur.
#[tokio::test]
async fn sending_addresses_make_their_mail_mine() {
    let (store, account) = setup().await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    store
        .ingest(
            &account,
            sent,
            &[sent_by(
                "a",
                "Depuis l'alias",
                "Hello@Alex.example",
                &[("Julien", "julien@exemple.fr")],
                100,
            )],
        )
        .await
        .unwrap();
    assert!(sent_subjects(&store).await.is_empty());

    let (id, touched) = store
        .add_account_address(account.id, " Hello@Alex.example ", Some("Alex Studio"))
        .await
        .unwrap();
    assert_eq!(touched.len(), 1);
    assert_eq!(sent_subjects(&store).await, ["Depuis l'alias"]);
    assert_eq!(
        store.account_addresses().await.unwrap(),
        [crate::AccountAddress {
            id,
            account_id: account.id,
            email: "hello@alex.example".into(),
            display_name: Some("Alex Studio".into())
        }]
    );

    store
        .ingest(
            &account,
            sent,
            &[sent_by("b", "Encore l'alias", "hello@alex.example", &[], 200)],
        )
        .await
        .unwrap();
    assert_eq!(sent_subjects(&store).await, ["Encore l'alias", "Depuis l'alias"]);

    let (owner, touched) = store.remove_account_address(id).await.unwrap();
    assert_eq!((owner, touched.len()), (account.id, 2));
    assert!(sent_subjects(&store).await.is_empty());
}

/// Une adresse qui a servi à envoyer depuis ce compte, ailleurs que dans l'appli, est proposée.
#[tokio::test]
async fn sending_addresses_are_suggested_from_the_sent_folder() {
    let (store, account) = setup().await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(
            &account,
            sent,
            &[
                sent_by("a", "Alias", "hello@alex.example", &[], 100),
                sent_by("b", "Principale", ME, &[], 200),
                sent_by("c", "Alias encore", "Hello@alex.example", &[], 300),
            ],
        )
        .await
        .unwrap();
    store
        .ingest(&account, inbox, &[msg("r", "Reçu", &[], 400)])
        .await
        .unwrap();

    let emails = |list: Vec<Address>| -> Vec<String> { list.into_iter().map(|a| a.email).collect() };
    assert_eq!(
        emails(store.sending_address_suggestions(account.id).await.unwrap()),
        ["hello@alex.example"]
    );
    store
        .add_account_address(account.id, "hello@alex.example", None)
        .await
        .unwrap();
    assert!(
        store
            .sending_address_suggestions(account.id)
            .await
            .unwrap()
            .is_empty()
    );
}

/// Une adresse n'appartient qu'à un contact ; le modifier remplace ses adresses ; le supprimer les libère.
#[tokio::test]
async fn contacts_keep_their_addresses_to_themselves() {
    let (store, _) = setup().await;
    let julien = store
        .save_contact(
            None,
            "Julien Martin",
            &["Julien@Exemple.fr".into(), "jm@perso.example".into()],
        )
        .await
        .unwrap();
    assert!(
        store
            .save_contact(None, "Autre", &["julien@exemple.fr".into()])
            .await
            .is_err()
    );

    store
        .save_contact(Some(julien), "Julien M.", &["julien@nouveau.example".into()])
        .await
        .unwrap();
    let claire = store
        .save_contact(None, "claire", &["julien@exemple.fr".into()])
        .await
        .unwrap();
    let list = store.contacts().await.unwrap();
    assert_eq!(
        list.iter()
            .map(|c| (c.name.as_str(), c.emails.clone()))
            .collect::<Vec<_>>(),
        [
            ("claire", vec!["julien@exemple.fr".to_owned()]),
            ("Julien M.", vec!["julien@nouveau.example".to_owned()])
        ],
        "par nom, sans tenir compte de la casse"
    );

    store.delete_contact(claire).await.unwrap();
    assert_eq!(store.contacts().await.unwrap().len(), 1);
}

/// Enregistrer quelqu'un depuis un message réutilise son contact s'il en a un, sinon le crée sous le nom du message.
#[tokio::test]
async fn a_sender_is_saved_once() {
    let (store, _) = setup().await;
    let first = store
        .save_contact_address(Some("Julien Martin"), "Julien@exemple.fr")
        .await
        .unwrap();
    let again = store
        .save_contact_address(Some("J. Martin"), "julien@exemple.fr")
        .await
        .unwrap();
    assert_eq!(first, again);
    store
        .save_contact_address(None, "support@service.example")
        .await
        .unwrap();
    let names: Vec<String> = store
        .contacts()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Julien Martin", "support"]);
}

/// Les suggestions viennent du carnet et des gens à qui j'ai écrit, jamais de ceux qui m'ont seulement écrit ; mes adresses et les bloqués n'en sont pas.
#[tokio::test]
async fn recipients_are_suggested_from_contacts_and_sent_mail() {
    let (store, account) = setup().await;
    let sent = folder(&store, &account, "Sent", Some(FolderRole::Sent)).await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(
            &account,
            sent,
            &[
                sent_by(
                    "a",
                    "Un",
                    ME,
                    &[("Élodie Durand", "elodie@exemple.fr"), ("Moi", ME)],
                    100,
                ),
                sent_by(
                    "b",
                    "Deux",
                    ME,
                    &[("Élodie", "elodie@exemple.fr"), ("Eric", "eric@exemple.fr")],
                    200,
                ),
                sent_by(
                    "c",
                    "Trois",
                    ME,
                    &[("Elsa", "elsa@exemple.fr"), ("Pub", "promo@pub.example")],
                    300,
                ),
                sent_by("d", "Quatre", ME, &[("Elodie", "Elodie@exemple.fr")], 400),
            ],
        )
        .await
        .unwrap();
    let mut stranger = msg("s", "Bonjour", &[], 500);
    stranger.from = Address::new("Eloïse", "eloise@inconnu.example");
    store.ingest(&account, inbox, &[stranger]).await.unwrap();
    store
        .add_account_address(account.id, "elle@alex.example", None)
        .await
        .unwrap();
    store.block_sender("promo@pub.example").await.unwrap();
    store
        .save_contact(None, "Emma Petit", &["emma@exemple.fr".into()])
        .await
        .unwrap();

    let suggested = |list: Vec<crate::RecipientSuggestion>| -> Vec<(Option<String>, String, bool)> {
        list.into_iter().map(|s| (s.name, s.email, s.saved)).collect()
    };
    assert_eq!(
        suggested(store.recipient_suggestions("el", &[], 10).await.unwrap()),
        [
            (Some("Elodie".into()), "elodie@exemple.fr".into(), false),
            (Some("Elsa".into()), "elsa@exemple.fr".into(), false),
        ],
        "le plus fréquent d'abord, sous son dernier nom ; ni moi, ni un inconnu qui m'a écrit"
    );
    assert_eq!(
        suggested(store.recipient_suggestions("E", &[], 10).await.unwrap())[0],
        (Some("Emma Petit".into()), "emma@exemple.fr".into(), true),
        "le carnet d'abord"
    );
    assert_eq!(
        store.recipient_suggestions("élo", &[], 10).await.unwrap().len(),
        1,
        "accents ignorés"
    );
    assert!(
        store
            .recipient_suggestions("promo", &[], 10)
            .await
            .unwrap()
            .is_empty(),
        "bloqué"
    );
    assert!(
        store
            .recipient_suggestions("moi@", &[], 10)
            .await
            .unwrap()
            .is_empty(),
        "mes adresses"
    );
    assert!(
        store
            .recipient_suggestions("  ", &[], 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.recipient_suggestions("e", &[], 2).await.unwrap().len(), 2);
    assert_eq!(
        suggested(
            store
                .recipient_suggestions("e", &["Emma@exemple.fr".into(), "elodie@exemple.fr".into()], 1)
                .await
                .unwrap()
        ),
        [(Some("Elsa".into()), "elsa@exemple.fr".into(), false)],
        "les destinataires déjà choisis sont écartés avant la limite"
    );
}

#[tokio::test]
async fn account_servers_can_be_corrected() {
    let (store, account) = setup().await;
    store
        .set_account_config(account.id, r#"{"port":1026}"#)
        .await
        .unwrap();
    assert_eq!(
        store.account_config(account.id).await.unwrap(),
        r#"{"port":1026}"#
    );
    assert!(matches!(
        store.set_account_config(account.id + 1, "{}").await,
        Err(StoreError::NotFound(_))
    ));
}

#[tokio::test]
async fn another_mailbox_starts_from_an_empty_cache() {
    let (store, account) = setup().await;
    let inbox = folder(&store, &account, "INBOX", Some(FolderRole::Inbox)).await;
    store
        .ingest(&account, inbox, &[msg("a", "Ancienne boîte", &[], NOW)])
        .await
        .unwrap();
    store.unannounced_mail(account.id, NOW).await.unwrap();
    store
        .add_account_address(account.id, "alias@exemple.fr", None)
        .await
        .unwrap();
    store.set_signature(account.id, "<p>Moi</p>").await.unwrap();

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
        .ingest(&other, other_inbox, &[msg("p", "Autre compte", &[], NOW)])
        .await
        .unwrap();

    store
        .reset_account_mail(account.id, r#"{"host":"autre"}"#)
        .await
        .unwrap();

    let subjects: Vec<_> = store
        .list_rows(&all_threads())
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.subject)
        .collect();
    assert_eq!(subjects, vec!["Autre compte"]);
    let count = |sql: &'static str| {
        let store = store.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .bind(account.id)
                .fetch_one(&store.pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(
        count("SELECT count(*) FROM folders WHERE account_id = ?1").await,
        0,
        "curseurs de synchro effacés"
    );
    assert_eq!(
        count("SELECT count(*) FROM threads WHERE account_id = ?1").await,
        0
    );
    let indexed: i64 = sqlx::query_scalar("SELECT count(*) FROM messages_fts")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(indexed, 1, "l'index ne garde que l'autre compte");
    assert_eq!(
        store.account_config(account.id).await.unwrap(),
        r#"{"host":"autre"}"#
    );
    assert_eq!(
        store.signature(account.id).await.unwrap().as_deref(),
        Some("<p>Moi</p>")
    );
    assert!(
        store
            .account_addresses()
            .await
            .unwrap()
            .iter()
            .any(|a| a.email == "alias@exemple.fr")
    );
    // Les annonces repartent d'un nouveau point de départ : rien de la nouvelle boîte n'est annoncé d'un coup.
    let mark: i64 = sqlx::query_scalar("SELECT count(*) FROM settings WHERE key = ?1")
        .bind(crate::notify::mark_key(account.id))
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(mark, 0);
}
