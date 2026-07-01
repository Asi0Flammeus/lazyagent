//! Application state and input handling.

use crate::agent::{Agent, Detector, Fleet};
use crate::config::Config;
use crate::preview::{self, Preview};
use crate::subs::{self, Shared};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Text;
use std::time::{Duration, Instant};

pub struct App {
    detector: Detector,
    pub fleet: Fleet,
    pub selected: usize,
    pub preview_on: bool,
    preview: Preview,
    pub subs: Shared,
    refresh: Duration,
    last_refresh: Instant,
    /// Event-loop poll cadence == preview refresh cadence (keeps redraws in step
    /// with the background capture thread).
    pub poll: Duration,
    pub status: Option<String>,
    pub should_quit: bool,
    /// Set when the user picks a pane; the jump runs after the TUI is torn down.
    pub jump_to: Option<String>,
}

impl App {
    pub fn new(cfg: Config) -> Self {
        let refresh = Duration::from_millis(cfg.refresh_ms);
        let poll = Duration::from_millis(cfg.preview_ms.max(16));
        let preview_on = cfg.preview;
        let subs = subs::spawn(
            cfg.subs_cmd.clone(),
            Duration::from_secs(cfg.subs_refresh_s.max(5)),
        );

        // Prime a CPU baseline, brief settle, then a first real sample so the
        // opening frame already shows CPU%.
        let mut detector = Detector::new(cfg);
        detector.prime();
        std::thread::sleep(Duration::from_millis(180));
        let fleet = detector.scan();

        let want = if preview_on {
            fleet.agents.first().and_then(|a| a.target.clone())
        } else {
            None
        };
        let preview = preview::spawn(want, poll);

        App {
            detector,
            fleet,
            selected: 0,
            preview_on,
            preview,
            subs,
            refresh,
            last_refresh: Instant::now(),
            poll,
            status: None,
            should_quit: false,
            jump_to: None,
        }
    }

    pub fn selected_agent(&self) -> Option<&Agent> {
        self.fleet.agents.get(self.selected)
    }

    /// Latest preview frame, cloned for rendering.
    pub fn preview_text(&self) -> Text<'static> {
        self.preview.lock().text.clone()
    }

    pub fn refresh_if_due(&mut self) {
        if self.last_refresh.elapsed() < self.refresh {
            return;
        }
        self.fleet = self.detector.scan();
        self.last_refresh = Instant::now();
        if self.selected >= self.fleet.agents.len() {
            self.selected = self.fleet.agents.len().saturating_sub(1);
        }
        self.sync_preview();
    }

    /// Tell the capture thread which pane to mirror (or nothing).
    fn sync_preview(&self) {
        let want = if self.preview_on {
            self.selected_agent().and_then(|a| a.target.clone())
        } else {
            None
        };
        self.preview.lock().want = want;
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        self.status = None;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => self.should_quit = true,
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::Char('g') | KeyCode::Home => self.select(0),
            KeyCode::Char('G') | KeyCode::End => {
                self.select(self.fleet.agents.len().saturating_sub(1))
            }
            KeyCode::Char('p') => {
                self.preview_on = !self.preview_on;
                self.sync_preview();
            }
            KeyCode::Char('r') => {
                self.last_refresh = Instant::now() - self.refresh;
                self.refresh_if_due();
            }
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => self.activate(),
            _ => {}
        }
    }

    fn move_by(&mut self, delta: isize) {
        let n = self.fleet.agents.len();
        if n == 0 {
            return;
        }
        let next = (self.selected as isize + delta).rem_euclid(n as isize) as usize;
        self.select(next);
    }

    fn select(&mut self, idx: usize) {
        if self.selected != idx {
            self.selected = idx;
            self.sync_preview();
        }
    }

    fn activate(&mut self) {
        match self.selected_agent().and_then(|a| a.target.clone()) {
            Some(target) => {
                self.jump_to = Some(target);
                self.should_quit = true;
            }
            None => self.status = Some("this agent is not in a tmux pane".to_string()),
        }
    }
}
