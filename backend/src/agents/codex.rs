use super::{Agent, ResumeTarget};
use crate::{
    agents::{Preview, Tokens, Turn},
    cache::{resolve_all, ParseCache},
    config::Config,
    payload::{fmt_size, fmt_time, Project, SessionOut},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::RwLock,
    time::SystemTime,
};
const PREVIEW_MAX_CHARS: usize = 1500;

pub fn command(cfg: &Config, id: Option<&str>) -> crate::launch::CommandSpec {
    let mut command = id
        .map(|id| Agent::Codex.resume(id))
        .unwrap_or_else(|| Agent::Codex.start());
    command.env.push((
        "CODEX_HOME".into(),
        std::path::absolute(&cfg.codex_home)
            .unwrap_or_else(|_| cfg.codex_home.clone())
            .to_string_lossy()
            .into_owned(),
    ));
    command
}

pub struct Parsed {
    pub id: String,
    excluded: bool,
    rate_limits: Option<RateLimits>,
    pub cwd: String,
    title: String,
    branch: String,
    model: String,
    mtime: f64,
    size: u64,
    tokens: Option<Tokens>,
    pub preview: Preview,
}

#[derive(Clone, serde::Serialize)]
pub struct RateLimits {
    pub recorded_at: i64,
    pub primary: Option<RateWindow>,
    pub secondary: Option<RateWindow>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RateWindow {
    pub used_percent: f64,
    pub window_minutes: u64,
    pub resets_at: i64,
}

fn rate_window(v: &Value) -> Option<RateWindow> {
    let w: RateWindow = serde_json::from_value(v.clone()).ok()?;
    (w.used_percent.is_finite()
        && (0.0..=100.0).contains(&w.used_percent)
        && w.window_minutes > 0
        && w.resets_at > 0)
        .then_some(w)
}

fn rate_limits(v: &Value) -> Option<RateLimits> {
    let r = &v["payload"]["rate_limits"];
    if r["limit_id"].as_str().is_some_and(|id| id != "codex") {
        return None;
    }
    let primary = rate_window(&r["primary"]);
    let secondary = rate_window(&r["secondary"]);
    if primary.is_none() && secondary.is_none() {
        return None;
    }
    Some(RateLimits {
        recorded_at: chrono::DateTime::parse_from_rfc3339(v["timestamp"].as_str()?)
            .ok()?
            .timestamp_millis(),
        primary,
        secondary,
    })
}

fn string(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").into()
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn scan(dir: &Path, out: &mut Vec<(PathBuf, SystemTime, u64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            scan(&entry.path(), out);
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "jsonl") {
            if let Ok(m) = entry.metadata() {
                if let Ok(t) = m.modified() {
                    out.push((entry.path(), t, m.len()));
                }
            }
        }
    }
}

fn visible_text(p: &Value) -> String {
    p.get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|b| {
            matches!(
                b.get("type").and_then(Value::as_str),
                Some("input_text" | "output_text")
            )
        })
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .filter(|s| {
            if p["role"] == "assistant" {
                return true;
            }
            let s = s.trim_start();
            ![
                "<environment_context>",
                "<permissions instructions>",
                "<skills_instructions>",
                "# AGENTS.md instructions",
                "<INSTRUCTIONS>",
            ]
            .iter()
            .any(|prefix| s.starts_with(prefix))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn usage(v: &Value) -> Tokens {
    let n = |k| v.get(k).and_then(Value::as_i64).unwrap_or(0).max(0);
    let cached = n("cached_input_tokens");
    Tokens {
        input: (n("input_tokens") - cached).max(0),
        output: n("output_tokens"),
        cache_read: cached,
        cache_creation: n("cache_write_input_tokens"),
    }
}

pub fn parse(path: &Path) -> Option<Parsed> {
    let data = std::fs::read(path).ok()?;
    let meta = std::fs::metadata(path).ok()?;
    let mut id = String::new();
    let mut cwd = String::new();
    let mut branch = String::new();
    let mut models = Vec::new();
    let mut tokens = None;
    let mut limits: Option<RateLimits> = None;
    let mut excluded = false;
    let mut turns = Vec::new();
    for line in String::from_utf8_lossy(&data).lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let p = &v["payload"];
        match v["type"].as_str() {
            Some("session_meta") => {
                if p["source"].is_object()
                    || matches!(p["source"].as_str(), Some("exec" | "subagent"))
                {
                    excluded = true;
                }
                id = string(p, "id");
                cwd = string(p, "cwd");
                branch = string(&p["git"], "branch");
            }
            Some("turn_context") => {
                let model = string(p, "model");
                if !model.is_empty() && !models.contains(&model) {
                    models.push(model);
                }
            }
            Some("response_item") if p["type"] == "message" => {
                let role = string(p, "role");
                if role != "user" && role != "assistant" {
                    continue;
                }
                let text = visible_text(p);
                if !text.trim().is_empty() {
                    turns.push(Turn {
                        role,
                        text: text.chars().take(PREVIEW_MAX_CHARS).collect(),
                    });
                }
            }
            Some("event_msg") if p["type"] == "token_count" => {
                if let Some(r) = rate_limits(&v) {
                    if limits
                        .as_ref()
                        .is_none_or(|old| r.recorded_at >= old.recorded_at)
                    {
                        limits = Some(r);
                    }
                }
                let total = &p["info"]["total_token_usage"];
                if total.is_object() {
                    tokens = Some(usage(total));
                }
            }
            _ => {}
        }
    }
    if !valid_id(&id) || cwd.is_empty() {
        return None;
    }
    let title = turns
        .iter()
        .find(|t| t.role == "user")
        .map(|t| {
            t.text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect()
        })
        .unwrap_or_else(|| "(無題)".into());
    let count = turns.len() as u64;
    let last = if turns.len() > 4 {
        turns.split_off(turns.len() - 2)
    } else {
        vec![]
    };
    if !last.is_empty() {
        turns.truncate(2);
    }
    Some(Parsed {
        id,
        excluded,
        rate_limits: limits,
        cwd,
        title,
        branch,
        model: models.join("/"),
        tokens,
        mtime: meta
            .modified()
            .ok()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_secs_f64(),
        size: meta.len(),
        preview: Preview {
            first: turns,
            last,
            count,
        },
    })
}

fn names(cfg: &Config) -> HashMap<String, String> {
    let mut names = HashMap::new();
    if let Ok(raw) = std::fs::read_to_string(cfg.codex_home.join("session_index.jsonl")) {
        for line in raw.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let name = string(&v, "thread_name");
            if !name.is_empty() {
                names.insert(string(&v, "id"), name);
            }
        }
    }
    names
}

pub fn find(cfg: &Config, id: &str) -> Option<Parsed> {
    if !valid_id(id) {
        return None;
    }
    let mut files = Vec::new();
    scan(&cfg.codex_home.join("sessions"), &mut files);
    files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let suffix = format!("-{id}.jsonl");
    files
        .into_iter()
        .filter(|(p, _, _)| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(&suffix))
        })
        .find_map(|(p, _, _)| parse(&p).filter(|p| !p.excluded && p.id == id))
}

