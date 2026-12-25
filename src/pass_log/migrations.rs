use crate::{AppResult, errors::AppError};
use rusqlite::{Connection, Result, params};

type Migration = fn(&Connection) -> Result<()>;

const MIGRATIONS: &[Migration] = &[create_base_schema, add_telemetry_columns];

const BASE_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS aircraft (
        icao INTEGER PRIMARY KEY NOT NULL
    );
    CREATE TABLE IF NOT EXISTS passes (
        id         INTEGER PRIMARY KEY NOT NULL,
        icao       INTEGER NOT NULL REFERENCES aircraft (icao),
        started_at TEXT    NOT NULL,
        ended_at   TEXT    NOT NULL
    );
    CREATE INDEX IF NOT EXISTS passes_icao ON passes (icao);
    CREATE TABLE IF NOT EXISTS fix_roles (
        id   INTEGER PRIMARY KEY NOT NULL,
        name TEXT    NOT NULL UNIQUE
    );
    INSERT OR IGNORE INTO fix_roles (id, name) VALUES (1, 'first'), (2, 'last');
    CREATE TABLE IF NOT EXISTS pass_fixes (
        pass_id     INTEGER NOT NULL REFERENCES passes (id),
        role_id     INTEGER NOT NULL REFERENCES fix_roles (id),
        observed_at TEXT    NOT NULL,
        lat         REAL    NOT NULL,
        lon         REAL    NOT NULL,
        altitude    INTEGER,
        PRIMARY KEY (pass_id, role_id)
    );
";

const TELEMETRY_COLUMNS: &[(&str, &str)] = &[
    ("altitude_gnss", "INTEGER"),
    ("vrate", "INTEGER"),
    ("track", "INTEGER"),
    ("heading", "INTEGER"),
    ("ground_speed", "INTEGER"),
    ("true_airspeed", "INTEGER"),
    ("indicated_airspeed", "INTEGER"),
    ("mach_number", "REAL"),
    ("temperature", "REAL"),
    ("wind_speed", "INTEGER"),
    ("wind_direction", "INTEGER"),
    ("humidity", "INTEGER"),
    ("pressure", "INTEGER"),
    ("turbulence", "INTEGER"),
    ("squawk", "INTEGER"),
];

pub(super) fn migrate(connection: &Connection) -> AppResult<()> {
    let current = schema_version(connection)?;
    let latest = MIGRATIONS.len() as i64;
    if current > latest {
        return Err(AppError::UnsupportedSchema {
            found: current,
            supported: latest,
        });
    }

    for (index, migration) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let transaction = connection.unchecked_transaction()?;
        migration(&transaction)?;
        transaction.pragma_update(None, "user_version", index as i64 + 1)?;
        transaction.commit()?;
    }
    Ok(())
}

fn schema_version(connection: &Connection) -> Result<i64> {
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn create_base_schema(connection: &Connection) -> Result<()> {
    connection.execute_batch(BASE_SCHEMA)
}

fn add_telemetry_columns(connection: &Connection) -> Result<()> {
    for (name, column_type) in TELEMETRY_COLUMNS {
        if !column_exists(connection, "pass_fixes", name)? {
            connection.execute_batch(&format!(
                "ALTER TABLE pass_fixes ADD COLUMN {name} {column_type}"
            ))?;
        }
    }
    Ok(())
}

fn column_exists(connection: &Connection, table: &str, column: &str) -> Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        params![table, column],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_version(connection: &Connection) -> i64 {
        schema_version(connection).unwrap()
    }

    fn has_column(connection: &Connection, column: &str) -> bool {
        column_exists(connection, "pass_fixes", column).unwrap()
    }

    #[test]
    fn fresh_database_reaches_latest_version() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();

        assert_eq!(user_version(&connection), MIGRATIONS.len() as i64);
        assert!(has_column(&connection, "wind_speed"));
        assert!(has_column(&connection, "squawk"));
    }

    #[test]
    fn rerunning_migrations_is_a_no_op() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        migrate(&connection).unwrap();

        assert_eq!(user_version(&connection), MIGRATIONS.len() as i64);
    }

    #[test]
    fn upgrades_base_schema_database_in_place() {
        let connection = Connection::open_in_memory().unwrap();
        create_base_schema(&connection).unwrap();
        connection
            .execute_batch("INSERT INTO aircraft (icao) VALUES (1); INSERT INTO passes (icao, started_at, ended_at) VALUES (1, 'a', 'b');")
            .unwrap();
        assert!(!has_column(&connection, "temperature"));

        migrate(&connection).unwrap();

        assert_eq!(user_version(&connection), MIGRATIONS.len() as i64);
        assert!(has_column(&connection, "temperature"));
        let passes: i64 = connection
            .query_row("SELECT COUNT(*) FROM passes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(passes, 1);
    }

    #[test]
    fn adopts_unversioned_database_that_already_has_columns() {
        let connection = Connection::open_in_memory().unwrap();
        create_base_schema(&connection).unwrap();
        add_telemetry_columns(&connection).unwrap();
        assert_eq!(user_version(&connection), 0);

        migrate(&connection).unwrap();

        assert_eq!(user_version(&connection), MIGRATIONS.len() as i64);
    }

    #[test]
    fn refuses_database_from_newer_binary() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "user_version", MIGRATIONS.len() as i64 + 1)
            .unwrap();

        assert!(migrate(&connection).is_err());
    }
}
