use std::sync::{Arc, RwLock};

use agent_session_hub::agents::claude::live;
use agent_session_hub::http::{build_router, AppState};
use agent_session_hub::{cache, config, repos};

struct Args {
    terminal: Option<agent_session_hub::terminals::Terminal>,
    host: String,
    port: u16,
    no_open: bool,
    wt_profile: Option<String>,
}

fn parse_args() -> Args {
    let mut args = Args {
        terminal: None,
        host: "127.0.0.1".into(),
        port: 8765,
        no_open: false,
        wt_profile: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--terminal" => {
                let value = it
                    .next()
                    .unwrap_or_else(|| die("--terminal に値がありません"));
                args.terminal = Some(
                    agent_session_hub::terminals::Terminal::parse(&value).unwrap_or_else(|| {
                        die("--terminal は auto / windows-terminal / terminator / foot / rio を指定してください")
                    }),
                );
            }
            "--host" => args.host = it.next().unwrap_or_else(|| die("--host に値がありません")),
            "--port" => {
                let v = it.next().unwrap_or_else(|| die("--port に値がありません"));
                args.port = v
                    .parse()
                    .unwrap_or_else(|_| die(&format!("不正なポート: {v}")));
            }
            "--no-open" => args.no_open = true,
            "--wt-profile" => {
                args.wt_profile = Some(
                    it.next()
                        .unwrap_or_else(|| die("--wt-profile に値がありません")),
                )
            }
            other => die(&format!("不明な引数: {other}")),
        }
    }
    args
}

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2);
}

fn open_browser(url: &str) {
    let is_wsl = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.to_lowercase().contains("microsoft"))
        .unwrap_or(false);
    let candidates: &[&str] = if is_wsl {
        &["wslview", "explorer.exe"]
    } else if cfg!(target_os = "macos") {
        &["open"]
    } else {
        &["xdg-open"]
    };
    for cmd in candidates {
        if std::process::Command::new(cmd)
            .arg(url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return;
        }
    }
}

#[tokio::main]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("claude-statusline") {
        let dir = config::claude_usage_dir(&config::state_path());
        if let Err(e) = agent_session_hub::agents::claude::usage::run_statusline(&dir) {
            die(&format!("利用量の記録に失敗: {e}"));
        }
        return;
    }
    let args = parse_args();
    #[cfg(unix)]
    let interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt());
    #[cfg(windows)]
    let interrupt = tokio::signal::windows::ctrl_c();
    let mut interrupt = interrupt.unwrap_or_else(|e| die(&format!("Ctrl+C の登録に失敗: {e}")));

    let mut cfg = config::Config::from_env();
    if let Some(terminal) = args.terminal {
        cfg.terminal = terminal;
        cfg.refresh_terminal();
    }
    if args.wt_profile.is_some() {
        cfg.wt_profile = args.wt_profile.clone();
    }

    let state = Arc::new(AppState {
        cfg,
        cache: RwLock::new(cache::ParseCache::default()),
        codex_cache: Default::default(),
        live: Box::new(live::PidLiveProbe),
        ghq: Default::default(),
    });

    {
        let st = Arc::clone(&state);
        std::thread::spawn(move || {
            repos::warm(&st.ghq, &st.cfg.login_shell);
            if st.cfg.win_claude_dir.is_some() {
                repos::list_win_repos();
            }
        });
    }

    let router = build_router(state, &args.host);

    let addr = format!("{}:{}", args.host, args.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| die(&format!("bind 失敗 {addr}: {e}")));
    let url = format!("http://{addr}/");
    println!("✅ live server: {url}  (Ctrl+C で停止)");
    if !args.no_open {
        std::thread::spawn(move || open_browser(&url));
    }
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            interrupt.recv().await;
        })
        .await
        .unwrap();
}
