pub mod claude;
pub mod codex;

use crate::{config::Config, launch::CommandSpec};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    #[default]
    Claude,
    Codex,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Host {
    #[default]
    Wsl,
    Windows,
}

impl Host {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "wsl" => Some(Self::Wsl),
            "windows" => Some(Self::Windows),
            _ => None,
        }
    }

    pub fn to_payload(self) -> Option<Self> {
        (self != Self::Wsl).then_some(self)
    }
}

pub struct ResumeTarget {
    pub cwd: String,
    pub title: String,
    pub command: CommandSpec,
}

impl Agent {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }

    pub fn start(self) -> CommandSpec {
        CommandSpec {
            program: match self {
                Self::Claude => "claude",
                Self::Codex => "codex",
            }
            .into(),
            args: vec![],
            env: vec![],
        }
    }

    pub fn resume(self, id: &str) -> CommandSpec {
        let mut command = self.start();
        command.args = vec![
            match self {
                Self::Claude => "--resume",
                Self::Codex => "resume",
            }
            .into(),
            id.into(),
        ];
        command
    }

    pub fn target(self, cfg: &Config, host: Host, id: &str) -> Option<ResumeTarget> {
        match (self, host) {
            (Self::Claude, host) => claude::target(cfg, host, id),
            (Self::Codex, Host::Wsl) => codex::target(cfg, id),
            (Self::Codex, Host::Windows) => None,
        }
    }

    pub fn preview(self, cfg: &Config, host: Host, id: &str) -> Option<Preview> {
        match (self, host) {
            (Self::Claude, host) => {
                let root = cfg.claude_root(host)?;
                claude::preview::find_session_file(&root.projects_dir, id)
                    .map(|p| claude::preview::session_preview(&p))
            }
            (Self::Codex, Host::Wsl) => codex::find(cfg, id).map(|p| p.preview),
            (Self::Codex, Host::Windows) => None,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RateLimits {
    pub recorded_at: i64,
    pub primary: Option<RateWindow>,
    pub secondary: Option<RateWindow>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct RateWindow {
    pub used_percent: f64,
    pub window_minutes: u64,
    pub resets_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Tokens {
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_creation: i64,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Turn {
    pub role: String,
    pub text: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Preview {
    pub first: Vec<Turn>,
    pub last: Vec<Turn>,
    pub count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    #[default]
    Unknown,
    Idle,
    Waiting,
    Busy,
}

impl SessionStatus {
    pub fn to_payload(self) -> Option<Self> {
        (self != SessionStatus::Unknown).then_some(self)
    }
}
