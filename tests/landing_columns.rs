//! The cells a stair or ladder lands in (`location_connections.landing_x` and
//! `landing_y`) and a way out of a lone room opens at (`door_wall`, `door_x`,
//! `door_y`): a database at a newer migration opens with or without the
//! columns, because the engine reads them where they are there, and one that
//! declares them any other way is still refused.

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

const ADD_DOOR: &str = r#"ALTER TABLE "location_connections" ADD "door_wall" varchar;
ALTER TABLE "location_connections" ADD "door_x" integer;
ALTER TABLE "location_connections" ADD "door_y" integer;"#;

#[test]
fn a_newer_database_opens_with_or_without_the_door_columns() {
    assert!(Engine::from_connection(migrated("")).is_ok());
    assert!(Engine::from_connection(migrated(ADD_DOOR)).is_ok());
}

#[test]
fn a_door_column_declared_another_way_is_refused() {
    let sql = r#"ALTER TABLE "location_connections" ADD "door_x" text;"#;
    match Engine::from_connection(migrated(sql)) {
        Err(Error::SchemaChanged { differences, .. }) => assert_eq!(
            differences,
            ["found column location_connections.door_x text pk=0"]
        ),
        other => panic!("expected a changed schema, got {:?}", other.err()),
    }
}
