//! The cell a stair or ladder lands in (`location_connections.landing_x` and
//! `landing_y`): a database at a newer migration opens with or without the
//! columns, because the engine reads and writes neither, and one that declares
//! them any other way is still refused.

use renderedstep_engine::engine::{Engine, Error};
use std::path::Path;

const ADD_LANDING: &str = r#"ALTER TABLE "location_connections" ADD "landing_x" integer;
ALTER TABLE "location_connections" ADD "landing_y" integer;"#;

/// The world at a migration newer than the engine's, with `sql` run over it.
fn migrated(sql: &str) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let world = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/worlds/the-quay-house.sql"),
    )
    .expect("a world fixture");
    conn.execute_batch(&world).unwrap();
    conn.execute_batch(sql).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (version) VALUES ('29990101000000')",
        [],
    )
    .unwrap();
    conn
}

#[test]
fn a_newer_database_opens_with_or_without_the_landing_columns() {
    assert!(Engine::from_connection(migrated("")).is_ok());
    assert!(Engine::from_connection(migrated(ADD_LANDING)).is_ok());
}

#[test]
fn a_landing_column_declared_another_way_is_refused() {
    let sql = r#"ALTER TABLE "location_connections" ADD "landing_x" text;"#;
    match Engine::from_connection(migrated(sql)) {
        Err(Error::SchemaChanged { differences, .. }) => assert_eq!(
            differences,
            ["found column location_connections.landing_x text pk=0"]
        ),
        other => panic!("expected a changed schema, got {:?}", other.err()),
    }
}
