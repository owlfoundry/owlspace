use super::*;
use owlspace_server::files::WorkspaceSource;

async fn seed(db: &mut PgConnection, scope: WorkspaceScope, account: Uuid, root: &str, count: i32) {
    sqlx::query(
        "WITH paths AS (
            INSERT INTO space_paths (organization_id,workspace_id,scope,path_id,canonical_path)
            SELECT $1,$2,'workspace',gen_random_uuid(),$4 || '/' || lpad(i::text, 4, '0')
            FROM generate_series(1,$5) i RETURNING path_id
         )
         INSERT INTO space_file_versions
            (organization_id,workspace_id,scope,path_id,version_id,storage_key,size_bytes,sha256,content_type,created_by_account_id)
         SELECT $1,$2,'workspace',path_id,gen_random_uuid(),gen_random_uuid()::text,1,repeat('0',64),'text/plain',$3
         FROM paths",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(account)
    .bind(root)
    .bind(count)
    .execute(&mut *db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE space_paths p SET revision = 1, current_version_id = v.version_id
         FROM space_file_versions v WHERE
             (p.organization_id,p.workspace_id,p.path_id) = (v.organization_id,v.workspace_id,v.path_id)
             AND (p.organization_id,p.workspace_id)=($1,$2) AND p.current_version_id IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .execute(db)
    .await
    .unwrap();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one fenced source selection and pinning transaction"
)]
async fn workspace_source_checks_full_tree_explicit_paths_and_pins() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let scope = f.scope;
    let root = tempfile::tempdir().unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(browser::secret(url)),
        storage: Some(PayloadStorage::Local(root.path().into())),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    let files = built.files.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    seed(&mut tx, scope, f.account, "site", 1000).await;
    seed(&mut tx, scope, f.account, "site-old", 1).await;
    let tree = uri(scope, "site/");
    let initial = files
        .workspace_source_in(&mut tx, scope, WorkspaceSource::Tree(&tree), 1000, None)
        .await
        .unwrap();
    assert_eq!(initial.len(), 1000);
    assert_eq!(initial.first().unwrap().0.canonical_path, "site/0001");
    assert_eq!(initial.last().unwrap().0.canonical_path, "site/1000");
    assert!(
        initial
            .iter()
            .all(|(_, version)| version.read_pinned_until.is_none())
    );
    for limit in [0, 999, 1001] {
        assert!(matches!(
            files
                .workspace_source_in(&mut tx, scope, WorkspaceSource::Tree("site"), limit, None)
                .await,
            Err(FileError::Invalid(_))
        ));
    }
    let paths = [uri(scope, "site/1000"), "site/0001".into()];
    let exact = files
        .workspace_source_in(
            &mut tx,
            scope,
            WorkspaceSource::Paths(&paths),
            1000,
            Some(Duration::minutes(15)),
        )
        .await
        .unwrap();
    assert_eq!(exact[0].1.version_id, initial[0].1.version_id);
    assert_eq!(exact[1].1.version_id, initial[999].1.version_id);
    assert!(
        exact
            .iter()
            .all(|(_, version)| version.read_pinned_until.is_some())
    );
    for paths in [
        &[][..],
        &[uri(scope, "site/%30%30%30%31"), "site/0001".into()],
    ] {
        assert!(matches!(
            files
                .workspace_source_in(&mut tx, scope, WorkspaceSource::Paths(paths), 1000, None)
                .await,
            Err(FileError::Invalid(_))
        ));
    }
    for ttl in [Duration::ZERO, Duration::seconds(-1), Duration::minutes(16)] {
        assert!(matches!(
            files
                .workspace_source_in(
                    &mut tx,
                    scope,
                    WorkspaceSource::Paths(&paths),
                    1000,
                    Some(ttl)
                )
                .await,
            Err(FileError::Invalid(_))
        ));
    }
    assert!(matches!(
        files
            .workspace_source_in(
                &mut tx,
                scope,
                WorkspaceSource::Paths(&["site/unknown".into()]),
                1000,
                None
            )
            .await,
        Err(FileError::NotFound)
    ));
    let queued = &initial[500].1;
    sqlx::query("INSERT INTO blob_gc_jobs (organization_id,workspace_id,storage_key,not_before) VALUES ($1,$2,$3,clock_timestamp())")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(&queued.storage_key).execute(&mut *tx).await.unwrap();
    assert!(matches!(
        files
            .workspace_source_in(
                &mut tx,
                scope,
                WorkspaceSource::Paths(&["site/0501".into()]),
                1000,
                Some(Duration::minutes(1))
            )
            .await,
        Err(FileError::NotFound)
    ));
    let pinned: Option<OffsetDateTime> = sqlx::query_scalar(
        "SELECT read_pinned_until FROM space_file_versions WHERE storage_key=$1",
    )
    .bind(&queued.storage_key)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(pinned.is_none());
    sqlx::query("DELETE FROM blob_gc_jobs WHERE storage_key=$1")
        .bind(&queued.storage_key)
        .execute(&mut *tx)
        .await
        .unwrap();
    seed(&mut tx, scope, f.account, "site/new", 1).await;
    assert!(matches!(
        files
            .workspace_source_in(&mut tx, scope, WorkspaceSource::Tree("site"), 1000, None)
            .await,
        Err(FileError::Invalid(_))
    ));
    tx.commit().await.unwrap();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one source snapshot across changes to its selected paths"
)]
async fn workspace_source_finalize_reads_added_removed_and_replaced_versions() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let root = tempfile::tempdir().unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(browser::secret(url)),
        storage: Some(PayloadStorage::Local(root.path().into())),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    let files = built.files.unwrap();
    let first = publish_local(&files, &f, root.path(), "site/index.html", b"first").await;
    let scope = f.scope;
    let candidates = [
        "site/style.css".into(),
        "site/index.html".into(),
        uri(scope, "site/index.html"),
        "site/missing.html".into(),
    ];
    let resolve = || async {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        let paths = files
            .workspace_source_in(
                &mut tx,
                scope,
                WorkspaceSource::ExistingPaths(&candidates),
                2,
                None,
            )
            .await
            .unwrap();
        assert!(
            files
                .workspace_source_in(
                    &mut tx,
                    scope,
                    WorkspaceSource::ExistingPaths(&["missing".into()]),
                    1,
                    None,
                )
                .await
                .unwrap()
                .is_empty()
        );
        if paths.len() == 2 {
            assert!(matches!(
                files
                    .workspace_source_in(
                        &mut tx,
                        scope,
                        WorkspaceSource::ExistingPaths(&candidates),
                        1,
                        None,
                    )
                    .await,
                Err(FileError::Invalid(_))
            ));
        }
        tx.commit().await.unwrap();
        paths
            .into_iter()
            .map(|(path, version)| (path.canonical_path, version.version_id))
            .collect::<Vec<_>>()
    };
    let initial = resolve().await;
    assert_eq!(initial, [("site/index.html".into(), first.version_id)]);
    let added = publish_local(&files, &f, root.path(), "site/style.css", b"css").await;
    assert_eq!(
        resolve().await,
        [
            initial[0].clone(),
            ("site/style.css".into(), added.version_id)
        ]
    );
    files
        .delete_path(f.caller(), scope, &uri(scope, "site/index.html"), 1)
        .await
        .unwrap();
    assert_eq!(
        resolve().await,
        [("site/style.css".into(), added.version_id)]
    );
    let intent = reserve(
        &files,
        f.caller(),
        scope,
        "site/style.css",
        1,
        "new-style",
        b"changed",
    )
    .await;
    local_write(root.path(), &intent, b"changed").await;
    let updated = files
        .publish_upload_intent(f.caller(), scope, intent.intent_id)
        .await
        .unwrap();
    assert_ne!(added.version_id, updated.version_id);
    assert_eq!(
        resolve().await,
        [("site/style.css".into(), updated.version_id)]
    );
}
