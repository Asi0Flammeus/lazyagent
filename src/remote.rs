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
                fleet: None,
                err: None,
            })
            .collect(),
    ));
    for (i, host) in hosts.into_iter().enumerate() {
        let out = states.clone();
        thread::spawn(move || loop {
            let fetched = fetch(&host);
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
        "-o",
        "ControlPersist=120",
    ]);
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
    use super::quote;

    #[test]
    fn quotes_shell_metacharacters() {
        assert_eq!(quote("main:1.0"), "'main:1.0'");
        assert_eq!(quote("a'b"), r"'a'\''b'");
        assert_eq!(quote("x; rm -rf"), "'x; rm -rf'");
    }
}
