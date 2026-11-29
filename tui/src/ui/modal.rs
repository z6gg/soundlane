use crate::app::App;
use crate::screens::Modal;
use crate::theme;
use crate::ui::text_field_scroll_and_cursor;
use crate::ui::welcome::centered_rect;
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;
use soundlane_core::Role;

pub fn render(f: &mut Frame, app: &mut App) {
    match &app.modal {
        Modal::Help => render_help(f, app),
        Modal::ConfirmQuit => render_confirm_quit(f),
        Modal::ConfirmKick { peer_id, peer_name } => render_confirm_kick(f, *peer_id, peer_name),
        Modal::ConfirmHandoff { peer_id, peer_name } => {
            render_confirm_handoff(f, *peer_id, peer_name)
        }
        Modal::HandoffRequested { from } => render_handoff_requested(f, from),
        Modal::SelectSource {
            for_handoff,
            for_guest_stream,
        } => render_select_source(f, app, *for_handoff, *for_guest_stream),
        Modal::ViewLogs => render_view_logs(f, app),
        Modal::None => {}
    }
}

fn render_help(f: &mut Frame, app: &App) {
    let area = centered_rect(68, 28, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .title(" SoundLane — Keyboard Shortcuts ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let mut lines = vec![
        Line::from(Span::styled("--- Global Controls ---", theme::header())),
        Line::from("  Tab / BackTab   : Cycle focus between Chat, Peers, and Health"),
        Line::from("  Space           : Toggle Play / Pause on host"),
        Line::from("  p / n (< / >)   : Previous / Next track on host"),
        Line::from("  + / -           : Adjust volume up / down by 5%"),
        Line::from("  l               : View core logs & diagnostics"),
        Line::from("  Mouse           : Click panel/peer, wheel to scroll chat/logs"),
        Line::from("  q / Ctrl+C      : Leave session (prompts confirmation)"),
        Line::from(""),
    ];

    if app.role == Role::Host {
        lines.push(Line::from(Span::styled(
            "--- Host Controls ---",
            theme::badge_host(),
        )));
        lines.push(Line::from(
            "  i               : Create new guest invite code",
        ));
        lines.push(Line::from("  r               : Refresh peers list"));
        lines.push(Line::from("  Up / Down       : Select peer in Peers panel"));
        lines.push(Line::from(
            "  a / d           : Allow / Deny selected peer to stream audio",
        ));
        lines.push(Line::from(
            "  A / D           : Allow / Deny selected peer to control media",
        ));
        lines.push(Line::from(
            "  k               : Kick selected peer from room",
        ));
        lines.push(Line::from(
            "  h               : Hand off party host role to selected peer",
        ));
    } else {
        lines.push(Line::from(Span::styled(
            "--- Guest Controls ---",
            theme::badge_guest(),
        )));
        lines.push(Line::from(
            "  s               : Start streaming an app (requires permission)",
        ));
        lines.push(Line::from("  S               : Stop streaming"));
        lines.push(Line::from(
            "  [ / ]           : Adjust playout trim by - / + 10ms",
        ));
        lines.push(Line::from(
            "  r               : Refresh sync and latency status",
        ));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "--- Chat Panel ---",
        theme::primary(),
    )));
    lines.push(Line::from("  Enter           : Send message"));
    lines.push(Line::from("  PgUp / PgDn     : Scroll message history"));
    lines.push(Line::from("  Esc             : Unfocus chat input"));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Press [Esc] or [?] to close help",
        theme::dim(),
    )));

    let p = Paragraph::new(lines).wrap(Wrap { trim: false });
    f.render_widget(p, inner);
}

fn render_confirm_quit(f: &mut Frame) {
    let area = centered_rect(50, 10, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .title(" Confirm Exit ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let text = vec![
        Line::from(""),
        Line::from("Are you sure you want to leave the session?"),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [Y] ", theme::selected()),
            Span::raw(" Yes, Leave    "),
            Span::styled(" [N / Esc] ", theme::dim()),
            Span::raw(" Cancel"),
        ]),
    ];

    let p = Paragraph::new(text).alignment(Alignment::Center);
    f.render_widget(p, inner);
}

