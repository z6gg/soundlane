use crate::app::App;
use crate::screens::DashboardFocus;
use crate::theme;
use crate::ui::text_field_scroll_and_cursor;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;
use soundlane_core::Role;

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();

    // Check if terminal is too small
    if area.width < 50 || area.height < 14 {
        let msg = Paragraph::new(format!(
            "Terminal too small ({}x{}). Please resize to at least 60x16.",
            area.width, area.height
        ))
        .alignment(Alignment::Center)
        .style(theme::warning());
        f.render_widget(msg, area);
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Top Header Bar
            Constraint::Min(8),    // Main Columns Area
            Constraint::Length(1), // Toast Line
            Constraint::Length(1), // Key Hint Bar
        ])
        .split(area);

    // 1. Header Bar
    render_header(f, app, chunks[0]);

    // 2. Main Columns Area
    if area.width >= 85 {
        // Full 3 columns
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(26), // Peers
                Constraint::Min(36),    // Chat
                Constraint::Length(28), // Health / Controls
            ])
            .split(chunks[1]);

        render_peers(f, app, cols[0]);
        render_chat(f, app, cols[1]);
        render_health_and_controls(f, app, cols[2]);
    } else if area.width >= 60 {
        // 2 columns: Peers + Chat
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(24), Constraint::Min(36)])
            .split(chunks[1]);

        render_peers(f, app, cols[0]);
        render_chat(f, app, cols[1]);
    } else {
        // Small: Chat only
        render_chat(f, app, chunks[1]);
    }

    // 3. Toast Line
    render_toasts(f, app, chunks[2]);

    // 4. Bottom Key Hint Bar
    render_key_hints(f, app, chunks[3]);
}

fn render_header(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme::border_normal());
    let inner = block.inner(area);
    f.render_widget(block, area);

    let role_span = if app.role == Role::Host {
        Span::styled(" [HOST] ", theme::badge_host())
    } else {
        Span::styled(" [GUEST] ", theme::badge_guest())
    };

    let mock_span = if app.is_mock {
        Span::styled(" [MOCK] ", theme::badge_mock())
    } else {
        Span::raw("")
    };

    let stream_info = if app.role == Role::Host {
        format!(
            "Broadcasting: {}",
            if app.hosting_app.is_empty() {
                "none"
            } else {
                &app.hosting_app
            }
        )
    } else {
        format!(
            "Listening: {}",
            if app.hosting_app.is_empty() {
                "none"
            } else {
                &app.hosting_app
            }
        )
    };

    let delay_text = if app.hosting_delay_ms > 0 {
        format!("Delay: {}ms", app.hosting_delay_ms)
    } else if let Some(lat) = &app.latency {
        format!("Delay: {}ms", lat.delay_ms)
    } else {
        "Delay: 400ms".to_string()
    };

    let vol_text = format!("Vol: {}%", app.volume);
    let trim_text = format!("Trim: {}ms", app.trim_ms);

    let header_line = Line::from(vec![
        role_span,
        mock_span,
        Span::raw("  "),
        Span::styled(stream_info, theme::primary()),
        Span::raw("  •  "),
        Span::styled(delay_text, theme::text()),
        Span::raw("  •  "),
        Span::styled(vol_text, theme::secondary()),
        if app.role == Role::Guest {
            Span::raw("  •  ")
        } else {
            Span::raw("")
        },
        if app.role == Role::Guest {
            Span::styled(trim_text, theme::text())
        } else {
            Span::raw("")
        },
    ]);

    f.render_widget(
        Paragraph::new(header_line).alignment(Alignment::Left),
        inner,
    );
}