pub fn target(cfg: &Config, id: &str) -> Option<ResumeTarget> {
    let p = find(cfg, id)?;
    Some(ResumeTarget {
        cwd: p.cwd,
        title: names(cfg).remove(id).unwrap_or(p.title),
        command: command(cfg, Some(id)),
    })
}

pub fn projects(cfg: &Config, cache: &RwLock<ParseCache<Parsed>>) -> Vec<Project> {
    projects_with_usage(cfg, cache).0
}

pub fn projects_with_usage(
    cfg: &Config,
    cache: &RwLock<ParseCache<Parsed>>,
) -> (Vec<Project>, Option<RateLimits>) {
    let mut files = Vec::new();
    scan(&cfg.codex_home.join("sessions"), &mut files);
    files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let resolved = resolve_all(cache, &files, parse);
    let limits = resolved
        .values()
        .filter_map(|p| p.rate_limits.as_ref())
        .max_by_key(|r| r.recorded_at)
        .cloned();
    let names = names(cfg);
    let mut seen = std::collections::HashSet::new();
    let mut grouped: HashMap<String, Project> = HashMap::new();
    for (file, _, _) in files {
        let Some(p) = resolved.get(&file) else {
            continue;
        };
        if p.excluded || !seen.insert(p.id.clone()) {
            continue;
        }
        let title = names.get(&p.id).unwrap_or(&p.title).clone();
        let project = grouped.entry(p.cwd.clone()).or_insert_with(|| Project {
            path: p.cwd.clone(),
            count: 0,
            last: fmt_time(p.mtime, &cfg.tz),
            last_ts: p.mtime,
            search: p.cwd.to_lowercase(),
            sessions: vec![],
        });
        project.count += 1;
        project
            .search
            .push_str(&format!(" {}", title.to_lowercase()));
        project.sessions.push(SessionOut {
            id: p.id.clone(),
            agent: Agent::Codex,
            host: None,
            title: title.clone(),
            live: None,
            live_count: 0,
            status: None,
            time: fmt_time(p.mtime, &cfg.tz),
            expires: None,
            expire_days: None,
            messages: p.preview.count,
            size: fmt_size(p.size as f64),
            branch: p.branch.clone(),
            model: p.model.clone(),
            tokens: p.tokens.clone(),
            resume: command(cfg, Some(&p.id)).shell_command(&p.cwd, None),
            search: format!("codex {} {} {} {}", title, p.title, p.id, p.branch).to_lowercase(),
            forked_from: None,
        });
    }
    let mut projects: Vec<_> = grouped.into_values().collect();
    projects.sort_by(|a, b| {
        b.last_ts
            .total_cmp(&a.last_ts)
            .then_with(|| a.path.cmp(&b.path))
    });
    (projects, limits)
}
