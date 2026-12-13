use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use axum::body::Body;
use axum::http::Request;
use serde_json::{json, Value};
use tower::ServiceExt;

use agent_session_hub::agents::claude::live::{LiveInfo, LiveProbe, PidLiveProbe, SessionStatus};
use agent_session_hub::agents::claude::preview::{find_session_file, session_preview};
use agent_session_hub::cache::{resolve_all, ParseCache};
use agent_session_hub::config::Config;
use agent_session_hub::http::{build_router, AppState};
use agent_session_hub::payload::build_payload;
use agent_session_hub::state::{load_state, save_state};

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S3: &str = "33333333-3333-4333-8333-333333333333";
const S4: &str = "44444444-4444-4444-8444-444444444444";
const S6: &str = "66666666-6666-4666-8666-666666666666";
const NOW: f64 = 1748736000.0;

#[test]
fn codex_usage_tracks_latest_record_and_file_changes() {
    use agent_session_hub::agents::codex;
    let root = std::env::temp_dir().join(format!("hub-usage-{}", std::process::id()));
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    let mut cfg = mixed_config();
    cfg.codex_home = root.clone();
    let cache = Default::default();
    let record = |timestamp: &str, used: f64| {
        json!({
            "type": "event_msg", "timestamp": timestamp,
            "payload": { "type": "token_count", "rate_limits": {
                "limit_id": "codex",
                "primary": { "used_percent": used, "window_minutes": 300, "resets_at": 1794096000 },
                "secondary": null
            }}
        })
        .to_string()
    };
    let meta = json!({"type":"session_meta","payload":{"id":S1,"cwd":"/test","source":"exec"}})
        .to_string();
    let path = root.join("sessions/usage.jsonl");
    std::fs::write(
        &path,
        format!(
            "{meta}\n{}\n{}\n{{broken",
            record("2026-11-08T01:00:00Z", 40.0),
            record("2026-11-08T00:00:00Z", 10.0)
        ),
    )
    .unwrap();
    let (projects, limits) = codex::projects_with_usage(&cfg, &cache);
    assert!(
        projects.is_empty(),
        "exec remains absent from the session list"
    );
    assert_eq!(limits.unwrap().primary.unwrap().used_percent, 40.0);
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    use std::io::Write;
    writeln!(file, "\n{}", record("2026-11-08T02:00:00Z", 55.0)).unwrap();
    assert_eq!(
        codex::projects_with_usage(&cfg, &cache)
            .1
            .unwrap()
            .primary
            .unwrap()
            .used_percent,
        55.0
    );
    writeln!(file, "{}", record("2026-11-08T03:00:00Z", 150.0)).unwrap();
    assert_eq!(
        codex::projects_with_usage(&cfg, &cache)
            .1
            .unwrap()
            .primary
            .unwrap()
            .used_percent,
        55.0
    );
    std::fs::remove_file(path).unwrap();
    assert!(codex::projects_with_usage(&cfg, &cache).1.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

fn tests_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tests")
}

fn apply_mtimes() {
    let fx = tests_dir().join("fixtures");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(fx.join("mtimes.json")).unwrap()).unwrap();
    for (rel, epoch) in manifest.as_object().unwrap() {
        let t = filetime::FileTime::from_unix_time(epoch.as_i64().unwrap(), 0);
        filetime::set_file_times(fx.join(rel), t, t).unwrap();
    }
}

fn test_config(tree: &str) -> Config {
    let fx = tests_dir().join("fixtures");
    let root = fx.join(tree);
    Config {
        agent: None,
        codex_home: PathBuf::from("/nonexistent/codex"),
        terminal: Default::default(),
        terminator_exe: None,
        foot_exe: None,
        rio_exe: None,
        has_wayland: false,
        has_display: false,
        projects_dir: root.join("projects"),
        sessions_dir: root.join("sessions"),
        settings_path: root.join("settings.json"),
        state_path: fx.join("state").join("state.json"),
        now: Some(NOW),
        can_terminal: false,
        tz: Some("Asia/Tokyo".parse().unwrap()),
        wt_profile: None,
        wsl_distro: None,
        wt_exe: None,
        wsl_exe: None,
        login_shell: "bash".into(),
        aws_config_path: fx.join("nonexistent-aws-config"),
        win_claude_dir: None,
        win_wt_profile: "PowerShell".into(),
    }
}

