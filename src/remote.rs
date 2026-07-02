//! Remote hosts over SSH. Each configured host is polled on a background
//! thread with `ssh <dest> lazyagent --json` (the remote side does its own
//! /proc + tmux discovery), and the resulting fleet is merged into the local
//! view. Pane preview and jump also go over ssh.
//!
//! Every ssh call shares a multiplexed control socket (`ControlMaster=auto`
//! with a per-destination `ControlPath`), so only the first connection pays a
//! handshake — subsequent polls and captures are cheap mux round-trips.

use crate::agent::Fleet;
use crate::config::Host;
use parking_lot::Mutex;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Latest poll result for one host. `fleet` is cleared on failure so a dead
/// host never shows stale agents; `err` drives the header's ✗ marker.
pub struct HostState {
    pub name: String,
    pub fleet: Option<Fleet>,
    pub err: Option<String>,
}

pub type Remotes = Arc<Mutex<Vec<HostState>>>;

/// Spawn one poll thread per host. Returns shared state the app merges from on
/// each refresh; an empty `hosts` yields a permanently-empty handle.
pub fn spawn(hosts: Vec<Host>, every: Duration) -> Remotes {
    let states: Remotes = Arc::new(Mutex::new(
        hosts
            .iter()
            .map(|h| HostState {
                name: h.ssh.clone(),
                fleet: load_cache(&h.ssh),
                err: None,
            })
            .collect(),
    ));
    for (i, host) in hosts.into_iter().enumerate() {
        let out = states.clone();
        thread::spawn(move || loop {
            let fetched = fetch(&host);
            if let Ok(fleet) = &fetched {
                save_cache(&host.ssh, fleet);
            }
            {
                let mut s = out.lock();
                match fetched {
                    Ok(fleet) => {
                        s[i].fleet = Some(fleet);
                        s[i].err = None;
                    }
                    Err(e) => {
                        s[i].fleet = None;
                        s[i].err = Some(e);
                    }
                }
            }
            thread::sleep(every);
        });
    }
    states
}

/// One poll: run the remote `--json` backend and tag its agents with the host.
fn fetch(host: &Host) -> Result<Fleet, String> {
    let out = ssh(&host.ssh)
        .arg(&host.cmd)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.lines().last().unwrap_or("ssh failed").to_string());
    }
    let mut fleet: Fleet =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("bad JSON: {e}"))?;
    for a in &mut fleet.agents {
        a.host = Some(host.ssh.clone());
    }
    Ok(fleet)
}

/// Cache file for one host's last good fleet. Seeding `HostState` from it on
/// spawn means the next popup shows a host's agents on the first frame instead
/// of an empty gap until the first ssh round-trip returns.
fn cache_path(dest: &str) -> Option<PathBuf> {
    let slug: String = dest
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    dirs::cache_dir().map(|d| d.join("lazyagent").join(format!("remote-{slug}.json")))
}

fn load_cache(dest: &str) -> Option<Fleet> {
    let data = fs::read(cache_path(dest)?).ok()?;
    serde_json::from_slice(&data).ok()
}

fn save_cache(dest: &str, fleet: &Fleet) {
    let Some(path) = cache_path(dest) else { return };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(data) = serde_json::to_vec(fleet) {
        let _ = fs::write(path, data);
    }
}

/// How long the shared ssh control master lingers after its last use. Long
/// enough that reopening the popup within a work session reuses a warm socket
/// — polls and pane captures become cheap mux round-trips instead of paying a
/// fresh TCP+auth handshake every time the popup is summoned.
const CONTROL_PERSIST_SECS: u32 = 900;

/// `ssh <dest>` with the batch + multiplexing options shared by every remote
/// call. The remote command is appended by the caller.
fn ssh(dest: &str) -> Command {
    let mut c = Command::new("ssh");
    c.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "ControlMaster=auto",
    ]);
    c.arg("-o")
        .arg(format!("ControlPersist={CONTROL_PERSIST_SECS}"));
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    c.arg("-o").arg(format!("ControlPath={dir}/lazyagent-%C"));
    c.arg(dest);
    c
}

/// Capture a remote pane with ANSI colours — `tmux::capture` over ssh.
pub fn capture(dest: &str, target: &str, history: u32) -> Option<Vec<u8>> {
    let mut cmd = format!("tmux capture-pane -p -e -t {}", quote(target));
    if history > 0 {
        cmd.push_str(&format!(" -S -{history}"));
    }
    let out = ssh(dest).arg(cmd).output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// Jump to a remote pane: retarget the remote tmux (window, pane, and any
/// attached client — the remote-side mirror of `tmux::jump`), then land the
/// local client on a window attached to that host: reuse a local window named
/// after the host if one exists, else open one running `ssh -t … tmux attach`.
pub fn jump(dest: &str, target: &str) {
    let window = target.rsplit_once('.').map(|(w, _)| w).unwrap_or(target);
    let session = target.split(':').next().unwrap_or(target);

    let remote = format!(
        "tmux select-window -t {w} ; tmux select-pane -t {t} ; \
         c=$(tmux list-clients -F '#{{client_name}}' | head -n1) ; \
         [ -n \"$c\" ] && tmux switch-client -c \"$c\" -t {t} ; true",
        w = quote(window),
        t = quote(target),
    );
    let _ = ssh(dest).arg(remote).status();

    let named = Command::new("tmux")
        .args(["list-windows", "-F", "#{window_name}"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|w| w == dest)
        })
        .unwrap_or(false);
    if named {
        let _ = Command::new("tmux")
            .args(["select-window", "-t", dest])
            .status();
    } else {
        let attach = format!("ssh -t {} tmux attach -t {}", quote(dest), quote(session));
        let _ = Command::new("tmux")
            .args(["new-window", "-n", dest, &attach])
            .status();
    }
}

/// Single-quote `s` for a POSIX shell.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::{load_cache, quote, save_cache};
    use crate::agent::Fleet;

    #[test]
    fn quotes_shell_metacharacters() {
        assert_eq!(quote("main:1.0"), "'main:1.0'");
        assert_eq!(quote("a'b"), r"'a'\''b'");
        assert_eq!(quote("x; rm -rf"), "'x; rm -rf'");
    }

    #[test]
    fn cache_round_trips_a_fleet() {
        let tmp = std::env::temp_dir().join(format!("lazyagent-test-{}", std::process::id()));
        std::env::set_var("XDG_CACHE_HOME", &tmp);
        let dest = "user@host:2222";

        assert!(load_cache(dest).is_none(), "empty cache yields None");

        let fleet = Fleet::from_agents(Vec::new());
        save_cache(dest, &fleet);
        let loaded = load_cache(dest).expect("saved fleet loads back");
        assert_eq!(loaded.count(), fleet.count());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
