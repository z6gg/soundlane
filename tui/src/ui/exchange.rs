use crate::app::App;
use crate::theme;
use crate::ui::welcome::centered_rect;
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use ratatui::Frame;

pub fn render_host_exchange(f: &mut Frame, app: &App) {
    let area = f.area();
    let card_area = centered_rect(80, 24, area);

    let block = Block::default()
        .title(" Host Invite & Guest Answer Exchange ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(card_area);
    f.render_widget(block, card_area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Hint
            Constraint::Length(7), // Invite code box
            Constraint::Length(2), // STUN / pure warning
            Constraint::Length(5), // Answer code input
            Constraint::Length(3), // Action hints
            Constraint::Min(1),    // Footer
        ])
        .split(inner);

    let step1_hint = Paragraph::new(Line::from(vec![
        Span::styled("STEP 1: ", theme::secondary()),
        Span::raw("Invite code auto-copied — send to your friend ("),
        Span::styled("'c'", theme::bold()),
        Span::raw(" to copy again)"),
    ]))
    .alignment(Alignment::Center);
    f.render_widget(step1_hint, chunks[0]);

    // Invite code block
    let invite_block = Block::default()
        .title(" 1. Invite Code (copy with 'c') ")
        .borders(Borders::ALL)
        .border_style(theme::border_focus());
    let invite_text = if app.invite_code.is_empty() {
        "Generating invite code...".to_string()
    } else {
        app.invite_code.clone()
    };
    let invite_p = Paragraph::new(invite_text)
        .style(theme::primary())
        .wrap(Wrap { trim: false })
        .block(invite_block);
    f.render_widget(invite_p, chunks[1]);

    // Connection / network status
    if app.awaiting_answer_result {
        let connecting = Paragraph::new("⏳ Answer submitted — connecting directly to peer...")
            .alignment(Alignment::Center)
            .style(theme::secondary());
        f.render_widget(connecting, chunks[2]);
    } else if !app.stun {
        let warning = Paragraph::new("⚠ Pure P2P mode (--no-stun): works on LAN/VPN/IPv6 only.")
            .alignment(Alignment::Center)
            .style(theme::warning());
        f.render_widget(warning, chunks[2]);
    } else {
        let ok = Paragraph::new("✓ Ready for LAN or internet connections.")
            .alignment(Alignment::Center)
            .style(theme::dim());
        f.render_widget(ok, chunks[2]);
    }

    // Step 2: Answer code input
    let answer_block = Block::default()
        .title(" 2. Paste Friend's Answer Code (Ctrl+V) and press Enter ")
        .borders(Borders::ALL)
        .border_style(theme::border_focus());
    let answer_text = if app.answer_code_input.is_empty() {
        Span::styled(
            "(waiting for answer code from friend — paste with Ctrl+V and press Enter)",
            theme::dim(),
        )
    } else {
        Span::styled(app.answer_code_input.value(), theme::text())
    };
    let answer_p = Paragraph::new(answer_text)
        .wrap(Wrap { trim: true })
        .block(answer_block);
    f.render_widget(answer_p, chunks[3]);

    // Buttons / actions
    let actions = Paragraph::new(vec![Line::from(vec![
        Span::styled(" [c] ", theme::selected()),
        Span::raw(" Copy Invite   "),
        Span::styled(" [Ctrl+V] ", theme::selected()),
        Span::raw(" Paste   "),
        Span::styled(" [Enter] ", theme::primary()),
        Span::raw(" Submit   "),
        Span::styled(" [Esc] ", theme::dim()),
        Span::raw(" Cancel"),
    ])])
    .alignment(Alignment::Center);
    f.render_widget(actions, chunks[4]);

    if let Some(diag) = &app.connect_diagnosis {
        let diag_p = Paragraph::new(diag.as_str())
            .alignment(Alignment::Center)
            .style(theme::error())
            .wrap(Wrap { trim: true });
        f.render_widget(diag_p, chunks[5]);
    } else {
        let footer = Paragraph::new(
            "Once your friend's answer is submitted, the session connects automatically.",
        )
        .alignment(Alignment::Center)
        .style(theme::dim());
        f.render_widget(footer, chunks[5]);
    }
}

pub fn render_guest_exchange(f: &mut Frame, app: &App) {
    let area = f.area();
    let card_area = centered_rect(80, 22, area);

    let block = Block::default()
        .title(" Guest Answer Exchange ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(card_area);
    f.render_widget(block, card_area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Hint
            Constraint::Length(7), // Answer code box
            Constraint::Length(3), // Waiting status
            Constraint::Length(3), // Actions
            Constraint::Min(1),    // Diagnosis if any
        ])
        .split(inner);

    let hint = Paragraph::new(Line::from(vec![
        Span::styled("ANSWER READY: ", theme::secondary()),
        Span::raw("Auto-copied to clipboard — send it back to the room host."),
    ]))
    .alignment(Alignment::Center);
    f.render_widget(hint, chunks[0]);

    // Answer code block
    let answer_block = Block::default()
        .title(" Answer Code (press 'c' to copy) ")
        .borders(Borders::ALL)
        .border_style(theme::border_focus());
    let answer_text = if app.guest_answer_code.is_empty() {
        "Preparing WebRTC connection...".to_string()
    } else {
        app.guest_answer_code.clone()
    };
    let answer_p = Paragraph::new(answer_text)
        .style(theme::primary())
        .wrap(Wrap { trim: false })
        .block(answer_block);
    f.render_widget(answer_p, chunks[1]);

    // Waiting status
    let waiting = Paragraph::new(vec![
        Line::from(Span::styled(
            "⏳ Waiting for host to paste your answer code...",
            theme::secondary(),
        )),
        Line::from("Keep this window open. Playout starts automatically once connected."),
    ])
    .alignment(Alignment::Center);
    f.render_widget(waiting, chunks[2]);

    // Actions
    let actions = Paragraph::new(Line::from(vec![
        Span::styled(" [c] ", theme::selected()),
        Span::raw(" Copy Answer Code      "),
        Span::styled(" [Esc] ", theme::dim()),
        Span::raw(" Quit"),
    ]))
    .alignment(Alignment::Center);
    f.render_widget(actions, chunks[3]);

    // Diagnosis if connection failed
    if let Some(diag) = &app.connect_diagnosis {
        let diag_block = Block::default()
            .title(" Connection Diagnosis ")
            .borders(Borders::ALL)
            .border_style(theme::border_normal());
        let diag_p = Paragraph::new(diag.as_str())
            .style(theme::error())
            .wrap(Wrap { trim: true })
            .block(diag_block);
        f.render_widget(diag_p, chunks[4]);
    }
}
