use crate::{AppResult, Plane};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params, types::Type};
use std::{collections::HashMap, path::Path};

mod migrations;

const FIRST_FIX_ROLE: i64 = 1;
const LAST_FIX_ROLE: i64 = 2;
const PASS_GAP_SECONDS: i64 = 15 * 60;

const INSERT_AIRCRAFT: &str = "INSERT OR IGNORE INTO aircraft (icao) VALUES (?1)";
const INSERT_PASS: &str = "INSERT INTO passes (icao, started_at, ended_at) VALUES (?1, ?2, ?2)";
const TOUCH_PASS: &str = "UPDATE passes SET ended_at = ?2 WHERE id = ?1";
const LATEST_PASS: &str = "
    SELECT id, started_at, ended_at FROM passes
    WHERE icao = ?1 ORDER BY ended_at DESC LIMIT 1";
const LAST_FIX_TIME: &str =
    "SELECT observed_at FROM pass_fixes WHERE pass_id = ?1 AND role_id = ?2";
const HAS_FIRST_FIX: &str =
    "SELECT EXISTS (SELECT 1 FROM pass_fixes WHERE pass_id = ?1 AND role_id = ?2)";

const INSERT_FIRST_FIX: &str = "
    INSERT OR IGNORE INTO pass_fixes (
        pass_id, role_id, observed_at, lat, lon, altitude, altitude_gnss, vrate, track,
        heading, ground_speed, true_airspeed, indicated_airspeed, mach_number, temperature,
        wind_speed, wind_direction, humidity, pressure, turbulence, squawk
    ) VALUES (
        :pass_id, :role_id, :observed_at, :lat, :lon, :altitude, :altitude_gnss, :vrate, :track,
        :heading, :ground_speed, :true_airspeed, :indicated_airspeed, :mach_number, :temperature,
        :wind_speed, :wind_direction, :humidity, :pressure, :turbulence, :squawk
    )";

const UPSERT_LAST_FIX: &str = "
    INSERT INTO pass_fixes (
        pass_id, role_id, observed_at, lat, lon, altitude, altitude_gnss, vrate, track,
        heading, ground_speed, true_airspeed, indicated_airspeed, mach_number, temperature,
        wind_speed, wind_direction, humidity, pressure, turbulence, squawk
    ) VALUES (
        :pass_id, :role_id, :observed_at, :lat, :lon, :altitude, :altitude_gnss, :vrate, :track,
        :heading, :ground_speed, :true_airspeed, :indicated_airspeed, :mach_number, :temperature,
        :wind_speed, :wind_direction, :humidity, :pressure, :turbulence, :squawk
    )
    ON CONFLICT (pass_id, role_id) DO UPDATE SET
        observed_at        = excluded.observed_at,
        lat                = excluded.lat,
        lon                = excluded.lon,
        altitude           = excluded.altitude,
        altitude_gnss      = excluded.altitude_gnss,
        vrate              = excluded.vrate,
        track              = excluded.track,
        heading            = excluded.heading,
        ground_speed       = excluded.ground_speed,
        true_airspeed      = excluded.true_airspeed,
        indicated_airspeed = excluded.indicated_airspeed,
        mach_number        = excluded.mach_number,
        temperature        = excluded.temperature,
        wind_speed         = excluded.wind_speed,
        wind_direction     = excluded.wind_direction,
        humidity           = excluded.humidity,
        pressure           = excluded.pressure,
        turbulence         = excluded.turbulence,
        squawk             = excluded.squawk";

#[derive(Clone, Copy)]
struct ActivePass {
    id: i64,
    started_at: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    last_fix_at: Option<DateTime<Utc>>,
    has_first_fix: bool,
}

pub struct PassLog {
    connection: Connection,
    active: HashMap<u32, ActivePass>,
}

