use crate::app::App;
use crate::screens::HostField;
use crate::theme;
use crate::ui::text_field_scroll_and_cursor;
use crate::ui::welcome::centered_rect;
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();
    let card_area = centered_rect(76, 26, area);

    let block = Block::default()
        .title(" Host Setup — Broadcast Configuration ")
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
            Constraint::Length(4), // app selector
            Constraint::Length(3), // manual process name
            Constraint::Length(3), // bitrate
            Constraint::Length(2), // toggles
            Constraint::Length(3), // TURN
            Constraint::Length(2), // Error message if any
            Constraint::Length(3), // Submit button
            Constraint::Min(1),    // key hints
        ])
        .split(inner);

    // Platform Hint
    let platform_hint = if cfg!(windows) {
        "Windows: capture app audio (e.g. spotify.exe, chrome.exe) or PID"
    } else if cfg!(target_os = "linux") {
        "Linux: PulseAudio/PipeWire per-application sink capture"
    } else {
        "Input device capture (virtual cable or line-in)"
    };
    f.render_widget(
        Paragraph::new(platform_hint)
            .alignment(Alignment::Center)
            .style(theme::dim()),
        chunks[0],
    );

    // Running Apps Selector
    let is_app_active = app.host_setup.active_field == HostField::SourceApp;
    let app_border = if is_app_active {
        theme::border_focus()
    } else {
        theme::border_normal()
    };

    let selected_app = if app.running_apps.is_empty() {
        "No audio playing apps detected (press 'r' to refresh, or type below)".to_string()
    } else {
        let idx = app
            .host_setup
            .selected_app_idx
            .min(app.running_apps.len() - 1);
        format!(
            "◀ [{}/{}] {} ▶",
            idx + 1,
            app.running_apps.len(),
            app.running_apps[idx]
        )
    };

    let app_block = Block::default()
        .borders(Borders::ALL)
        .border_style(app_border)
        .title(if is_app_active {
            " ◉ Detected Audio Apps (Left/Right to select, 'r' refresh) "
        } else {
            " Detected Audio Apps "
        });
    f.render_widget(
        Paragraph::new(selected_app)
            .alignment(Alignment::Center)
            .style(if is_app_active {
                theme::primary()
            } else {
                theme::text()
            })
            .block(app_block),
        chunks[1],
    );

    // Manual process name / PID
    let is_text_active = app.host_setup.active_field == HostField::SourceText;
    let text_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_text_active {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_text_active {
            " ◉ Or Specific Process / PID (overrides selection above) "
        } else {
            " Or Specific Process / PID "
        });
    let text_scroll = text_field_scroll_and_cursor(
        f,
        chunks[2],
        app.host_setup.source_text.cursor(),
        is_text_active && app.modal == crate::screens::Modal::None,
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            if app.host_setup.source_text.is_empty() && !is_text_active {
                "(leave blank to use selected app above)"
            } else {
                app.host_setup.source_text.value()
            },
            if app.host_setup.source_text.is_empty() && !is_text_active {
                theme::dim()
            } else {
                theme::text()
            },
        ))
        .scroll((0, text_scroll))
        .block(text_block),
        chunks[2],
    );

    // Bitrate
    let is_bitrate_active = app.host_setup.active_field == HostField::Bitrate;
    let bitrate_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if is_bitrate_active {
            theme::border_focus()
        } else {
            theme::border_normal()
        })
        .title(if is_bitrate_active {
            " ◉ Opus Bitrate in kbps (16 - 510) "
        } else {
            " Opus Bitrate (kbps) "
        });
    text_field_scroll_and_cursor(
        f,
        chunks[3],
        app.host_setup.bitrate.cursor(),
        is_bitrate_active && app.modal == crate::screens::Modal::None,
    );
    f.render_widget(
        Paragraph::new(format!("{} kbps", app.host_setup.bitrate.value())).block(bitrate_block),
        chunks[3],
    );

    // Toggles line
    #[allow(unused_mut)]
    let mut toggles = vec![
        Span::styled(
            if app.host_setup.mute_host {
                "[x] Mute Host [m]"
            } else {
                "[ ] Mute Host [m]"
            },
            if app.host_setup.active_field == HostField::MuteHost {
                theme::selected()
            } else {
                theme::text()
            },
        ),
        Span::raw("    "),
        Span::styled(
            if app.host_setup.monitor {
                "[x] Monitor Delayed Stream [o]"
            } else {
                "[ ] Monitor Delayed Stream [o]"
            },
            if app.host_setup.active_field == HostField::Monitor {
                theme::selected()
            } else {
                theme::text()
            },
        ),
    ];

    #[cfg(target_os = "linux")]
    {
        toggles.push(Span::raw("    "));
        toggles.push(Span::styled(
            if app.host_setup.direct {
                "[x] Direct Playout [d]"
            } else {
                "[ ] Direct Playout [d]"
            },
            if app.host_setup.active_field == HostField::Direct {
                theme::selected()
            } else {
                theme::text()
            },
        ));
    }

    f.render_widget(
        Paragraph::new(Line::from(toggles)).alignment(Alignment::Center),
        chunks[4],
    );

    // TURN text field
    let is_turn_active = app.host_setup.active_field == HostField::Turn;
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
        chunks[5],
        app.host_setup.turn.cursor(),
        is_turn_active && app.modal == crate::screens::Modal::None,
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            if app.host_setup.turn.is_empty() && !is_turn_active {
                "(none - direct P2P)"
            } else {
                app.host_setup.turn.value()
            },
            if app.host_setup.turn.is_empty() && !is_turn_active {
                theme::dim()
            } else {
                theme::text()
            },
        ))
        .scroll((0, turn_scroll))
        .block(turn_block),
        chunks[5],
    );

    // Error Line
    if let Some(err) = &app.host_setup.error {
        f.render_widget(
            Paragraph::new(format!("Error: {err}"))
                .alignment(Alignment::Center)
                .style(theme::error()),
            chunks[6],
        );
    }

    // Submit button
    let is_submit_active = app.host_setup.active_field == HostField::Submit;
    let submit_btn = Paragraph::new("▶  [ ENTER / F5: OPEN BROADCAST ROOM ]  ◀")
        .alignment(Alignment::Center)
        .style(if is_submit_active {
            theme::selected()
        } else {
            theme::primary()
        });
    f.render_widget(submit_btn, chunks[7]);

    // Bottom Navigation Hint
    let hint =
        Paragraph::new("Tab/Down: Next  •  BackTab/Up: Prev  •  F5/Enter: Start  •  Esc: Cancel")
            .alignment(Alignment::Center)
            .style(theme::dim());
    f.render_widget(hint, chunks[8]);
}
