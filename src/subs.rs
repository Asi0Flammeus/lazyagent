//! Subscription-usage panel. Runs a user-configured command (`subs_cmd`) that
//! prints normalized JSON, on a background thread so a slow probe never blocks
//! the UI. Last good result is cached; the panel hides until one arrives.
//!
//! Expected JSON shape (as produced by the user's eww `sub_usage` script):
//! ```json
//! { "available": true,
//!   "claude": { "h5": 42, "h5r": "3h28", "wk": 21, "wkr": "4d16h" },
//!   "gpt":    { "h5": 0,  "h5r": "?",    "wk": 0,  "wkr": "?" } }
//! ```

use parking_lot::Mutex;
use serde::Deserialize;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Deserialize)]
pub struct Subs {
    pub available: bool,
    #[serde(default)]
    pub claude: Windows,
    #[serde(default)]
    pub gpt: Windows,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Windows {
    /// 5-hour window used-percent.
    #[serde(default)]
    pub h5: u16,
    /// 5-hour window humanized time-until-reset.
    #[serde(default)]
    pub h5r: String,
    /// Weekly window used-percent.
    #[serde(default)]
    pub wk: u16,
    /// Weekly window humanized time-until-reset.
    #[serde(default)]
    pub wkr: String,
}

pub type Shared = Arc<Mutex<Option<Subs>>>;

/// Spawn the poller. Returns shared state the UI reads each frame. When
/// `cmd` is `None`, returns a permanently-empty handle (panel stays hidden).
pub fn spawn(cmd: Option<String>, every: Duration) -> Shared {
    let state: Shared = Arc::new(Mutex::new(None));
    if let Some(cmd) = cmd {
        let out = state.clone();
        thread::spawn(move || loop {
            let fetched = fetch(&cmd);
            if fetched.is_some() {
                *out.lock() = fetched;
            }
            thread::sleep(every);
        });
    }
    state
}

fn fetch(cmd: &str) -> Option<Subs> {
    let out = Command::new("sh").arg("-c").arg(cmd).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let subs: Subs = serde_json::from_slice(&out.stdout).ok()?;
    subs.available.then_some(subs)
}

#[cfg(test)]
mod tests {
    use super::Subs;

    #[test]
    fn parses_normalized_json() {
        let json = r#"{"available":true,
            "claude":{"h5":42,"h5r":"3h28","wk":21,"wkr":"4d16h"},
            "gpt":{"h5":0,"h5r":"?","wk":0,"wkr":"?"}}"#;
        let s: Subs = serde_json::from_str(json).unwrap();
        assert!(s.available);
        assert_eq!(s.claude.h5, 42);
        assert_eq!(s.claude.h5r, "3h28");
        assert_eq!(s.claude.wk, 21);
        assert_eq!(s.gpt.h5r, "?");
    }

    #[test]
    fn missing_provider_defaults_empty() {
        let s: Subs = serde_json::from_str(r#"{"available":true}"#).unwrap();
        assert_eq!(s.claude.h5, 0);
        assert_eq!(s.gpt.wkr, "");
    }
}
