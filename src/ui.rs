//! Rendering. Layout:
//!
//! ```text
//! ┌ lazyagent ─────────────────────────────────────────┐
//! │ ● 3 running · 2 idle    CPU 142%    RAM 5.1G        │
//! ├ Agents (5) ───────────────┬ pane preview ──────────┤
//! │ ▍● claude  centaur   2h13 │  … live capture-pane …  │
//! │  ● omp     dicton    41m  │                         │
//! │  ○ pi      vault     3d1h ├ Subscriptions ──────────┤
//! │                          │ claude 5h ▓▓░ 42% ·3h28 │
//! ├──────────────────────────┴─────────────────────────┤
//! │ j/k move · ⏎ jump · p preview · r refresh · q quit  │
//! └─────────────────────────────────────────────────────┘
//! ```

use crate::app::App;
use crate::subs::{Subs, Windows};
use crate::theme;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;

fn panel(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::COMMENT))
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(theme::PINK)
                .add_modifier(Modifier::BOLD),
        ))
}

fn bold(color: ratatui::style::Color) -> Style {
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

pub fn render(f: &mut Frame, app: &App) {
    let root = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(f.area());

    render_header(f, root[0], app);
    render_body(f, root[1], app);
    render_footer(f, root[2], app);
}

fn render_header(f: &mut Frame, area: Rect, app: &App) {
    let fleet = &app.fleet;
    let dot_color = if fleet.running > 0 {
        theme::GREEN
    } else {
        theme::COMMENT
    };
    let sep = Span::styled("   ·   ", Style::default().fg(theme::COMMENT));
    let line = Line::from(vec![
        Span::styled("● ", Style::default().fg(dot_color)),
        Span::styled(format!("{} running", fleet.running), bold(theme::GREEN)),
        sep.clone(),
        Span::styled(format!("{} idle", fleet.idle()), Style::default().fg(theme::COMMENT)),
        sep.clone(),
        Span::styled("CPU ", Style::default().fg(theme::COMMENT)),
        Span::styled(format!("{}%", fleet.cpu_pct), bold(theme::ORANGE)),
        sep,
        Span::styled("RAM ", Style::default().fg(theme::COMMENT)),
        Span::styled(format!("{:.1}G", fleet.ram_gb), bold(theme::CYAN)),
    ]);
    let title = format!("lazyagent · {} agents", fleet.count());
    f.render_widget(Paragraph::new(line).block(panel(&title)), area);
}

fn render_body(f: &mut Frame, area: Rect, app: &App) {
    let subs = app.subs.lock().clone();
    let show_right = app.preview_on || subs.is_some();

    if !show_right {
        render_list(f, area, app);
        return;
    }

    let cols = Layout::horizontal([Constraint::Percentage(37), Constraint::Percentage(63)]).split(area);
    render_list(f, cols[0], app);

    match (app.preview_on, &subs) {
        (true, Some(s)) => {
            let v = Layout::vertical([Constraint::Min(3), Constraint::Length(6)]).split(cols[1]);
            render_preview(f, v[0], app);
            render_subs(f, v[1], s);
        }
        (true, None) => render_preview(f, cols[1], app),
        (false, Some(s)) => render_subs(f, cols[1], s),
        (false, None) => {}
    }
}

fn render_list(f: &mut Frame, area: Rect, app: &App) {
    let title = format!("Agents ({})", app.fleet.count());
    if app.fleet.agents.is_empty() {
        let p = Paragraph::new("\n  No agent session running")
            .style(Style::default().fg(theme::COMMENT))
            .block(panel(&title));
        f.render_widget(p, area);
        return;
    }

    let header = Row::new(["", "TOOL", "AGENT", "UP", "CPU", "RAM"])
        .style(Style::default().fg(theme::COMMENT).add_modifier(Modifier::BOLD));

    let rows: Vec<Row> = app
        .fleet
        .agents
        .iter()
        .map(|a| {
            let dot_color = if a.running { theme::GREEN } else { theme::COMMENT };
            let name_color = if a.running { theme::FG } else { theme::COMMENT };
            let cpu_color = if a.cpu > 80 { theme::RED } else { theme::COMMENT };
            Row::new(vec![
                Cell::from(Span::styled(if a.running { "●" } else { "○" }, Style::default().fg(dot_color))),
                Cell::from(Span::styled(a.tool.clone(), bold(theme::tool_color(&a.tool)))),
                Cell::from(Span::styled(a.name.clone(), Style::default().fg(name_color))),
                Cell::from(Span::styled(a.uptime.clone(), Style::default().fg(theme::COMMENT))),
                Cell::from(Span::styled(format!("{}%", a.cpu), Style::default().fg(cpu_color))),
                Cell::from(Span::styled(fmt_ram(a.ram_mb), Style::default().fg(theme::COMMENT))),
            ])
        })
        .collect();

    let widths = [
        Constraint::Length(1),
        Constraint::Length(7),
        Constraint::Min(8),
        Constraint::Length(5),
        Constraint::Length(5),
        Constraint::Length(6),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .column_spacing(1)
        .row_highlight_style(bold(theme::FG).bg(theme::CURRENT))
        .highlight_symbol(Span::styled("▍ ", Style::default().fg(theme::PINK)))
        .block(panel(&title));

    let mut state = TableState::default();
    state.select(Some(app.selected));
    f.render_stateful_widget(table, area, &mut state);
}

fn render_preview(f: &mut Frame, area: Rect, app: &App) {
    let title = app
        .selected_agent()
        .map(|a| format!("{} · {}", a.tool, a.name))
        .unwrap_or_else(|| "preview".to_string());

    let text = app.preview_text();
    let inner_h = area.height.saturating_sub(2);
    let total = text.lines.len() as u16;
    let scroll = total.saturating_sub(inner_h);

    let p = Paragraph::new(text)
        .block(panel(&title))
        .scroll((scroll, 0));
    f.render_widget(p, area);
}

fn render_subs(f: &mut Frame, area: Rect, s: &Subs) {
    let block = panel("Subscriptions");
    let inner_w = area.width.saturating_sub(2) as usize;
    let bar_w = inner_w.saturating_sub(24).clamp(4, 32);

    let mut lines = Vec::new();
    for (provider, color) in [("claude", theme::ORANGE), ("gpt", theme::PURPLE)] {
        let w: &Windows = if provider == "claude" { &s.claude } else { &s.gpt };
        lines.push(usage_line(provider, color, "5h", w.h5, &w.h5r, bar_w));
        lines.push(usage_line(provider, color, "wk", w.wk, &w.wkr, bar_w));
    }
    f.render_widget(Paragraph::new(lines).block(block), area);
}

fn usage_line<'a>(
    provider: &'a str,
    color: ratatui::style::Color,
    tag: &'a str,
    pct: u16,
    reset: &'a str,
    bar_w: usize,
) -> Line<'a> {
    let uc = theme::usage_color(pct);
    Line::from(vec![
        Span::styled(format!("{provider:<6} "), bold(color)),
        Span::styled(format!("{tag} "), Style::default().fg(theme::COMMENT)),
        Span::styled(bar(pct, bar_w), Style::default().fg(uc)),
        Span::styled(format!(" {pct:>3}%"), Style::default().fg(uc)),
        Span::styled(format!(" ·{reset}"), Style::default().fg(theme::COMMENT)),
    ])
}

