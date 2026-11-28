use crate::app::App;
use crate::screens::JoinField;
use crate::theme;
use crate::ui::text_field_scroll_and_cursor;
use crate::ui::welcome::centered_rect;
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();
    let card_area = centered_rect(76, 24, area);

    let block = Block::default()
        .title(" Join Room — Guest Connection ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(card_area);
    f.render_widget(block, card_area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // hint
            Constraint::Length(4), // Invite code
            Constraint::Length(3), // Name
            Constraint::Length(3), // Trim ms
            Constraint::Length(3), // TURN
            Constraint::Length(2), // Error
            Constraint::Length(3), // Submit
            Constraint::Min(1),    // Hints
        ])
        .split(inner);

    let hint =
        Paragraph::new("Paste the invite code from your host, then send the answer code back.")
            .alignment(Alignment::Center)
            .style(theme::dim());
    f.render_widget(hint, chunks[0]);

    // Invite code field
    let is_invite_active = app.join_setup.active_field == JoinField::InviteCode;
    let invite_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_invite_active {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_invite_active {
            " ◉ Host Invite Code (Ctrl+V to paste) "
        } else {
            " Host Invite Code "
        });
    f.render_widget(
        Paragraph::new(Span::styled(
            if app.join_setup.invite_code.is_empty() && !is_invite_active {
                "(paste host invite code here with Ctrl+V)"
            } else {
                app.join_setup.invite_code.value()
            },
            if app.join_setup.invite_code.is_empty() && !is_invite_active {
                theme::dim()
            } else {
                theme::text()
            },
        ))
        .wrap(Wrap { trim: true })
        .block(invite_block),
        chunks[1],
    );

    // Name field
    let is_name_active = app.join_setup.active_field == JoinField::Name;
    let name_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_name_active {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_name_active {
            " ◉ Your Display Name "
        } else {
            " Your Display Name "
        });
    let name_scroll = text_field_scroll_and_cursor(
        f,
        chunks[2],
        app.join_setup.name.cursor(),
        is_name_active && app.modal == crate::screens::Modal::None,
    );
    f.render_widget(
        Paragraph::new(Span::styled(app.join_setup.name.value(), theme::text()))
            .scroll((0, name_scroll))
            .block(name_block),
        chunks[2],
    );

    // Playout trim field
    let is_trim_active = app.join_setup.active_field == JoinField::Trim;
    let trim_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_trim_active {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_trim_active {
            " ◉ Playout Trim (ms offset, e.g. for Bluetooth delay) "
        } else {
            " Playout Trim (ms) "
        });
    text_field_scroll_and_cursor(
        f,
        chunks[3],
        app.join_setup.trim.cursor(),
        is_trim_active && app.modal == crate::screens::Modal::None,
    );
    f.render_widget(
        Paragraph::new(format!("{} ms", app.join_setup.trim.value())).block(trim_block),
        chunks[3],
    );

    // TURN field
    let is_turn_active = app.join_setup.active_field == JoinField::Turn;
    let turn_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_turn_active {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_turn_active {
            " ◉ TURN Relay (Optional: url,user,pass) "
        } else {
            " TURN Relay (Optional) "
        });
    let turn_scroll = text_field_scroll_and_cursor(
        f,
        chunks[4],
        app.join_setup.turn.cursor(),
        is_turn_active && app.modal == crate::screens::Modal::None,
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            if app.join_setup.turn.is_empty() && !is_turn_active {
                "(none - direct P2P)"
            } else {
                app.join_setup.turn.value()
            },
            if app.join_setup.turn.is_empty() && !is_turn_active {
                theme::dim()
            } else {
                theme::text()
            },
        ))
        .scroll((0, turn_scroll))
        .block(turn_block),
        chunks[4],
    );

    // Error
    if let Some(err) = &app.join_setup.error {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Error: ", theme::error()),
                Span::styled(err, theme::error()),
            ]))
            .alignment(Alignment::Center),
            chunks[5],
        );
    }

    // Submit button
    let is_submit_active = app.join_setup.active_field == JoinField::Submit;
    let submit_btn = Paragraph::new("▶  [ ENTER / F5: JOIN ROOM ]  ◀")
        .alignment(Alignment::Center)
        .style(if is_submit_active {
            theme::selected()
        } else {
            theme::primary()
        });
    f.render_widget(submit_btn, chunks[6]);

    // Hint
    let hint = Paragraph::new("Tab/↑↓: Nav  •  Ctrl+V: Paste  •  F5/Enter: Join  •  Esc: Back")
        .alignment(Alignment::Center)
        .style(theme::dim());
    f.render_widget(hint, chunks[7]);
}
