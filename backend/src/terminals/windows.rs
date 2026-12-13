use crate::config::Config;
use std::path::PathBuf;
pub fn find_wt() -> Option<PathBuf> {
    let base = PathBuf::from("/mnt/c/Users");
    let rd = std::fs::read_dir(&base).ok()?;
    for e in rd.flatten() {
        let p = e.path().join("AppData/Local/Microsoft/WindowsApps/wt.exe");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn find_wsl() -> Option<PathBuf> {
    for p in [
        "/mnt/c/Windows/System32/wsl.exe",
        "/mnt/c/WINDOWS/system32/wsl.exe",
    ] {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    None
}

pub(crate) fn to_windows_path(p: &std::path::Path) -> Option<String> {
    let rest = p.to_str()?.strip_prefix("/mnt/")?;
    let (drive, tail) = rest.split_once('/')?;
    if drive.len() != 1 {
        return None;
    }
    Some(format!(
        "{}:\\{}",
        drive.to_uppercase(),
        tail.replace('/', "\\")
    ))
}

pub(crate) fn wt_escape(s: &str) -> String {
    s.replace(';', "\\;")
}

pub(crate) fn build_win_args(cfg: &Config, title: &str, cwd: &str, command: Option<&str>) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        "-w".into(),
        "0".into(),
        "new-tab".into(),
        "--profile".into(),
        cfg.win_wt_profile.clone(),
        "--title".into(),
        title.into(),
    ];
    if !cwd.is_empty() {
        argv.push("-d".into());
        argv.push(cwd.into());
    }
    argv.extend(["--".into(), "pwsh.exe".into()]);
    if let Some(command) = command {
        argv.extend(["-NoExit".into(), "-Command".into(), command.into()]);
    }
    argv.iter().map(|a| wt_escape(a)).collect()
}

pub(crate) fn build_wt_args(
    cfg: &Config,
    wsl: &std::path::Path,
    title: &str,
    inner: &str,
) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        "-w".into(),
        "0".into(),
        "new-tab".into(),
        "--title".into(),
        title.into(),
    ];
    if let Some(profile) = &cfg.wt_profile {
        argv.push("--profile".into());
        argv.push(profile.clone());
    }
    argv.push("--".into());
    argv.push(to_windows_path(wsl).unwrap_or_else(|| "wsl.exe".into()));
    if let Some(distro) = &cfg.wsl_distro {
        argv.push("-d".into());
        argv.push(distro.clone());
    }
    argv.extend([
        "--exec".into(),
        cfg.login_shell.clone(),
        "-ic".into(),
        inner.into(),
    ]);
    argv.iter().map(|a| wt_escape(a)).collect()
}
