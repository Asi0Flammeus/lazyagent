//! Configuration: loaded from `~/.config/lazyagent/config.toml`, with baked-in
//! defaults so the tool works zero-config.

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Primary running/idle signal: seconds of no pane output after which an
    /// agent is considered idle (waiting for input). Streaming output and
    /// animated spinners keep a working agent under this; an idle prompt is not.
    pub active_secs: u64,
    /// Fallback signal: live-CPU% at/above which an agent counts as running even
    /// with no recent pane output (e.g. a CPU-bound, non-redrawing task).
    pub run_cpu: u16,
    /// Data refresh cadence, milliseconds.
    pub refresh_ms: u64,
    /// Subscription-usage refresh cadence, seconds.
    pub subs_refresh_s: u64,
    /// Shell command emitting normalized subscription JSON (see README).
    /// `None` hides the subscriptions panel.
    pub subs_cmd: Option<String>,
    /// Show the pane-preview panel on startup.
    pub preview: bool,
    /// Pane-preview capture cadence, milliseconds. Also the event-loop poll /
    /// redraw cadence, so lower = snappier preview (and a touch more CPU).
    pub preview_ms: u64,
    /// Scrollback lines to capture for the preview (enables scrolling its
    /// history with Ctrl-u/Ctrl-d / PageUp/PageDown).
    pub preview_history: u32,
    /// How a process becomes an agent.
    pub matchers: Vec<Matcher>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Matcher {
    /// Exact `/proc/<pid>/comm` to match.
    pub comm: String,
    /// Optional substring the full command line must contain.
    #[serde(default)]
    pub contains: Option<String>,
    /// Label shown for a matched agent.
    pub tool: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            run_cpu: 8,
            active_secs: 3,
            refresh_ms: 1500,
            subs_refresh_s: 60,
            subs_cmd: None,
            preview: true,
            preview_ms: 100,
            preview_history: 300,
            matchers: default_matchers(),
        }
    }
}

fn default_matchers() -> Vec<Matcher> {
    let m = |comm: &str, contains: Option<&str>, tool: &str| Matcher {
        comm: comm.into(),
        contains: contains.map(Into::into),
        tool: tool.into(),
    };
    vec![
        m("claude", None, "claude"),
        m("pi", None, "pi"),
        m("omp", None, "omp"),
        m("bun", Some("pi-coding-agent"), "omp"),
        m("bun", Some("/omp"), "omp"),
    ]
}

impl Config {
    pub fn load() -> Self {
        let mut cfg = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str::<Config>(&s).ok())
            .unwrap_or_default();
        if cfg.matchers.is_empty() {
            cfg.matchers = default_matchers();
        }
        cfg
    }

    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("lazyagent").join("config.toml"))
    }
}
