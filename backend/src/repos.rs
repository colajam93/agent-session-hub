use crate::agents::Host;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(serde::Serialize, PartialEq, Debug)]
pub struct Repo {
    pub path: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<Host>,
}

#[derive(serde::Serialize)]
pub struct ReposOut {
    pub can_launch: bool,
    pub repos: Vec<Repo>,
}

const MARKER: &str = "@@@CCS-REPOS@@@";

#[derive(Clone, PartialEq, Debug)]
pub struct GhqEnv {
    pub bin: std::path::PathBuf,
    pub root: String,
}

pub type GhqCache = std::sync::Mutex<Option<GhqEnv>>;

fn probe_ghq_env(login_shell: &str) -> Option<GhqEnv> {
    let script = format!("printf '%s\\n' {MARKER}; command -v ghq && ghq root");
    let mut command = std::process::Command::new(login_shell);
    command.args(["-ic", &script]);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let out = command.output().ok()?;
    parse_ghq_env(std::str::from_utf8(&out.stdout).ok()?)
}

pub fn parse_ghq_env(stdout: &str) -> Option<GhqEnv> {
    let after = stdout.split_once(MARKER)?.1;
    let mut lines = after.lines().map(str::trim).filter(|l| !l.is_empty());
    let bin = lines.next()?;
    let root = lines.next()?;
    Some(GhqEnv { bin: std::path::PathBuf::from(bin), root: root.to_string() })
}

fn run_ghq_list(env: &GhqEnv) -> Option<String> {
    let out = std::process::Command::new(&env.bin)
        .arg("list")
        .env("GHQ_ROOT", &env.root)
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok())?
}

pub fn list_repos(cache: &GhqCache, login_shell: &str) -> ReposOut {
    resolve_and_list(cache, || probe_ghq_env(login_shell), run_ghq_list)
}

pub fn warm(cache: &GhqCache, login_shell: &str) {
    let _ = list_repos(cache, login_shell);
}

pub fn resolve_and_list(
    cache: &GhqCache,
    probe: impl Fn() -> Option<GhqEnv>,
    list: impl Fn(&GhqEnv) -> Option<String>,
) -> ReposOut {
    let cached = cache.lock().ok().and_then(|c| c.clone());
    if let Some(env) = cached {
        if let Some(out) = list(&env) {
            return build_output(Some(&env.root), Some(&out));
        }
        if let Ok(mut c) = cache.lock() {
            *c = None;
        }
    }
    let Some(env) = probe() else {
        return build_output(None, None);
    };
    let Some(out) = list(&env) else {
        return build_output(None, None);
    };
    if let Ok(mut c) = cache.lock() {
        *c = Some(env.clone());
    }
    build_output(Some(&env.root), Some(&out))
}

pub fn resolve_candidate<'a>(repos: &'a [Repo], cwd: &str) -> Option<&'a Repo> {
    repos.iter().find(|r| r.path == cwd)
}

pub fn build_output(root: Option<&str>, list: Option<&str>) -> ReposOut {
    let (Some(root), Some(list)) = (root, list) else {
        return ReposOut { can_launch: false, repos: Vec::new() };
    };
    let root = root.trim().trim_end_matches('/');
    let repos = list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|label| Repo { path: format!("{root}/{label}"), label: label.to_string(), host: None })
        .collect();
    ReposOut { can_launch: true, repos }
}

pub fn list_all(cfg: &crate::config::Config, cache: &GhqCache) -> ReposOut {
    let mut out = list_repos(cache, &cfg.login_shell);
    if cfg.win_claude_dir.is_some() {
        let win = list_win_repos();
        out.can_launch |= !win.is_empty();
        out.repos.extend(win);
    }
    out
}

#[derive(Clone, PartialEq, Debug)]
pub struct WinGhq {
    pub bin: PathBuf,
    pub root: String,
}

static WIN_GHQ: LazyLock<Mutex<Option<WinGhq>>> = LazyLock::new(|| Mutex::new(None));