fn snap(name: &str) -> Value {
    let p = tests_dir().join("api-snapshots").join(name);
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p:?}: {e}")))
        .unwrap()
}

fn normalize(mut v: Value) -> Value {
    v["generated"] = json!("1970-01-01 00:00:00");
    if let Some(projects) = v["projects"].as_array_mut() {
        for p in projects {
            if let Some(sessions) = p["sessions"].as_array_mut() {
                for s in sessions {
                    let o = s.as_object_mut().unwrap();
                    assert_eq!(o.remove("agent"), Some(json!("claude")));
                    o.remove("live");
                    o.remove("live_count");
                    o.remove("status");
                }
            }
        }
    }
    v
}

fn build_value(tree: &str) -> Value {
    let cache = RwLock::new(ParseCache::default());
    let payload = build_payload(
        &test_config(tree),
        &cache,
        &Default::default(),
        &PidLiveProbe,
    );
    serde_json::to_value(&payload).unwrap()
}

#[test]
fn sessions_matches_snapshot() {
    apply_mtimes();
    assert_eq!(normalize(build_value("claude")), snap("sessions.json"));
}

#[test]
fn sessions_nosettings_cleanup_days_30() {
    apply_mtimes();
    let got = normalize(build_value("claude-nosettings"));
    assert_eq!(got["cleanup_days"], json!(30));
    assert_eq!(got, snap("sessions-nosettings.json"));
}

#[test]
fn expire_days_floor_negative() {
    apply_mtimes();
    let v = build_value("claude");
    let s8 = v["projects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["sessions"].as_array().unwrap())
        .find(|s| s["id"] == json!("88888888-8888-4888-8888-888888888888"))
        .unwrap()
        .clone();
    assert_eq!(s8["expire_days"], json!(-14));
}

#[test]
fn previews_match_snapshots() {
    apply_mtimes();
    let cfg = test_config("claude");
    for sid in [S1, S3, S4, S6] {
        let f =
            find_session_file(&cfg.projects_dir, sid).unwrap_or_else(|| panic!("missing {sid}"));
        let got = serde_json::to_value(session_preview(&f)).unwrap();
        assert_eq!(
            got,
            snap(&format!("session-{sid}.json")),
            "preview mismatch: {sid}"
        );
    }
}

#[test]
fn state_get_matches_snapshot() {
    let cfg = test_config("claude");
    let got = serde_json::to_value(load_state(&cfg.state_path)).unwrap();
    assert_eq!(got, snap("state-get.json"));
}

fn tmp_state_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ccs-contract-{}-{tag}.json", std::process::id()))
}

#[test]
fn state_post_cases_match_snapshots() {
    let cases: [(&str, Value); 4] = [
        ("dup", json!({"dismissed": ["a", "a", "b"], "later": []})),
        ("nonstr", json!({"dismissed": [1, "x", null, "y"]})),
        (
            "extra",
            json!({"dismissed": ["z"], "later": ["w"], "bogus": 123}),
        ),
        ("empty", json!({})),
    ];
    for (name, body) in cases {
        let path = tmp_state_path(name);
        let got = serde_json::to_value(save_state(&path, &body).unwrap()).unwrap();
        assert_eq!(got, snap(&format!("state-post-{name}.json")), "case {name}");
        std::fs::remove_file(&path).ok();
    }
}

fn router_for(tree: &str, state_path: Option<PathBuf>) -> axum::Router {
    let mut cfg = test_config(tree);
    if let Some(p) = state_path {
        cfg.state_path = p;
    }
    build_router(Arc::new(AppState {
        codex_cache: Default::default(),
        cfg,
        cache: RwLock::new(ParseCache::default()),
        live: Box::new(PidLiveProbe),
        ghq: Default::default(),
    }), "127.0.0.1")
}

