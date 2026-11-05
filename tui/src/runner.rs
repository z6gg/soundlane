use crate::app::{App, Screen};
use crate::ui;
use ratatui::crossterm::event::{
    self, Event as CrosstermEvent, KeyCode, KeyEventKind, KeyModifiers,
};
use soundlane_core::{CoreHandle, Event as CoreEvent};
use std::io;
use std::time::{Duration, Instant};

pub fn run(core: CoreHandle, mut app: App) -> io::Result<()> {
    let mut terminal = ratatui::init();
    let res = loop_run(&mut terminal, &core, &mut app);
    ratatui::restore();
    res
}

fn loop_run(
    terminal: &mut ratatui::DefaultTerminal,
    core: &CoreHandle,
    app: &mut App,
) -> io::Result<()> {
    let mut ended = false;
    let mut quit_deadline: Option<Instant> = None;
    loop {
        terminal.draw(|f| match app.screen {
            Screen::Welcome => ui::welcome::render(f, app),
            Screen::HostSetup | Screen::Starting => ui::host_setup::render(f, app),
            Screen::JoinSetup => ui::join::render(f, app),
            Screen::HostingPlaceholder { .. } => {
                let p = ratatui::widgets::Paragraph::new("Hosting - exchange screen comes next");
                f.render_widget(p, f.area());
            }
            Screen::AnswerPlaceholder { .. } => {
                let p =
                    ratatui::widgets::Paragraph::new("Answer ready - exchange screen comes next");
                f.render_widget(p, f.area());
            }
        })?;

        while let Some(ev) = core.try_recv() {
            if let CoreEvent::Ended { .. } = ev {
                ended = true;
            }
            let outs = app.on_core(ev);
            for o in outs {
                if let crate::app::Out::Core(c) = o {
                    core.send(c);
                }
            }
        }
        if ended {
            break;
        }

        if event::poll(Duration::from_millis(50))? {
            if let CrosstermEvent::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    let ks = key_to_str(key.code, key.modifiers);
                    let outs = app.on_key(&ks);
                    for o in outs {
                        match o {
                            crate::app::Out::Core(c) => core.send(c),
                            crate::app::Out::Quit => {
                                core.send(soundlane_core::Command::Quit);
                                quit_deadline = Some(Instant::now() + Duration::from_secs(2));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if let Some(d) = quit_deadline {
            if Instant::now() >= d {
                break;
            }
        }
    }
    Ok(())
}

fn key_to_str(code: KeyCode, mods: KeyModifiers) -> String {
    match code {
        KeyCode::Esc => "Esc".into(),
        KeyCode::Enter => "Enter".into(),
        KeyCode::F(5) => "F5".into(),
        KeyCode::Char('s') if mods.is_empty() => "s".into(),
        KeyCode::Char(c) => c.to_string(),
        _ => "".into(),
    }
}
