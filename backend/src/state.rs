use std::path::Path;

use serde::Serialize;
use serde_json::Value;

pub const STATE_KEYS: [&str; 2] = ["dismissed", "later"];

#[derive(Serialize, Debug, PartialEq)]
pub struct State {
    pub dismissed: Vec<String>,
    pub later: Vec<String>,
}

fn key_list(raw: &Value, key: &str) -> Vec<String> {
    let Some(Value::Array(items)) = raw.get(key) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for x in items {
        if let Value::String(s) = x {
            if seen.insert(s.clone()) {
                out.push(s.clone());
            }
        }
    }
    out
}

pub fn load_state(path: &Path) -> State {
    let raw: Value = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    State {
        dismissed: key_list(&raw, "dismissed"),
        later: key_list(&raw, "later"),
    }
}

pub fn save_state(path: &Path, raw: &Value) -> std::io::Result<State> {
    let state = State {
        dismissed: key_list(raw, "dismissed"),
        later: key_list(raw, "later"),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(&state)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(state)
}
