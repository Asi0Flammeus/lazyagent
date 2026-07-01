//! Thin wrappers over the `tmux` CLI: pane discovery, output capture, and the
//! jump-to-pane routine (ported from the eww `agent_focus` script, tmux-only —
//! no i3/eww, since we already run inside the terminal).

use std::collections::HashMap;
use std::process::Command;

/// Run `tmux <args>` and return stdout on success.
fn run(args: &[&str]) -> Option<String> {
    let out = Command::new("tmux").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// tmux facts we key off a pane's shell pid.
pub struct PaneInfo {
    pub target: String,
    pub window: String,
    /// Epoch seconds of the window's last output activity (advances on redraw:
    /// streaming tokens, spinners, tool output; freezes at an idle prompt).
    pub activity: u64,
}

/// Map every pane's shell pid → its facts.
pub fn pane_map() -> HashMap<i32, PaneInfo> {
    let mut map = HashMap::new();
    let fmt = "#{pane_pid}\t#{session_name}:#{window_index}.#{pane_index}\t#{window_name}\t#{window_activity}";
    if let Some(s) = run(&["list-panes", "-a", "-F", fmt]) {
        for line in s.lines() {
            let mut it = line.splitn(4, '\t');
            if let (Some(pid), Some(target), Some(win), Some(act)) =
                (it.next(), it.next(), it.next(), it.next())
            {
                if let Ok(pid) = pid.parse::<i32>() {
                    map.insert(
                        pid,
                        PaneInfo {
                            target: target.to_string(),
                            window: win.to_string(),
                            activity: act.trim().parse().unwrap_or(0),
                        },
                    );
                }
            }
        }
    }
    map
}

/// Capture a pane's content with ANSI colours. `history` = extra scrollback
/// lines to include (0 = just the visible screen).
pub fn capture(target: &str, history: u32) -> Option<Vec<u8>> {
    let start;
    let mut args = vec!["capture-pane", "-p", "-e", "-t", target];
    if history > 0 {
        start = format!("-{history}");
        args.push("-S");
        args.push(&start);
    }
    let out = Command::new("tmux").args(&args).output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// Select a pane and retarget the attached client onto it. Returns whether the
/// jump commands were issued (target parses as a pane).
pub fn jump(target: &str) {
    // `session:window.pane` → window key is everything before the final '.'.
    let window = target.rsplit_once('.').map(|(w, _)| w).unwrap_or(target);
    let _ = run(&["select-window", "-t", window]);
    let _ = run(&["select-pane", "-t", target]);

    // If the attached client sits on another session, move it there too.
    let session = target.split(':').next().unwrap_or(target);
    if let Some(line) = run(&["list-clients", "-F", "#{client_name} #{session_name}"])
        .and_then(|s| s.lines().next().map(str::to_string))
    {
        if let Some((client, client_session)) = line.split_once(' ') {
            if client_session != session {
                let _ = run(&["switch-client", "-c", client, "-t", target]);
            }
        }
    }
}
