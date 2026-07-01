//! Dracula palette — matches the user's tmux status bar and eww-pill agent modal.

use ratatui::style::Color;

pub const CURRENT: Color = Color::Rgb(0x44, 0x47, 0x5a);
pub const FG: Color = Color::Rgb(0xf8, 0xf8, 0xf2);
pub const COMMENT: Color = Color::Rgb(0x62, 0x72, 0xa4);
pub const CYAN: Color = Color::Rgb(0x8b, 0xe9, 0xfd);
pub const GREEN: Color = Color::Rgb(0x50, 0xfa, 0x7b);
pub const ORANGE: Color = Color::Rgb(0xff, 0xb8, 0x6c);
pub const PINK: Color = Color::Rgb(0xff, 0x79, 0xc6);
pub const PURPLE: Color = Color::Rgb(0xbd, 0x93, 0xf9);
pub const RED: Color = Color::Rgb(0xff, 0x55, 0x55);
pub const YELLOW: Color = Color::Rgb(0xf1, 0xfa, 0x8c);

/// Accent colour for an agent's tool label (mirrors eww's `.agent-*` classes).
pub fn tool_color(tool: &str) -> Color {
    match tool {
        "claude" => ORANGE,
        "omp" | "pi" => CYAN,
        _ => PURPLE,
    }
}

/// Colour for a usage percentage: calm below 70, warn 70-85, hot above.
pub fn usage_color(pct: u16) -> Color {
    match pct {
        0..=69 => GREEN,
        70..=85 => YELLOW,
        _ => RED,
    }
}
