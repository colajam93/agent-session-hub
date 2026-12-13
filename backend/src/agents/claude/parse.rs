use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

pub use crate::agents::Tokens;

#[derive(Clone, Debug, PartialEq)]
pub struct ForkOrigin {
    pub id: String,
    pub inherited: u64,
    pub branch_point_ts: f64,
}

#[derive(Clone, Debug)]
pub struct ParsedSession {
    pub id: String,
    pub jsonl_custom: String,
    pub ai_title: String,
    pub first_title: String,
    pub command_title: String,
    pub mtime: f64,
    pub size: u64,
    pub messages: u64,
    pub branch: String,
    pub cwd: String,
    pub model: String,
    pub tokens: Tokens,
    pub entrypoint: String,
    pub forked_from: Option<ForkOrigin>,
}

static RE_COMMAND_PAIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<command-[^>]*>.*?</command-[^>]*>").unwrap());
static RE_COMMAND_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?command-[^>]*>").unwrap());
static RE_ANY_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static RE_CMD_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<command-name>(.*?)</command-name>").unwrap());
static RE_CMD_ARGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<command-args>(.*?)</command-args>").unwrap());
static RE_WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

pub fn clean_title(text: &str) -> String {
    let t = RE_COMMAND_PAIR.replace_all(text, " ");
    let t = RE_COMMAND_TAG.replace_all(&t, " ");
    let t = RE_ANY_TAG.replace_all(&t, " ");
    RE_WS.replace_all(&t, " ").trim().to_string()
}

const SETTINGS_COMMANDS: [&str; 5] = ["/model", "/mcp", "/login", "/clear", "/plugin"];

pub fn is_settings_command(name: &str) -> bool {
    SETTINGS_COMMANDS.contains(&name)
}

pub fn extract_command(text: &str) -> Option<(String, String)> {
    let raw_name = RE_CMD_NAME.captures(text)?.get(1)?.as_str();
    let name = RE_WS.replace_all(raw_name, " ").trim().to_string();
    if name.is_empty() {
        return None;
    }
    let args = RE_CMD_ARGS
        .captures(text)
        .and_then(|c| c.get(1).map(|m| m.as_str()))
        .map(|a| RE_WS.replace_all(a, " ").trim().to_string())
        .unwrap_or_default();
    Some((name, args))
}

pub fn extract_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .map(|b| b.get("text").and_then(Value::as_str).unwrap_or(""))
                .collect();
            parts.join("\n")
        }
        _ => String::new(),
    }
}

pub fn char_prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn is_truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

pub fn is_tool_result_only(content: Option<&Value>) -> bool {
    match content {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .all(|b| b.is_object() && b.get("type").and_then(Value::as_str) == Some("tool_result")),
        _ => false,
    }
}

pub fn is_headless(entrypoint: &str) -> bool {
    entrypoint == "sdk-cli"
}

pub fn is_forked_copy(obj: &Value) -> bool {
    forked_from_id(obj).is_some()
}

