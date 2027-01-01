//! Local storage. Activity is stored as one row per (tool, minute):
//! a minute counts once for a tool however many sources (window focus,
//! session logs) saw it, which is how the two sources are combined
//! without double counting.

use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS minutes(
           tool TEXT NOT NULL,
           minute INTEGER NOT NULL,
           PRIMARY KEY(tool, minute)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )?;
    Ok(c)
}

/// Marks every minute from `from` to `to` (inclusive, epoch minutes) as active.
pub fn mark_spans(c: &mut Connection, tool: &str, spans: &[(i64, i64)]) -> rusqlite::Result<()> {
    if spans.is_empty() {
        return Ok(());
    }
    let tx = c.transaction()?;
    {
        let mut st = tx.prepare_cached("INSERT OR IGNORE INTO minutes(tool, minute) VALUES (?1, ?2)")?;
        for &(from, to) in spans {
            for m in from..=to {
                st.execute(params![tool, m])?;
            }
        }
    }
    tx.commit()
}

pub fn get_meta(c: &Connection, key: &str) -> Option<String> {
    c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

pub fn set_meta(c: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Minutes per tool for each local date between `from` and `to` (YYYY-MM-DD, inclusive).
pub fn days(c: &Connection, from: &str, to: &str) -> rusqlite::Result<Vec<(String, i64, i64, i64)>> {
    let mut st = c.prepare(
        "SELECT date(minute * 60, 'unixepoch', 'localtime') AS d,
                SUM(tool = 'claude'), SUM(tool = 'opencode'),
                SUM(tool = 'grokbot')
         FROM minutes
         WHERE d BETWEEN ?1 AND ?2
         GROUP BY d ORDER BY d",
    )?;
    let rows = st.query_map(params![from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    rows.collect()
}

pub fn first_day(c: &Connection) -> Option<String> {
    c.query_row(
        "SELECT date(MIN(minute) * 60, 'unixepoch', 'localtime') FROM minutes",
        [],
        |r| r.get::<_, Option<String>>(0),
    )
    .ok()
    .flatten()
}
