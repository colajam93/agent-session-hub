use crate::{
    agents::{Agent, Host},
    config::Config,
    terminals,
};

#[derive(Debug, PartialEq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl CommandSpec {
    pub fn shell_command(&self, cwd: &str, profile: Option<&str>) -> String {
        self.render(cwd, profile, false)
    }

    fn render(&self, cwd: &str, profile: Option<&str>, replace: bool) -> String {
        use crate::payload::shlex_quote as quote;
        let mut words = Vec::new();
        if replace {
            words.push("exec".into());
        }
        if let Some(p) = profile {
            words.extend(["aws-vault".into(), "exec".into(), quote(p), "--".into()]);
        }
        if !self.env.is_empty() {
            words.push("env".into());
            words.extend(self.env.iter().map(|(k, v)| quote(&format!("{k}={v}"))));
        }
        words.push(quote(&self.program));
        words.extend(self.args.iter().map(|a| quote(a)));
        let cmd = words.join(" ");
        if cwd.is_empty() {
            cmd
        } else {
            format!("cd {} && {cmd}", quote(cwd))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LaunchMode {
    Claude,
    Codex,
    Shell,
}

impl LaunchMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "shell" => Some(Self::Shell),
            _ => None,
        }
    }
}

pub fn build_inner(mode: LaunchMode, cwd: &str, shell: &str, profile: Option<&str>) -> String {
    match mode {
        LaunchMode::Claude => Agent::Claude.start().shell_command(cwd, profile),
        LaunchMode::Codex => Agent::Codex.start().shell_command(cwd, profile),
        LaunchMode::Shell => CommandSpec {
            program: shell.into(),
            args: vec!["-i".into()],
            env: vec![],
        }
        .render(cwd, profile, true),
    }
}

pub fn build_resume_inner(cwd: &str, sid: &str, profile: Option<&str>) -> String {
    Agent::Claude.resume(sid).shell_command(cwd, profile)
}

