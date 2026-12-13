use std::sync::{Arc, RwLock};

use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use serde_json::Value;

use crate::agents::claude::live::LiveProbe;
use crate::agents::{codex, Agent, Host};
use crate::cache::ParseCache;
use crate::config::Config;
use crate::launch::{open_launch, open_terminal, LaunchMode};
use crate::payload::build_payload;
use crate::state::{load_state, save_state};

pub struct AppState {
    pub cfg: Config,
    pub cache: RwLock<ParseCache<crate::agents::claude::parse::ParsedSession>>,
    pub codex_cache: RwLock<ParseCache<codex::Parsed>>,
    pub live: Box<dyn LiveProbe>,
    pub ghq: crate::repos::GhqCache,
}

fn resp(code: StatusCode, ctype: &str, body: Vec<u8>) -> Response {
    Response::builder()
        .status(code)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_FRAME_OPTIONS, "DENY")
        .body(axum::body::Body::from(body))
        .unwrap()
}

fn json_resp<T: serde::Serialize>(v: &T) -> Response {
    let body = serde_json::to_vec(v).unwrap_or_else(|_| b"{}".to_vec());
    resp(StatusCode::OK, "application/json; charset=utf-8", body)
}

fn text_404(msg: &str) -> Response {
    resp(StatusCode::NOT_FOUND, "text/plain", msg.as_bytes().to_vec())
}

fn bad_request(msg: &str) -> Response {
    resp(
        StatusCode::BAD_REQUEST,
        "text/plain; charset=utf-8",
        format!("bad request: {msg}").into_bytes(),
    )
}

async fn api_sessions(State(st): State<Arc<AppState>>) -> Response {
    json_resp(&build_payload(
        &st.cfg,
        &st.cache,
        &st.codex_cache,
        st.live.as_ref(),
    ))
}

#[derive(serde::Deserialize)]
struct SessionQuery {
    #[serde(default)]
    agent: Agent,
    #[serde(default)]
    host: Host,
}

async fn api_session_preview(
    State(st): State<Arc<AppState>>,
    AxPath(sid): AxPath<String>,
    Query(query): Query<SessionQuery>,
) -> Response {
    match query.agent.preview(&st.cfg, query.host, &sid) {
        None => text_404("no such session"),
        Some(preview) => json_resp(&preview),
    }
}

async fn api_state_get(State(st): State<Arc<AppState>>) -> Response {
    json_resp(&load_state(&st.cfg.state_path))
}

fn read_body_object(body: &Bytes) -> Result<Value, String> {
    if body.is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("body must be an object".into());
    }
    Ok(v)
}

async fn api_state_post(State(st): State<Arc<AppState>>, body: Bytes) -> Response {
    match read_body_object(&body) {
        Err(e) => bad_request(&e),
        Ok(raw) => match save_state(&st.cfg.state_path, &raw) {
            Ok(state) => json_resp(&state),
            Err(e) => bad_request(&e.to_string()),
        },
    }
}

async fn api_repos(State(st): State<Arc<AppState>>) -> Response {
    json_resp(&crate::repos::list_all(&st.cfg, &st.ghq))
}

async fn api_aws_profiles(State(st): State<Arc<AppState>>) -> Response {
    json_resp(&crate::aws::list_profiles(&st.cfg.aws_config_path))
}

fn read_host(raw: &Value) -> Result<Host, &'static str> {
    match raw.get("host") {
        None => Ok(Host::Wsl),
        Some(v) => v.as_str().and_then(Host::parse).ok_or("不明なホストです"),
    }
}

fn read_profile(raw: &Value) -> Option<&str> {
    raw.get("profile")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

async fn api_launch(State(st): State<Arc<AppState>>, body: Bytes) -> Response {
    let raw = match read_body_object(&body) {
        Err(e) => return bad_request(&e),
        Ok(v) => v,
    };
    let cwd = raw.get("cwd").and_then(Value::as_str).unwrap_or("");
    let Some(mode) = raw
        .get("mode")
        .and_then(Value::as_str)
        .and_then(LaunchMode::parse)
    else {
        return resp(
            StatusCode::BAD_REQUEST,
            "text/plain; charset=utf-8",
            "起動モードが不正です".into(),
        );
    };
    let host = match read_host(&raw) {
        Ok(host) => host,
        Err(e) => return bad_request(e),
    };
    match open_launch(&st.cfg, &st.ghq, cwd, mode, host, read_profile(&raw)) {
        Ok(()) => json_resp(&serde_json::json!({"ok": true})),
        Err(msg) => resp(
            StatusCode::BAD_REQUEST,
            "text/plain; charset=utf-8",
            msg.into_bytes(),
        ),
    }
}

async fn api_open_terminal(State(st): State<Arc<AppState>>, body: Bytes) -> Response {
    let raw = match read_body_object(&body) {
        Err(e) => return bad_request(&e),
        Ok(v) => v,
    };
    let sid = raw
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let agent = match raw.get("agent") {
        None => Agent::Claude,
        Some(v) => match v.as_str().and_then(Agent::parse) {
            Some(agent) => agent,
            None => return bad_request("不明なエージェントです"),
        },
    };
    let host = match read_host(&raw) {
        Ok(host) => host,
        Err(e) => return bad_request(e),
    };
    match open_terminal(&st.cfg, agent, host, &sid, read_profile(&raw)) {
        Ok(()) => json_resp(&serde_json::json!({"ok": true})),
        Err(msg) => resp(
            StatusCode::BAD_REQUEST,
            "text/plain; charset=utf-8",
            msg.into_bytes(),
        ),
    }
}

#[derive(rust_embed::RustEmbed)]
#[folder = "../frontend/dist/"]
struct Assets;

fn content_type_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

async fn static_fallback(req: Request) -> Response {
    let rel = match req.uri().path() {
        "/" | "/index.html" => "index.html",
        p => p.trim_start_matches('/'),
    };
    match Assets::get(rel) {
        Some(f) => resp(StatusCode::OK, content_type_for(rel), f.data.into_owned()),
        None => text_404("not found"),
    }
}

pub fn build_router(state: Arc<AppState>, bind_host: &str) -> Router {
    let bind_host: Arc<str> = bind_host.into();
    Router::new()
        .route("/api/sessions", get(api_sessions))
        .route("/api/session/{sid}", get(api_session_preview))
        .route("/api/state", get(api_state_get).post(api_state_post))
        .route("/api/open-terminal", post(api_open_terminal))
        .route("/api/repos", get(api_repos))
        .route("/api/aws-profiles", get(api_aws_profiles))
        .route("/api/launch", post(api_launch))
        .fallback(static_fallback)
        .layer(middleware::from_fn(move |req: Request, next: Next| {
            let checked = crate::guard::check(req.method(), req.headers(), &bind_host);
            async move {
                match checked {
                    Ok(()) => next.run(req).await,
                    Err((code, msg)) => resp(code, "text/plain", msg.as_bytes().to_vec()),
                }
            }
        }))
        .with_state(state)
}
