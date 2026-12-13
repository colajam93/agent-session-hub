use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::agents::claude::parse::{char_prefix, clean_title, extract_text, is_forked_copy, is_tool_result_only, is_truthy};

pub const PREVIEW_MAX_CHARS: usize = 1500;

static RE_SID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9A-Za-z-]{8,}$").unwrap());

pub use crate::agents::{Preview, Turn};

pub fn find_session_file(projects_dir: &Path, sid: &str) -> Option<PathBuf> {
    if !RE_SID.is_match(sid) {
        return None;
    }
    let rd = std::fs::read_dir(projects_dir).ok()?;
    for e in rd.flatten() {
        let dir = e.path();
        if dir.is_dir() {
            let f = dir.join(format!("{sid}.jsonl"));
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

pub fn session_preview(path: &Path) -> Preview {
    let Ok(bytes) = std::fs::read(path) else {
        return Preview { first: vec![], last: vec![], count: 0 };
    };
    let text = String::from_utf8_lossy(&bytes);

    let mut turns: Vec<Turn> = Vec::new();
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
        if (t != "user" && t != "assistant") || is_truthy(obj.get("isMeta")) {
            continue;
        }
        if is_forked_copy(&obj) {
            continue;
        }
        let raw = obj.get("message").and_then(|m| m.get("content"));
        if t == "user" && is_tool_result_only(raw) {
            continue;
        }
        let txt = if t == "user" {
            clean_title(&extract_text(raw))
        } else {
            extract_text(raw).trim().to_string()
        };
        if txt.is_empty() {
            continue;
        }
        turns.push(Turn { role: t.to_string(), text: char_prefix(&txt, PREVIEW_MAX_CHARS) });
    }

    let count = turns.len() as u64;
    if turns.len() <= 4 {
        Preview { first: turns, last: vec![], count }
    } else {
        let last = turns.split_off(turns.len() - 2);
        turns.truncate(2);
        Preview { first: turns, last, count }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, lines: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ccs-preview-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let f = root.join(format!("{name}.jsonl"));
        std::fs::write(&f, lines.join("\n")).unwrap();
        f
    }

    #[test]
    fn forked_copies_are_not_part_of_the_preview() {
        let ff = r#""forkedFrom":{"sessionId":"aaaa1111","messageUuid":"u1"}"#;
        let f = write(
            "forked",
            &[
                &format!(r#"{{"type":"user",{ff},"message":{{"role":"user","content":"親の発言"}}}}"#),
                &format!(r#"{{"type":"assistant",{ff},"message":{{"role":"assistant","content":"親の応答"}}}}"#),
                r#"{"type":"user","message":{"role":"user","content":"分岐後の発言"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","content":"分岐後の応答"}}"#,
            ],
        );

        let p = session_preview(&f);
        assert_eq!(p.count, 2);
        assert_eq!(
            p.first,
            vec![
                Turn { role: "user".into(), text: "分岐後の発言".into() },
                Turn { role: "assistant".into(), text: "分岐後の応答".into() },
            ]
        );
        assert!(p.last.is_empty());

        std::fs::remove_file(&f).ok();
    }
}
