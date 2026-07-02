//! Live pane preview. A background thread captures the selected agent's pane on
//! a fast interval and parses its ANSI into ratatui `Text`, so the UI mirrors
//! what the agent is doing in near-realtime without ever blocking the
//! render/input loop on a `capture-pane` call.

use crate::{remote, tmux};
use ansi_to_tui::IntoText;
use parking_lot::Mutex;
use ratatui::text::Text;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// A pane the preview can mirror: local, or on a remote host over ssh.
#[derive(Clone)]
pub struct Pane {
    /// ssh destination for remote panes; `None` = local tmux.
    pub host: Option<String>,
    pub target: String,
}

pub struct Shared {
    /// Pane the UI wants mirrored. `None` => nothing to capture (preview off, or
    /// the selected agent has no tmux pane).
    pub want: Option<Pane>,
    /// Latest parsed capture, read by the renderer each frame.
    pub text: Text<'static>,
}

pub type Preview = Arc<Mutex<Shared>>;

/// Capture + parse one pane, including `history` scrollback lines. Pure and
/// cheap when `want` is `None` (no tmux call), so it also seeds the first frame.
pub fn capture(want: &Option<Pane>, history: u32) -> Text<'static> {
    match want {
        Some(p) => {
            let bytes = match &p.host {
                None => tmux::capture(&p.target, history),
                Some(dest) => remote::capture(dest, &p.target, history),
            };
            match bytes {
                Some(bytes) => bytes
                    .into_text()
                    .unwrap_or_else(|_| Text::raw(String::from_utf8_lossy(&bytes).into_owned())),
                None => Text::raw("(could not capture pane)"),
            }
        }
        None => Text::raw("no tmux pane for this agent"),
    }
}

/// Spawn the capture loop: `local_every` cadence for local panes, the slower
/// `remote_every` for panes captured over ssh. The clone/capture/store dance
/// keeps the (slow) subprocess call outside the lock.
pub fn spawn(
    initial: Option<Pane>,
    local_every: Duration,
    remote_every: Duration,
    history: u32,
) -> Preview {
    // Seed the first frame synchronously only when it's cheap: a local
    // capture-pane. A remote pane would block startup on a cold ssh handshake
    // (up to ConnectTimeout), so show a placeholder and let the thread fill it.
    let text = match &initial {
        Some(p) if p.host.is_some() => Text::raw("connecting…"),
        other => capture(other, history),
    };
    let shared: Preview = Arc::new(Mutex::new(Shared {
        text,
        want: initial,
    }));
    let handle = shared.clone();
    thread::spawn(move || loop {
        let want = handle.lock().want.clone();
        let text = capture(&want, history);
        handle.lock().text = text;
        let every = if want.as_ref().is_some_and(|p| p.host.is_some()) {
            remote_every
        } else {
            local_every
        };
        thread::sleep(every);
    });
    shared
}