pub fn to_wsl_path(p: &str) -> Option<PathBuf> {
    let (drive, rest) = p.split_once(':')?;
    let drive = drive.chars().next().filter(|c| c.is_ascii_alphabetic() && drive.len() == 1)?;
    let rest = rest.trim_start_matches(['\\', '/']).replace('\\', "/");
    Some(PathBuf::from(format!("/mnt/{}/{rest}", drive.to_ascii_lowercase())))
}

const WIN_GHQ_TIMEOUT: Duration = Duration::from_secs(5);

fn run_windows(bin: &Path, args: &[&str], deadline: Instant) -> Option<String> {
    let out = crate::interop::run(bin, args, deadline)?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok())?
}

fn probe_win_ghq(deadline: Instant) -> Option<WinGhq> {
    let bin = match std::env::var("CCS_WIN_GHQ") {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => {
            let out = run_windows(Path::new("/mnt/c/Windows/System32/cmd.exe"), &["/d", "/c", "where", "ghq"], deadline)?;
            to_wsl_path(out.lines().next()?.trim())?
        }
    };
    let root = run_windows(&bin, &["root"], deadline)?.trim().to_string();
    (!root.is_empty()).then_some(WinGhq { bin, root })
}

pub fn build_win_repos(root: &str, list: &str) -> Vec<Repo> {
    let root = root.trim().trim_end_matches(['\\', '/']);
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|label| Repo {
            path: format!("{root}\\{}", label.replace('/', "\\")),
            label: label.to_string(),
            host: Some(Host::Windows),
        })
        .collect()
}

