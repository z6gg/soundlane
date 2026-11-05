#![allow(dead_code)]
use ratatui::style::{Color, Modifier, Style};

pub fn base() -> Style {
    Style::default()
}
pub fn accent() -> Style {
    Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD)
}
pub fn title() -> Style {
    Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD)
}
pub fn error() -> Style {
    Style::default().fg(Color::Red)
}
pub fn muted() -> Style {
    Style::default().fg(Color::DarkGray)
}