impl PassLog {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
        )?;
        migrations::migrate(&connection)?;
        Ok(PassLog {
            connection,
            active: HashMap::new(),
        })
    }

    pub fn record(&mut self, plane: &Plane) -> rusqlite::Result<()> {
        let seen_at = plane.timestamp;
        let mut pass = match self.continuing_pass(plane.icao, seen_at)? {
            Some(pass) => pass,
            None => self.start_pass(plane.icao, seen_at)?,
        };

        pass.last_seen = seen_at;
        self.connection
            .prepare_cached(TOUCH_PASS)?
            .execute(params![pass.id, timestamp_text(seen_at)])?;

        if let Some(fix_at) = plane.position_timestamp
            && fix_at >= pass.started_at
            && pass.last_fix_at != Some(fix_at)
        {
            self.write_fix(&mut pass, plane, fix_at)?;
        }

        self.active.insert(plane.icao, pass);
        Ok(())
    }

    fn continuing_pass(
        &self,
        icao: u32,
        seen_at: DateTime<Utc>,
    ) -> rusqlite::Result<Option<ActivePass>> {
        if let Some(pass) = self.active.get(&icao).copied() {
            return Ok(within_gap(pass.last_seen, seen_at).then_some(pass));
        }
        self.resume_latest_pass(icao, seen_at)
    }

    fn resume_latest_pass(
        &self,
        icao: u32,
        seen_at: DateTime<Utc>,
    ) -> rusqlite::Result<Option<ActivePass>> {
        let latest = self
            .connection
            .prepare_cached(LATEST_PASS)?
            .query_row(params![icao], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    parse_column(row, 1)?,
                    parse_column(row, 2)?,
                ))
            })
            .optional()?;

        let Some((id, started_at, last_seen)) = latest else {
            return Ok(None);
        };
        if !within_gap(last_seen, seen_at) {
            return Ok(None);
        }

        let last_fix_at = self
            .connection
            .prepare_cached(LAST_FIX_TIME)?
            .query_row(params![id, LAST_FIX_ROLE], |row| parse_column(row, 0))
            .optional()?;
        let has_first_fix = self
            .connection
            .prepare_cached(HAS_FIRST_FIX)?
            .query_row(params![id, FIRST_FIX_ROLE], |row| row.get(0))?;

        Ok(Some(ActivePass {
            id,
            started_at,
            last_seen,
            last_fix_at,
            has_first_fix,
        }))
    }

    fn start_pass(&self, icao: u32, seen_at: DateTime<Utc>) -> rusqlite::Result<ActivePass> {
        self.connection
            .prepare_cached(INSERT_AIRCRAFT)?
            .execute(params![icao])?;
        self.connection
            .prepare_cached(INSERT_PASS)?
            .execute(params![icao, timestamp_text(seen_at)])?;

        Ok(ActivePass {
            id: self.connection.last_insert_rowid(),
            started_at: seen_at,
            last_seen: seen_at,
            last_fix_at: None,
            has_first_fix: false,
        })
    }

    fn write_fix(
        &self,
        pass: &mut ActivePass,
        plane: &Plane,
        fix_at: DateTime<Utc>,
    ) -> rusqlite::Result<()> {
        let observed_at = timestamp_text(fix_at);
        let wind = plane.wind;

        let fix = named_params! {
            ":pass_id": pass.id,
            ":observed_at": observed_at,
            ":lat": plane.lat,
            ":lon": plane.lon,
            ":altitude": plane.altitude.map(i64::from),
            ":altitude_gnss": plane.altitude_gnss.map(i64::from),
            ":vrate": plane.vrate.map(i64::from),
            ":track": plane.track.map(i64::from),
            ":heading": plane.heading.map(i64::from),
            ":ground_speed": plane.grspeed.map(i64::from),
            ":true_airspeed": plane.true_airspeed.map(i64::from),
            ":indicated_airspeed": plane.indicated_airspeed.map(i64::from),
            ":mach_number": plane.mach_number,
            ":temperature": plane.temperature,
            ":wind_speed": wind.map(|(speed, _)| i64::from(speed)),
            ":wind_direction": wind.map(|(_, direction)| i64::from(direction)),
            ":humidity": plane.humidity.map(i64::from),
            ":pressure": plane.pressure.map(i64::from),
            ":turbulence": plane.turbulence.map(i64::from),
            ":squawk": plane.squawk.map(i64::from),
        };

        if !pass.has_first_fix {
            let mut first = fix.to_vec();
            first.push((":role_id", &FIRST_FIX_ROLE));
            self.connection
                .prepare_cached(INSERT_FIRST_FIX)?
                .execute(first.as_slice())?;
            pass.has_first_fix = true;
        }

        let mut last = fix.to_vec();
        last.push((":role_id", &LAST_FIX_ROLE));
        self.connection
            .prepare_cached(UPSERT_LAST_FIX)?
            .execute(last.as_slice())?;

        pass.last_fix_at = Some(fix_at);
        Ok(())
    }
}

