use std::env;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Config {
    pub agent: Option<crate::agents::Agent>,
    pub codex_home: PathBuf,
    pub terminal: crate::terminals::Terminal,
    pub terminator_exe: Option<PathBuf>,
    pub foot_exe: Option<PathBuf>,
    pub rio_exe: Option<PathBuf>,
    pub has_wayland: bool,
    pub has_display: bool,
    pub projects_dir: PathBuf,
    pub sessions_dir: PathBuf,
    pub settings_path: PathBuf,
    pub state_path: PathBuf,
    pub now: Option<f64>,
    pub can_terminal: bool,
    pub tz: Option<chrono_tz::Tz>,
    pub wt_profile: Option<String>,
    pub wsl_distro: Option<String>,
    pub wt_exe: Option<PathBuf>,
    pub wsl_exe: Option<PathBuf>,
    pub login_shell: String,
    pub aws_config_path: PathBuf,
    pub win_claude_dir: Option<PathBuf>,
    pub win_wt_profile: String,
}

pub struct ClaudeRoot {
    pub host: crate::agents::Host,
    pub projects_dir: PathBuf,
    pub sessions_dir: PathBuf,
    pub settings_path: PathBuf,
}

impl ClaudeRoot {
    fn new(host: crate::agents::Host, dir: &std::path::Path) -> Self {
        Self {
            host,
            projects_dir: dir.join("projects"),
            sessions_dir: dir.join("sessions"),
            settings_path: dir.join("settings.json"),
        }
    }
}

pub const DEFAULT_WIN_WT_PROFILE: &str = "PowerShell";

pub fn find_win_claude_dir(users: &std::path::Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(users)
        .ok()?
        .flatten()
        .map(|e| e.path().join(".claude"))
        .filter(|d| d.join("projects").is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter().next()
}

fn win_claude_dir() -> Option<PathBuf> {
    if !env_flag("CCS_WIN_CLAUDE", true) {
        return None;
    }
    match env::var("CCS_WIN_CLAUDE_HOME") {
        Ok(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => find_win_claude_dir(std::path::Path::new("/mnt/c/Users")),
    }
}

pub fn pick_login_shell(env_shell: Option<&str>) -> String {
    match env_shell {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => "bash".to_string(),
    }
}

pub fn parse_agent(value: &str) -> Result<Option<crate::agents::Agent>, &'static str> {
    match value {
        "" | "all" => Ok(None),
        value => crate::agents::Agent::parse(value)
            .map(Some)
            .ok_or("CCS_AGENT must be all, claude or codex"),
    }
}

pub fn parse_terminal(value: &str) -> Result<crate::terminals::Terminal, &'static str> {
    match value {
        "" => Ok(Default::default()),
        value => crate::terminals::Terminal::parse(value)
            .ok_or("CCS_TERMINAL must be auto, windows-terminal, terminator, foot or rio"),
    }
}

fn env_path(var: &str, default: PathBuf) -> PathBuf {
    match env::var(var) {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => default,
    }
}

pub fn env_flag(var: &str, default: bool) -> bool {
    match env::var(var) {
        Err(_) => default,
        Ok(v) => !matches!(v.as_str(), "" | "0" | "false" | "False"),
    }
}

fn home() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".into()))
}

pub fn state_path() -> PathBuf {
    env_path(
        "CCS_STATE",
        home()
            .join(".cache")
            .join("agent-session-hub")
            .join("state.json"),
    )
}

/// Next to the state file, so that `CCS_STATE` moves both.
pub fn claude_usage_dir(state_path: &std::path::Path) -> PathBuf {
    state_path.with_file_name("claude-usage")
}

impl Config {
    pub fn claude_usage_dir(&self) -> PathBuf {
        claude_usage_dir(&self.state_path)
    }