fn router_with_aws(aws_config: &std::path::Path) -> axum::Router {
    let mut cfg = test_config("claude");
    cfg.aws_config_path = aws_config.to_path_buf();
    build_router(Arc::new(AppState {
        codex_cache: Default::default(),
        cfg,
        cache: RwLock::new(ParseCache::default()),
        live: Box::new(PidLiveProbe),
        ghq: Default::default(),
    }), "127.0.0.1")
}

async fn call(router: &axum::Router, method: &str, uri: &str, body: &str) -> (u16, String) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1:8765")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn status_with(router: &axum::Router, method: &str, uri: &str, headers: &[(&str, &str)]) -> u16 {
    let mut req = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp = router.clone().oneshot(req.body(Body::from("{}")).unwrap()).await.unwrap();
    resp.status().as_u16()
}

const ROUTES: [(&str, &str); 8] = [
    ("GET", "/"),
    ("GET", "/api/sessions"),
    ("GET", "/api/session/11111111-1111-4111-8111-111111111111"),
    ("GET", "/api/state"),
    ("GET", "/api/aws-profiles"),
    ("POST", "/api/state"),
    ("POST", "/api/launch"),
    ("POST", "/api/open-terminal"),
];

#[tokio::test]
async fn untrusted_hosts_are_rejected_on_every_route() {
    let router = router_for("claude", Some(tmp_state_path("host")));
    let json = ("content-type", "application/json");
    for (method, uri) in ROUTES {
        for host in ["evil.example", "evil.example:8765", "localhost.evil.example", "127.0.0.1.evil.example", "user@localhost", ""] {
            assert_eq!(status_with(&router, method, uri, &[("host", host), json]).await, 403, "{method} {uri} {host}");
        }
        assert_eq!(status_with(&router, method, uri, &[json]).await, 403, "{method} {uri} without host");
        let twice = [("host", "localhost"), ("host", "evil.example"), json];
        assert_eq!(status_with(&router, method, uri, &twice).await, 403, "{method} {uri} two hosts");
    }
}

#[tokio::test]
async fn localhost_ip_literals_and_the_bind_host_are_trusted() {
    let state = || Arc::new(AppState {
        codex_cache: Default::default(),
        cfg: test_config("claude"),
        cache: RwLock::new(ParseCache::default()),
        live: Box::new(PidLiveProbe),
        ghq: Default::default(),
    });
    let router = build_router(state(), "example-host");
    for host in ["localhost:8765", "LOCALHOST", "127.0.0.1:8765", "[::1]:8765", "192.0.2.1:8765", "example-host:8765"] {
        assert_eq!(status_with(&router, "GET", "/api/state", &[("host", host)]).await, 200, "{host}");
    }
    let router = build_router(state(), "127.0.0.1");
    assert_eq!(status_with(&router, "GET", "/api/state", &[("host", "example-host:8765")]).await, 403);
}

#[tokio::test]
async fn foreign_origins_are_rejected_without_side_effects() {
    let path = tmp_state_path("origin");
    let router = router_for("claude", Some(path.clone()));
    for (method, uri) in ROUTES {
        for origin in ["https://evil.example", "null", "http://localhost:3000", "https://localhost:8765", "http://127.0.0.1:8765", "http://localhost:8765.evil.example"] {
            let headers = [("host", "localhost:8765"), ("origin", origin), ("content-type", "application/json")];
            assert_eq!(status_with(&router, method, uri, &headers).await, 403, "{method} {uri} {origin}");
        }
    }
    assert!(!path.exists());
    let same = [("host", "localhost:8765"), ("origin", "http://localhost:8765"), ("content-type", "application/json")];
    assert_eq!(status_with(&router, "POST", "/api/state", &same).await, 200);
    assert!(path.exists());
    std::fs::remove_file(&path).ok();
}

