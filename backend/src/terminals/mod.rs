pub mod foot;
pub mod rio;
pub mod terminator;
pub mod windows;
use crate::config::Config;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Terminal {
    #[default]
    Auto,
    Windows,
    Terminator,
    Foot,
    Rio,
}

impl Terminal {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "windows-terminal" => Some(Self::Windows),
            "terminator" => Some(Self::Terminator),
            "foot" => Some(Self::Foot),
            "rio" => Some(Self::Rio),
            _ => None,
        }
    }
}

pub fn find_executable(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain([PathBuf::from("/usr/bin"), PathBuf::from("/usr/local/bin")])
        .map(|p| p.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

pub fn selected(cfg: &Config) -> Option<Terminal> {
    let windows = cfg.wt_exe.is_some() && cfg.wsl_exe.is_some();
    let linux = cfg.terminator_exe.is_some() && cfg.has_display;
    let foot = cfg.foot_exe.is_some() && cfg.has_wayland;
    let rio = cfg.rio_exe.is_some() && cfg.has_display;
    match cfg.terminal {
        Terminal::Auto if windows => Some(Terminal::Windows),
        Terminal::Auto if linux => Some(Terminal::Terminator),
        Terminal::Auto if rio => Some(Terminal::Rio),
        Terminal::Rio if rio => Some(Terminal::Rio),
        Terminal::Windows if windows => Some(Terminal::Windows),
        Terminal::Foot if foot => Some(Terminal::Foot),
        Terminal::Terminator if linux => Some(Terminal::Terminator),
        _ => None,
    }
}

pub fn ensure_available(cfg: &Config) -> Result<(), String> {
    if cfg.can_terminal && selected(cfg).is_some() {
        Ok(())
    } else {
        Err("指定したターミナルが利用できません（Windows Terminal / wsl.exe、Terminator / Rio と DISPLAY / WAYLAND_DISPLAY、または foot と WAYLAND_DISPLAY を確認してください）".into())
    }
}

pub fn command(cfg: &Config, title: &str, inner: &str) -> Result<(PathBuf, Vec<String>), String> {
    ensure_available(cfg)?;
    match selected(cfg).unwrap() {
        Terminal::Windows => Ok((
            cfg.wt_exe.clone().unwrap(),
            windows::build_wt_args(cfg, cfg.wsl_exe.as_deref().unwrap(), title, inner),
        )),
        Terminal::Terminator => Ok((
            cfg.terminator_exe.clone().unwrap(),
            terminator::args(&cfg.login_shell, title, inner),
        )),
        Terminal::Foot => Ok((
            cfg.foot_exe.clone().unwrap(),
            foot::args(&cfg.login_shell, title, inner),
        )),
        Terminal::Rio => Ok((
            cfg.rio_exe.clone().unwrap(),
            rio::args(&cfg.login_shell, title, inner),
        )),
        Terminal::Auto => unreachable!(),
    }
}

pub fn spawn(cfg: &Config, title: &str, inner: &str) -> Result<(), String> {
    let (exe, args) = command(cfg, title, inner)?;
    spawn_command(&exe, &args, None)
}

pub fn spawn_windows(cfg: &Config, title: &str, cwd: &str, command: Option<&str>) -> Result<(), String> {
    let wt = match (&cfg.wt_exe, cfg.can_terminal) {
        (Some(wt), true) => wt,
        _ => return Err("Windows Terminal が利用できません".into()),
    };
    let args = windows::build_win_args(cfg, title, cwd, command);
    let drive = Path::new("/mnt/c");
    spawn_command(wt, &args, drive.is_dir().then_some(drive))
}

fn spawn_command(exe: &Path, args: &[String], cwd: Option<&Path>) -> Result<(), String> {
    let mut command = std::process::Command::new(exe);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("起動に失敗: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
