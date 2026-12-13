use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveInfo {
    pub count: u64,
    pub status: SessionStatus,
}

pub trait LiveProbe: Send + Sync {
    fn load(&self, sessions_dir: &Path) -> HashMap<String, LiveInfo>;

    fn load_windows(&self, _sessions_dir: &Path) -> Option<HashMap<String, LiveInfo>> {
        None
    }
}

pub fn pid_alive(pid: i64) -> bool {
    if pid <= 0 || pid > i32::MAX as i64 {
        return false;
    }
    let ret = unsafe { libc::kill(pid as i32, 0) };
    if ret == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn iter_session_files(sessions_dir: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(sessions_dir) else {
        return out;
    };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            out.push(v);
        }
    }
    out
}

pub use crate::agents::SessionStatus;

pub fn session_status(kind: &str, status: &str) -> SessionStatus {
    if kind == "bg" {
        return SessionStatus::Unknown;
    }
    match status {
        "idle" => SessionStatus::Idle,
        "waiting" => SessionStatus::Waiting,
        "busy" | "shell" => SessionStatus::Busy,
        _ => SessionStatus::Unknown,
    }
}

pub struct PidLiveProbe;

fn collect_live(files: &[Value], alive: impl Fn(&Value, i64) -> bool) -> HashMap<String, LiveInfo> {
    let mut live: HashMap<String, LiveInfo> = HashMap::new();
    for d in files {
        let sid = d.get("sessionId").and_then(Value::as_str).unwrap_or("");
        let pid = d.get("pid").and_then(Value::as_i64);
        if let (false, Some(pid)) = (sid.is_empty(), pid) {
            if alive(d, pid) {
                let kind = d.get("kind").and_then(Value::as_str).unwrap_or("");
                let status = d.get("status").and_then(Value::as_str).unwrap_or("");
                let e = live.entry(sid.to_string()).or_default();
                e.count += 1;
                e.status = merge_status(e.status, session_status(kind, status));
            }
        }
    }
    live
}

impl LiveProbe for PidLiveProbe {
    fn load(&self, sessions_dir: &Path) -> HashMap<String, LiveInfo> {
        collect_live(&iter_session_files(sessions_dir), |_, pid| pid_alive(pid))
    }

    fn load_windows(&self, sessions_dir: &Path) -> Option<HashMap<String, LiveInfo>> {
        let files = iter_session_files(sessions_dir);
        let keys = windows_process_keys(&files);
        let running = if keys.is_empty() {
            HashMap::new()
        } else {
            windows::running(&keys)?
        };
        Some(collect_live(&files, |d, pid| {
            windows_process_key(d).is_some_and(|k| running.get(&pid) == Some(&k.1))
        }))
    }
}

fn windows_process_key(d: &Value) -> Option<(i64, String)> {
    let pid = d.get("pid").and_then(Value::as_i64).filter(|p| *p > 0)?;
    let start = d.get("procStart").and_then(Value::as_str)?;
    (!start.is_empty() && start.bytes().all(|b| b.is_ascii_digit())).then(|| (pid, start.to_string()))
}

fn windows_process_keys(files: &[Value]) -> Vec<(i64, String)> {
    let mut keys: Vec<(i64, String)> = files.iter().filter_map(windows_process_key).collect();
    keys.sort();
    keys.dedup();
    keys
}

const PROCESS_LIST_END: &str = "end";

pub fn parse_process_starts(out: &str) -> Option<HashMap<i64, String>> {
    let (list, last) = out.trim_end().rsplit_once('\n').unwrap_or(("", out.trim_end()));
    if last != PROCESS_LIST_END {
        return None;
    }
    let starts = list
        .lines()
        .filter_map(|l| {
            let (pid, start) = l.trim().split_once(' ')?;
            let start = start.trim();
            start.bytes().all(|b| b.is_ascii_digit()).then_some(())?;
            Some((pid.parse().ok()?, start.to_string()))
        })
        .collect();
    Some(starts)
}