#[tokio::test]
async fn posts_require_a_json_content_type() {
    let path = tmp_state_path("ctype");
    let router = router_for("claude", Some(path.clone()));
    let host = ("host", "localhost:8765");
    for uri in ["/api/state", "/api/launch", "/api/open-terminal"] {
        assert_eq!(status_with(&router, "POST", uri, &[host]).await, 415, "{uri}");
        for ctype in ["text/plain", "application/x-www-form-urlencoded", "text/plain; application/json"] {
            assert_eq!(status_with(&router, "POST", uri, &[host, ("content-type", ctype)]).await, 415, "{uri} {ctype}");
        }
    }
    assert!(!path.exists());
    let json = ("content-type", "application/json; charset=utf-8");
    assert_eq!(status_with(&router, "POST", "/api/state", &[host, json]).await, 200);
    std::fs::remove_file(&path).ok();
}

#[tokio::test]
async fn responses_cannot_be_framed() {
    let router = router_for("claude", None);
    let req = Request::builder().uri("/").header("host", "localhost").body(Body::empty()).unwrap();
    let resp = router.oneshot(req).await.unwrap();
    assert_eq!(resp.headers()["x-frame-options"], "DENY");
}

#[tokio::test]
async fn http_sessions_endpoint_matches_snapshot() {
    apply_mtimes();
    let router = router_for("claude", None);
    let (status, body) = call(&router, "GET", "/api/sessions", "").await;
    assert_eq!(status, 200);
    let got = normalize(serde_json::from_str(&body).unwrap());
    assert_eq!(got, snap("sessions.json"));
}

#[tokio::test]
async fn http_state_post_nonobject_is_400() {
    let router = router_for("claude", Some(tmp_state_path("nonobject")));
    let (status, body) = call(&router, "POST", "/api/state", "[1,2,3]").await;
    let expected = snap("state-post-nonobject.json");
    assert_eq!(u64::from(status), expected["status"].as_u64().unwrap());
    let prefix = expected["body_prefix"].as_str().unwrap();
    assert!(
        body.starts_with(prefix),
        "body {body:?} !startswith {prefix:?}"
    );
}

#[tokio::test]
async fn http_session_unknown_and_traversal_are_404() {
    apply_mtimes();
    let router = router_for("claude", None);
    let (status, body) = call(
        &router,
        "GET",
        "/api/session/aaaaaaaa-0000-0000-0000-000000000000",
        "",
    )
    .await;
    assert_eq!((status, body.as_str()), (404, "no such session"));
    let (status, body) = call(&router, "GET", "/api/session/short", "").await;
    assert_eq!((status, body.as_str()), (404, "no such session"));
}

#[tokio::test]
async fn http_unknown_path_is_404_not_spa_fallback() {
    let router = router_for("claude", None);
    let (status, body) = call(&router, "GET", "/favicon.ico", "").await;
    assert_eq!((status, body.as_str()), (404, "not found"));
}

#[tokio::test]
async fn http_launch_rejects_unknown_mode() {
    let router = router_for("claude", None);
    let (status, body) = call(
        &router,
        "POST",
        "/api/launch",
        r#"{"cwd":"/tmp","mode":"rm -rf"}"#,
    )
    .await;
    assert_eq!(status, 400);
    assert!(body.contains("モード"), "body {body:?}");
}

#[tokio::test]
async fn http_open_terminal_rejects_an_unknown_host() {
    let router = router_for("claude", None);
    let (status, body) = call(
        &router,
        "POST",
        "/api/open-terminal",
        &format!(r#"{{"id":"{S1}","host":"mac"}}"#),
    )
    .await;
    assert_eq!(status, 400);
    assert!(body.contains("ホスト"), "body {body:?}");
}

#[tokio::test]
async fn http_aws_profiles_lists_only_profile_sections() {
    let path = std::env::temp_dir().join(format!("ccs-aws-http-{}.config", std::process::id()));
    std::fs::write(
        &path,
        "[default]\n[sso-session example]\n[profile example-dev-admin]\n",
    )
    .unwrap();
    let router = router_with_aws(&path);
    let (status, body) = call(&router, "GET", "/api/aws-profiles", "").await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"profiles": ["example-dev-admin"]})
    );
    std::fs::remove_file(&path).ok();
}