fn render_footer(f: &mut Frame, area: Rect, app: &App) {
    if let Some(msg) = &app.status {
        let line = Line::from(Span::styled(
            format!(" {msg}"),
            Style::default().fg(theme::YELLOW),
        ));
        f.render_widget(Paragraph::new(line), area);
        return;
    }
    let hints = [
        ("j/k", "move"),
        ("g/G", "top/bottom"),
        ("⏎", "jump"),
        ("p", "preview"),
        ("r", "refresh"),
        ("q", "quit"),
    ];
    let mut spans = vec![Span::raw(" ")];
    for (i, (key, desc)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(theme::CURRENT)));
        }
        spans.push(Span::styled(*key, bold(theme::FG)));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(*desc, Style::default().fg(theme::COMMENT)));
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).alignment(Alignment::Left),
        area,
    );
}

fn bar(pct: u16, width: usize) -> String {
    let filled = ((pct as usize) * width / 100).min(width);
    let mut s = String::with_capacity(width * 3);
    for _ in 0..filled {
        s.push('▓');
    }
    for _ in 0..width.saturating_sub(filled) {
        s.push('░');
    }
    s
}

fn fmt_ram(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1}G", mb as f64 / 1024.0)
    } else {
        format!("{mb}M")
    }
}

#[cfg(test)]
mod tests {
    use super::{bar, fmt_ram};

    #[test]
    fn ram_units() {
        assert_eq!(fmt_ram(573), "573M");
        assert_eq!(fmt_ram(1024), "1.0G");
        assert_eq!(fmt_ram(1536), "1.5G");
    }

    #[test]
    fn bars_fill_proportionally() {
        assert_eq!(bar(50, 10), "▓▓▓▓▓░░░░░");
        assert_eq!(bar(0, 4), "░░░░");
        assert_eq!(bar(100, 4), "▓▓▓▓");
        assert_eq!(bar(200, 4), "▓▓▓▓"); // clamps to width
    }
}
