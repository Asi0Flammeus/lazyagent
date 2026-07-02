//! Application state and input handling.

use crate::agent::{Agent, Detector, Fleet};
use crate::config::Config;
use crate::preview::{self, Pane, Preview};
use crate::remote::{self, Remotes};
use crate::subs::{self, Shared};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Text;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Ordering of the agent list.
#[derive(Clone, Copy, PartialEq)]
pub enum Sort {
    /// Waiting-for-you first, then running, then idle — the "who needs me" view.
    Smart,
    Uptime,
    Cpu,
    Name,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Smart => "smart",
            Sort::Uptime => "uptime",
            Sort::Cpu => "cpu",
            Sort::Name => "name",
        }
    }
    fn next(self) -> Self {
        match self {
            Sort::Smart => Sort::Uptime,
            Sort::Uptime => Sort::Cpu,
            Sort::Cpu => Sort::Name,
            Sort::Name => Sort::Smart,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    All,
    Running,
    Waiting,
}

impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Running => "running",
            Filter::Waiting => "waiting",
        }
    }
    fn next(self) -> Self {
        match self {
            Filter::All => Filter::Running,
            Filter::Running => Filter::Waiting,
            Filter::Waiting => Filter::All,
        }
    }
    fn keeps(self, a: &Agent) -> bool {
        match self {
            Filter::All => true,
            Filter::Running => a.running,
            Filter::Waiting => !a.running,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Normal,
    Search,
}

pub struct App {
    detector: Detector,
    pub fleet: Fleet,
    /// Indices into `fleet.agents` after filter + sort (+ search) — the list the
    /// user actually sees and navigates.
    view: Vec<usize>,
    /// Selection index into `view`.
    pub selected: usize,
    pub sort: Sort,
    pub filter: Filter,
    pub mode: Mode,
    pub query: String,
    /// Agents that finished (running -> idle) and haven't been looked at yet,
    /// keyed by (host, pid) — pids alone collide across hosts.
    attention: HashSet<(Option<String>, i32)>,
    /// Previous scan's running state per (host, pid), to detect finish
    /// transitions.
    prev_running: HashMap<(Option<String>, i32), bool>,
    pub preview_on: bool,
    pub zoom: bool,
    /// Lines scrolled up from the bottom of the preview (0 = follow latest).
    pub preview_scroll: u16,
    preview_history: u16,
    preview: Preview,
    /// Latest fleet snapshot per configured remote host, fed by ssh pollers.
    remotes: Remotes,
    pub subs: Shared,
    refresh: Duration,
    last_refresh: Instant,
    pub poll: Duration,
    pub status: Option<String>,
    pub should_quit: bool,
    /// Set when the user picks a pane; the jump runs after the TUI is torn
    /// down. `(remote host, pane target)` — host `None` = local tmux.
    pub jump_to: Option<(Option<String>, String)>,
}

impl App {
    pub fn new(cfg: Config) -> Self {
        let refresh = Duration::from_millis(cfg.refresh_ms);
        let poll = Duration::from_millis(cfg.preview_ms.max(16));
        let preview_on = cfg.preview;
        let history = cfg.preview_history;
        let subs = subs::spawn(
            cfg.subs_cmd.clone(),
            Duration::from_secs(cfg.subs_refresh_s.max(5)),
        );
        let remotes = remote::spawn(
            cfg.remote_hosts(),
            Duration::from_millis(cfg.remote_refresh_ms.max(500)),
        );
        let remote_poll = Duration::from_millis(cfg.remote_preview_ms.max(100));

        // Prime a CPU baseline, brief settle, then a first real sample so the
        // opening frame already shows CPU%.
        let mut detector = Detector::new(cfg);
        detector.prime();
        std::thread::sleep(Duration::from_millis(180));
        let mut fleet = detector.scan();
        // Fold in the remote fleets right away — they're seeded from the
        // on-disk cache, so remote lines are on the very first frame instead
        // of waiting for the first refresh tick (~refresh_ms later).
        for h in remotes.lock().iter() {
            if let Some(f) = &h.fleet {
                fleet.absorb(f.clone());
            }
        }

        let prev_running = fleet.agents.iter().map(|a| (key(a), a.running)).collect();
        let attention = HashSet::new();
        let sort = Sort::Smart;
        let filter = Filter::All;

        let view = build_view(&fleet, sort, filter, "", &attention);
        let want = if preview_on {
            view.first().and_then(|&i| pane(&fleet.agents[i]))
        } else {
            None
        };
        let preview = preview::spawn(want, poll, remote_poll, history);

        App {
            detector,
            fleet,
            view,
            selected: 0,
            sort,
            filter,
            mode: Mode::Normal,
            query: String::new(),
            attention,
            prev_running,
            preview_on,
            zoom: false,
            preview_scroll: 0,
            preview_history: history.min(u16::MAX as u32) as u16,
            preview,
            remotes,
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
        self.view.get(self.selected).map(|&i| &self.fleet.agents[i])
    }

    /// Visible agents paired with their attention flag, in view order.
    pub fn visible(&self) -> Vec<(&Agent, bool)> {
        self.view
            .iter()
            .map(|&i| {
                let a = &self.fleet.agents[i];
                (a, self.attention.contains(&key(a)))
            })
            .collect()
    }

    pub fn view_len(&self) -> usize {
        self.view.len()
    }

    pub fn attention_count(&self) -> usize {
        self.attention.len()
    }

    pub fn preview_text(&self) -> Text<'static> {
        self.preview.lock().text.clone()
    }

    /// Remote hosts whose last poll failed (shown as ✗ in the header).
    pub fn remote_down(&self) -> Vec<String> {
        self.remotes
            .lock()
            .iter()
            .filter(|h| h.err.is_some())
            .map(|h| h.name.clone())
            .collect()
    }

    pub fn refresh_if_due(&mut self) {
        if self.last_refresh.elapsed() < self.refresh {
            return;
        }
        let mut fleet = self.detector.scan();
        for h in self.remotes.lock().iter() {
            if let Some(f) = &h.fleet {
                fleet.absorb(f.clone());
            }
        }

        // Detect finish transitions (running -> idle) and acknowledgements.
        for a in &fleet.agents {
            if matches!(self.prev_running.get(&key(a)), Some(true)) && !a.running {
                self.attention.insert(key(a));
            }
            if a.running {
                self.attention.remove(&key(a));
            }
        }
        self.prev_running = fleet.agents.iter().map(|a| (key(a), a.running)).collect();
        let alive: HashSet<_> = fleet.agents.iter().map(key).collect();
        self.attention.retain(|k| alive.contains(k));

        self.fleet = fleet;
        self.last_refresh = Instant::now();
        self.rebuild_view();
    }

    /// Recompute the filtered/sorted view, keeping the same agent selected
    /// across reorders when possible.
    fn rebuild_view(&mut self) {
        let keep = self.selected_agent().map(key);
        self.view = build_view(
            &self.fleet,
            self.sort,
            self.filter,
            &self.query,
            &self.attention,
        );
        self.selected = keep
            .and_then(|k| {
                self.view
                    .iter()
                    .position(|&i| key(&self.fleet.agents[i]) == k)
            })
            .unwrap_or(0);
        if self.selected >= self.view.len() {
            self.selected = self.view.len().saturating_sub(1);
        }
        self.sync_preview();
    }

    fn sync_preview(&self) {
        let want = if self.preview_on || self.zoom {
            self.selected_agent().and_then(pane)
        } else {
            None
        };
        self.preview.lock().want = want;
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }
        match self.mode {
            Mode::Search => self.on_key_search(key, ctrl),
            Mode::Normal => self.on_key_normal(key, ctrl),
        }
    }

    fn on_key_normal(&mut self, key: KeyEvent, ctrl: bool) {
        self.status = None;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::Char('g') | KeyCode::Home => self.select(0),
            KeyCode::Char('G') | KeyCode::End => self.select(self.view.len().saturating_sub(1)),
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => self.activate(),
            KeyCode::Char('p') => {
                self.preview_on = !self.preview_on;
                self.sync_preview();
            }
            KeyCode::Char('z') => {
                self.zoom = !self.zoom;
                if self.zoom {
                    self.preview_on = true;
                }
                self.sync_preview();
            }
            KeyCode::Char('u') if ctrl => self.scroll_preview(10),
            KeyCode::Char('d') if ctrl => self.scroll_preview(-10),
            KeyCode::PageUp => self.scroll_preview(10),
            KeyCode::PageDown => self.scroll_preview(-10),
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.rebuild_view();
                self.status = Some(format!("sort: {}", self.sort.label()));
            }
            KeyCode::Char('f') => {
                self.filter = self.filter.next();
                self.rebuild_view();
                self.status = Some(format!("filter: {}", self.filter.label()));
            }
            KeyCode::Char('/') => {
                self.mode = Mode::Search;
                self.query.clear();
                self.rebuild_view();
            }
            KeyCode::Char('r') => {
                self.last_refresh = Instant::now() - self.refresh;
                self.refresh_if_due();
            }
            _ => {}
        }
    }

    fn on_key_search(&mut self, key: KeyEvent, ctrl: bool) {
        self.status = None;
        match key.code {
            KeyCode::Esc => self.exit_search(),
            KeyCode::Enter => {
                self.activate();
                if !self.should_quit {
                    self.exit_search();
                }
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.rebuild_view();
            }
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::Char('n') if ctrl => self.move_by(1),
            KeyCode::Char('p') if ctrl => self.move_by(-1),
            KeyCode::Char(c) if !ctrl => {
                self.query.push(c);
                self.rebuild_view();
            }
            _ => {}
        }
    }

    fn exit_search(&mut self) {
        self.mode = Mode::Normal;
        self.query.clear();
        self.rebuild_view();
    }

    fn scroll_preview(&mut self, delta: i32) {
        let max = self.preview_history;
        let next = (self.preview_scroll as i32 + delta).clamp(0, max as i32);
        self.preview_scroll = next as u16;
    }

    fn move_by(&mut self, delta: isize) {
        let n = self.view.len();
        if n == 0 {
            return;
        }
        let next = (self.selected as isize + delta).rem_euclid(n as isize) as usize;
        self.select(next);
    }

    fn select(&mut self, idx: usize) {
        self.selected = idx;
        self.preview_scroll = 0;
        if let Some(k) = self.selected_agent().map(key) {
            self.attention.remove(&k);
        }
        self.sync_preview();
    }

    fn activate(&mut self) {
        let picked = self
            .selected_agent()
            .map(|a| (key(a), a.host.clone(), a.target.clone()));
        match picked {
            Some((k, host, Some(target))) => {
                self.attention.remove(&k);
                self.jump_to = Some((host, target));
                self.should_quit = true;
            }
            Some((_, _, None)) => {
                self.status = Some("this agent is not in a tmux pane".to_string())
            }
            None => {}
        }
    }
}

