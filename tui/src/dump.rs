use crate::app::App;
use crate::screens::*;
use crate::ui;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use soundlane_core::{LatencyInfo, PeerInfo, Role};

pub fn dump_all_screens() {
    println!("=== Welcome ===");
    let mut app = App::new(
        "test_user".into(),
        Some(soundlane_core::DEFAULT_STUN.into()),
        false,
    );
    render_and_print(&mut app, 100, 30);

    println!("\n=== HostSetup ===");
    let mut app = App::new("alice".into(), None, false);
    app.screen = Screen::HostSetup;
    app.running_apps = vec![
        "spotify.exe".into(),
        "firefox.exe".into(),
        "discord.exe".into(),
    ];
    render_and_print(&mut app, 100, 30);

    println!("\n=== JoinSetup ===");
    let mut app = App::new("bob".into(), None, false);
    app.screen = Screen::JoinSetup;
    app.join_setup
        .invite_code
        .set("O-TEST-INVITE-CODE-ABCXYZ1234567890");
    render_and_print(&mut app, 100, 30);

    println!("\n=== Starting ===");
    let mut app = App::new("carol".into(), None, false);
    app.screen = Screen::Starting {
        message: "Establishing peer connection...".into(),
    };
    render_and_print(&mut app, 100, 30);

    println!("\n=== ExchangeHost ===");
    let mut app = App::new(
        "host".into(),
        Some(soundlane_core::DEFAULT_STUN.into()),
        false,
    );
    app.screen = Screen::ExchangeHost;
    app.invite_code = "O-LONGSOUNDLANEINVITECODE-ABCDEF1234567890-XYZ-SPECIAL-STREAM-CODE-000111222333444555666777888999".into();
    render_and_print(&mut app, 100, 30);

    println!("\n=== ExchangeGuest ===");
    let mut app = App::new("guest".into(), None, false);
    app.screen = Screen::ExchangeGuest;
    app.guest_answer_code =
        "A-LONGANSWERCODE-FOOBAR9876543210-ANSWER-CHANNEL-ESTABLISHED-123456789".into();
    render_and_print(&mut app, 100, 30);

    println!("\n=== Dashboard (Host) ===");
    let mut app = App::new("host".into(), None, false);
    app.screen = Screen::Dashboard;
    app.role = Role::Host;
    app.hosting_app = "spotify.exe".into();
    app.hosting_delay_ms = 400;
    app.peers = vec![
        PeerInfo {
            id: 1,
            name: "alice".into(),
            state: "connected".into(),
            can_stream: true,
            can_media: false,
        },
        PeerInfo {
            id: 2,
            name: "bob".into(),
            state: "connected".into(),
            can_stream: false,
            can_media: true,
        },
    ];
    app.chat.push(crate::screens::ChatMessage {
        from: String::new(),
        text: "alice joined (peer 1)".into(),
        own: false,
        system: true,
        timestamp: "12:00:00".into(),
    });
    app.chat.push(crate::screens::ChatMessage {
        from: "alice".into(),
        text: "Hey, sound quality is great!".into(),
        own: false,
        system: false,
        timestamp: "12:00:01".into(),
    });
    app.chat.push(crate::screens::ChatMessage {
        from: "host".into(),
        text: "Glad to hear! Enjoy the tunes.".into(),
        own: true,
        system: false,
        timestamp: "12:00:15".into(),
    });
    app.toast("alice joined the session", ToastKind::Success);
    render_and_print(&mut app, 100, 30);

    println!("\n=== Dashboard (Guest) ===");
    let mut app = App::new("guest".into(), None, false);
    app.screen = Screen::Dashboard;
    app.role = Role::Guest;
    app.hosting_app = "spotify.exe".into();
    app.volume = 75;
    app.latency = Some(LatencyInfo {
        app: "spotify.exe".into(),
        delay_ms: 400,
        trim_ms: 0,
        rtt_ms: Some(24.5),
        offset_ms: Some(12.3),
        sync_error_ms: 0.4,
        buffered_ms: 395.0,
        resyncs: 0,
        gaps: 0,
        frames: 14500,
    });
    render_and_print(&mut app, 100, 30);

    println!("\n=== Dashboard (Narrow 70x20) ===");
    render_and_print(&mut app, 70, 20);

    println!("\n=== Modal (Help) ===");
    let mut app = App::new("guest".into(), None, false);
    app.screen = Screen::Dashboard;
    app.role = Role::Guest;
    app.modal = Modal::Help;
    render_and_print(&mut app, 100, 30);

    println!("\n=== Modal (SelectSource) ===");
    let mut app = App::new("guest".into(), None, false);
    app.screen = Screen::Dashboard;
    app.running_apps = vec!["spotify.exe".into(), "vlc.exe".into(), "youtube.exe".into()];
    app.modal = Modal::SelectSource {
        for_handoff: false,
        for_guest_stream: true,
    };
    render_and_print(&mut app, 100, 30);

    println!("\n=== Modal (ConfirmKick) ===");
    let mut app = App::new("host".into(), None, false);
    app.screen = Screen::Dashboard;
    app.modal = Modal::ConfirmKick {
        peer_id: 2,
        peer_name: "bob".into(),
    };
    render_and_print(&mut app, 100, 30);

    println!("\n=== Modal (HandoffRequested) ===");
    let mut app = App::new("guest".into(), None, false);
    app.screen = Screen::Dashboard;
    app.modal = Modal::HandoffRequested {
        from: "alice".into(),
    };
    render_and_print(&mut app, 100, 30);

    println!("\n=== Ended ===");
    let mut app = App::new("guest".into(), None, false);
    app.screen = Screen::Ended {
        reason: "bye".into(),
    };
    render_and_print(&mut app, 100, 30);
}

fn render_and_print(app: &mut App, width: u16, height: u16) {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("create test terminal");
    terminal
        .draw(|f| ui::draw(f, app))
        .expect("draw test frame");

    let buffer = terminal.backend().buffer();
    for y in 0..height {
        let mut line = String::new();
        for x in 0..width {
            let cell = buffer.cell((x, y)).unwrap();
            line.push_str(cell.symbol());
        }
        println!("{}", line.trim_end());
    }
}
