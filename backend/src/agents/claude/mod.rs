pub mod live;
pub mod parse;
pub mod preview;
pub mod usage;
use crate::agents::claude::live::{load_custom_names, LiveProbe};
use crate::agents::claude::parse::{is_headless, parse_session, ParsedSession};
use crate::cache::{resolve_all, ParseCache};
use crate::agents::Host;
use crate::config::Config;
use crate::payload::*;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::SystemTime;
pub fn load_cleanup_days(settings_path: &std::path::Path) -> i64 {
    let read = || -> Option<i64> {
        let raw = std::fs::read_to_string(settings_path).ok()?;
        let v: Value = serde_json::from_str(&raw).ok()?;
        let d = v.get("cleanupPeriodDays")?.as_f64()?;
        (d > 0.0).then_some(d as i64)
    };
    read().unwrap_or(30)
}

type ScannedFile = (PathBuf, SystemTime, u64);

fn list_jsonl(dir: &std::path::Path) -> Vec<ScannedFile> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let Ok(mtime) = meta.modified() else { continue };
        out.push((path, mtime, meta.len()));
    }
    out
}

fn fallback_cwd(host: Host, dir: &std::path::Path) -> String {
    match host {
        Host::Wsl => {
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            format!("/{}", name.trim_start_matches('-').replace('-', "/"))
        }
        Host::Windows => String::new(),
    }
}

