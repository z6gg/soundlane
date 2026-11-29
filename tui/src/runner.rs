use crate::app::{App, Out};
use crate::screens::{Screen, ToastKind};
use crate::ui;
use arboard::Clipboard;
use crossterm::event::{self, Event as CrossEvent, KeyEventKind};
use ratatui::backend::Backend;
use ratatui::Terminal;
use soundlane_core::{Command, CoreHandle, Event as CoreEvent};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    mut app: App,
    core: Arc<CoreHandle>,
) -> std::io::Result<()>
where
    std::io::Error: From<B::Error>,
{
    let mut clipboard = Clipboard::new().ok();
    let tick_rate = Duration::from_millis(50);
    let mut last_tick = Instant::now();
    let mut quit_deadline: Option<Instant> = None;

    loop {
        app.terminal_width = terminal.size().map(|s| s.width).unwrap_or(100);

        // 1. Draw current state
        terminal.draw(|f| ui::draw(f, &mut app))?;

        // 2. Poll input with timeout
        let timeout = tick_rate
            .checked_sub(last_tick.elapsed())
            .unwrap_or_else(|| Duration::from_millis(0));

        if event::poll(timeout)? {
            // Drain all available events in a burst (Windows paste handling)
            loop {
                match event::read()? {
                    CrossEvent::Key(key) => {
                        // Ignore release events on Windows
                        if key.kind == KeyEventKind::Press {
                            let outs = app.on_key(key);
                            handle_outs(&outs, &mut app, &core, &mut clipboard, &mut quit_deadline);
                        }
                    }
                    CrossEvent::Mouse(mouse) => {
                        let outs = app.on_mouse(mouse);
                        handle_outs(&outs, &mut app, &core, &mut clipboard, &mut quit_deadline);
                    }
                    CrossEvent::Paste(text) => {
                        let outs = app.on_paste(text);
                        handle_outs(&outs, &mut app, &core, &mut clipboard, &mut quit_deadline);
                    }
                    CrossEvent::Resize(w, _) => {
                        app.terminal_width = w;
                    }
                    _ => {}
                }

                if !event::poll(Duration::from_millis(0))? {
                    break;
                }
            }
        }

        // 3. Drain all pending core events
        while let Some(ev) = core.try_recv() {
            if matches!(ev, CoreEvent::Ended { .. }) && quit_deadline.is_some() {
                app.should_quit = true;
            }
            let outs = app.on_core(ev);
            handle_outs(&outs, &mut app, &core, &mut clipboard, &mut quit_deadline);
        }

        // 4. Tick
        if last_tick.elapsed() >= tick_rate {
            let outs = app.on_tick();
            handle_outs(&outs, &mut app, &core, &mut clipboard, &mut quit_deadline);
            last_tick = Instant::now();
        }

        // 5. Check if quitting
        if app.should_quit {
            break;
        }

        if let Some(deadline) = quit_deadline {
            if Instant::now() >= deadline {
                // Hard timeout reached on quit
                break;
            }
        }
    }

    Ok(())
}

fn handle_outs(
    outs: &[Out],
    app: &mut App,
    core: &Arc<CoreHandle>,
    clipboard: &mut Option<Clipboard>,
    quit_deadline: &mut Option<Instant>,
) {
    for out in outs {
        match out {
            Out::Core(cmd) => {
                core.send(cmd.clone());
            }
            Out::CopyToClipboard(text) => {
                if let Some(cb) = clipboard {
                    if let Err(e) = cb.set_text(text.clone()) {
                        app.toast(format!("Clipboard copy failed: {e}"), ToastKind::Error);
                    }
                } else {
                    app.toast("Clipboard unavailable", ToastKind::Error);
                }
            }
            Out::PasteFromClipboard => {
                if let Some(cb) = clipboard {
                    match cb.get_text() {
                        Ok(text) => {
                            let paste_outs = app.on_paste(text);
                            handle_outs(&paste_outs, app, core, clipboard, quit_deadline);
                        }
                        Err(e) => {
                            app.toast(format!("Clipboard paste failed: {e}"), ToastKind::Error);
                        }
                    }
                } else {
                    app.toast("Clipboard unavailable", ToastKind::Error);
                }
            }
            Out::Quit => {
                if matches!(app.screen, Screen::Ended { .. }) {
                    app.should_quit = true;
                } else {
                    core.send(Command::Quit);
                    // Give core up to 2 seconds to shut down cleanly
                    *quit_deadline = Some(Instant::now() + Duration::from_secs(2));
                }
            }
        }
    }
}