mod windows {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};

    const POWERSHELL: &str = "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";
    const KEEP: Duration = Duration::from_secs(10);
    const TIMEOUT: Duration = Duration::from_secs(3);

    type Answer = (Instant, Vec<(i64, String)>, Option<HashMap<i64, String>>);
    static LAST: LazyLock<Mutex<Option<Answer>>> = LazyLock::new(|| Mutex::new(None));

    pub fn running(keys: &[(i64, String)]) -> Option<HashMap<i64, String>> {
        if let Some((at, k, r)) = LAST.lock().ok()?.as_ref() {
            if k == keys && at.elapsed() < KEEP {
                return r.clone();
            }
        }
        let ids = keys.iter().map(|k| k.0.to_string()).collect::<Vec<_>>().join(",");
        let script = format!(
            "Get-Process -Id {ids} -ErrorAction SilentlyContinue | ForEach-Object {{ '{{0}} {{1}}' -f $_.Id, $_.StartTime.ToFileTimeUtc() }}; '{}'",
            super::PROCESS_LIST_END
        );
        let running = crate::interop::run(
            std::path::Path::new(POWERSHELL),
            &["-NoProfile", "-NonInteractive", "-Command", &script],
            Instant::now() + TIMEOUT,
        )
        .and_then(|out| super::parse_process_starts(&String::from_utf8_lossy(&out.stdout)));
        *LAST.lock().ok()? = Some((Instant::now(), keys.to_vec(), running.clone()));
        running
    }
}

fn merge_status(a: SessionStatus, b: SessionStatus) -> SessionStatus {
    if attention_rank(b) > attention_rank(a) { b } else { a }
}

fn attention_rank(s: SessionStatus) -> u8 {
    match s {
        SessionStatus::Waiting => 3,
        SessionStatus::Idle => 2,
        SessionStatus::Busy => 1,
        SessionStatus::Unknown => 0,
    }
}

pub fn is_derived_name(name_source: &str) -> bool {
    name_source == "derived"
}