/// Attention/identity key: pids collide across hosts, so key on both.
fn key(a: &Agent) -> (Option<String>, i32) {
    (a.host.clone(), a.pid)
}

/// The preview pane for an agent, if it lives in a (possibly remote) tmux pane.
fn pane(a: &Agent) -> Option<Pane> {
    a.target.as_ref().map(|t| Pane {
        host: a.host.clone(),
        target: t.clone(),
    })
}

/// Build the ordered/filtered list of indices into `fleet.agents`.
fn build_view(
    fleet: &Fleet,
    sort: Sort,
    filter: Filter,
    query: &str,
    attention: &HashSet<(Option<String>, i32)>,
) -> Vec<usize> {
    let needle = query.to_lowercase();
    let mut idx: Vec<usize> = (0..fleet.agents.len())
        .filter(|&i| filter.keeps(&fleet.agents[i]))
        .filter(|&i| needle.is_empty() || fuzzy(&haystack(&fleet.agents[i]), &needle))
        .collect();

    idx.sort_by(|&a, &b| {
        let (x, y) = (&fleet.agents[a], &fleet.agents[b]);
        match sort {
            Sort::Smart => group(x, attention)
                .cmp(&group(y, attention))
                .then(x.since_output.cmp(&y.since_output))
                .then(y.secs.cmp(&x.secs)),
            Sort::Uptime => y.secs.cmp(&x.secs),
            Sort::Cpu => y.cpu.cmp(&x.cpu).then(y.secs.cmp(&x.secs)),
            Sort::Name => x
                .name
                .to_lowercase()
                .cmp(&y.name.to_lowercase())
                .then(y.secs.cmp(&x.secs)),
        }
    });
    idx
}

/// Smart-sort bucket: waiting-for-you (0) < running (1) < idle (2).
fn group(a: &Agent, attention: &HashSet<(Option<String>, i32)>) -> u8 {
    if attention.contains(&key(a)) {
        0
    } else if a.running {
        1
    } else {
        2
    }
}

fn haystack(a: &Agent) -> String {
    let host = a.host.as_deref().unwrap_or("");
    format!("{} {} {} {}", a.tool, a.name, a.project, host).to_lowercase()
}

/// Case-insensitive subsequence match (`needle` already lowercased).
fn fuzzy(hay: &str, needle: &str) -> bool {
    let mut chars = hay.chars();
    needle.chars().all(|c| chars.any(|h| h == c))
}