pub fn windows_command(command: &CommandSpec) -> String {
    std::iter::once(command.program.as_str())
        .chain(command.args.iter().map(String::as_str))
        .map(crate::payload::ps_quote)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn open_terminal(
    cfg: &Config,
    agent: Agent,
    host: Host,
    sid: &str,
    profile: Option<&str>,
) -> Result<(), String> {
    if host == Host::Windows {
        if profile.is_some() {
            return Err("Windows のセッションには AWS プロファイルを指定できません".into());
        }
        let target = agent.target(cfg, host, sid).ok_or("セッションが見つかりません")?;
        let command = format!("& {}", windows_command(&target.command));
        return terminals::spawn_windows(cfg, &target.title, &target.cwd, Some(&command));
    }
    let profile = check_profile(cfg, profile)?;
    terminals::ensure_available(cfg)?;
    let target = agent.target(cfg, host, sid).ok_or("セッションが見つかりません")?;
    terminals::spawn(
        cfg,
        &target.title,
        &target.command.shell_command(&target.cwd, profile),
    )
}

pub fn open_launch(
    cfg: &Config,
    ghq: &crate::repos::GhqCache,
    cwd: &str,
    mode: LaunchMode,
    host: Host,
    profile: Option<&str>,
) -> Result<(), String> {
    if host == Host::Windows {
        return open_windows_launch(cfg, cwd, mode, profile);
    }
    let profile = check_profile(cfg, profile)?;
    terminals::ensure_available(cfg)?;
    let out = crate::repos::list_repos(ghq, &cfg.login_shell);
    if !out.can_launch {
        return Err("ghq が見つかりません".into());
    }
    let repo =
        crate::repos::resolve_candidate(&out.repos, cwd).ok_or("候補にないディレクトリです")?;
    let inner = if mode == LaunchMode::Codex {
        crate::agents::codex::command(cfg, None).shell_command(cwd, profile)
    } else {
        build_inner(mode, cwd, &cfg.login_shell, profile)
    };
    terminals::spawn(cfg, &repo.label, &inner)
}

fn open_windows_launch(cfg: &Config, cwd: &str, mode: LaunchMode, profile: Option<&str>) -> Result<(), String> {
    if profile.is_some() {
        return Err("Windows では AWS プロファイルを指定できません".into());
    }
    let command = match mode {
        LaunchMode::Claude => Some(format!("& {}", windows_command(&Agent::Claude.start()))),
        LaunchMode::Shell => None,
        LaunchMode::Codex => return Err("Windows では codex を起動できません".into()),
    };
    if cfg.win_claude_dir.is_none() {
        return Err("Windows のレポジトリは無効です".into());
    }
    let repos = crate::repos::list_win_repos();
    let repo = crate::repos::resolve_candidate(&repos, cwd).ok_or("候補にないディレクトリです")?;
    terminals::spawn_windows(cfg, &repo.label, &repo.path, command.as_deref())
}

fn check_profile<'a>(cfg: &Config, profile: Option<&'a str>) -> Result<Option<&'a str>, String> {
    let Some(p) = profile else { return Ok(None) };
    let known = crate::aws::list_profiles(&cfg.aws_config_path).profiles;
    if crate::aws::is_known(&known, p) {
        Ok(Some(p))
    } else {
        Err("知らない AWS プロファイルです".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminals::windows::{build_wt_args, to_windows_path};
    use std::path::PathBuf;

    fn cfg(profile: Option<&str>, distro: Option<&str>) -> Config {
        cfg_with_shell(profile, distro, "/bin/zsh")
    }

    fn cfg_with_shell(profile: Option<&str>, distro: Option<&str>, shell: &str) -> Config {
        Config {
            agent: None,
            codex_home: PathBuf::from("/nonexistent/codex"),
            terminal: Default::default(),
            terminator_exe: None,
            foot_exe: None,
            rio_exe: None,
            has_wayland: false,
            has_display: false,
            projects_dir: PathBuf::new(),
            sessions_dir: PathBuf::new(),
            settings_path: PathBuf::new(),
            state_path: PathBuf::new(),
            now: None,
            can_terminal: true,
            tz: None,
            wt_profile: profile.map(String::from),
            wsl_distro: distro.map(String::from),
            wt_exe: Some(PathBuf::from("/mnt/c/wt.exe")),
            wsl_exe: Some(PathBuf::from("/mnt/c/wsl.exe")),
            login_shell: shell.into(),
            aws_config_path: PathBuf::new(),
            win_claude_dir: None,
            win_wt_profile: "PowerShell".into(),
        }
    }

    #[test]
    fn wt_option_parsing_is_terminated_before_wsl_command() {
        let argv = build_wt_args(
            &cfg(Some("P"), Some("Ubuntu-24.04")),
            &PathBuf::from("/mnt/c/Windows/System32/wsl.exe"),
            "T",
            "cd /x && claude --resume id",
        );
        assert_eq!(
            argv,
            vec![
                "-w",
                "0",
                "new-tab",
                "--title",
                "T",
                "--profile",
                "P",
                "--",
                r"C:\Windows\System32\wsl.exe",
                "-d",
                "Ubuntu-24.04",
                "--exec",
                "/bin/zsh",
                "-ic",
                "cd /x && claude --resume id",
            ]
        );
    }

    #[test]
    fn a_semicolon_in_any_argument_is_escaped_for_windows_terminal() {
        let argv = build_wt_args(
            &cfg(Some("P;1"), None),
            &PathBuf::from("/mnt/c/Windows/System32/wsl.exe"),
            "a; b",
            "cd '/x;y' && claude",
        );
        assert_eq!(argv[4], r"a\; b");
        assert_eq!(argv[6], r"P\;1");
        assert_eq!(argv.last().unwrap(), r"cd '/x\;y' && claude");
    }

    #[test]
    fn a_windows_session_resumes_in_powershell_with_the_configured_profile() {
        use crate::terminals::windows::build_win_args;
        let command = format!("& {}", windows_command(&Agent::Claude.resume("sid-1")));
        assert_eq!(command, "& 'claude' '--resume' 'sid-1'");
        let argv = build_win_args(&cfg(None, None), "t; u", r"C:\a b\日本", Some(&command));
        assert_eq!(
            argv,
            vec![
                "-w", "0", "new-tab", "--profile", "PowerShell", "--title", r"t\; u",
                "-d", r"C:\a b\日本", "--", "pwsh.exe", "-NoExit", "-Command",
                "& 'claude' '--resume' 'sid-1'",
            ]
        );
        let argv = build_win_args(&cfg(None, None), "t", "", Some("c"));
        assert!(!argv.contains(&"-d".to_string()), "cwd が不明なら -d を付けない");
        let argv = build_win_args(&cfg(None, None), "t", r"C:\r", None);
        assert_eq!(argv[argv.len() - 2..], ["--", "pwsh.exe"], "シェルはコマンドなしの PowerShell");
    }

    #[test]
    fn every_quote_powershell_accepts_is_doubled() {
        use crate::payload::ps_quote;
        assert_eq!(ps_quote(r"C:\it's"), r"'C:\it''s'");
        for q in ['\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'] {
            assert_eq!(ps_quote(&format!("a{q}b")), format!("'a{q}{q}b'"));
        }
    }

    #[test]
    fn quoted_words_have_no_double_quote_of_their_own_and_survive_a_shell() {
        use crate::payload::shlex_quote;
        assert_eq!(shlex_quote("/a/b-c_d.e"), "/a/b-c_d.e");
        assert_eq!(shlex_quote("it's"), r"'it'\''s'");
        assert_eq!(shlex_quote(r"a\b"), r"'a'\\'b'");
        assert_eq!(shlex_quote("%PATH%"), "'%PATH%'");
        for word in [
            "it's", "a'; echo x; '", r"a\'; echo x; '", r"a\b", r"a\", "a$HOME", "`echo x`",
            "$(echo x)", "two  spaces", "a;b", "a\nb", "日本 語",
        ] {
            let quoted = shlex_quote(word);
            assert!(!quoted.contains('"'), "{quoted}");
            let out = std::process::Command::new("/bin/sh")
                .args(["-c", &format!("printf %s {quoted}")])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), word);
        }
    }

    #[test]
    fn a_windows_session_rejects_an_aws_profile() {
        let err = open_terminal(&cfg(None, None), Agent::Claude, Host::Windows, "sid-1", Some("p"));
        assert!(err.unwrap_err().contains("AWS"));
    }

    #[test]
    fn a_windows_launch_rejects_codex_and_an_aws_profile_before_listing_repositories() {
        let c = cfg(None, None);
        let err = open_windows_launch(&c, r"C:\r", LaunchMode::Codex, None).unwrap_err();
        assert!(err.contains("codex"), "{err}");
        let err = open_windows_launch(&c, r"C:\r", LaunchMode::Claude, Some("p")).unwrap_err();
        assert!(err.contains("AWS"), "{err}");
        let err = open_windows_launch(&c, r"C:\r", LaunchMode::Shell, None).unwrap_err();
        assert!(err.contains("無効"), "Windows が無効なら ghq を呼ばない: {err}");
    }

    #[test]
    fn codex_has_no_windows_sessions() {
        let c = cfg(None, None);
        assert!(Agent::Codex.target(&c, Host::Windows, "sid-1").is_none());
        assert!(Agent::Codex.preview(&c, Host::Windows, "sid-1").is_none());
    }

    #[test]
    fn without_distro_and_profile() {
        let argv = build_wt_args(
            &cfg(None, None),
            &PathBuf::from("/mnt/c/Windows/System32/wsl.exe"),
            "T",
            "inner",
        );
        assert_eq!(
            argv,
            vec![
                "-w",
                "0",
                "new-tab",
                "--title",
                "T",
                "--",
                r"C:\Windows\System32\wsl.exe",
                "--exec",
                "/bin/zsh",
                "-ic",
                "inner"
            ]
        );
    }

    #[test]
    fn command_runs_in_the_login_shell_not_hardcoded_bash() {
        let argv = build_wt_args(
            &cfg_with_shell(None, None, "/usr/bin/fish"),
            &PathBuf::from("/mnt/c/Windows/System32/wsl.exe"),
            "T",
            "inner",
        );
        assert_eq!(argv[argv.len() - 4..], ["--exec", "/usr/bin/fish", "-ic", "inner"]);
    }

    #[test]
    fn claude_launch_runs_claude_in_the_target_directory() {
        assert_eq!(
            build_inner(LaunchMode::Claude, "/a b/c", "/bin/zsh", None),
            "cd '/a b/c' && claude"
        );
    }

    #[test]
    fn shell_launch_replaces_the_wrapper_with_an_interactive_shell() {
        assert_eq!(
            build_inner(LaunchMode::Shell, "/x", "/bin/zsh", None),
            "cd /x && exec /bin/zsh -i"
        );
    }

    #[test]
    fn resume_runs_claude_with_the_session_id() {
        assert_eq!(
            build_resume_inner("/a b/c", "sid-1", None),
            "cd '/a b/c' && claude --resume sid-1"
        );
    }

    #[test]
    fn a_profile_wraps_the_command_with_aws_vault_exec() {
        let p = Some("example-dev-admin");
        assert_eq!(
            build_resume_inner("/x", "sid-1", p),
            "cd /x && aws-vault exec example-dev-admin -- claude --resume sid-1"
        );
        assert_eq!(
            build_inner(LaunchMode::Claude, "/x", "/bin/zsh", p),
            "cd /x && aws-vault exec example-dev-admin -- claude"
        );
        assert_eq!(
            build_inner(LaunchMode::Shell, "/x", "/bin/zsh", p),
            "cd /x && exec aws-vault exec example-dev-admin -- /bin/zsh -i"
        );
    }

    #[test]
    fn an_unknown_profile_is_rejected_before_launching() {
        let path = std::env::temp_dir().join(format!("ccs-aws-{}.config", std::process::id()));
        std::fs::write(&path, "[profile ok]\n").unwrap();
        let mut c = cfg(None, None);
        c.aws_config_path = path.clone();
        assert_eq!(check_profile(&c, Some("ok")), Ok(Some("ok")));
        assert!(check_profile(&c, Some("ok; id")).is_err());
        assert!(check_profile(&c, Some("nope")).is_err());
        assert_eq!(check_profile(&c, None), Ok(None));
        c.aws_config_path = PathBuf::from("/nonexistent/aws/config");
        assert_eq!(check_profile(&c, None), Ok(None));
        assert!(check_profile(&c, Some("ok")).is_err());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn launch_mode_parses_only_known_values() {
        assert_eq!(LaunchMode::parse("claude"), Some(LaunchMode::Claude));
        assert_eq!(LaunchMode::parse("shell"), Some(LaunchMode::Shell));
        assert_eq!(LaunchMode::parse("codex"), Some(LaunchMode::Codex));
        assert_eq!(LaunchMode::parse("Claude"), None);
        assert_eq!(LaunchMode::parse(""), None);
    }

    #[test]
    fn to_windows_path_conversion() {
        assert_eq!(
            to_windows_path(&PathBuf::from("/mnt/c/Windows/System32/wsl.exe")).as_deref(),
            Some(r"C:\Windows\System32\wsl.exe")
        );
        assert_eq!(to_windows_path(&PathBuf::from("/usr/bin/wsl.exe")), None);
    }

    #[test]
    fn both_agents_work_with_all_terminal_transports() {
        use terminals::Terminal;
        let mut c = cfg(Some("Ubuntu"), Some("Ubuntu-24.04"));
        c.terminator_exe = Some("/usr/bin/terminator".into());
        c.has_display = true;
        for (agent, expected) in [
            (Agent::Claude, "claude --resume session-123"),
            (Agent::Codex, "codex resume session-123"),
        ] {
            let inner = agent
                .resume("session-123")
                .shell_command("/a b", Some("staging"));
            assert_eq!(
                inner,
                format!("cd '/a b' && aws-vault exec staging -- {expected}")
            );
            c.rio_exe = Some("/usr/bin/rio".into());
            c.foot_exe = Some("/usr/bin/foot".into());
            c.has_wayland = true;
            for terminal in [Terminal::Windows, Terminal::Terminator, Terminal::Foot, Terminal::Rio] {
                c.terminal = terminal;
                let (exe, argv) = terminals::command(&c, "a title; $(ignored)", &inner).unwrap();
                assert_eq!(argv.last().unwrap(), &inner);
                if terminal == Terminal::Windows {
                    assert_eq!(exe, PathBuf::from("/mnt/c/wt.exe"));
                    assert!(argv.windows(2).any(|v| v == ["--", r"C:\wsl.exe"]));
                } else if terminal == Terminal::Rio {
                    assert_eq!(exe, PathBuf::from("/usr/bin/rio"));
                    assert_eq!(argv, ["--title-placeholder=a title; $(ignored)", "-e", "/bin/zsh", "-ic", &inner]);
                } else if terminal == Terminal::Foot {
                    assert_eq!(exe, PathBuf::from("/usr/bin/foot"));
                    assert_eq!(argv, ["--title=a title; $(ignored)", "--", "/bin/zsh", "-ic", &inner]);
                } else {
                    assert_eq!(exe, PathBuf::from("/usr/bin/terminator"));
                    assert_eq!(
                        argv,
                        [
                            "--no-dbus",
                            "--title=a title; $(ignored)",
                            "-x",
                            "/bin/zsh",
                            "-ic",
                            &inner
                        ]
                    );
                }
            }
        }
        assert_eq!(
            build_inner(LaunchMode::Codex, "/a b", "/bin/zsh", None),
            "cd '/a b' && codex"
        );
    }

    #[test]
    fn terminal_selection_respects_explicit_choice_and_headless_environments() {
        use terminals::{selected, Terminal};
        let mut c = cfg(None, None);
        c.terminator_exe = Some("/usr/bin/terminator".into());
        c.has_display = true;
        assert_eq!(selected(&c), Some(Terminal::Windows));
        c.terminal = Terminal::Terminator;
        assert_eq!(selected(&c), Some(Terminal::Terminator));
        c.has_display = false;
        assert_eq!(
            selected(&c),
            None,
            "explicit selection must not silently use Windows"
        );
        assert!(terminals::command(&c, "title", "inner").is_err());
        c.terminal = Terminal::Auto;
        c.wsl_exe = None;
        assert_eq!(selected(&c), None);
        c.has_display = true;
        assert_eq!(selected(&c), Some(Terminal::Terminator));
        c.can_terminal = false;
        assert!(terminals::command(&c, "title", "inner").is_err());
    }

    #[test]
    fn rio_requires_display_and_respects_selection() {
        use terminals::{selected, Terminal};
        assert_eq!(Terminal::parse("rio"), Some(Terminal::Rio));
        let mut c = cfg(None, None);
        c.rio_exe = Some("/usr/bin/rio".into());
        c.terminal = Terminal::Rio;
        assert_eq!(selected(&c), None);
        c.has_display = true;
        assert_eq!(selected(&c), Some(Terminal::Rio));
        c.rio_exe = None;
        assert_eq!(selected(&c), None);
        c.rio_exe = Some("/usr/bin/rio".into());
        c.terminal = Terminal::Auto;
        assert_eq!(selected(&c), Some(Terminal::Windows));
        c.wsl_exe = None;
        assert_eq!(selected(&c), Some(Terminal::Rio));
        c.terminator_exe = Some("/usr/bin/terminator".into());
        assert_eq!(selected(&c), Some(Terminal::Terminator));
        c.has_display = false;
        assert_eq!(selected(&c), None);
    }

    #[test]
    fn foot_requires_wayland_and_respects_explicit_selection() {
        use terminals::{selected, Terminal};
        assert_eq!(Terminal::parse("foot"), Some(Terminal::Foot));
        let mut c = cfg(None, None);
        c.foot_exe = Some("/usr/bin/foot".into());
        c.terminal = Terminal::Foot;
        c.has_display = true;
        assert_eq!(selected(&c), None);
        c.has_wayland = true;
        assert_eq!(selected(&c), Some(Terminal::Foot));
        c.foot_exe = None;
        assert_eq!(selected(&c), None);
    }

    #[test]
    fn command_arguments_and_codex_home_are_shell_quoted() {
        let mut c = cfg(None, None);
        c.codex_home = "/tmp/a b;$HOME".into();
        let command = crate::agents::codex::command(&c, Some("session-123"));
        assert_eq!(
            command.shell_command("/tmp/a'b", None),
            r"cd '/tmp/a'\''b' && env 'CODEX_HOME=/tmp/a b;$HOME' codex resume session-123"
        );
        assert!(crate::agents::codex::command(&c, None).args.is_empty());
    }
}
