//! Reads the tools' own session history and turns it into active minutes.
//!
//! - Claude Code: every line of ~/.claude/projects/**/*.jsonl has a top-level
//!   "timestamp". Files are read incrementally from the last byte offset.
//! - OpenCode: ~/.local/share/opencode/opencode.db (read-only); every message
//!   part has a `time_created` in epoch milliseconds.
//!
//! Two events less than GAP_MS apart are treated as one continuous stretch of
//! work, so the minutes between them count too.

use crate::db;
use rusqlite::{Connection, OpenFlags};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const GAP_MS: i64 = 5 * 60_000;
const MIN_VALID_MS: i64 = 1_577_836_800_000; // 2020-01-01

/// Turns event times into minute spans, continuing from `last` (the previous
/// newest event, or 0). Returns the spans and the new newest event.
fn to_spans(last: i64, ts: &mut [i64]) -> (Vec<(i64, i64)>, i64) {
    ts.sort_unstable();
    let now = chrono::Utc::now().timestamp_millis();
    let mut out = Vec::new();
    let mut last = last;
    for &t in ts.iter() {
        if t < MIN_VALID_MS || t > now + 60_000 {
            continue;
        }
        let m = t / 60_000;
        if last > 0 && t >= last && t - last <= GAP_MS {
            out.push((last / 60_000, m));
        } else {
            out.push((m, m));
        }
        last = last.max(t);
    }
    (out, last)
}

fn parse_cursor(v: Option<String>) -> (u64, i64) {
    let v = v.unwrap_or_default();
    let mut it = v.split('|');
    let off = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let last = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (off, last)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

pub fn scan_claude(db: &Mutex<Connection>) {
    let Some(home) = dirs::home_dir() else { return };
    let mut files = Vec::new();
    walk(&home.join(".claude").join("projects"), &mut files);

    for f in files {
        let key = format!("claude:{}", f.display());
        let (mut off, last) = parse_cursor(db::get_meta(&db.lock().unwrap(), &key));
        let Ok(meta) = fs::metadata(&f) else { continue };
        let len = meta.len();
        if len < off {
            off = 0; // file was rewritten
        }
        if len == off {
            continue;
        }
        let Ok(mut file) = File::open(&f) else { continue };
        if file.seek(SeekFrom::Start(off)).is_err() {
            continue;
        }
        let mut buf = Vec::with_capacity((len - off) as usize);
        if file.read_to_end(&mut buf).is_err() {
            continue;
        }
        // Only complete lines; a line still being written is read next time.
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else { continue };
        let mut ts: Vec<i64> = buf[..end]
            .split(|&b| b == b'\n')
            .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
            .filter_map(|v| {
                let s = v.get("timestamp")?.as_str()?.to_owned();
                chrono::DateTime::parse_from_rfc3339(&s).ok().map(|d| d.timestamp_millis())
            })
            .collect();
        let (spans, new_last) = to_spans(last, &mut ts);
        let mut c = db.lock().unwrap();
        if db::mark_spans(&mut c, "claude", &spans).is_ok() {
            let _ = db::set_meta(&c, &key, &format!("{}|{}", off + end as u64 + 1, new_last));
        }
    }
}

fn opencode_db_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")))?;
    let p = base.join("opencode").join("opencode.db");
    p.exists().then_some(p)
}

pub fn scan_opencode(db: &Mutex<Connection>) {
    let Some(path) = opencode_db_path() else { return };
    let Ok(src) = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else {
        return;
    };
    let _ = src.busy_timeout(Duration::from_secs(2));
    let last: i64 = db::get_meta(&db.lock().unwrap(), "opencode:last")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut ts: Vec<i64> = match src.prepare("SELECT time_created FROM part WHERE time_created > ?1 ORDER BY time_created") {
        Ok(mut st) => match st.query_map([last], |r| r.get(0)) {
            Ok(rows) => rows.flatten().collect(),
            Err(_) => return,
        },
        Err(_) => return,
    };
    if ts.is_empty() {
        return;
    }
    let (spans, new_last) = to_spans(last, &mut ts);
    let mut c = db.lock().unwrap();
    if db::mark_spans(&mut c, "opencode", &spans).is_ok() {
        let _ = db::set_meta(&c, "opencode:last", &new_last.to_string());
    }
}

pub fn scan_all(db: &Mutex<Connection>) {
    scan_claude(db);
    scan_opencode(db);
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_797_000_000_000 - 1_797_000_000_000 % 60_000; // a minute boundary in Dec 2026

    #[test]
    fn close_events_fill_the_minutes_between() {
        let mut ts = vec![T0, T0 + 4 * 60_000];
        let (spans, last) = to_spans(0, &mut ts);
        assert_eq!(spans, vec![(T0 / 60_000, T0 / 60_000), (T0 / 60_000, T0 / 60_000 + 4)]);
        assert_eq!(last, T0 + 4 * 60_000);
    }

    #[test]
    fn far_apart_events_count_only_their_own_minute() {
        let mut ts = vec![T0, T0 + 30 * 60_000];
        let (spans, _) = to_spans(0, &mut ts);
        assert_eq!(spans[1], (T0 / 60_000 + 30, T0 / 60_000 + 30));
    }

    #[test]
    fn continues_from_previous_scan() {
        let mut ts = vec![T0 + 2 * 60_000];
        let (spans, _) = to_spans(T0, &mut ts);
        assert_eq!(spans, vec![(T0 / 60_000, T0 / 60_000 + 2)]);
    }

    #[test]
    fn ignores_bogus_times() {
        let mut ts = vec![0, 42, i64::MAX / 2];
        let (spans, last) = to_spans(0, &mut ts);
        assert!(spans.is_empty());
        assert_eq!(last, 0);
    }
}
