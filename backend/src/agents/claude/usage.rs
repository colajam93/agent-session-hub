//! Claude Code only hands its rate limits to the `statusLine` command, so
//! `agent-session-hub claude-statusline` runs as that command and saves them.
//!
//! Each session has its own file, so concurrent sessions never overwrite each other.

use std::path::Path;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::agents::{RateLimits, RateWindow};

/// No window outlives the weekly one.
const KEEP: Duration = Duration::from_secs(8 * 24 * 60 * 60);

fn window(v: &Value, window_minutes: u64) -> Option<RateWindow> {
    let used_percent = v["used_percentage"].as_f64()?.clamp(0.0, 100.0);
    let resets_at = v["resets_at"].as_f64()? as i64;
    (resets_at > 0).then_some(RateWindow {
        used_percent,
        window_minutes,
        resets_at,
    })
}

fn parse(input: &Value, now_ms: i64) -> Option<RateLimits> {
    let r = &input["rate_limits"];
    let primary = window(&r["five_hour"], 300);
    let secondary = window(&r["seven_day"], 10080);
    (primary.is_some() || secondary.is_some()).then_some(RateLimits {
        recorded_at: now_ms,
        primary,
        secondary,
    })
}

fn read(path: &Path) -> Option<RateLimits> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Whether `new` says nothing beyond `old`. The status line also runs when an idle
/// session changes mode or a window expires (which only drops that window), and those
/// runs repeat old values that must not look newer than another session's.
fn is_repeat(old: &RateLimits, new: &RateLimits) -> bool {
    (new.primary.is_none() || new.primary == old.primary)
        && (new.secondary.is_none() || new.secondary == old.secondary)
}

/// Save the limits in a status line input and return them.
pub fn record(dir: &Path, input: &Value, now_ms: i64) -> std::io::Result<Option<RateLimits>> {
    let Some(limits) = parse(input, now_ms) else {
        return Ok(None);
    };
    let id = input["session_id"].as_str().unwrap_or("");
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Ok(Some(limits));
    }
    let path = dir.join(format!("{id}.json"));
    if read(&path).is_some_and(|old| is_repeat(&old, &limits)) {
        return Ok(Some(limits));
    }
    std::fs::create_dir_all(dir)?;
    prune(dir);
    let tmp = dir.join(format!("{id}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(&limits)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(Some(limits))
}

fn prune(dir: &Path) {
    let Some(limit) = SystemTime::now().checked_sub(KEEP) else {
        return;
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < limit)
        {
            std::fs::remove_file(entry.path()).ok();
        }
    }
}

/// The most recently changed limits of any session.
pub fn latest(dir: &Path) -> Option<RateLimits> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| read(&p))
        .max_by_key(|r| r.recorded_at)
}

/// The text shown in Claude Code's status line.
pub fn status_text(limits: &RateLimits) -> String {
    [("5時間枠", &limits.primary), ("週間枠", &limits.secondary)]
        .into_iter()
        .filter_map(|(label, w)| {
            let w = w.as_ref()?;
            Some(format!("{label} 残り {:.0}%", 100.0 - w.used_percent))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Entry point of `agent-session-hub claude-statusline`.
pub fn run_statusline(dir: &Path) -> std::io::Result<()> {
    let input: Value = serde_json::from_reader(std::io::stdin().lock())?;
    if let Some(limits) = record(dir, &input, chrono::Utc::now().timestamp_millis())? {
        println!("{}", status_text(&limits));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(id: &str, five: Option<f64>, week: f64) -> Value {
        let mut v = json!({"session_id": id, "rate_limits": {
            "seven_day": {"used_percentage": week, "resets_at": 1738857600}
        }});
        if let Some(five) = five {
            v["rate_limits"]["five_hour"] =
                json!({"used_percentage": five, "resets_at": 1738425600});
        }
        v
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hub-claude-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn repeats_from_an_idle_session_do_not_replace_newer_limits() {
        let dir = tmp("repeat");
        assert!(latest(&dir).is_none());
        record(&dir, &input("a", Some(20.0), 40.0), 1).unwrap();
        record(&dir, &input("b", Some(30.0), 41.0), 2).unwrap();
        record(&dir, &input("a", Some(20.0), 40.0), 3).unwrap();
        record(&dir, &input("a", None, 40.0), 4).unwrap();
        let got = latest(&dir).unwrap();
        assert_eq!(got.recorded_at, 2);
        assert_eq!(got.primary.unwrap().used_percent, 30.0);
        record(&dir, &input("a", Some(35.0), 42.0), 5).unwrap();
        let got = latest(&dir).unwrap();
        assert_eq!(got.recorded_at, 5);
        assert_eq!(got.secondary.unwrap().window_minutes, 10080);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_limits_and_unsafe_ids_write_nothing() {
        let dir = tmp("invalid");
        assert!(record(&dir, &json!({"session_id": "a"}), 1).unwrap().is_none());
        assert!(record(&dir, &input("../a", None, 1.0), 1).unwrap().is_some());
        assert!(!dir.exists());
    }

    #[test]
    fn status_text_shows_what_remains() {
        let l = parse(&input("a", Some(23.5), 41.2), 1).unwrap();
        assert_eq!(status_text(&l), "5時間枠 残り 76% · 週間枠 残り 59%");
        let l = parse(&input("a", None, 41.2), 1).unwrap();
        assert_eq!(status_text(&l), "週間枠 残り 59%");
    }
}
