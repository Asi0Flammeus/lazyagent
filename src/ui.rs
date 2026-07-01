//! Rendering. Layout:
//!
//! ```text
//! ╭ lazyagent · 5 agents ─────────────────────────────────────────────╮
//! │ ● 2 running · 3 idle · ▲ 1 waiting · CPU 37% · RAM 2.8G            │
//! ├ Agents (5) ───────────────────────┬ omp · fix-cloud ──────────────┤
//! │ ▍▲ omp  bec-pr-review  1h  0%  2m  │  … live capture-pane …        │
//! │  ● omp  reduce-cost    1h  9%      │                               │
//! │  ○ omp  change-image   1h  0% 12m  ├ Subscriptions ────────────────┤
//! │                                    │ claude 5h ▓▓░ 42% ·3h28       │
//! ├────────────────────────────────────┴───────────────────────────────┤
//! │ j/k move · ⏎ jump · / find · s sort · f filter · z zoom · q quit   │
//! ╰─────────────────────────────────────────────────────────────────────╯
//! ```

use crate::agent::{human_dur, Agent};
use crate::app::{App, Mode};
use crate::subs::{Subs, Windows};
use crate::theme;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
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

fn fg(color: Color) -> Style {
    Style::default().fg(color)
}

fn bold(color: Color) -> Style {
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
    let sep = Span::styled(" · ", fg(theme::COMMENT));
    let mut spans = vec![
        Span::styled("● ", fg(dot_color)),
        Span::styled(format!("{} running", fleet.running), bold(theme::GREEN)),
        sep.clone(),
        Span::styled(format!("{} idle", fleet.idle()), fg(theme::COMMENT)),
    ];
    let waiting = app.attention_count();
    if waiting > 0 {
        spans.push(sep.clone());
        spans.push(Span::styled(
            format!("▲ {waiting} waiting"),
            bold(theme::YELLOW),
        ));
    }
    spans.push(sep.clone());
    spans.push(Span::styled("CPU ", fg(theme::COMMENT)));
    spans.push(Span::styled(
        format!("{}%", fleet.cpu_pct),
        bold(theme::ORANGE),
    ));
    spans.push(sep.clone());
    spans.push(Span::styled("RAM ", fg(theme::COMMENT)));
    spans.push(Span::styled(
        format!("{:.1}G", fleet.ram_gb),
        bold(theme::CYAN),
    ));
    let down = app.remote_down();
    if !down.is_empty() {
        spans.push(sep);
        spans.push(Span::styled(
            format!("✗ {}", down.join(" ")),
            bold(theme::RED),
        ));
    }

    let title = format!("lazyagent · {} agents", fleet.count());
    f.render_widget(Paragraph::new(Line::from(spans)).block(panel(&title)), area);
}

fn render_body(f: &mut Frame, area: Rect, app: &App) {
    if app.zoom {
        render_preview(f, area, app);
        return;
    }

    let subs = app.subs.lock().clone();
    let show_right = app.preview_on || subs.is_some();
    if !show_right {
        render_list(f, area, app);
        return;
    }

    let cols =
        Layout::horizontal([Constraint::Percentage(37), Constraint::Percentage(63)]).split(area);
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
    let (shown, total) = (app.view_len(), app.fleet.count());
    let title = if shown == total {
        format!("Agents ({total})")
    } else {
        format!("Agents ({shown}/{total})")
    };

    let agents = app.visible();
    if agents.is_empty() {
        let msg = if total == 0 {
            "\n  No agent session running"
        } else {
            "\n  No agents match"
        };
        let p = Paragraph::new(msg)
            .style(fg(theme::COMMENT))
            .block(panel(&title));
        f.render_widget(p, area);
        return;
    }

    // The HOST column only exists once a remote agent is visible, so purely
    // local fleets keep the original compact table.
    let host_w = agents
        .iter()
        .filter_map(|(a, _)| a.host.as_ref().map(|h| h.len()))
        .max();

    let mut titles = vec!["", "TOOL", "AGENT", "UP", "CPU", "IDLE", "RAM"];
    let mut widths = vec![
        Constraint::Length(1),
        Constraint::Length(6),
        Constraint::Min(6),
        Constraint::Length(5),
        Constraint::Length(4),
        Constraint::Length(5),
        Constraint::Length(5),
    ];
    if let Some(w) = host_w {
        titles.insert(2, "HOST");
        widths.insert(2, Constraint::Length(w.clamp(4, 12) as u16));
    }
    let header = Row::new(titles).style(bold(theme::COMMENT));

    let rows: Vec<Row> = agents
        .iter()
        .map(|(a, attention)| {
            let (glyph, glyph_color) = if *attention {
                ("▲", theme::YELLOW)
            } else if a.running {
                ("●", theme::GREEN)
            } else {
                ("○", theme::COMMENT)
            };
            let name_color = if *attention {
                theme::YELLOW
            } else if a.running {
                theme::FG
            } else {
                theme::COMMENT
            };
            let cpu_color = if a.cpu > 80 {
                theme::RED
            } else {
                theme::COMMENT
            };
            let idle_color = if *attention {
                theme::YELLOW
            } else {
                theme::COMMENT
            };
            let mut cells = vec![
                Cell::from(Span::styled(glyph, bold(glyph_color))),
                Cell::from(Span::styled(
                    a.tool.clone(),
                    bold(theme::tool_color(&a.tool)),
                )),
                Cell::from(Span::styled(a.name.clone(), fg(name_color))),
                Cell::from(Span::styled(a.uptime.clone(), fg(theme::COMMENT))),
                Cell::from(Span::styled(format!("{}%", a.cpu), fg(cpu_color))),
                Cell::from(Span::styled(fmt_idle(a), fg(idle_color))),
                Cell::from(Span::styled(fmt_ram(a.ram_mb), fg(theme::COMMENT))),
            ];
            if host_w.is_some() {
                let host = a.host.clone().unwrap_or_default();
                cells.insert(2, Cell::from(Span::styled(host, fg(theme::PURPLE))));
            }
            Row::new(cells)
        })
        .collect();

    let table = Table::new(rows, widths)
        .header(header)
        .column_spacing(1)
        .row_highlight_style(bold(theme::FG).bg(theme::CURRENT))
        .highlight_symbol(Span::styled("▍ ", fg(theme::PINK)))
        .block(panel(&title));

    let mut state = TableState::default();
    state.select(Some(app.selected));
    f.render_stateful_widget(table, area, &mut state);
}