fn render_peers(f: &mut Frame, app: &App, area: Rect) {
    let is_focused = app.dashboard_focus == DashboardFocus::Peers;
    let block = Block::default()
        .title(if is_focused {
            " ◉ Peers [Tab] "
        } else {
            " Peers "
        })
        .borders(Borders::ALL)
        .border_type(if is_focused {
            BorderType::Rounded
        } else {
            BorderType::Plain
        })
        .border_style(if is_focused {
            theme::border_focus()
        } else {
            theme::border_normal()
        });

    let inner = block.inner(area);
    f.render_widget(block, area);

    let mut items = Vec::new();

    if app.role == Role::Host {
        if app.peers.is_empty() {
            items.push(ListItem::new(Span::styled(
                "No guests joined yet.",
                theme::dim(),
            )));
            items.push(ListItem::new(Span::styled(
                "Press 'i' to invite",
                theme::primary(),
            )));
        } else {
            for (idx, peer) in app.peers.iter().enumerate() {
                let is_selected = is_focused && idx == app.selected_peer_idx;
                let cursor = if is_selected { "▶ " } else { "  " };

                let mut tags = String::new();
                if peer.can_stream {
                    tags.push_str(" [stream]");
                }
                if peer.can_media {
                    tags.push_str(" [media]");
                }

                let line = Line::from(vec![
                    Span::styled(
                        cursor,
                        if is_selected {
                            theme::primary()
                        } else {
                            theme::dim()
                        },
                    ),
                    Span::styled(
                        format!("{}: {}", peer.id, peer.name),
                        if is_selected {
                            theme::selected()
                        } else {
                            theme::text()
                        },
                    ),
                    Span::styled(tags, theme::secondary()),
                ]);
                items.push(ListItem::new(line));
            }
        }
    } else {
        // Guest perspective
        items.push(ListItem::new(Line::from(vec![
            Span::styled("★ Host: ", theme::secondary()),
            Span::styled(
                if app.hosting_app.is_empty() {
                    "Room Host"
                } else {
                    &app.hosting_app
                },
                theme::text(),
            ),
        ])));
        items.push(ListItem::new(Line::from(vec![
            Span::styled("● You: ", theme::primary()),
            Span::styled(app.join_setup.name.value(), theme::text()),
        ])));

        items.push(ListItem::new(""));
        let stream_perm = if app.can_stream { "Allowed" } else { "Denied" };
        let media_perm = if app.can_media { "Allowed" } else { "Denied" };
        items.push(ListItem::new(format!("Stream Perm: {stream_perm}")));
        items.push(ListItem::new(format!("Media Perm:  {media_perm}")));
    }

    f.render_widget(List::new(items), inner);
}

fn render_chat(f: &mut Frame, app: &App, area: Rect) {
    let is_focused = app.dashboard_focus == DashboardFocus::Chat;
    let block = Block::default()
        .title(if is_focused {
            " ◉ Chat Log & Input "
        } else {
            " Chat Log [Tab to focus] "
        })
        .borders(Borders::ALL)
        .border_type(if is_focused {
            BorderType::Rounded
        } else {
            BorderType::Plain
        })
        .border_style(if is_focused {
            theme::border_focus()
        } else {
            theme::border_normal()
        });

    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(4),    // Messages history
            Constraint::Length(3), // Input box
        ])
        .split(inner);

    // Messages history
    let max_lines = chunks[0].height as usize;
    let total_msgs = app.chat.len();
    let scroll_offset = app.chat_scroll.min(total_msgs.saturating_sub(1));

    let end_idx = total_msgs.saturating_sub(scroll_offset).min(total_msgs);
    let start_idx = end_idx.saturating_sub(max_lines);

    let mut msg_lines = Vec::new();
    if app.chat.is_empty() {
        msg_lines.push(Line::from(Span::styled(
            "No chat messages yet. Type below to chat!",
            theme::dim(),
        )));
    } else {
        for msg in &app.chat[start_idx..end_idx] {
            if msg.own {
                msg_lines.push(Line::from(vec![
                    Span::styled(format!("[{}] You: ", msg.timestamp), theme::chat_own()),
                    Span::styled(&msg.text, theme::text()),
                ]));
            } else {
                msg_lines.push(Line::from(vec![
                    Span::styled(format!("[{}] ", msg.timestamp), theme::dim()),
                    Span::styled(format!("{}: ", msg.from), theme::chat_peer_name()),
                    Span::styled(&msg.text, theme::chat_peer()),
                ]));
            }
        }
    }

    let history_p = Paragraph::new(msg_lines).wrap(Wrap { trim: false });
    f.render_widget(history_p, chunks[0]);

    // Input box
    let input_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_focused {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_focused {
            " Message (Press Enter to Send) "
        } else {
            " Press / or Tab to Type "
        });

    let input_text = if app.chat_input.is_empty() && !is_focused {
        Span::styled("Type a message or press Tab...", theme::dim())
    } else {
        Span::styled(app.chat_input.value(), theme::text())
    };

    let input_scroll = text_field_scroll_and_cursor(
        f,
        chunks[1],
        app.chat_input.cursor(),
        is_focused && app.modal == crate::screens::Modal::None,
    );
    let input_p = Paragraph::new(input_text)
        .scroll((0, input_scroll))
        .block(input_block);
    f.render_widget(input_p, chunks[1]);
}