pub fn list_win_repos() -> Vec<Repo> {
    let deadline = Instant::now() + WIN_GHQ_TIMEOUT;
    let cached = WIN_GHQ.lock().ok().and_then(|c| c.clone());
    if let Some(ghq) = cached {
        if let Some(list) = run_windows(&ghq.bin, &["list"], deadline) {
            return build_win_repos(&ghq.root, &list);
        }
    }
    let Some(ghq) = probe_win_ghq(deadline) else { return Vec::new() };
    if let Ok(mut c) = WIN_GHQ.lock() {
        *c = Some(ghq.clone());
    }
    let Some(list) = run_windows(&ghq.bin, &["list"], deadline) else { return Vec::new() };
    build_win_repos(&ghq.root, &list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;

    #[test]
    fn windows_repositories_get_backslash_paths_and_the_windows_host() {
        let repos = build_win_repos("C:\\Users\\u\\ghq\r\n", "github.com/a/b\r\n\r\n");
        assert_eq!(
            repos,
            vec![Repo {
                path: r"C:\Users\u\ghq\github.com\a\b".into(),
                label: "github.com/a/b".into(),
                host: Some(Host::Windows),
            }]
        );
    }

    #[test]
    fn a_windows_path_becomes_a_wsl_path() {
        assert_eq!(to_wsl_path(r"C:\Program Files\x.exe"), Some(PathBuf::from("/mnt/c/Program Files/x.exe")));
        assert_eq!(to_wsl_path("/usr/bin/x"), None);
        assert_eq!(to_wsl_path(r"\\server\x"), None);
    }

    #[test]
    fn ghq_list_lines_become_full_path_candidates() {
        let out = build_output(Some("/home/u/work/ghq"), Some("github.com/a/b\ngitlab.com/c/d\n"));
        assert!(out.can_launch);
        assert_eq!(
            out.repos,
            vec![
                Repo { path: "/home/u/work/ghq/github.com/a/b".into(), label: "github.com/a/b".into(), host: None },
                Repo { path: "/home/u/work/ghq/gitlab.com/c/d".into(), label: "gitlab.com/c/d".into(), host: None },
            ]
        );
    }

    #[test]
    fn no_candidates_when_ghq_is_unavailable() {
        for (root, list) in [(None, None), (Some("/r"), None), (None, Some("a/b/c"))] {
            let out = build_output(root, list);
            assert!(!out.can_launch);
            assert!(out.repos.is_empty());
        }
    }

    #[test]
    fn only_an_exact_path_is_a_valid_launch_target() {
        let out = build_output(Some("/r"), Some("h/u/a\n"));
        assert!(resolve_candidate(&out.repos, "/r/h/u/a").is_some());
        assert!(resolve_candidate(&out.repos, "/r/h/u/a/").is_none());
        assert!(resolve_candidate(&out.repos, "/r/h/u/a/sub").is_none());
        assert!(resolve_candidate(&out.repos, "/r/h/u").is_none());
        assert!(resolve_candidate(&out.repos, "/r/h/u/a; id").is_none());
        assert!(resolve_candidate(&out.repos, "").is_none());
    }

    #[test]
    fn ghq_env_is_parsed_from_the_marked_output() {
        let stdout = "Welcome!\nmise activated\n\
                      @@@CCS-REPOS@@@\n/home/u/.local/share/mise/installs/ghq/1.8.0/ghq\n/home/u/work/ghq\n";
        assert_eq!(
            parse_ghq_env(stdout),
            Some(GhqEnv {
                bin: PathBuf::from("/home/u/.local/share/mise/installs/ghq/1.8.0/ghq"),
                root: "/home/u/work/ghq".into(),
            })
        );
    }

    #[test]
    fn ghq_env_is_none_unless_both_lines_are_present() {
        assert!(parse_ghq_env("zsh: command not found: ghq\n").is_none());
        assert!(parse_ghq_env("@@@CCS-REPOS@@@\n").is_none());
        assert!(parse_ghq_env("@@@CCS-REPOS@@@\n/usr/bin/ghq\n").is_none());
    }

    fn env_for(root: &str) -> GhqEnv {
        GhqEnv { bin: PathBuf::from("/x/ghq"), root: root.into() }
    }

    #[test]
    fn the_resolved_ghq_is_reused_without_probing_again() {
        let cache = GhqCache::default();
        let (probes, lists) = (Cell::new(0), Cell::new(0));
        let probe = || {
            probes.set(probes.get() + 1);
            Some(env_for("/r"))
        };
        let list = |_: &GhqEnv| {
            lists.set(lists.get() + 1);
            Some("h/u/a\n".to_string())
        };
        for _ in 0..3 {
            assert_eq!(resolve_and_list(&cache, probe, list).repos.len(), 1);
        }
        assert_eq!((probes.get(), lists.get()), (1, 3));
    }

    #[test]
    fn a_failed_probe_is_not_memoized() {
        let cache = GhqCache::default();
        let probes = Cell::new(0);
        let probe = || {
            probes.set(probes.get() + 1);
            None
        };
        let list = |_: &GhqEnv| Some(String::new());
        assert!(!resolve_and_list(&cache, probe, list).can_launch);
        assert!(!resolve_and_list(&cache, probe, list).can_launch);
        assert_eq!(probes.get(), 2);
    }

    #[test]
    fn a_stale_ghq_path_triggers_a_reprobe() {
        let cache = GhqCache::default();
        *cache.lock().unwrap() = Some(env_for("/old"));
        let probes = Cell::new(0);
        let probe = || {
            probes.set(probes.get() + 1);
            Some(env_for("/new"))
        };
        let list = |e: &GhqEnv| (e.root == "/new").then(|| "h/u/a\n".to_string());
        let out = resolve_and_list(&cache, probe, list);
        assert_eq!(probes.get(), 1);
        assert_eq!(out.repos[0].path, "/new/h/u/a");
    }

    #[test]
    fn trailing_slash_and_blank_lines_are_ignored() {
        let out = build_output(Some("/home/u/work/ghq/\n"), Some("github.com/a/b\n\n  \n"));
        assert_eq!(
            out.repos,
            vec![Repo { path: "/home/u/work/ghq/github.com/a/b".into(), label: "github.com/a/b".into(), host: None }]
        );
    }
}
