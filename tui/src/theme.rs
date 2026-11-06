use ratatui::style::{Color, Modifier, Style};

fn no_color() -> bool {
    std::env::var_os("NO_COLOR").is_some()
}

#[allow(dead_code)]
pub fn base() -> Style {
    Style::default().bg(Color::Reset)
}

pub fn text() -> Style {
    if no_color() {
        Style::default()
    } else {
        Style::default().fg(Color::White).bg(Color::Reset)
    }
}

pub fn dim() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray).bg(Color::Reset)
    }
}

pub fn bold() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

pub fn primary() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Cyan)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn secondary() -> Style {
    if no_color() {
        Style::default()
    } else {
        Style::default().fg(Color::Yellow).bg(Color::Reset)
    }
}

pub fn success() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Green)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn warning() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Yellow)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn error() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Red)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn header() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Cyan)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn border_normal() -> Style {
    if no_color() {
        Style::default()
    } else {
        Style::default().fg(Color::DarkGray).bg(Color::Reset)
    }
}

pub fn border_focus() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Cyan)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn selected() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn badge_host() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn badge_guest() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Magenta)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn badge_mock() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn chat_own() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Green).bg(Color::Reset)
    }
}

pub fn chat_peer() -> Style {
    if no_color() {
        Style::default()
    } else {
        Style::default().fg(Color::White).bg(Color::Reset)
    }
}

pub fn chat_peer_name() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Yellow)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn toast_info() -> Style {
    if no_color() {
        Style::default()
    } else {
        Style::default().fg(Color::Cyan).bg(Color::Reset)
    }
}

pub fn toast_warning() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Yellow).bg(Color::Reset)
    }
}

pub fn toast_error() -> Style {
    if no_color() {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Red)
            .bg(Color::Reset)
            .add_modifier(Modifier::BOLD)
    }
}

pub fn toast_success() -> Style {
    if no_color() {
        Style::default()
    } else {
        Style::default().fg(Color::Green).bg(Color::Reset)
    }
}
