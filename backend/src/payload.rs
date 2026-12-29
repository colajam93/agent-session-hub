use std::sync::RwLock;

use chrono::TimeZone;
use serde::Serialize;

use crate::agents::claude::live::LiveProbe;
use crate::agents::{codex, Agent, Host, RateLimits, SessionStatus, Tokens};
use crate::cache::ParseCache;
use crate::config::Config;

#[derive(Serialize)]
pub struct Payload {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_usage: Option<RateLimits>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_usage: Option<RateLimits>,
    pub generated: String,
    pub total: u64,
    pub cleanup_days: i64,
    pub can_terminal: bool,
    pub projects: Vec<Project>,
}

#[derive(Serialize)]
pub struct Project {
    pub path: String,
    pub count: u64,
    pub last: String,
    pub last_ts: f64,
    pub search: String,
    pub sessions: Vec<SessionOut>,
}

#[derive(Serialize)]
pub struct SessionOut {
    pub id: String,
    pub agent: Agent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<Host>,
    pub title: String,
    pub live: Option<bool>,
    pub live_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<SessionStatus>,
    pub time: String,
    pub expires: Option<String>,
    pub expire_days: Option<i64>,
    pub messages: u64,
    pub size: String,
    pub branch: String,
    pub model: String,
    pub tokens: Option<Tokens>,
    pub resume: String,
    pub search: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<ForkedFromOut>,
}

#[derive(Serialize)]
pub struct ForkedFromOut {
    pub id: String,
    pub inherited: u64,
    pub branch_point: String,
}

pub fn fmt_ts(ts: f64, tz: &Option<chrono_tz::Tz>, fmt: &str) -> String {
    let secs = ts.floor() as i64;
    match tz {
        Some(z) => z
            .timestamp_opt(secs, 0)
            .single()
            .map(|d| d.format(fmt).to_string())
            .unwrap_or_default(),
        None => chrono::Local
            .timestamp_opt(secs, 0)
            .single()
            .map(|d| d.format(fmt).to_string())
            .unwrap_or_default(),
    }
}

pub fn fmt_time(ts: f64, tz: &Option<chrono_tz::Tz>) -> String {
    fmt_ts(ts, tz, "%Y-%m-%d %H:%M")
}

pub fn fmt_size(mut n: f64) -> String {
    for unit in ["B", "KB", "MB", "GB"] {
        if n < 1024.0 {
            return if unit == "B" {
                format!("{n:.0}{unit}")
            } else {
                format!("{n:.1}{unit}")
            };
        }
        n /= 1024.0;
    }
    format!("{n:.1}TB")
}

pub fn shlex_quote(s: &str) -> String {
    let safe = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@+=:,./-".contains(c));
    if safe {
        return s.to_string();
    }
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\'' => out.push_str(r"'\''"),
            '\\' => out.push_str(r"'\\'"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

pub fn ps_quote(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

pub fn build_payload(
    cfg: &Config,
    cache: &RwLock<ParseCache<crate::agents::claude::parse::ParsedSession>>,
    codex_cache: &RwLock<ParseCache<codex::Parsed>>,
    probe: &dyn LiveProbe,
) -> Payload {
    let mut out = if cfg.agent == Some(Agent::Codex) {
        Payload {
            agent: cfg.agent,
            claude_usage: None,
            codex_usage: None,
            generated: fmt_ts(cfg.now_ts(), &cfg.tz, "%Y-%m-%d %H:%M:%S"),
            total: 0,
            cleanup_days: crate::agents::claude::load_cleanup_days(&cfg.settings_path),
            can_terminal: cfg.can_terminal,
            projects: Vec::new(),
        }
    } else {
        crate::agents::claude::build_payload(cfg, cache, probe)
    };
    if cfg.agent != Some(Agent::Claude) {
        let (projects, usage) = codex::projects_with_usage(cfg, codex_cache);
        out.projects.extend(projects);
        out.codex_usage = usage;
    }
    out.projects.sort_by(|a, b| b.last_ts.total_cmp(&a.last_ts));
    out.total = out.projects.iter().map(|p| p.count).sum();
    out
}