fn render_confirm_kick(f: &mut Frame, peer_id: u32, peer_name: &str) {
    let area = centered_rect(52, 10, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .title(" Kick Peer ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let text = vec![
        Line::from(""),
        Line::from(format!(
            "Kick {peer_name} (Peer {peer_id}) from the session?"
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [Y] ", theme::selected()),
            Span::raw(" Yes, Kick    "),
            Span::styled(" [N / Esc] ", theme::dim()),
            Span::raw(" Cancel"),
        ]),
    ];

    let p = Paragraph::new(text).alignment(Alignment::Center);
    f.render_widget(p, inner);
}

fn render_confirm_handoff(f: &mut Frame, peer_id: u32, peer_name: &str) {
    let area = centered_rect(58, 12, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .title(" Party Host Handoff ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let text = vec![
        Line::from(""),
        Line::from(format!(
            "Hand off party host to {peer_name} (Peer {peer_id})?"
        )),
        Line::from("They will be asked to accept and pick an audio stream."),
        Line::from("You will seamlessly become a listening guest."),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [Y] ", theme::selected()),
            Span::raw(" Yes, Hand Off    "),
            Span::styled(" [N / Esc] ", theme::dim()),
            Span::raw(" Cancel"),
        ]),
    ];

    let p = Paragraph::new(text).alignment(Alignment::Center);
    f.render_widget(p, inner);
}

fn render_handoff_requested(f: &mut Frame, from: &str) {
    let area = centered_rect(58, 12, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .title(" Party Host Handoff Requested! ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_style(theme::primary());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let text = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled(from, theme::primary()),
            Span::raw(" wants YOU to become the party host!"),
        ]),
        Line::from("Accepting will allow you to broadcast your own app."),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [Y / Enter] ", theme::selected()),
            Span::raw(" Accept Handoff    "),
            Span::styled(" [N / Esc] ", theme::dim()),
            Span::raw(" Decline"),
        ]),
    ];

    let p = Paragraph::new(text).alignment(Alignment::Center);
    f.render_widget(p, inner);
}

fn render_select_source(f: &mut Frame, app: &App, for_handoff: bool, _for_guest_stream: bool) {
    let area = centered_rect(64, 18, f.area());
    f.render_widget(Clear, area);

    let title = if for_handoff {
        " Accept Handoff — Select Broadcast Source "
    } else {
        " Stream Audio — Select Application "
    };

    let block = Block::default()
        .title(title)
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Hint
            Constraint::Min(6),    // Detected apps list
            Constraint::Length(3), // Manual input
            Constraint::Length(2), // Buttons
        ])
        .split(inner);

    let hint = Paragraph::new("Choose a running audio app, or type process name/PID below:")
        .style(theme::dim());
    f.render_widget(hint, chunks[0]);

    // List of detected apps
    let mut items = Vec::new();
    if app.running_apps.is_empty() {
        items.push(ListItem::new(Span::styled(
            "No running apps detected (type below)",
            theme::dim(),
        )));
    } else {
        for (i, a) in app.running_apps.iter().enumerate() {
            let is_sel = i == app.source_modal_selected_idx;
            let cursor = if is_sel { "▶ " } else { "  " };
            items.push(ListItem::new(Span::styled(
                format!("{cursor}{a}"),
                if is_sel {
                    theme::selected()
                } else {
                    theme::text()
                },
            )));
        }
    }
    f.render_widget(List::new(items), chunks[1]);

    // Manual input
    let manual_block = Block::default()
        .title(" Or Specific Process / PID ")
        .borders(Borders::ALL)
        .border_style(theme::border_normal());
    let manual_scroll =
        text_field_scroll_and_cursor(f, chunks[2], app.source_modal_text.cursor(), true);
    let manual_p = Paragraph::new(Span::styled(app.source_modal_text.value(), theme::text()))
        .scroll((0, manual_scroll))
        .block(manual_block);
    f.render_widget(manual_p, chunks[2]);

    // Buttons
    let btns = Paragraph::new("Enter: Confirm Stream  •  Esc: Cancel")
        .alignment(Alignment::Center)
        .style(theme::dim());
    f.render_widget(btns, chunks[3]);
}

fn render_view_logs(f: &mut Frame, app: &mut App) {
    let area = centered_rect(76, 22, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .title(" Core Diagnostic Logs (Esc to close, Up/Down to scroll) ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let max_lines = inner.height as usize;
    let total = app.logs.len();
    let max_scroll = total.saturating_sub(max_lines);
    app.layout.log_max_scroll = max_scroll;
    let scroll = app.log_scroll.min(max_scroll);

    let end = total.saturating_sub(scroll).min(total);
    let start = end.saturating_sub(max_lines);

    let mut lines = Vec::new();
    if app.logs.is_empty() {
        lines.push(Line::from(Span::styled(
            "No log messages recorded yet.",
            theme::dim(),
        )));
    } else {
        for log in &app.logs[start..end] {
            lines.push(Line::from(Span::styled(log, theme::text())));
        }
    }

    let p = Paragraph::new(lines).wrap(Wrap { trim: false });
    f.render_widget(p, inner);
}
