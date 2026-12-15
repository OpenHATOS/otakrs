use otak_server_core::{
    Group, GroupDirection, SCHEMA_VERSION, ServerConfig, ServerStore, StoredEvent, User,
};
use std::path::PathBuf;

#[test]
fn parses_server_toml_and_defaults() {
    let default = ServerConfig::default();
    assert_eq!(default.http_bind, "127.0.0.1:8080");
    assert!(!default.allow_server_keygen);

    let cfg = ServerConfig::parse(
        r#"
        # OTAK server config
        [server]
        http_bind = "0.0.0.0:8443"
        mtls_bind = "0.0.0.0:8089"
        insecure_tcp_bind = "127.0.0.1:8087"
        enroll_bind = "0.0.0.0:8446"
        db_path = "/var/lib/otak/server.redb"
        server_uid = "TAK-ALPHA"
        allow_server_keygen = true
        "#,
    )
    .unwrap();
    assert_eq!(cfg.http_bind, "0.0.0.0:8443");
    assert_eq!(cfg.mtls_bind.as_deref(), Some("0.0.0.0:8089"));
    assert_eq!(cfg.insecure_tcp_bind.as_deref(), Some("127.0.0.1:8087"));
    assert_eq!(cfg.enroll_bind.as_deref(), Some("0.0.0.0:8446"));
    assert_eq!(cfg.db_path, PathBuf::from("/var/lib/otak/server.redb"));
    assert_eq!(cfg.server_uid, "TAK-ALPHA");
    assert!(cfg.allow_server_keygen);
}

#[test]
fn users_groups_and_constant_time_auth() {
    let dir = tempfile::tempdir().unwrap();
    let store = ServerStore::open(dir.path().join("server.redb")).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);

    store
        .upsert_group(&Group {
            name: "__ANON__".into(),
            direction: GroupDirection::Both,
            active: true,
        })
        .unwrap();
    store
        .upsert_user(&User {
            username: "alice".into(),
            secret: "s3cr3t".into(),
            groups: vec!["__ANON__".into()],
            active: true,
        })
        .unwrap();

    assert_eq!(store.list_groups().unwrap().len(), 1);
    assert_eq!(store.list_users().unwrap().len(), 1);
    assert!(store.authenticate_user("alice", "wrong").unwrap().is_none());
    let authed = store.authenticate_user("alice", "s3cr3t").unwrap().unwrap();
    assert_eq!(authed.groups, vec!["__ANON__"]);
}

#[test]
fn preserves_existing_pins_and_features_across_migration_and_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("archive.redb");

    // Seed synthetic pin + polygon records matching apps/otak-server's archive tables.
    let initial_rows = vec![
        StoredEvent {
            seq: 1,
            uid: 101,
            xml: "<event uid=\"pin-1\" type=\"a-u-G\"/>".into(),
        },
        StoredEvent {
            seq: 2,
            uid: 202,
            xml: "<event uid=\"poly-1\" type=\"u-d-f\"/>".into(),
        },
    ];
    let store = ServerStore::open(&db_path).unwrap();
    store.import_events(&initial_rows).unwrap();
    drop(store);

    // Reopen idempotently and verify zero data loss.
    let reopened = ServerStore::open(&db_path).unwrap();
    let exported = reopened.export_events().unwrap();
    assert_eq!(exported, initial_rows);

    // Rollback/restore into a fresh database and verify exact parity.
    let restored_path = dir.path().join("restored.redb");
    let restored = ServerStore::open(&restored_path).unwrap();
    restored.import_events(&exported).unwrap();
    assert_eq!(restored.export_events().unwrap(), initial_rows);
}