fn render_health_and_controls(f: &mut Frame, app: &App, area: Rect) {
    let is_focused = app.dashboard_focus == DashboardFocus::Health;
    let block = Block::default()
        .title(if is_focused {
            " ◉ Audio & Health "
        } else {
            " Audio & Health "
        })
        .borders(Borders::ALL)
        .border_type(if is_focused {
            BorderType::Rounded
        } else {
            BorderType::Plain
        })
        .border_style(if is_focused {
            theme::border_focus()
        } else {
            theme::border_normal()
        });

    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Volume Gauge
            Constraint::Min(6),    // Health stats
        ])
        .split(inner);

    // Volume Gauge
    let vol_gauge = Gauge::default()
        .block(
            Block::default()
                .title(" Volume (+/-) ")
                .borders(Borders::ALL)
                .border_style(theme::border_normal()),
        )
        .gauge_style(theme::primary())
        .percent(app.volume as u16);
    f.render_widget(vol_gauge, chunks[0]);

    // Health Stats
    let mut stats = Vec::new();

    if let Some(lat) = &app.latency {
        stats.push(Line::from(vec![
            Span::styled("App: ", theme::dim()),
            Span::styled(&lat.app, theme::text()),
        ]));

        let rtt_str = lat
            .rtt_ms
            .map(|v| format!("{v:.1} ms"))
            .unwrap_or_else(|| "?".into());
        stats.push(Line::from(vec![
            Span::styled("RTT: ", theme::dim()),
            Span::styled(rtt_str, theme::primary()),
        ]));

        let offset_str = lat
            .offset_ms
            .map(|v| format!("{v:.1} ms"))
            .unwrap_or_else(|| "?".into());
        stats.push(Line::from(vec![
            Span::styled("Offset: ", theme::dim()),
            Span::styled(offset_str, theme::text()),
        ]));

        stats.push(Line::from(vec![
            Span::styled("Sync Error: ", theme::dim()),
            Span::styled(
                format!("{:+.1} ms", lat.sync_error_ms),
                if lat.sync_error_ms.abs() < 2.0 {
                    theme::success()
                } else {
                    theme::warning()
                },
            ),
        ]));

        stats.push(Line::from(vec![
            Span::styled("Buffer: ", theme::dim()),
            Span::styled(format!("{:.0} ms", lat.buffered_ms), theme::text()),
        ]));

        stats.push(Line::from(vec![
            Span::styled("Frames: ", theme::dim()),
            Span::styled(format!("{}", lat.frames), theme::text()),
        ]));

        stats.push(Line::from(vec![
            Span::styled("Resyncs/Gaps: ", theme::dim()),
            Span::styled(
                format!("{}/{}", lat.resyncs, lat.gaps),
                if lat.resyncs == 0 {
                    theme::text()
                } else {
                    theme::warning()
                },
            ),
        ]));
    } else if app.role == Role::Host {
        stats.push(Line::from(vec![
            Span::styled("Status: ", theme::dim()),
            Span::styled("Broadcasting Live", theme::success()),
        ]));
        stats.push(Line::from(vec![
            Span::styled("App: ", theme::dim()),
            Span::styled(&app.hosting_app, theme::primary()),
        ]));
        stats.push(Line::from(vec![
            Span::styled("Peers: ", theme::dim()),
            Span::styled(format!("{}", app.peers.len()), theme::text()),
        ]));
        stats.push(Line::from(vec![
            Span::styled("Monitor: ", theme::dim()),
            Span::styled(
                if app.hosting_monitored {
                    "Enabled"
                } else {
                    "Off"
                },
                theme::text(),
            ),
        ]));
    } else {
        stats.push(Line::from(Span::styled(
            "Connecting sync buffer...",
            theme::dim(),
        )));
    }

    f.render_widget(Paragraph::new(stats).alignment(Alignment::Left), chunks[1]);
}

fn render_toasts(f: &mut Frame, app: &App, area: Rect) {
    if let Some(toast) = app.toasts.last() {
        let style = match toast.kind {
            crate::screens::ToastKind::Info => theme::toast_info(),
            crate::screens::ToastKind::Success => theme::toast_success(),
            crate::screens::ToastKind::Warning => theme::toast_warning(),
            crate::screens::ToastKind::Error => theme::toast_error(),
        };

        let p = Paragraph::new(Line::from(vec![
            Span::styled(" ● ", style),
            Span::styled(&toast.text, style),
        ]))
        .alignment(Alignment::Left);
        f.render_widget(p, area);
    }
}

fn render_key_hints(f: &mut Frame, app: &App, area: Rect) {
    let hints = if app.role == Role::Host {
        "Tab:Focus • /:Chat • i:Invite • Spc:Play • +/-:Vol • k:Kick • h:Handoff • ?:Help • q:Quit"
    } else {
        "Tab:Focus • /:Chat • Spc:Play • +/-:Vol • s/S:Stream • [/]:Trim • l:Logs • ?:Help • q:Quit"
    };

    let p = Paragraph::new(hints)
        .alignment(Alignment::Center)
        .style(theme::dim());
    f.render_widget(p, area);
}
