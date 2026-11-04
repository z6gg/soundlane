//! soundlane TUI entry point.

use clap::Parser;
use soundlane_core::{spawn, mock, Command, VERSION, DEFAULT_STUN};

mod runner;

#[derive(Parser)]
#[command(name = "soundlane-tui", version = VERSION, about = "SoundLane terminal UI")]
struct Cli {
    /// Use the mock core (no network/audio).
    #[arg(long)]
    mock: bool,

    /// Chat display name.
    #[arg(long)]
    name: Option<String>,

    /// OPTIONAL: use a public STUN server (stateless, free, no relay) so peers behind home NATs
    /// can find each other. Default: none (pure P2P: works on LAN, VPN, or IPv6)
    #[arg(long, num_args = 0..=1, default_missing_value = DEFAULT_STUN, value_name = "URL")]
    stun: Option<String>,
}

fn default_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "me".into())
}

fn main() {
    let cli = Cli::parse();

    let name = cli.name.unwrap_or_else(default_name);
    let stun = cli.stun;

    let core = if cli.mock {
        soundlane_core::mock::spawn()
    } else {
        spawn()
    };

    if cli.mock {
        core.send(Command::ListApps);
    }

    // Keep args referenced (used in later phases).
    let _ = (name, stun);

    if let Err(e) = runner::run(core) {
        eprintln!("error: {e}");
    }
}