    pub fn from_env() -> Self {
        let claude_dir = env_path("CCS_HOME", home().join(".claude"));
        let wt_exe = crate::terminals::windows::find_wt();
        let wsl_exe = crate::terminals::windows::find_wsl();
        let mut cfg = Config {
            agent: parse_agent(&env::var("CCS_AGENT").unwrap_or_default()).unwrap_or_else(
                |error| {
                    eprintln!("{error}");
                    std::process::exit(2);
                },
            ),
            codex_home: env_path(
                "CCS_CODEX_HOME",
                env_path("CODEX_HOME", home().join(".codex")),
            ),
            terminal: parse_terminal(&env::var("CCS_TERMINAL").unwrap_or_default())
                .unwrap_or_else(|error| {
                    eprintln!("{error}");
                    std::process::exit(2);
                }),
            terminator_exe: crate::terminals::find_executable("terminator"),
            foot_exe: crate::terminals::find_executable("foot"),
            rio_exe: crate::terminals::find_executable("rio"),
            has_wayland: env::var("WAYLAND_DISPLAY").is_ok_and(|v| !v.is_empty()),
            has_display: ["DISPLAY", "WAYLAND_DISPLAY"]
                .iter()
                .any(|k| env::var(k).is_ok_and(|v| !v.is_empty())),
            projects_dir: claude_dir.join("projects"),
            sessions_dir: claude_dir.join("sessions"),
            settings_path: claude_dir.join("settings.json"),
            state_path: state_path(),
            now: env::var("CCS_NOW").ok().and_then(|v| v.parse().ok()),
            can_terminal: false,
            tz: env::var("TZ").ok().and_then(|v| v.parse().ok()),
            wt_profile: env::var("CCS_WT_PROFILE").ok().filter(|s| !s.is_empty()),
            wsl_distro: env::var("WSL_DISTRO_NAME").ok().filter(|s| !s.is_empty()),
            wt_exe,
            wsl_exe,
            login_shell: pick_login_shell(env::var("SHELL").ok().as_deref()),
            aws_config_path: env_path(
                "CCS_AWS_CONFIG",
                env_path("AWS_CONFIG_FILE", home().join(".aws").join("config")),
            ),
            win_claude_dir: win_claude_dir(),
            win_wt_profile: env::var("CCS_WIN_WT_PROFILE")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| DEFAULT_WIN_WT_PROFILE.into()),
        };
        cfg.refresh_terminal();
        cfg
    }

    pub fn refresh_terminal(&mut self) {
        self.can_terminal =
            env_flag("CCS_CAN_TERMINAL", true) && crate::terminals::selected(self).is_some();
    }

    pub fn claude_root(&self, host: crate::agents::Host) -> Option<ClaudeRoot> {
        use crate::agents::Host;
        match host {
            Host::Wsl => Some(ClaudeRoot {
                host,
                projects_dir: self.projects_dir.clone(),
                sessions_dir: self.sessions_dir.clone(),
                settings_path: self.settings_path.clone(),
            }),
            Host::Windows => self.win_claude_dir.as_deref().map(|d| ClaudeRoot::new(host, d)),
        }
    }

    pub fn claude_roots(&self) -> Vec<ClaudeRoot> {
        [crate::agents::Host::Wsl, crate::agents::Host::Windows]
            .into_iter()
            .filter_map(|h| self.claude_root(h))
            .collect()
    }

    pub fn now_ts(&self) -> f64 {
        self.now.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_selection_accepts_only_supported_values() {
        use crate::agents::Agent;
        assert_eq!(parse_agent(""), Ok(None));
        assert_eq!(parse_agent("all"), Ok(None));
        assert_eq!(parse_agent("claude"), Ok(Some(Agent::Claude)));
        assert_eq!(parse_agent("codex"), Ok(Some(Agent::Codex)));
        for value in ["both", "Claude", "claude,codex", " "] {
            assert!(parse_agent(value).is_err());
        }
    }

    #[test]
    fn an_empty_terminal_means_auto_and_an_unknown_one_is_an_error() {
        use crate::terminals::Terminal;
        assert_eq!(parse_terminal(""), Ok(Terminal::Auto));
        assert_eq!(parse_terminal("auto"), Ok(Terminal::Auto));
        assert_eq!(parse_terminal("foot"), Ok(Terminal::Foot));
        assert!(parse_terminal("xterm").is_err());
    }

    #[test]
    fn the_windows_claude_dir_is_the_first_user_with_projects() {
        let root = std::env::temp_dir().join(format!("ccs-win-users-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("Public")).unwrap();
        std::fs::create_dir_all(root.join("b/.claude/projects")).unwrap();
        std::fs::create_dir_all(root.join("a/.claude")).unwrap();
        assert_eq!(find_win_claude_dir(&root), Some(root.join("b/.claude")));
        std::fs::create_dir_all(root.join("a/.claude/projects")).unwrap();
        assert_eq!(find_win_claude_dir(&root), Some(root.join("a/.claude")));
        assert_eq!(find_win_claude_dir(&root.join("missing")), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn login_shell_comes_from_env() {
        assert_eq!(pick_login_shell(Some("/bin/zsh")), "/bin/zsh");
    }

    #[test]
    fn login_shell_falls_back_to_bash_when_env_is_absent_or_empty() {
        assert_eq!(pick_login_shell(None), "bash");
        assert_eq!(pick_login_shell(Some("")), "bash");
    }
}