pub fn load_custom_names(sessions_dir: &Path) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for d in iter_session_files(sessions_dir) {
        let sid = d.get("sessionId").and_then(Value::as_str).unwrap_or("");
        let name = d.get("name").and_then(Value::as_str).unwrap_or("");
        let src = d.get("nameSource").and_then(Value::as_str).unwrap_or("");
        if !sid.is_empty() && !name.is_empty() && !is_derived_name(src) {
            names.insert(sid.to_string(), name.to_string());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_name_source_is_not_a_user_given_name() {
        assert!(is_derived_name("derived"));
    }

    #[test]
    fn a_missing_name_source_is_a_user_given_name() {
        assert!(!is_derived_name(""));
    }

    #[test]
    fn an_unknown_name_source_is_kept() {
        assert!(!is_derived_name("user"));
        assert!(!is_derived_name("Derived"));
        assert!(!is_derived_name("derived-from-cwd"));
    }

    #[test]
    fn load_custom_names_skips_derived_and_keeps_user_given() {
        let root = std::env::temp_dir().join(format!("ccs-derived-name-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("12345.json"),
            r#"{"pid":12345,"sessionId":"cccc3333","name":"example-7f","nameSource":"derived"}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("2000000000.json"),
            r#"{"pid":2000000000,"sessionId":"22222222","name":"名前 A"}"#,
        )
        .unwrap();

        let names = load_custom_names(&root);

        assert_eq!(names.get("cccc3333"), None);
        assert_eq!(names.get("22222222").map(String::as_str), Some("名前 A"));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn idle_means_waiting_for_the_next_input() {
        assert_eq!(session_status("interactive", "idle"), SessionStatus::Idle);
    }

    #[test]
    fn waiting_is_a_permission_dialog_and_busy_or_shell_is_work() {
        assert_eq!(session_status("interactive", "waiting"), SessionStatus::Waiting);
        assert_eq!(session_status("interactive", "busy"), SessionStatus::Busy);
        assert_eq!(session_status("interactive", "shell"), SessionStatus::Busy);
    }

    #[test]
    fn a_missing_status_is_unknown() {
        assert_eq!(session_status("interactive", ""), SessionStatus::Unknown);
    }

    #[test]
    fn an_unknown_status_is_unknown() {
        assert_eq!(session_status("interactive", "ready"), SessionStatus::Unknown);
        assert_eq!(session_status("interactive", "Idle"), SessionStatus::Unknown);
    }

    #[test]
    fn a_background_job_has_no_status() {
        assert_eq!(session_status("bg", "idle"), SessionStatus::Unknown);
        assert_eq!(session_status("bg", "busy"), SessionStatus::Unknown);
    }

    fn pid_dir(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("ccs-live-{}-{tag}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_pid_file(dir: &Path, name: &str, pid: i64, sid: &str, fields: &str) {
        let body = format!(r#"{{"pid":{pid},"sessionId":"{sid}"{fields}}}"#);
        std::fs::write(dir.join(format!("{name}.json")), body).unwrap();
    }

    fn alive() -> i64 {
        std::process::id() as i64
    }
    const DEAD: i64 = 2_000_000_000;

    #[test]
    fn the_probe_reads_the_status_of_living_sessions_only() {
        let dir = pid_dir("status");
        write_pid_file(&dir, "a", alive(), "alive-1", r#","kind":"interactive","status":"waiting""#);
        write_pid_file(&dir, "d", DEAD, "dead-1", r#","kind":"interactive","status":"idle""#);

        let live = PidLiveProbe.load(&dir);

        assert_eq!(live.get("alive-1"), Some(&LiveInfo { count: 1, status: SessionStatus::Waiting }));
        assert_eq!(live.get("dead-1"), None, "終了したセッションの status は残っていても採らない");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn two_terminals_on_one_session_report_the_one_that_needs_a_human() {
        let dir = pid_dir("two");
        write_pid_file(&dir, "t1", alive(), "same", r#","kind":"interactive","status":"busy""#);
        write_pid_file(&dir, "t2", alive(), "same", r#","kind":"interactive","status":"idle""#);

        let live = PidLiveProbe.load(&dir);

        assert_eq!(live.get("same"), Some(&LiveInfo { count: 2, status: SessionStatus::Idle }));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn process_starts_are_read_from_powershell_output() {
        let got = parse_process_starts("1234 134100000000000000\r\n\r\n77 x\nbad 1\n5 134100000000000001\r\nend\r\n");
        assert_eq!(
            got,
            Some(HashMap::from([(1234, "134100000000000000".into()), (5, "134100000000000001".into())]))
        );
    }

    #[test]
    fn powershell_output_without_the_end_is_unknown_rather_than_not_running() {
        assert_eq!(parse_process_starts("end\r\n"), Some(HashMap::new()));
        assert_eq!(parse_process_starts(""), None);
        assert_eq!(parse_process_starts("5 134100000000000001\r\n"), None);
    }

    #[test]
    fn a_windows_session_is_live_only_while_its_process_has_the_same_start_time() {
        let file = |pid: i64, sid: &str, start: &str| -> Value {
            serde_json::json!({"pid": pid, "sessionId": sid, "procStart": start,
                "kind": "interactive", "status": "waiting"})
        };
        let files = vec![
            file(1, "running", "100"),
            file(2, "reused-pid", "200"),
            file(3, "killed", "300"),
            serde_json::json!({"pid": 4, "sessionId": "no-start"}),
        ];
        assert_eq!(
            windows_process_keys(&files),
            vec![(1, "100".into()), (2, "200".into()), (3, "300".into())]
        );
        let running: HashMap<i64, String> = HashMap::from([(1, "100".into()), (2, "999".into()), (4, "1".into())]);
        let live = collect_live(&files, |d, pid| {
            windows_process_key(d).is_some_and(|k| running.get(&pid) == Some(&k.1))
        });
        assert_eq!(live.keys().collect::<Vec<_>>(), vec!["running"]);
        assert_eq!(live["running"].status, SessionStatus::Waiting);
    }

    #[test]
    fn a_background_job_still_counts_as_live() {
        let dir = pid_dir("bg");
        write_pid_file(&dir, "b", alive(), "bgjob", r#","kind":"bg","jobId":"x","status":"idle""#);

        let live = PidLiveProbe.load(&dir);

        assert_eq!(live.get("bgjob"), Some(&LiveInfo { count: 1, status: SessionStatus::Unknown }));

        std::fs::remove_dir_all(&dir).ok();
    }
}
