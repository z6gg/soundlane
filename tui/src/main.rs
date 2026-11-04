mod app;
mod dump;
mod input;
mod runner;
mod screens;
mod theme;
mod ui;

use clap::Parser;
use soundlane_core::{spawn, Command, DEFAULT_STUN, VERSION};

#[derive(Parser)]
#[command(name = "soundlane-tui", version = VERSION, about = "SoundLane terminal UI")]
struct Cli {
    #[arg(long)]
    mock: bool,

    #[arg(long)]
    name: Option<String>,

    #[arg(long)]
    dump_screens: bool,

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

    if cli.dump_screens {
        dump::dump();
        return;
    }

    let name = cli.name.unwrap_or_else(default_name);
    let stun_url = cli.stun.clone();

    let core = if cli.mock {
        soundlane_core::mock::spawn()
    } else {
        spawn()
    };

    if cli.mock {
        core.send(Command::ListApps);
    }

    let app = app::App::new(name, stun_url);
    if let Err(e) = runner::run(core, app) {
        eprintln!("error: {e}");
    }
}
