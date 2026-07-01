//! Live pane preview. A background thread captures the selected agent's pane on
//! a fast interval and parses its ANSI into ratatui `Text`, so the UI mirrors
//! what the agent is doing in near-realtime without ever blocking the
//! render/input loop on a `capture-pane` call.

use crate::tmux;
use ansi_to_tui::IntoText;
use parking_lot::Mutex;
use ratatui::text::Text;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub struct Shared {
    /// Pane the UI wants mirrored. `None` => nothing to capture (preview off, or
    /// the selected agent has no tmux pane).
    pub want: Option<String>,
    /// Latest parsed capture, read by the renderer each frame.
    pub text: Text<'static>,
}

pub type Preview = Arc<Mutex<Shared>>;

/// Capture + parse one pane, including `history` scrollback lines. Pure and
/// cheap when `want` is `None` (no tmux call), so it also seeds the first frame.
pub fn capture(want: &Option<String>, history: u32) -> Text<'static> {
    match want {
        Some(t) => match tmux::capture(t, history) {
            Some(bytes) => bytes
                .into_text()
                .unwrap_or_else(|_| Text::raw(String::from_utf8_lossy(&bytes).into_owned())),
            None => Text::raw("(could not capture pane)"),
        },
        None => Text::raw("no tmux pane for this agent"),
    }
}

/// Spawn the capture loop at cadence `every`. The clone/capture/store dance keeps
/// the (slow) subprocess call outside the lock.
pub fn spawn(initial: Option<String>, every: Duration, history: u32) -> Preview {
    let shared: Preview = Arc::new(Mutex::new(Shared {
        text: capture(&initial, history),
        want: initial,
    }));
    let handle = shared.clone();
    thread::spawn(move || loop {
        let want = handle.lock().want.clone();
        let text = capture(&want, history);
        handle.lock().text = text;
        thread::sleep(every);
    });
    shared
}