fn render_preview(f: &mut Frame, area: Rect, app: &App) {
    let base = app
        .selected_agent()
        .map(|a| match &a.host {
            Some(h) => format!("{} · {} @ {}", a.tool, a.name, h),
            None => format!("{} · {}", a.tool, a.name),
        })
        .unwrap_or_else(|| "preview".to_string());
    let title = if app.preview_scroll > 0 {
        format!("{base}  ↑{}", app.preview_scroll)
    } else if app.zoom {
        format!("{base}  (zoom)")
    } else {
        base
    };

    let text = app.preview_text();
    let inner_h = area.height.saturating_sub(2);
    let total = text.lines.len() as u16;
    let bottom = total.saturating_sub(inner_h);
    let scroll = bottom.saturating_sub(app.preview_scroll);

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
        let w: &Windows = if provider == "claude" {
            &s.claude
        } else {
            &s.gpt
        };
        lines.push(usage_line(provider, color, "5h", w.h5, &w.h5r, bar_w));
        lines.push(usage_line(provider, color, "wk", w.wk, &w.wkr, bar_w));
    }
    f.render_widget(Paragraph::new(lines).block(block), area);
}

fn usage_line<'a>(
    provider: &'a str,
    color: Color,
    tag: &'a str,
    pct: u16,
    reset: &'a str,
    bar_w: usize,
) -> Line<'a> {
    let uc = theme::usage_color(pct);
    Line::from(vec![
        Span::styled(format!("{provider:<6} "), bold(color)),
        Span::styled(format!("{tag} "), fg(theme::COMMENT)),
        Span::styled(bar(pct, bar_w), fg(uc)),
        Span::styled(format!(" {pct:>3}%"), fg(uc)),
        Span::styled(format!(" ·{reset}"), fg(theme::COMMENT)),
    ])
}

fn render_footer(f: &mut Frame, area: Rect, app: &App) {
    if app.mode == Mode::Search {
        let spans = vec![
            Span::styled(" find ", bold(theme::PINK)),
            Span::styled(app.query.clone(), fg(theme::FG)),
            Span::styled("▏", fg(theme::PINK)),
            Span::styled(format!("   {} matches", app.view_len()), fg(theme::COMMENT)),
            Span::styled("   ⏎ jump · esc cancel", fg(theme::COMMENT)),
        ];
        f.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }

    if let Some(msg) = &app.status {
        let line = Line::from(Span::styled(format!(" {msg}"), fg(theme::YELLOW)));
        f.render_widget(Paragraph::new(line), area);
        return;
    }

    let hints = [
        ("j/k", "move"),
        ("⏎", "jump"),
        ("/", "find"),
        ("s", "sort"),
        ("f", "filter"),
        ("z", "zoom"),
        ("p", "preview"),
        ("q", "quit"),
    ];
    let mut spans = vec![Span::raw(" ")];
    for (i, (key, desc)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", fg(theme::CURRENT)));
        }
        spans.push(Span::styled(*key, bold(theme::FG)));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(*desc, fg(theme::COMMENT)));
    }
    spans.push(Span::styled(
        format!(
            "    sort:{} · filter:{}",
            app.sort.label(),
            app.filter.label()
        ),
        fg(theme::COMMENT),
    ));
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

/// Idle-for label: blank while active, seconds under a minute, else a compact
/// duration.
fn fmt_idle(a: &Agent) -> String {
    if a.running {
        String::new()
    } else if a.since_output < 60 {
        format!("{}s", a.since_output)
    } else {
        human_dur(a.since_output)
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
