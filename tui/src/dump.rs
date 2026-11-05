use crate::app::{App, Screen};
use crate::ui;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

pub fn dump() {
    let cases: Vec<(&str, App)> = vec![
        ("Welcome", App::new("me".into(), None)),
        (
            "HostSetup",
            {
                let mut a = App::new("me".into(), Some("stun:x".into()));
                a.screen = Screen::HostSetup;
                a.apps = vec!["spotify.exe".into(), "firefox".into()];
                a
            },
        ),
        (
            "JoinSetup",
            {
                let mut a = App::new("me".into(), None);
                a.screen = Screen::JoinSetup;
                a.invite = "ABC".into();
                a
            },
        ),
        (
            "Starting",
            {
                let mut a = App::new("me".into(), None);
                a.screen = Screen::Starting;
                a
            },
        ),
    ];
    for (name, app) in cases {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| match app.screen {
                Screen::Welcome => ui::welcome::render(f, &app),
                Screen::HostSetup => ui::host_setup::render(f, &app),
                Screen::JoinSetup => ui::join::render(f, &app),
                Screen::Starting => {
                    let p = ratatui::widgets::Paragraph::new("Starting...");
                    f.render_widget(p, f.area());
                }
                _ => {}
            })
            .unwrap();
        println!("=== {} ===", name);
        for row in 0..30 {
            let mut line = String::new();
            for col in 0..100 {
                let cell = terminal.backend().buffer().cell((col, row)).unwrap();
                line.push_str(cell.symbol());
            }
            println!("{}", line.trim_end());
        }
    }
}