#[tokio::test]
async fn http_aws_production_profiles_are_neither_listed_nor_launchable() {
    let path = std::env::temp_dir().join(format!("ccs-aws-prod-{}.config", std::process::id()));
    std::fs::write(
        &path,
        "[profile example-dev-admin]\n[profile example-prod-admin]\n",
    )
    .unwrap();
    let router = router_with_aws(&path);
    let (status, body) = call(&router, "GET", "/api/aws-profiles", "").await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"profiles": ["example-dev-admin"]})
    );
    let launch = r#"{"cwd":"/tmp","mode":"claude","profile":"example-prod-admin"}"#;
    let (status, body) = call(&router, "POST", "/api/launch", launch).await;
    assert_eq!(status, 400);
    assert!(body.contains("プロファイル"), "body {body:?}");
    std::fs::remove_file(&path).ok();
}

#[tokio::test]
async fn http_launch_rejects_an_unknown_aws_profile() {
    let router = router_for("claude", None);
    for (uri, body) in [
        ("/api/open-terminal", r#"{"id":"x","profile":"nope; id"}"#),
        (
            "/api/launch",
            r#"{"cwd":"/tmp","mode":"claude","profile":"nope"}"#,
        ),
    ] {
        let (status, body) = call(&router, "POST", uri, body).await;
        assert_eq!(status, 400, "{uri}");
        assert!(body.contains("プロファイル"), "{uri}: body {body:?}");
    }
}

struct FakeProbe;
impl LiveProbe for FakeProbe {
    fn load(&self, _dir: &std::path::Path) -> std::collections::HashMap<String, LiveInfo> {
        let info = LiveInfo {
            count: 2,
            status: SessionStatus::Waiting,
        };
        [(S6.to_string(), info)].into_iter().collect()
    }
}

#[test]
fn live_probe_swap_sets_live_and_count() {
    apply_mtimes();
    let cache = RwLock::new(ParseCache::default());
    let payload = build_payload(
        &test_config("claude"),
        &cache,
        &Default::default(),
        &FakeProbe,
    );
    let v = serde_json::to_value(&payload).unwrap();
    let s6 = v["projects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["sessions"].as_array().unwrap())
        .find(|s| s["id"] == json!(S6))
        .unwrap()
        .clone();
    assert_eq!(s6["live"], json!(true));
    assert_eq!(s6["live_count"], json!(2));
    assert_eq!(s6["status"], json!("waiting"));
}

#[test]
fn cache_hits_and_evicts() {
    let dir = std::env::temp_dir().join(format!("ccs-cache-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("aaaaaaaa-1111-4111-8111-111111111111.jsonl");
    std::fs::write(
        &f,
        r#"{"type":"user","message":{"role":"user","content":"hi"}}"#,
    )
    .unwrap();
    let t0 = filetime::FileTime::from_unix_time(1_700_000_000, 0);
    filetime::set_file_times(&f, t0, t0).unwrap();

    let meta = std::fs::metadata(&f).unwrap();
    let entry = (f.clone(), meta.modified().unwrap(), meta.len());
    let cache = RwLock::new(ParseCache::default());
    let calls = AtomicUsize::new(0);
    let parse = |p: &std::path::Path| {
        calls.fetch_add(1, Ordering::SeqCst);
        agent_session_hub::agents::claude::parse::parse_session(p)
    };

    let r1 = resolve_all(&cache, std::slice::from_ref(&entry), parse);
    assert_eq!((r1.len(), calls.load(Ordering::SeqCst)), (1, 1));
    let r2 = resolve_all(&cache, std::slice::from_ref(&entry), parse);
    assert_eq!((r2.len(), calls.load(Ordering::SeqCst)), (1, 1));
    let t1 = filetime::FileTime::from_unix_time(1_700_000_999, 0);
    filetime::set_file_times(&f, t1, t1).unwrap();
    let meta = std::fs::metadata(&f).unwrap();
    let entry2 = (f.clone(), meta.modified().unwrap(), meta.len());
    resolve_all(&cache, std::slice::from_ref(&entry2), parse);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    resolve_all(&cache, &[], parse);
    assert_eq!(cache.read().unwrap().len(), 0);

    std::fs::remove_dir_all(&dir).ok();
}

fn mixed_config() -> Config {
    let mut cfg = test_config("claude");
    cfg.codex_home = tests_dir().join("fixtures/codex");
    cfg
}

#[test]
fn selected_agent_limits_sessions_and_skips_other_logs() {
    use agent_session_hub::agents::Agent;
    for agent in [Agent::Claude, Agent::Codex] {
        let mut cfg = mixed_config();
        cfg.agent = Some(agent);
        let cache = Default::default();
        let codex_cache = Default::default();
        let out = build_payload(&cfg, &cache, &codex_cache, &PidLiveProbe);
        assert_eq!(out.agent, Some(agent));
        assert!(out.total > 0);
        assert_eq!(out.total, out.projects.iter().map(|p| p.count).sum::<u64>());
        assert!(out
            .projects
            .iter()
            .flat_map(|p| &p.sessions)
            .all(|s| s.agent == agent));
        assert_eq!(cache.read().unwrap().is_empty(), agent == Agent::Codex);
        assert_eq!(
            codex_cache.read().unwrap().is_empty(),
            agent == Agent::Claude
        );
    }
}

#[test]
fn excluded_or_incomplete_files_are_retried_only_when_changed() {
    let cache: RwLock<ParseCache<usize>> = Default::default();
    let entry = (
        PathBuf::from("incomplete.jsonl"),
        std::time::SystemTime::UNIX_EPOCH,
        10,
    );
    let calls = AtomicUsize::new(0);
    for _ in 0..2 {
        let result = resolve_all(&cache, std::slice::from_ref(&entry), |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            None
        });
        assert!(result.is_empty());
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let complete = (entry.0.clone(), entry.1, 20);
    let result = resolve_all(&cache, &[complete], |_| Some(42));
    assert_eq!(**result.get(&entry.0).unwrap(), 42);
}

#[test]
fn codex_sessions_normalize_without_inventing_claude_metadata() {
    let cfg = mixed_config();
    let cache = Default::default();
    let codex_cache = Default::default();
    let value =
        serde_json::to_value(build_payload(&cfg, &cache, &codex_cache, &PidLiveProbe)).unwrap();
    let sessions: Vec<_> = value["projects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["sessions"].as_array().unwrap())
        .collect();
    let codex: Vec<_> = sessions.iter().filter(|s| s["agent"] == "codex").collect();
    assert_eq!(
        codex.len(),
        2,
        "exec, subagents and archived sessions are excluded"
    );
    assert!(sessions
        .iter()
        .any(|s| s["agent"] == "claude" && s["id"] == S1));
    let s = codex.iter().find(|s| s["id"] == S1).unwrap();
    assert_eq!(s["title"], "Codex の改名済みセッション");
    assert_eq!(
        s["messages"], 6,
        "event_msg copies and tool calls must not double count"
    );
    assert_eq!(s["model"], "gpt-example/gpt-example-2");
    assert_eq!(
        s["tokens"],
        json!({"input":180,"output":40,"cache_read":120,"cache_creation":0})
    );
    assert_eq!(s["branch"], "feature/codex");
    assert!(s["live"].is_null());
    assert!(s["expires"].is_null());
    assert!(s["expire_days"].is_null());
    let cmd = s["resume"].as_str().unwrap();
    assert!(cmd.starts_with("cd '/home/alice/proj alpha' && env CODEX_HOME="));
    assert!(cmd.ends_with(&format!("codex resume {S1}")));
    assert!(cmd.contains(cfg.codex_home.to_str().unwrap()));
    let untitled = codex.iter().find(|s| s["id"] != S1).unwrap();
    assert_eq!(untitled["title"], "設計を確認して");
    assert!(untitled["tokens"].is_null());
    assert!(!cache.read().unwrap().is_empty());
    assert_eq!(
        codex_cache.read().unwrap().len(),
        4,
        "excluded files are cached too"
    );
    let repeat =
        serde_json::to_value(build_payload(&cfg, &cache, &codex_cache, &PidLiveProbe)).unwrap();
    assert_eq!(
        value, repeat,
        "cache hits must not evict another agent's entries"
    );
}

#[tokio::test]
async fn codex_preview_and_resume_resolve_the_agent_and_validate_ids() {
    use agent_session_hub::agents::{Agent, Host};
    let cfg = mixed_config();
    let target = Agent::Codex.target(&cfg, Host::Wsl, S1).unwrap();
    assert_eq!(target.cwd, "/home/alice/proj alpha");
    assert_eq!(target.title, "Codex の改名済みセッション");
    assert_eq!(target.command.program, "codex");
    assert_eq!(target.command.args, ["resume", S1]);
    assert!(Agent::Codex.target(&cfg, Host::Wsl, "../../etc/passwd").is_none());
    assert!(Agent::Codex.target(&cfg, Host::Wsl, "--help").is_none());
    let router = build_router(Arc::new(AppState {
        cfg,
        cache: Default::default(),
        codex_cache: Default::default(),
        live: Box::new(PidLiveProbe),
        ghq: Default::default(),
    }), "127.0.0.1");
    let (status, body) = call(
        &router,
        "GET",
        &format!("/api/session/{S1}?agent=codex"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    let preview: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        preview,
        json!({
            "first": [{"role":"user","text":"一覧画面を作って"}, {"role":"assistant","text":"構成を確認します"}],
            "last": [{"role":"user","text":"<div> を表示して"}, {"role":"assistant","text":"完了しました"}],
            "count": 6
        })
    );
    let (status, claude) = call(&router, "GET", &format!("/api/session/{S1}"), "").await;
    assert_eq!(status, 200);
    assert_ne!(body, claude);
    assert_eq!(
        call(
            &router,
            "GET",
            &format!("/api/session/{S1}?agent=unknown"),
            ""
        )
        .await
        .0,
        400
    );
    assert_eq!(
        call(
            &router,
            "POST",
            "/api/open-terminal",
            &format!(r#"{{"id":"{S1}","agent":"unknown"}}"#)
        )
        .await
        .0,
        400
    );
    for id in [S3, S4, "55555555-5555-4555-8555-555555555555", "--help"] {
        assert_eq!(
            call(
                &router,
                "GET",
                &format!("/api/session/{id}?agent=codex"),
                ""
            )
            .await
            .0,
            404
        );
    }
}

#[test]
fn codex_names_refresh_without_reparsing_and_marks_preserve_namespaces() {
    use agent_session_hub::agents::codex;
    let root = std::env::temp_dir().join(format!("ccs-codex-update-{}", std::process::id()));
    let dir = root.join("sessions/2026/09/01");
    std::fs::create_dir_all(&dir).unwrap();
    let filename = format!("rollout-2026-09-01T00-00-00-{S1}.jsonl");
    std::fs::copy(
        tests_dir()
            .join("fixtures/codex/sessions/2026/09/01")
            .join(&filename),
        dir.join(&filename),
    )
    .unwrap();
    let mut cfg = mixed_config();
    cfg.codex_home = root.clone();
    let cache = Default::default();
    let first = codex::projects(&cfg, &cache);
    assert_eq!(first[0].sessions[0].title, "一覧画面を作って");
    std::fs::write(
        root.join("session_index.jsonl"),
        format!(r#"{{"id":"{S1}","thread_name":"新しい名前"}}"#),
    )
    .unwrap();
    assert_eq!(
        codex::projects(&cfg, &cache)[0].sessions[0].title,
        "新しい名前"
    );
    let marks = json!({"dismissed":[S1], "later":[format!("codex:{S1}")]});
    let path = root.join("state.json");
    save_state(&path, &marks).unwrap();
    assert_eq!(serde_json::to_value(load_state(&path)).unwrap(), marks);
    std::fs::remove_file(dir.join(filename)).unwrap();
    assert!(codex::projects(&cfg, &cache).is_empty());
    assert!(cache.read().unwrap().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}
