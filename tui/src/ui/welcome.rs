use crate::app::App;
use crate::theme;
use crate::ui::text_field_scroll_and_cursor;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(area);

    // Title / Logo
    let title = Paragraph::new(Line::from(vec![
        Span::styled("SOUNDLANE", theme::primary()),
        Span::raw("  —  "),
        Span::styled("Serverless P2P Shared Listening", theme::dim()),
        Span::raw("  "),
        Span::styled(format!("v{}", soundlane_core::VERSION), theme::secondary()),
        if app.is_mock {
            Span::styled(" [MOCK]", theme::badge_mock())
        } else {
            Span::raw("")
        },
    ]))
    .alignment(Alignment::Center);
    f.render_widget(title, chunks[0]);

    // Main Card
    let card_area = centered_rect(64, 16, chunks[1]);
    let block = Block::default()
        .title(" Welcome ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(card_area);
    f.render_widget(block, card_area);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Length(5),
            Constraint::Min(1),
        ])
        .split(inner);

    // Intro text
    let intro = Paragraph::new("Share any application's audio with friends in real-time sync.")
        .alignment(Alignment::Center)
        .style(theme::dim());
    f.render_widget(intro, rows[0]);

    // Name field
    let name_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(if app.welcome_editing_name {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if app.welcome_editing_name {
            " ◉ Display Name (Enter/Esc to finish) "
        } else {
            " Display Name (press 'e' to edit) "
        });
    let scroll_x = text_field_scroll_and_cursor(
        f,
        rows[1],
        app.name.cursor(),
        app.welcome_editing_name && app.modal == crate::screens::Modal::None,
    );
    let name_p = Paragraph::new(Span::styled(app.name.value(), theme::text()))
        .scroll((0, scroll_x))
        .block(name_block);
    f.render_widget(name_p, rows[1]);

    // STUN toggle line
    let stun_text = Line::from(vec![
        Span::raw("STUN Server: "),
        if app.stun {
            Span::styled("Enabled", theme::success())
        } else {
            Span::styled("Disabled (Pure LAN/IPv6)", theme::warning())
        },
        Span::styled("  [Press 's' to toggle]", theme::dim()),
    ]);
    f.render_widget(
        Paragraph::new(stun_text).alignment(Alignment::Center),
        rows[2],
    );

    // Action buttons
    let actions = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(" [H] ", theme::selected()),
            Span::raw("  Host a room (broadcast application audio)"),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [J] ", theme::selected()),
            Span::raw("  Join a room (paste host's invite code)"),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [Q] ", theme::dim()),
            Span::raw("  Quit"),
        ]),
    ])
    .alignment(Alignment::Left);
    f.render_widget(actions, rows[3]);

    // Bottom hint
    let footer = Paragraph::new(Line::from(vec![
        Span::styled("e", theme::bold()),
        Span::raw(" Name  •  "),
        Span::styled("H", theme::bold()),
        Span::raw(" Host  •  "),
        Span::styled("J", theme::bold()),
        Span::raw(" Join  •  "),
        Span::styled("s", theme::bold()),
        Span::raw(" STUN  •  "),
        Span::styled("?", theme::bold()),
        Span::raw(" Help  •  "),
        Span::styled("Q", theme::bold()),
        Span::raw(" Quit"),
    ]))
    .alignment(Alignment::Center)
    .style(theme::dim());
    f.render_widget(footer, chunks[2]);
}

pub fn centered_rect(width: u16, height: u16, r: Rect) -> Rect {
    let padding_x = r.width.saturating_sub(width) / 2;
    let padding_y = r.height.saturating_sub(height) / 2;
    Rect {
        x: r.x + padding_x,
        y: r.y + padding_y,
        width: width.min(r.width),
        height: height.min(r.height),
    }
}
