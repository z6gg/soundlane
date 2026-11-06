use crate::theme;
use crate::ui::welcome::centered_rect;
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

pub fn render(f: &mut Frame, reason: &str) {
    let area = centered_rect(60, 14, f.area());

    let block = Block::default()
        .title(" SoundLane Session Ended ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Min(1),
        ])
        .split(inner);

    let display_reason = if reason == "bye" {
        "Session closed cleanly.".to_string()
    } else {
        format!("Session ended: {reason}")
    };

    let msg = Paragraph::new(Line::from(vec![
        Span::styled("● ", theme::primary()),
        Span::styled(display_reason, theme::text()),
    ]))
    .alignment(Alignment::Center);
    f.render_widget(msg, chunks[1]);

    let prompt = Paragraph::new("Press [Enter] or [Q] to exit.")
        .alignment(Alignment::Center)
        .style(theme::dim());
    f.render_widget(prompt, chunks[2]);
}