fn resume_text(host: Host, cwd: &str, sid: &str) -> String {
    let command = crate::agents::Agent::Claude.resume(sid);
    match host {
        Host::Wsl => command.shell_command(cwd, None),
        Host::Windows => {
            let words = std::iter::once(command.program.as_str())
                .chain(command.args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            if cwd.is_empty() {
                words
            } else {
                format!("cd {}; {words}", crate::payload::ps_quote(cwd))
            }
        }
    }
}

struct ScannedRoot {
    host: Host,
    custom_names: CustomNames,
    live: Option<HashMap<String, crate::agents::claude::live::LiveInfo>>,
    cleanup_days: i64,
    projects: Vec<(PathBuf, Vec<ScannedFile>)>,
}

pub fn build_payload(
    cfg: &Config,
    cache: &RwLock<ParseCache<crate::agents::claude::parse::ParsedSession>>,
    probe: &dyn LiveProbe,
) -> Payload {
    let now = cfg.now_ts();
    let mut roots: Vec<ScannedRoot> = Vec::new();
    let mut all_files: Vec<ScannedFile> = Vec::new();
    for root in cfg.claude_roots() {
        let mut proj_dirs: Vec<PathBuf> = std::fs::read_dir(&root.projects_dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        proj_dirs.sort();
        let mut projects = Vec::new();
        for dir in proj_dirs {
            let files = list_jsonl(&dir);
            all_files.extend(files.iter().cloned());
            projects.push((dir, files));
        }
        roots.push(ScannedRoot {
            host: root.host,
            custom_names: load_custom_names(&root.sessions_dir),
            live: match root.host {
                Host::Wsl => Some(probe.load(&root.sessions_dir)),
                Host::Windows => probe.load_windows(&root.sessions_dir),
            },
            cleanup_days: load_cleanup_days(&root.settings_path),
            projects,
        });
    }

    let resolved = resolve_all(cache, &all_files, parse_session);

    let mut projects: Vec<Project> = Vec::new();
    for root in &roots {
        let host = root.host;
        let cleanup_days = root.cleanup_days;
        for (dir, files) in &root.projects {
            let mut sessions: Vec<Arc<ParsedSession>> = files
                .iter()
                .filter_map(|(p, _, _)| resolved.get(p).cloned())
                .filter(|s| !is_headless(&s.entrypoint))
                .collect();
            if sessions.is_empty() {
                continue;
            }
            sessions.sort_by(|a, b| b.mtime.partial_cmp(&a.mtime).unwrap());

            let real_path = sessions
                .iter()
                .find(|s| !s.cwd.is_empty())
                .map(|s| s.cwd.clone())
                .unwrap_or_else(|| fallback_cwd(host, dir));

            let mut out_sessions: Vec<SessionOut> = Vec::new();
            let mut titles: Vec<String> = Vec::new();
            for s in &sessions {
                let custom = root
                    .custom_names
                    .get(&s.id)
                    .cloned()
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| s.jsonl_custom.clone());
                let auto = if !s.ai_title.is_empty() {
                    s.ai_title.clone()
                } else if !s.first_title.is_empty() {
                    s.first_title.clone()
                } else {
                    s.command_title.clone()
                };
                let title = if !custom.is_empty() {
                    custom
                } else if !auto.is_empty() {
                    auto.clone()
                } else {
                    "(無題)".to_string()
                };
                titles.push(title.clone());

                let sess_cwd = if s.cwd.is_empty() {
                    real_path.clone()
                } else {
                    s.cwd.clone()
                };
                let resume = resume_text(host, &sess_cwd, &s.id);
                let expire_ts = s.mtime + (cleanup_days as f64) * 86400.0;
                let info = root
                    .live
                    .as_ref()
                    .map(|l| l.get(&s.id).copied().unwrap_or_default());
                let search = [
                    title.as_str(),
                    auto.as_str(),
                    s.id.as_str(),
                    s.branch.as_str(),
                    if host == Host::Windows { "windows" } else { "" },
                ]
                .iter()
                .filter(|x| !x.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();

                out_sessions.push(SessionOut {
                    id: s.id.clone(),
                    agent: crate::agents::Agent::Claude,
                    host: host.to_payload(),
                    title,
                    live: info.map(|i| i.count > 0),
                    live_count: info.map_or(0, |i| i.count),
                    status: info.and_then(|i| i.status.to_payload()),
                    time: fmt_time(s.mtime, &cfg.tz),
                    expires: Some(fmt_time(expire_ts, &cfg.tz)),
                    expire_days: Some(((expire_ts - now) / 86400.0).floor() as i64),
                    messages: s.messages,
                    size: fmt_size(s.size as f64),
                    branch: s.branch.clone(),
                    model: s.model.clone(),
                    tokens: Some(s.tokens.clone()),
                    resume,
                    search,
                    forked_from: s.forked_from.as_ref().map(|o| ForkedFromOut {
                        id: o.id.clone(),
                        inherited: o.inherited,
                        branch_point: if o.branch_point_ts > 0.0 {
                            fmt_time(o.branch_point_ts, &cfg.tz)
                        } else {
                            String::new()
                        },
                    }),
                });
            }

            projects.push(Project {
                path: real_path.clone(),
                count: out_sessions.len() as u64,
                last: fmt_time(sessions[0].mtime, &cfg.tz),
                last_ts: sessions[0].mtime,
                search: format!("{} {}", real_path, titles.join(" ")).to_lowercase(),
                sessions: out_sessions,
            });
        }
    }

    projects.sort_by(|a, b| b.last_ts.partial_cmp(&a.last_ts).unwrap());
    Payload {
        claude_usage: usage::latest(&cfg.claude_usage_dir()),
        codex_usage: None,
        agent: cfg.agent,
        generated: fmt_ts(now, &cfg.tz, "%Y-%m-%d %H:%M:%S"),
        total: projects.iter().map(|p| p.count).sum(),
        cleanup_days: load_cleanup_days(&cfg.settings_path),
        can_terminal: cfg.can_terminal,
        projects,
    }
}

pub type CustomNames = HashMap<String, String>;

pub fn target(cfg: &Config, host: Host, sid: &str) -> Option<super::ResumeTarget> {
    use preview::find_session_file;
    let root = cfg.claude_root(host)?;
    let f = find_session_file(&root.projects_dir, sid)?;
    let info = parse_session(&f);
    let cwd = info
        .as_ref()
        .map(|i| i.cwd.clone())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| fallback_cwd(host, f.parent().unwrap_or(&f)));
    let custom = load_custom_names(&root.sessions_dir).remove(sid);
    let title = info
        .as_ref()
        .map(|i| {
            if let Some(c) = custom.filter(|c| !c.is_empty()) {
                c
            } else if !i.jsonl_custom.is_empty() {
                i.jsonl_custom.clone()
            } else if !i.ai_title.is_empty() {
                i.ai_title.clone()
            } else if !i.first_title.is_empty() {
                i.first_title.clone()
            } else {
                "(無題)".to_string()
            }
        })
        .unwrap_or_else(|| crate::agents::claude::parse::char_prefix(sid, 8));

    Some(super::ResumeTarget {
        cwd,
        title,
        command: super::Agent::Claude.resume(sid),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoLive;
    impl LiveProbe for NoLive {
        fn load(
            &self,
            _dir: &std::path::Path,
        ) -> HashMap<String, crate::agents::claude::live::LiveInfo> {
            HashMap::new()
        }
    }

    fn write_session(dir: &std::path::Path, id: &str, cwd: &str, entrypoint: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        let ep = match entrypoint {
            Some(e) => format!(r#","entrypoint":"{e}""#),
            None => String::new(),
        };
        let line = format!(
            r#"{{"type":"user","cwd":"{cwd}"{ep},"message":{{"role":"user","content":"hi"}}}}"#
        );
        std::fs::write(dir.join(format!("{id}.jsonl")), line).unwrap();
    }

    fn payload_for(tag: &str, build: impl Fn(&std::path::Path)) -> (Payload, PathBuf) {
        payload_with_probe(tag, &NoLive, build)
    }

    fn payload_with_probe(
        tag: &str,
        probe: &dyn LiveProbe,
        build: impl Fn(&std::path::Path),
    ) -> (Payload, PathBuf) {
        let root = std::env::temp_dir().join(format!("ccs-payload-{}-{tag}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let projects = root.join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        build(&projects);
        let cfg = Config {
            agent: None,
            codex_home: PathBuf::from("/nonexistent/codex"),
            terminal: Default::default(),
            terminator_exe: None,
            foot_exe: None,
            rio_exe: None,
            has_wayland: false,
            has_display: false,
            projects_dir: projects,
            sessions_dir: root.join("sessions"),
            settings_path: root.join("settings.json"),
            state_path: root.join("state.json"),
            now: Some(1_748_736_000.0),
            can_terminal: false,
            tz: Some("Asia/Tokyo".parse().unwrap()),
            wt_profile: None,
            wsl_distro: None,
            wt_exe: None,
            wsl_exe: None,
            login_shell: "bash".into(),
            aws_config_path: root.join("aws-config"),
            win_claude_dir: Some(root.join("win")),
            win_wt_profile: "PowerShell".into(),
        };
        let cache = RwLock::new(ParseCache::default());
        (build_payload(&cfg, &cache, probe), root)
    }

    fn paths(p: &Payload) -> Vec<&str> {
        p.projects.iter().map(|x| x.path.as_str()).collect()
    }

    fn write_forked_session(dir: &std::path::Path, id: &str, cwd: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let ff = r#""forkedFrom":{"sessionId":"aaaa1111","messageUuid":"u1"}"#;
        let lines = [
            format!(
                r#"{{"type":"user",{ff},"cwd":"{cwd}","entrypoint":"cli","timestamp":"2026-01-01T00:00:00.000Z","message":{{"role":"user","content":"親の発言"}}}}"#
            ),
            format!(
                r#"{{"type":"user","cwd":"{cwd}","entrypoint":"cli","message":{{"role":"user","content":"分岐後の発言"}}}}"#
            ),
        ];
        std::fs::write(dir.join(format!("{id}.jsonl")), lines.join("\n")).unwrap();
    }

    fn session_json(p: &Payload, id: &str) -> Value {
        let v = serde_json::to_value(p).unwrap();
        v["projects"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|pr| pr["sessions"].as_array().unwrap().clone())
            .find(|s| s["id"] == id)
            .unwrap()
    }

    struct Live(&'static str);
    impl LiveProbe for Live {
        fn load(
            &self,
            _dir: &std::path::Path,
        ) -> HashMap<String, crate::agents::claude::live::LiveInfo> {
            HashMap::from([(
                self.0.to_string(),
                crate::agents::claude::live::LiveInfo { count: 1, status: Default::default() },
            )])
        }
    }

    #[test]
    fn windows_sessions_carry_their_host_and_an_unknown_live_state() {
        let id = "99999999-1111-4111-8111-111111111111";
        let (p, root) = payload_with_probe("win", &Live(id), |projects| {
            write_session(&projects.join("-w-repo"), id, "/w/repo", Some("cli"));
            let win = projects.parent().unwrap().join("win");
            let dir = win.join("projects").join("C--w-a-b");
            std::fs::create_dir_all(&dir).unwrap();
            let line = serde_json::json!({
                "type": "user", "cwd": r"C:\w\a b", "entrypoint": "cli",
                "message": {"role": "user", "content": "hi"}
            });
            std::fs::write(dir.join(format!("{id}.jsonl")), line.to_string()).unwrap();
            std::fs::write(win.join("settings.json"), r#"{"cleanupPeriodDays":7}"#).unwrap();
        });

        let mut got = paths(&p);
        got.sort();
        assert_eq!(got, vec!["/w/repo", r"C:\w\a b"]);
        let at = |path: &str| &p.projects.iter().find(|x| x.path == path).unwrap().sessions[0];
        let (wsl, win) = (at("/w/repo"), at(r"C:\w\a b"));
        assert_eq!((wsl.host, wsl.live), (None, Some(true)));
        assert_eq!((win.host, win.live), (Some(Host::Windows), None));
        assert_eq!(win.resume, format!(r"cd 'C:\w\a b'; claude --resume {id}"));
        let gap = wsl.expire_days.unwrap() - win.expire_days.unwrap();
        assert!((22..=24).contains(&gap), "Windows の cleanupPeriodDays を使う: {gap}");
        assert!(win.search.contains("windows"));
        assert!(serde_json::to_value(wsl).unwrap().get("host").is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn forked_from_is_exposed_only_for_branched_sessions() {
        let forked = "77777777-7777-4777-8777-777777777777";
        let plain = "88888888-8888-4888-8888-888888888888";
        let (p, root) = payload_for("fork", |projects| {
            let dir = projects.join("-w-repo");
            write_forked_session(&dir, forked, "/w/repo");
            write_session(&dir, plain, "/w/repo", Some("cli"));
        });

        let f = session_json(&p, forked);
        assert_eq!(f["forked_from"]["id"], "aaaa1111");
        assert_eq!(f["forked_from"]["inherited"], 1);
        assert_eq!(f["forked_from"]["branch_point"], "2026-01-01 09:00");
        assert_eq!(f["messages"], 1, "継承分は数えない");

        assert!(session_json(&p, plain).get("forked_from").is_none());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn headless_sessions_are_excluded_but_interactive_ones_remain() {
        let (p, root) = payload_for("mixed", |projects| {
            let dir = projects.join("-w-repo");
            write_session(
                &dir,
                "11111111-1111-4111-8111-111111111111",
                "/w/repo",
                Some("cli"),
            );
            write_session(
                &dir,
                "22222222-2222-4222-8222-222222222222",
                "/w/repo",
                Some("sdk-cli"),
            );
        });
        assert_eq!(paths(&p), vec!["/w/repo"]);
        let ids: Vec<&str> = p.projects[0]
            .sessions
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["11111111-1111-4111-8111-111111111111"]);
        assert_eq!((p.projects[0].count, p.total), (1, 1));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn project_holding_only_headless_sessions_disappears() {
        let (p, root) = payload_for("onlybot", |projects| {
            write_session(
                &projects.join("-w-bot"),
                "33333333-3333-4333-8333-333333333333",
                "/w/bot",
                Some("sdk-cli"),
            );
        });
        assert!(paths(&p).is_empty(), "got {:?}", paths(&p));
        assert_eq!(p.total, 0);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sessions_without_entrypoint_are_kept() {
        let (p, root) = payload_for("legacy", |projects| {
            write_session(
                &projects.join("-w-old"),
                "44444444-4444-4444-8444-444444444444",
                "/w/old",
                None,
            );
        });
        assert_eq!(paths(&p), vec!["/w/old"]);
        assert_eq!(p.total, 1);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn display_path_comes_from_the_remaining_sessions() {
        let (p, root) = payload_for("path", |projects| {
            let dir = projects.join("-w-repo");
            write_session(
                &dir,
                "55555555-5555-4555-8555-555555555555",
                "/w/repo",
                Some("cli"),
            );
            write_session(
                &dir,
                "66666666-6666-4666-8666-666666666666",
                "/elsewhere",
                Some("sdk-cli"),
            );
        });
        assert_eq!(paths(&p), vec!["/w/repo"]);
        std::fs::remove_dir_all(&root).ok();
    }

    fn write_command_session(dir: &std::path::Path, id: &str, ai_title: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        let content = Value::String(
            "<command-message>code-review</command-message>\n\
             <command-name>/code-review</command-name>\n\
             <command-args>high https://example.com/mr/1</command-args>"
                .into(),
        );
        let mut lines = vec![format!(
            r#"{{"type":"user","cwd":"/w/repo","entrypoint":"cli","message":{{"role":"user","content":{content}}}}}"#
        )];
        if let Some(t) = ai_title {
            lines.push(format!(r#"{{"type":"ai-title","aiTitle":"{t}"}}"#));
        }
        std::fs::write(dir.join(format!("{id}.jsonl")), lines.join("\n")).unwrap();
    }

    #[test]
    fn a_command_only_session_is_titled_by_its_command() {
        let id = "77777777-7777-4777-8777-777777777777";
        let (p, root) = payload_for("cmd-title", |projects| {
            write_command_session(&projects.join("-w-repo"), id, None);
        });

        assert_eq!(
            session_json(&p, id)["title"],
            "/code-review high https://example.com/mr/1"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    struct StatusProbe(&'static str, crate::agents::claude::live::SessionStatus);
    impl LiveProbe for StatusProbe {
        fn load(
            &self,
            _dir: &std::path::Path,
        ) -> HashMap<String, crate::agents::claude::live::LiveInfo> {
            let info = crate::agents::claude::live::LiveInfo {
                count: 1,
                status: self.1,
            };
            [(self.0.to_string(), info)].into_iter().collect()
        }
    }

    const LIVE_ID: &str = "99999999-9999-4999-8999-999999999999";

    #[test]
    fn the_status_of_a_live_session_is_exposed() {
        let (p, root) = payload_with_probe(
            "status-idle",
            &StatusProbe(LIVE_ID, crate::agents::claude::live::SessionStatus::Idle),
            |projects| write_session(&projects.join("-w-repo"), LIVE_ID, "/w/repo", Some("cli")),
        );

        let s = session_json(&p, LIVE_ID);
        assert_eq!(s["live"], true);
        assert_eq!(s["status"], "idle");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_unknown_status_does_not_appear_in_the_payload() {
        let (p, root) = payload_with_probe(
            "status-unknown",
            &StatusProbe(LIVE_ID, crate::agents::claude::live::SessionStatus::Unknown),
            |projects| write_session(&projects.join("-w-repo"), LIVE_ID, "/w/repo", Some("cli")),
        );

        let s = session_json(&p, LIVE_ID);
        assert_eq!(s["live"], true, "status が不明でも実行中の判定は従来どおり");
        assert!(s.get("status").is_none());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_ai_title_wins_over_the_command_title() {
        let id = "88888888-8888-4888-8888-888888888888";
        let (p, root) = payload_for("cmd-ai", |projects| {
            write_command_session(&projects.join("-w-repo"), id, Some("自動で付いた名前"));
        });

        assert_eq!(session_json(&p, id)["title"], "自動で付いた名前");

        std::fs::remove_dir_all(&root).ok();
    }
}
