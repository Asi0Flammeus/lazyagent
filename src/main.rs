//! lazyagent — a lazygit-style TUI to monitor and jump to your running AI
//! coding agents in tmux.

mod agent;
mod app;
mod config;
mod preview;
mod remote;
mod subs;
mod theme;
mod tmux;
mod ui;

use app::App;
use config::Config;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use std::io;
use std::time::Duration;

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("lazyagent {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(());
    }

    let cfg = Config::load();

    // `--json`: print the locally detected fleet once and exit. Intentionally
    // local-only — it is also the backend that remote hosts are polled with.
    if args.iter().any(|a| a == "--json") {
        let mut detector = agent::Detector::new(cfg);
        detector.prime();
        std::thread::sleep(Duration::from_millis(200));
        let fleet = detector.scan();
        println!("{}", serde_json::to_string(&fleet).unwrap_or_default());
        return Ok(());
    }

    let mut app = App::new(cfg);
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result?;

    // Jump only after the TUI is torn down, so the tmux popup closes onto the
    // selected pane. Remote panes go through ssh + a local attach window.
    match app.jump_to {
        Some((None, target)) => tmux::jump(&target),
        Some((Some(host), target)) => remote::jump(&host, &target),
        None => {}
    }
    Ok(())
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> io::Result<()> {
    while !app.should_quit {
        terminal.draw(|f| ui::render(f, app))?;
        if event::poll(app.poll)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.on_key(key);
                }
            }
        }
        app.refresh_if_due();
    }
    Ok(())
}

fn print_help() {
    println!(
        "lazyagent {}\n\
         A lazygit-style TUI for your running AI coding agents in tmux.\n\n\
         USAGE:\n    lazyagent [FLAGS]\n\n\
         FLAGS:\n\
         \x20   --json         Print the locally detected fleet as JSON and exit\n\
         \x20   -h, --help     Show this help\n\
         \x20   -V, --version  Show version\n\n\
         KEYS:\n\
         \x20   j/k, ↓/↑       Move selection\n\
         \x20   g/G            Top / bottom\n\
         \x20   Enter, l       Jump to the agent's tmux pane\n\
         \x20   /              Fuzzy-find agents\n\
         \x20   s              Cycle sort (smart/uptime/cpu/name)\n\
         \x20   f              Cycle filter (all/running/waiting)\n\
         \x20   p              Toggle pane preview\n\
         \x20   z              Zoom (fullscreen) preview\n\
         \x20   Ctrl-u/Ctrl-d  Scroll preview (PgUp/PgDn)\n\
         \x20   r              Force refresh\n\
         \x20   q, Esc         Quit\n\n\
         CONFIG:\n    ~/.config/lazyagent/config.toml",
        env!("CARGO_PKG_VERSION")
    );
}
