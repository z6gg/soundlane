mod app;
mod dump;
mod input;
mod runner;
mod screens;
mod theme;
mod ui;

use app::App;
use clap::Parser;
use crossterm::cursor::Show;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use soundlane_core::{DEFAULT_STUN, VERSION};
use std::io::stdout;
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(
    name = "soundlane-tui",
    version = VERSION,
    about = "Serverless P2P shared listening — Ratatui frontend"
)]
struct Cli {
    /// Use mock core with simulated audio and dummy peers (no networking/soundcard needed)
    #[arg(long)]
    mock: bool,

    /// Initial display name (default from USER / USERNAME)
    #[arg(long)]
    name: Option<String>,

    /// Public STUN server url for NAT traversal (default: Google STUN)
    #[arg(long)]
    stun: Option<String>,

    /// Disable STUN and use pure P2P only (for completely offline LAN/VPN/IPv6)
    #[arg(long, conflicts_with = "stun")]
    no_stun: bool,

    /// Dump all TUI screens as text and exit (for headless CI and layout verification)
    #[arg(long)]
    dump_screens: bool,
}

fn default_name() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "me".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    if cli.dump_screens {
        dump::dump_all_screens();
        return Ok(());
    }

    let name = cli.name.unwrap_or_else(default_name);
    let stun_url = if cli.no_stun {
        None
    } else {
        Some(cli.stun.unwrap_or_else(|| DEFAULT_STUN.into()))
    };
    let app = App::new(name, stun_url, cli.mock);

    // Setup terminal
    enable_raw_mode()?;
    let mut stdout = stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // Set panic hook to always restore terminal on panic
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            std::io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen,
            Show
        );
        original_hook(panic_info);
    }));

    // Start core
    let core = if cli.mock {
        Arc::new(soundlane_core::mock::spawn())
    } else {
        Arc::new(soundlane_core::spawn())
    };

    let res = runner::run(&mut terminal, app, core);

    // Restore terminal
    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen,
        Show
    );
    terminal.show_cursor()?;

    if let Err(err) = res {
        eprintln!("Error: {err:?}");
    }

    Ok(())
}
