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
    /// Remote hosts to monitor over ssh. Plain string = ssh destination
    /// (`"crqpt"`, `"user@10.0.0.2"`, any `~/.ssh/config` alias) polled with
    /// the default remote command; table form overrides the command:
    /// `hosts = ["crqpt", { ssh = "vps", cmd = "~/bin/lazyagent --json" }]`.
    pub hosts: Vec<HostCfg>,
    /// Remote fleet poll cadence, milliseconds.
    pub remote_refresh_ms: u64,
    /// Remote pane-preview capture cadence, milliseconds. Each capture is an
    /// ssh round-trip (multiplexed), so this runs slower than `preview_ms`.
    pub remote_preview_ms: u64,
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

/// One `hosts` entry: a bare ssh destination, or destination + custom command.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum HostCfg {
    Ssh(String),
    Full {
        ssh: String,
        #[serde(default)]
        cmd: Option<String>,
    },
}

/// Normalized remote host: ssh destination (also the UI label) + the remote
/// command that prints a fleet as JSON.
#[derive(Debug, Clone)]
pub struct Host {
    pub ssh: String,
    pub cmd: String,
}

/// Non-interactive ssh shells often miss `~/.cargo/bin`; prepend the usual
/// install dirs so a plain `cargo install`ed binary is found.
const REMOTE_CMD: &str = "PATH=\"$HOME/.cargo/bin:$HOME/.local/bin:$PATH\" lazyagent --json";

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
            hosts: Vec::new(),
            remote_refresh_ms: 2000,
            remote_preview_ms: 500,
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

    /// `hosts` entries normalized to (ssh destination, remote command).
    pub fn remote_hosts(&self) -> Vec<Host> {
        self.hosts
            .iter()
            .map(|h| match h {
                HostCfg::Ssh(ssh) => Host {
                    ssh: ssh.clone(),
                    cmd: REMOTE_CMD.to_string(),
                },
                HostCfg::Full { ssh, cmd } => Host {
                    ssh: ssh.clone(),
                    cmd: cmd.clone().unwrap_or_else(|| REMOTE_CMD.to_string()),
                },
            })
            .collect()
    }

    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("lazyagent").join("config.toml"))
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn parses_hosts_string_and_table_forms() {
        let cfg: Config =
            toml::from_str(r#"hosts = ["crqpt", { ssh = "vps", cmd = "~/bin/lazyagent --json" }]"#)
                .unwrap();
        let hosts = cfg.remote_hosts();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].ssh, "crqpt");
        assert!(hosts[0].cmd.contains("lazyagent --json"));
        assert_eq!(hosts[1].ssh, "vps");
        assert_eq!(hosts[1].cmd, "~/bin/lazyagent --json");
    }

    #[test]
    fn no_hosts_by_default() {
        assert!(Config::default().remote_hosts().is_empty());
    }
}