fn forked_from_id(obj: &Value) -> Option<&str> {
    obj.get("forkedFrom")
        .and_then(|f| f.get("sessionId"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

fn parse_iso_ts(s: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp() as f64)
}

const MACHINE_WRAPPERS: [&str; 7] = [
    "local-command-caveat",
    "task-notification",
    "bash-stdout",
    "system-reminder",
    "local-command-stdout",
    "local-command-stderr",
    "bash-stderr",
];

pub fn starts_with_machine_wrapper(text: &str) -> bool {
    let Some(rest) = text.trim_start().strip_prefix('<') else {
        return false;
    };
    MACHINE_WRAPPERS
        .iter()
        .any(|w| rest.strip_prefix(*w).is_some_and(|r| r.starts_with('>')))
}

pub fn is_title_candidate(line: &Value) -> bool {
    if is_truthy(line.get("isMeta")) {
        return false;
    }
    let content = line.get("message").and_then(|m| m.get("content"));
    !is_tool_result_only(content) && !starts_with_machine_wrapper(&extract_text(content))
}

pub fn dir_name_matches_cwd(dir_name: &str, cwd: &str) -> bool {
    let encoded = cwd.encode_utf16().map(|u| match u8::try_from(u) {
        Ok(b) if b.is_ascii_alphanumeric() => char::from(b),
        _ => '-',
    });
    dir_name.chars().eq(encoded)
}

pub fn pick_cwd(dir_name: &str, cwds: &[String]) -> String {
    cwds.iter()
        .find(|c| dir_name_matches_cwd(dir_name, c))
        .or_else(|| cwds.first())
        .cloned()
        .unwrap_or_default()
}

fn usage_i64(u: &Value, key: &str) -> i64 {
    u.get(key).and_then(Value::as_i64).unwrap_or(0)
}

pub fn parse_session(path: &Path) -> Option<ParsedSession> {
    let id = path.file_stem()?.to_string_lossy().into_owned();
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs_f64();

    let mut jsonl_custom = String::new();
    let mut ai_title = String::new();
    let mut first_title = String::new();
    let mut real_cmd = String::new();
    let mut settings_cmd = String::new();
    let mut settings_cmd_args = String::new();
    let mut cwds: Vec<String> = Vec::new();
    let mut branch = String::new();
    let mut entrypoint = String::new();
    let mut fork_id = String::new();
    let mut inherited: u64 = 0;
    let mut branch_point_ts = 0.0;
    let mut messages: u64 = 0;
    let mut models: Vec<String> = Vec::new();
    let mut tok = Tokens::default();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let obj: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let t = obj.get("type").and_then(Value::as_str).unwrap_or("");
        let copied = match forked_from_id(&obj) {
            Some(id) => {
                if fork_id.is_empty() {
                    fork_id = id.to_string();
                }
                if t == "user" || t == "assistant" {
                    inherited += 1;
                }
                if let Some(ts) = obj.get("timestamp").and_then(Value::as_str) {
                    if let Some(e) = parse_iso_ts(ts) {
                        branch_point_ts = e;
                    }
                }
                true
            }
            None => false,
        };
        if !copied && (t == "user" || t == "assistant") {
            messages += 1;
        }
        if t == "assistant" && !copied {
            let msg = obj.get("message").cloned().unwrap_or(Value::Null);
            if let Some(m) = msg.get("model").and_then(Value::as_str) {
                if !m.is_empty() && m != "<synthetic>" && !models.iter().any(|x| x == m) {
                    models.push(m.to_string());
                }
            }
            let empty = Value::Object(Default::default());
            let u = match msg.get("usage") {
                Some(v) if !v.is_null() => v,
                _ => &empty,
            };
            tok.input += usage_i64(u, "input_tokens");
            tok.output += usage_i64(u, "output_tokens");
            tok.cache_read += usage_i64(u, "cache_read_input_tokens");
            tok.cache_creation += usage_i64(u, "cache_creation_input_tokens");
        } else if t == "custom-title" {
            if let Some(c) = obj.get("customTitle").and_then(Value::as_str) {
                if !c.is_empty() {
                    jsonl_custom = c.to_string();
                }
            }
        } else if t == "ai-title" {
            if let Some(a) = obj.get("aiTitle").and_then(Value::as_str) {
                if !a.is_empty() {
                    ai_title = a.to_string();
                }
            }
        }
        if let Some(c) = obj.get("cwd").and_then(Value::as_str) {
            if !c.is_empty() && !cwds.iter().any(|x| x == c) {
                cwds.push(c.to_string());
            }
        }
        if branch.is_empty() {
            if let Some(b) = obj.get("gitBranch").and_then(Value::as_str) {
                if !b.is_empty() {
                    branch = b.to_string();
                }
            }
        }
        if entrypoint.is_empty() {
            if let Some(e) = obj.get("entrypoint").and_then(Value::as_str) {
                if !e.is_empty() {
                    entrypoint = e.to_string();
                }
            }
        }
        if first_title.is_empty() && t == "user" && !copied && is_title_candidate(&obj) {
            let text = clean_title(&extract_text(obj.get("message").and_then(|m| m.get("content"))));
            if !text.is_empty() {
                first_title = char_prefix(&text, 160);
            }
        }
        if first_title.is_empty() && real_cmd.is_empty() && t == "user" && !copied {
            let raw = obj.get("message").and_then(|m| m.get("content")).and_then(Value::as_str);
            if let Some((name, args)) = raw.and_then(extract_command) {
                let joined =
                    if args.is_empty() { name.clone() } else { format!("{name} {args}") };
                if is_settings_command(&name) {
                    if settings_cmd.is_empty() {
                        settings_cmd = char_prefix(&joined, 160);
                    }
                    if !args.is_empty() && settings_cmd_args.is_empty() {
                        settings_cmd_args = char_prefix(&joined, 160);
                    }
                } else {
                    real_cmd = char_prefix(&joined, 160);
                }
            }
        }
    }

    let command_title = if !real_cmd.is_empty() {
        real_cmd
    } else if !settings_cmd_args.is_empty() {
        settings_cmd_args
    } else {
        settings_cmd
    };

    let model = models
        .iter()
        .map(|m| m.strip_prefix("claude-").unwrap_or(m))
        .collect::<Vec<_>>()
        .join("/");

    let dir_name = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cwd = pick_cwd(&dir_name, &cwds);

    Some(ParsedSession {
        id,
        jsonl_custom,
        ai_title,
        first_title,
        command_title,
        mtime,
        size: meta.len(),
        messages,
        branch,
        cwd,
        model,
        tokens: tok,
        entrypoint,
        forked_from: (!fork_id.is_empty())
            .then_some(ForkOrigin { id: fork_id, inherited, branch_point_ts }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_is_encoded_to_hyphen() {
        assert!(dir_name_matches_cwd("-home-alice-proj", "/home/alice/proj"));
    }

    #[test]
    fn partial_match_is_not_a_match() {
        assert!(!dir_name_matches_cwd("-home-alice-proj-sub", "/home/alice/proj"));
        assert!(!dir_name_matches_cwd("-home-alice", "/home/alice/proj"));
    }

    #[test]
    fn dot_and_underscore_are_also_encoded_to_hyphen() {
        assert!(dir_name_matches_cwd("-home-x-work-dir-example-app", "/home/x/work_dir/example_app"));
        assert!(dir_name_matches_cwd("-repo--wt-feature-1", "/repo/.wt/feature/1"));
    }

    #[test]
    fn every_other_character_is_encoded_to_one_hyphen() {
        assert!(dir_name_matches_cwd("-home-x-a-b-c", "/home/x/a b~c"));
        assert!(dir_name_matches_cwd("-home-x---", "/home/x/日本"));
        assert!(!dir_name_matches_cwd("-home-x-日本", "/home/x/日本"));
    }

    #[test]
    fn a_character_outside_the_bmp_is_encoded_to_two_hyphens() {
        assert!(dir_name_matches_cwd("-home-x------a", "/home/x/日本😀 a"));
        assert!(!dir_name_matches_cwd("-home-x-----a", "/home/x/日本😀 a"));
    }

    #[test]
    fn a_windows_cwd_is_encoded_like_any_other() {
        assert!(dir_name_matches_cwd(
            "C--Users-example-tmp-------",
            r"C:\Users\example\tmp\にほん 空白"
        ));
        assert!(!dir_name_matches_cwd("C--Users-example", r"C:\Users\example\tmp"));
    }

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_candidate_yields_empty() {
        assert_eq!(pick_cwd("-home-alice-proj", &[]), "");
    }

    #[test]
    fn single_unmatched_candidate_is_kept_as_is() {
        assert_eq!(pick_cwd("-home-alice-proj-alpha", &v(&["/home/alice/proj/alpha-old"])), "/home/alice/proj/alpha-old");
    }

    #[test]
    fn candidate_matching_dir_name_wins_even_if_it_is_neither_first_nor_last() {
        let cwds = v(&["/repo/example-api", "/repo/example-api/.wt/feature/1234", "/repo/example-api/.wt/feature/1234/infra"]);
        assert_eq!(pick_cwd("-repo-example-api--wt-feature-1234", &cwds), "/repo/example-api/.wt/feature/1234");
    }

    #[test]
    fn candidate_matching_dir_name_wins_when_it_is_last() {
        let cwds = v(&["/w/example-api", "/w/example-api/sub", "/w/example-docs"]);
        assert_eq!(pick_cwd("-w-example-docs", &cwds), "/w/example-docs");
    }

    #[test]
    fn first_candidate_is_used_when_none_match() {
        let cwds = v(&["/w/a", "/w/b"]);
        assert_eq!(pick_cwd("-w-zzz", &cwds), "/w/a");
    }

    fn line(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn json_str(s: &str) -> String {
        Value::String(s.to_string()).to_string()
    }

    #[test]
    fn meta_user_line_is_not_a_title_candidate() {
        let l = line(
            r#"{"type":"user","isMeta":true,"message":{"content":"<local-command-caveat>Caveat: The messages below were generated by the user while running local commands.</local-command-caveat>"}}"#,
        );
        assert!(!is_title_candidate(&l));
    }

    #[test]
    fn plain_user_line_is_a_title_candidate() {
        assert!(is_title_candidate(&line(r#"{"type":"user","message":{"content":"直してほしい"}}"#)));
    }

    #[test]
    fn falsy_is_meta_is_still_a_title_candidate() {
        assert!(is_title_candidate(&line(r#"{"type":"user","isMeta":false,"message":{"content":"x"}}"#)));
        assert!(is_title_candidate(&line(r#"{"type":"user","message":{"content":"x"}}"#)));
    }

    #[test]
    fn tool_result_only_line_is_not_a_title_candidate() {
        let l = line(r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#);
        assert!(!is_title_candidate(&l));
    }

    #[test]
    fn parse_session_skips_the_caveat_line_and_uses_the_real_utterance() {
        let root = std::env::temp_dir().join(format!("ccs-meta-title-test-{}", std::process::id()));
        let dir = root.join("-w-repo");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("bbbbbbbb-1111-4111-8111-111111111111.jsonl");
        std::fs::write(
            &f,
            [
                r#"{"type":"user","isMeta":true,"cwd":"/w/repo","message":{"role":"user","content":"<local-command-caveat>Caveat: The messages below were generated by the user while running local commands.</local-command-caveat>"}}"#,
                r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"直してほしい"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();

        let s = parse_session(&f).unwrap();
        assert_eq!(s.first_title, "直してほしい");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn machine_output_wrappers_are_not_title_candidates() {
        for raw in [
            "<local-command-stdout>Set model to Opus 4.8</local-command-stdout>",
            "<task-notification><task-id>example1</task-id></task-notification>",
            "<bash-stdout>total 24</bash-stdout>",
            "<system-reminder>Your todo list has changed</system-reminder>",
        ] {
            let l = line(&format!(r#"{{"type":"user","message":{{"content":{}}}}}"#, json_str(raw)));
            assert!(!is_title_candidate(&l), "should be skipped: {raw}");
        }
    }

    #[test]
    fn bash_input_is_a_title_candidate() {
        let l = line(r#"{"type":"user","message":{"content":"<bash-input>cd ..</bash-input>"}}"#);
        assert!(is_title_candidate(&l));
    }

    #[test]
    fn unknown_angle_bracket_text_is_still_a_title_candidate() {
        assert!(starts_with_machine_wrapper("<task-notification>x</task-notification>"));
        assert!(!starts_with_machine_wrapper("<div> をエスケープしたい"));
        assert!(!starts_with_machine_wrapper("<task-notificationX>x"));
        assert!(!starts_with_machine_wrapper("普通の発言"));
        assert!(!starts_with_machine_wrapper(""));
    }

    #[test]
    fn parse_session_skips_machine_output_and_uses_the_real_utterance() {
        let root = std::env::temp_dir().join(format!("ccs-wrapper-title-test-{}", std::process::id()));
        let dir = root.join("-w-repo");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("ffffffff-1111-4111-8111-111111111111.jsonl");
        std::fs::write(
            &f,
            [
                r#"{"type":"user","isMeta":true,"cwd":"/w/repo","message":{"role":"user","content":"<local-command-caveat>Caveat: ...</local-command-caveat>"}}"#,
                r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"<command-name>/model</command-name>\n<command-args></command-args>"}}"#,
                r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"<local-command-stdout>Set model to Opus 4.8</local-command-stdout>"}}"#,
                r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"タイトルにしたい発言"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();

        let s = parse_session(&f).unwrap();
        assert_eq!(s.first_title, "タイトルにしたい発言");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sdk_cli_entrypoint_is_headless() {
        assert!(is_headless("sdk-cli"));
    }

    #[test]
    fn interactive_and_unknown_entrypoints_are_not_headless() {
        assert!(!is_headless("cli"));
        assert!(!is_headless(""));
        assert!(!is_headless("sdk"));
    }

    #[test]
    fn parse_session_captures_entrypoint() {
        let root = std::env::temp_dir().join(format!("ccs-entrypoint-test-{}", std::process::id()));
        let dir = root.join("-w-repo");
        std::fs::create_dir_all(&dir).unwrap();

        let headless = dir.join("cccccccc-1111-4111-8111-111111111111.jsonl");
        std::fs::write(
            &headless,
            [
                r#"{"type":"queue-operation","cwd":"/w/repo"}"#,
                r#"{"type":"user","entrypoint":"sdk-cli","cwd":"/w/repo","message":{"role":"user","content":"x"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        assert_eq!(parse_session(&headless).unwrap().entrypoint, "sdk-cli");

        let interactive = dir.join("dddddddd-1111-4111-8111-111111111111.jsonl");
        std::fs::write(
            &interactive,
            r#"{"type":"user","entrypoint":"cli","cwd":"/w/repo","message":{"role":"user","content":"x"}}"#,
        )
        .unwrap();
        assert_eq!(parse_session(&interactive).unwrap().entrypoint, "cli");

        let bare = dir.join("eeeeeeee-1111-4111-8111-111111111111.jsonl");
        std::fs::write(&bare, r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"x"}}"#).unwrap();
        assert_eq!(parse_session(&bare).unwrap().entrypoint, "");

        std::fs::remove_dir_all(&root).ok();
    }

    fn json(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn a_line_carrying_forked_from_is_a_copy() {
        assert!(is_forked_copy(&json(
            r#"{"type":"user","forkedFrom":{"sessionId":"aaaa1111","messageUuid":"bbbb2222"}}"#
        )));
    }

    #[test]
    fn a_line_without_forked_from_is_not_a_copy() {
        assert!(!is_forked_copy(&json(r#"{"type":"user","uuid":"bbbb2222"}"#)));
    }

    #[test]
    fn malformed_forked_from_is_not_a_copy() {
        assert!(!is_forked_copy(&json(r#"{"forkedFrom":null}"#)));
        assert!(!is_forked_copy(&json(r#"{"forkedFrom":"aaaa1111"}"#)));
        assert!(!is_forked_copy(&json(r#"{"forkedFrom":{"messageUuid":"bbbb2222"}}"#)));
    }

    fn write_forked(dir: &std::path::Path, id: &str) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let f = dir.join(format!("{id}.jsonl"));
        let ff = r#""forkedFrom":{"sessionId":"aaaa1111","messageUuid":"u1"}"#;
        std::fs::write(
            &f,
            [
                format!(r#"{{"type":"user",{ff},"cwd":"/w/repo","message":{{"role":"user","content":"親の発言"}}}}"#),
                format!(r#"{{"type":"assistant",{ff},"cwd":"/w/repo","timestamp":"2026-01-01T00:00:00.000Z","message":{{"role":"assistant","model":"claude-opus-4","content":"親の応答","usage":{{"input_tokens":100,"output_tokens":200,"cache_read_input_tokens":300,"cache_creation_input_tokens":400}}}}}}"#),
                r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"分岐後の発言"}}"#.to_string(),
                r#"{"type":"assistant","cwd":"/w/repo","message":{"role":"assistant","model":"claude-sonnet-5","content":"分岐後の応答","usage":{"input_tokens":1,"output_tokens":2,"cache_read_input_tokens":3,"cache_creation_input_tokens":4}}}"#.to_string(),
            ]
            .join("\n"),
        )
        .unwrap();
        f
    }

    #[test]
    fn parse_session_counts_only_what_happened_after_the_branch() {
        let root = std::env::temp_dir().join(format!("ccs-fork-counts-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let f = write_forked(&root.join("-w-repo"), "aaaaaaaa-1111-4111-8111-111111111111");

        let s = parse_session(&f).unwrap();
        assert_eq!(s.messages, 2, "コピーした user/assistant は数えない");
        assert_eq!(s.tokens, Tokens { input: 1, output: 2, cache_read: 3, cache_creation: 4 });
        assert_eq!(s.model, "sonnet-5", "分岐元のモデルは引き継がない");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_title_candidate_comes_from_after_the_branch() {
        let root = std::env::temp_dir().join(format!("ccs-fork-title-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let f = write_forked(&root.join("-w-repo"), "eeeeeeee-2222-4222-8222-222222222222");

        assert_eq!(parse_session(&f).unwrap().first_title, "分岐後の発言");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn parse_session_records_where_the_branch_came_from() {
        let root = std::env::temp_dir().join(format!("ccs-fork-origin-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let f = write_forked(&root.join("-w-repo"), "cccccccc-1111-4111-8111-111111111111");

        let o = parse_session(&f).unwrap().forked_from.expect("分岐元を持つ");
        assert_eq!(o.id, "aaaa1111");
        assert_eq!(o.inherited, 2, "継承は行数ではなくメッセージ数（messages と基準を揃える）");
        assert_eq!(o.branch_point_ts, 1_767_225_600.0);

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_session_that_was_not_branched_has_no_origin() {
        let root = std::env::temp_dir().join(format!("ccs-fork-none-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let dir = root.join("-w-repo");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("dddddddd-1111-4111-8111-111111111111.jsonl");
        std::fs::write(&f, r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"hi"}}"#).unwrap();

        assert!(parse_session(&f).unwrap().forked_from.is_none());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn cwd_candidates_include_forked_copies() {
        let root = std::env::temp_dir().join(format!("ccs-fork-cwd-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let dir = root.join("-w-repo--wt-feature-1234");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("bbbbbbbb-1111-4111-8111-111111111111.jsonl");
        let ff = r#""forkedFrom":{"sessionId":"aaaa1111","messageUuid":"u1"}"#;
        std::fs::write(
            &f,
            [
                format!(r#"{{"type":"user",{ff},"cwd":"/w/repo","message":{{"role":"user","content":"a"}}}}"#),
                format!(r#"{{"type":"user",{ff},"cwd":"/w/repo/.wt/feature/1234","message":{{"role":"user","content":"b"}}}}"#),
                r#"{"type":"user","cwd":"/w/repo/.wt/feature/1234/infra","message":{"role":"user","content":"c"}}"#.to_string(),
            ]
            .join("\n"),
        )
        .unwrap();

        let s = parse_session(&f).unwrap();
        assert_eq!(s.cwd, "/w/repo/.wt/feature/1234");
        assert_eq!(s.messages, 1, "数える方はコピーを除く");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn parse_session_picks_cwd_matching_the_containing_directory() {
        let root = std::env::temp_dir().join(format!("ccs-parse-test-{}", std::process::id()));
        let dir = root.join("-w-repo--wt-feature-1");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("aaaaaaaa-1111-4111-8111-111111111111.jsonl");
        std::fs::write(
            &f,
            [
                r#"{"type":"user","cwd":"/w/repo","message":{"role":"user","content":"hi"}}"#,
                r#"{"type":"assistant","cwd":"/w/repo/.wt/feature/1","message":{"role":"assistant","content":"y"}}"#,
                r#"{"type":"user","cwd":"/w/repo/.wt/feature/1/sub","message":{"role":"user","content":"z"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();

        let s = parse_session(&f).unwrap();
        assert_eq!(s.cwd, "/w/repo/.wt/feature/1");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn extract_command_takes_the_name_and_flattens_args() {
        let raw = "<command-message>code-review</command-message>\n\
                   <command-name>/code-review</command-name>\n\
                   <command-args>high\nhttps://example.com/mr/1</command-args>";
        assert_eq!(
            extract_command(raw),
            Some(("/code-review".to_string(), "high https://example.com/mr/1".to_string()))
        );
    }

    #[test]
    fn a_line_without_command_tags_has_no_command() {
        assert_eq!(extract_command("直してほしい"), None);
        assert_eq!(extract_command("<local-command-stdout>Set model to Fable 5</local-command-stdout>"), None);
    }

    #[test]
    fn a_command_without_args_yields_an_empty_args() {
        assert_eq!(
            extract_command("<command-name>/example-command</command-name>"),
            Some(("/example-command".to_string(), String::new()))
        );
        assert_eq!(
            extract_command("<command-name>/model</command-name>\n<command-args></command-args>"),
            Some(("/model".to_string(), String::new()))
        );
    }

    #[test]
    fn an_empty_command_name_is_not_a_command() {
        assert_eq!(extract_command("<command-name></command-name>"), None);
        assert_eq!(extract_command("<command-name>   </command-name>"), None);
    }

    fn user_line(text: &str) -> String {
        format!(
            r#"{{"type":"user","cwd":"/w/repo","message":{{"role":"user","content":{}}}}}"#,
            json_str(text)
        )
    }

    fn write_session(tag: &str, lines: &[String]) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("ccs-cmd-{}-{tag}", std::process::id()));
        let dir = root.join("-w-repo");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("aaaaaaaa-1111-4111-8111-111111111111.jsonl");
        std::fs::write(&f, lines.join("\n")).unwrap();
        (root, f)
    }

    #[test]
    fn a_command_only_session_falls_back_to_the_first_real_command() {
        let (root, f) = write_session(
            "real",
            &[
                user_line("<command-name>/model</command-name>\n<command-args></command-args>"),
                user_line(
                    "<command-message>code-review</command-message>\n\
                     <command-name>/code-review</command-name>\n\
                     <command-args>high\nhttps://example.com/mr/1</command-args>",
                ),
            ],
        );

        let s = parse_session(&f).unwrap();
        assert_eq!(s.first_title, "", "コマンド行は実発言ではない");
        assert_eq!(s.command_title, "/code-review high https://example.com/mr/1");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_settings_only_session_prefers_the_one_that_has_args() {
        let (root, f) = write_session(
            "settings",
            &[
                user_line("<command-name>/plugin</command-name>\n<command-args></command-args>"),
                user_line("<command-name>/plugin</command-name>\n<command-args>list</command-args>"),
                user_line("<command-name>/plugin</command-name>\n<command-args></command-args>"),
            ],
        );

        assert_eq!(parse_session(&f).unwrap().command_title, "/plugin list");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_real_utterance_is_still_found_among_command_lines() {
        let (root, f) = write_session(
            "plain",
            &[
                user_line("<command-name>/model</command-name>\n<command-args></command-args>"),
                user_line("これを直してほしい"),
            ],
        );

        assert_eq!(parse_session(&f).unwrap().first_title, "これを直してほしい");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn commands_copied_by_branch_are_not_used_as_the_title() {
        let copied = format!(
            r#"{{"type":"user","cwd":"/w/repo","uuid":"bbbb2222","forkedFrom":{{"sessionId":"aaaa1111","messageUuid":"bbbb2222"}},"message":{{"role":"user","content":{}}}}}"#,
            json_str("<command-name>/code-review</command-name>\n<command-args>分岐元のもの</command-args>")
        );
        let (root, f) = write_session(
            "forked",
            &[
                copied,
                user_line("<command-name>/grill-me</command-name>\n<command-args>分岐後のもの</command-args>"),
            ],
        );

        assert_eq!(parse_session(&f).unwrap().command_title, "/grill-me 分岐後のもの");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn settings_commands_are_told_apart_from_real_work() {
        for c in ["/model", "/mcp", "/login", "/clear", "/plugin"] {
            assert!(is_settings_command(c), "should be settings: {c}");
        }
        for c in [
            "/code-review",
            "/grill-me",
            "/example-command",
            "/example-plugin:example-command",
            "/pr-review-toolkit:review-pr",
            "/model-something",
        ] {
            assert!(!is_settings_command(c), "should be real work: {c}");
        }
    }
}