fn within_gap(last_seen: DateTime<Utc>, seen_at: DateTime<Utc>) -> bool {
    seen_at - last_seen <= Duration::seconds(PASS_GAP_SECONDS)
}

fn parse_column(row: &Row<'_>, index: usize) -> rusqlite::Result<DateTime<Utc>> {
    let text: String = row.get(index)?;
    DateTime::parse_from_rfc3339(&text)
        .map(|at| at.with_timezone(&Utc))
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(e)))
}

fn timestamp_text(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(log: &PassLog, table: &str) -> i64 {
        log.connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn sighting(icao: u32, at: DateTime<Utc>) -> Plane {
        let mut plane = Plane::new();
        plane.icao = icao;
        plane.lat = 52.0;
        plane.lon = -8.0;
        plane.timestamp = at;
        plane.position_timestamp = Some(at);
        plane
    }

    fn temp_db_path(name: &str) -> std::path::PathBuf {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or_default();
        std::env::temp_dir().join(format!("squitterator-{name}-{nanos}.db"))
    }

    #[test]
    fn contact_within_fifteen_minutes_continues_pass() {
        let mut log = PassLog::open(":memory:").unwrap();
        let start = Utc::now();
        log.record(&sighting(0xABC123, start)).unwrap();
        log.record(&sighting(0xABC123, start + Duration::minutes(14)))
            .unwrap();

        assert_eq!(count(&log, "passes"), 1);
    }

    #[test]
    fn contact_after_fifteen_minutes_starts_new_pass() {
        let mut log = PassLog::open(":memory:").unwrap();
        let start = Utc::now();
        let mut plane = sighting(0xABC123, start);
        log.record(&plane).unwrap();

        plane.timestamp = start + Duration::minutes(16);
        plane.position_timestamp = Some(plane.timestamp);
        plane.lat = 51.5;
        log.record(&plane).unwrap();

        assert_eq!(count(&log, "aircraft"), 1);
        assert_eq!(count(&log, "passes"), 2);
        assert_eq!(count(&log, "pass_fixes"), 4);
    }

    #[test]
    fn last_fix_is_updated_within_pass() {
        let mut log = PassLog::open(":memory:").unwrap();
        let start = Utc::now();
        log.record(&sighting(0xABC123, start)).unwrap();

        let mut later = sighting(0xABC123, start + Duration::minutes(5));
        later.lat = 51.5;
        log.record(&later).unwrap();

        assert_eq!(count(&log, "passes"), 1);
        assert_eq!(count(&log, "pass_fixes"), 2);
        let last_lat: f64 = log
            .connection
            .query_row(
                "SELECT lat FROM pass_fixes WHERE role_id = ?1",
                [LAST_FIX_ROLE],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(last_lat, 51.5);
    }

    #[test]
    fn stale_position_before_pass_is_not_recorded() {
        let mut log = PassLog::open(":memory:").unwrap();
        let start = Utc::now();
        let mut plane = Plane::new();
        plane.icao = 0x111111;
        plane.position_timestamp = Some(start - Duration::seconds(500));
        plane.timestamp = start;
        log.record(&plane).unwrap();

        assert_eq!(count(&log, "passes"), 1);
        assert_eq!(count(&log, "pass_fixes"), 0);
    }

    #[test]
    fn pass_continues_across_restart_within_gap() {
        let path = temp_db_path("resume");
        let start = Utc::now();
        {
            let mut log = PassLog::open(&path).unwrap();
            log.record(&sighting(0xABC123, start)).unwrap();
        }
        {
            let mut log = PassLog::open(&path).unwrap();
            log.record(&sighting(0xABC123, start + Duration::minutes(10)))
                .unwrap();
            assert_eq!(count(&log, "passes"), 1);
            assert_eq!(count(&log, "pass_fixes"), 2);
        }
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn restart_after_gap_starts_new_pass() {
        let path = temp_db_path("expired");
        let start = Utc::now();
        {
            let mut log = PassLog::open(&path).unwrap();
            log.record(&sighting(0xABC123, start)).unwrap();
        }
        {
            let mut log = PassLog::open(&path).unwrap();
            log.record(&sighting(0xABC123, start + Duration::minutes(20)))
                .unwrap();
            assert_eq!(count(&log, "passes"), 2);
        }
        std::fs::remove_file(&path).ok();
    }
}
