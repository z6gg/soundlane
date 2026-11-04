use ratatui::crossterm::event::{self, Event as CrosstermEvent, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::Alignment;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph};
use soundlane_core::{CoreHandle, Event as CoreEvent, VERSION};
use std::io;
use std::time::{Duration, Instant};

pub fn run(core: CoreHandle) -> io::Result<()> {
    let mut terminal = ratatui::init();
    let result = run_loop(&mut terminal, core);
    ratatui::restore();
    result
}

fn run_loop(terminal: &mut ratatui::DefaultTerminal, core: CoreHandle) -> io::Result<()> {
    let mut last_event: Option<CoreEvent> = None;
    let mut ended = false;
    let mut quit_deadline: Option<Instant> = None;

    loop {
        terminal.draw(|frame| {
            let block = Block::default().borders(Borders::ALL).title(" soundlane ");
            let text = format!(
                "soundlane {}\n[Q] quit\nlast event: {:?}",
                VERSION,
                last_event
            );
            let paragraph = Paragraph::new(text)
                .block(block)
                .alignment(Alignment::Center)
                .style(Style::default());
            frame.render_widget(paragraph, frame.area());
        })?;

        // Drain core events.
        while let Some(ev) = core.try_recv() {
            if let CoreEvent::Ended { .. } = ev {
                ended = true;
            }
            last_event = Some(ev);
        }
        if ended {
            break;
        }
        if let Some(deadline) = quit_deadline {
            if Instant::now() >= deadline {
                break;
            }
        }

        // Poll input.
        if event::poll(Duration::from_millis(50))? {
            match event::read()? {
                CrosstermEvent::Key(key) if key.kind == KeyEventKind::Press => {
                    let ctrl_c = key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL);
                    let q = key.code == KeyCode::Char('q');
                    if ctrl_c || q {
                        core.send(soundlane_core::Command::Quit);
                        quit_deadline = Some(Instant::now() + Duration::from_secs(2));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
