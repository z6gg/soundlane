//! soundlane CLI: a terminal screen on top of soundlane-core.
//!
//!   HOST :  soundlane host        (pick an app, create invites)
//!   GUEST:  soundlane join        (paste invite, send answer back)
//!
//! This file only reads lines and prints events. All networking / audio lives
//! in `soundlane-core`.

use clap::{Parser, Subcommand};
use soundlane_core::*;
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "soundlane", version = VERSION, about = "Serverless P2P shared listening")]
struct Cli {
    #[command(subcommand)]
    mode: Mode,
}

#[derive(clap::Args, Clone)]
struct Common {
    /// Public STUN server URL for NAT traversal (enabled by default when signalling is active)
    #[arg(long, num_args = 0..=1, default_missing_value = DEFAULT_STUN, value_name = "URL")]
    stun: Option<String>,
    /// Disable STUN and use pure P2P only (LAN / VPN / IPv6)
    #[arg(long, conflicts_with = "stun")]
    no_stun: bool,
    /// Signalling broker URL for short room codes (default: https://ntfy.sh)
    #[arg(long, value_name = "URL")]
    signal: Option<String>,
    /// Disable short room-code signalling and use manual O-/A- invite codes only
    #[arg(long, conflicts_with = "signal")]
    no_signal: bool,
    /// relay server for networks where direct P2P is impossible (CGNAT). Both sides must use
    /// it. Use | between several urls.
    #[arg(long, value_name = "URL,USER,PASS")]
    turn: Option<String>,
    /// output device index
    #[arg(long)]
    output: Option<u32>,
}

impl Common {
    fn to_net_options(&self) -> NetOptions {
        let signal = if self.no_signal {
            None
        } else {
            Some(self.signal.clone().unwrap_or_else(|| DEFAULT_SIGNAL.into()))
        };
        let stun = if self.no_stun {
            None
        } else if let Some(url) = &self.stun {
            Some(url.clone())
        } else if signal.is_some() {
            Some(DEFAULT_STUN.into())
        } else {
            None
        };
        NetOptions { stun, turn: self.turn.clone(), signal, output: self.output }
    }
}

#[derive(Subcommand)]
enum Mode {
    /// create a room
    Host {
        #[command(flatten)]
        common: Common,
        /// Opus kbit/s
        #[arg(long, default_value_t = 128)]
        bitrate: u32,
        /// Linux: you hear the app live (no delay); listeners lag by the playout delay
        #[arg(long)]
        direct: bool,
        /// don't play the stream on the host
        #[arg(long)]
        mute_host: bool,
        /// Windows: also play the delayed, synced copy on the host (only useful if the app itself is muted)
        #[arg(long)]
        monitor: bool,
        /// capture this input device instead of per-app capture
        #[arg(long)]
        input: Option<u32>,
        /// display name
        #[arg(long, default_value_t = default_name("host"))]
        name: String,
    },
    /// join a room
    Join {
        #[command(flatten)]
        common: Common,
        /// fine-tune ms (e.g. Bluetooth latency)
        #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
        trim: i32,
        #[arg(long, default_value_t = default_name("guest"))]
        name: String,
    },
    /// list audio devices
    Devices,
}

fn default_name(fallback: &str) -> String {
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| fallback.into())
}

fn say(s: impl AsRef<str>) {
    println!("{}", s.as_ref());
    let _ = std::io::stdout().flush();
}
fn prompt(s: &str) {
    print!("{s}");
    let _ = std::io::stdout().flush();
}

const HOST_HELP: &str = "commands: /lock | /unlock | /newcode | /invite | /peers | /handoff <id> | /allow <id> <stream|media> | /deny <id> <stream|media> | /vol <0-100> | /kick <id> | /playpause | /prev | /next | /help | /quit";
const GUEST_HELP: &str =
    "commands: /status | /stream | /stream stop | /playpause | /prev | /next | /trim <ms> | /vol <0-100> | /help | /quit";

enum In {
    Line(Option<String>),
    Ev(Event),
}

#[derive(PartialEq, Clone, Copy)]
enum Ask {
    /// first thing on `host`: which app to broadcast
    HostSource,
    /// guest paste of the invite code
    InviteCode,
    /// nothing is asked; lines are commands
    Command,
    /// host: paste the answer code
    Answer,
    /// guest asked to take over
    HandoffSource,
    /// guest wants to stream
    StreamSource,
}

struct Ui {
    core: Arc<CoreHandle>,
    ask: Ask,
    role: Role,
    join: Option<JoinOptions>,
    host: Option<HostOptions>,
    input_dev: Option<u32>,
    stun: bool,
    want_status: bool,
    waiting_start: bool,
    /// a Host command is in flight (waiting for Hosting or an Error)
    starting_host: bool,
}

fn source_prompt() -> &'static str {
    if cfg!(windows) {
        "\nProcess to broadcast (e.g. spotify.exe) or PID, q = quit: "
    } else if cfg!(target_os = "linux") {
        "\nApplication to broadcast (e.g. firefox), ? = list, q = quit: "
    } else {
        "\nDevice number (q = quit): "
    }
}

fn parse_source(ans: &str) -> Source {
    match ans.parse::<u32>() {
        Ok(n) if !cfg!(windows) && !cfg!(target_os = "linux") => Source::Device(n),
        _ => Source::App(ans.to_string()),
    }
}

impl Ui {
    fn prompt(&self) {
        match self.ask {
            Ask::Command => prompt(if self.role == Role::Host { "host> " } else { "guest> " }),
            Ask::Answer => prompt("answer> "),
            _ => {}
        }
    }

    fn ask_source(&mut self, kind: Ask) {
        self.ask = kind;
        if !cfg!(windows) && !cfg!(target_os = "linux") {
            say("\nNo native per-process capture on this OS: route the app to a virtual device (e.g. BlackHole) and pick it:");
            for (i, n) in audio::list_input_devices() {
                say(format!("  {i}) {n}"));
            }
        }
        prompt(source_prompt());
    }

    /// Returns false when the program should end.
    fn line(&mut self, line: Option<String>) -> bool {
        let Some(line) = line else {
            self.core.send(Command::Quit);
            return true;
        };
        match self.ask {
            Ask::InviteCode => {
                let code = line.trim().to_string();
                if code.is_empty() {
                    self.core.send(Command::Quit);
                    return true;
                }
                self.waiting_start = true;
                self.core.send(Command::Join { invite: code, options: self.join.clone().unwrap() });
                self.ask = Ask::Command;
            }
            Ask::HostSource => {
                let a = line.trim();
                if a.eq_ignore_ascii_case("q") {
                    self.core.send(Command::Quit);
                } else if a == "?" || a.is_empty() {
                    self.core.send(Command::ListApps);
                } else {
                    let mut o = self.host.clone().unwrap();
                    o.source = parse_source(a);
                    self.starting_host = true;
                    self.ask = Ask::Command;
                    self.core.send(Command::Host(o));
                }
            }
            Ask::HandoffSource => {
                let a = line.trim();
                if a.eq_ignore_ascii_case("q") || a.is_empty() {
                    self.core.send(Command::DeclineHandoff);
                    say("declined");
                } else if a == "?" {
                    self.core.send(Command::ListApps);
                    return true;
                } else {
                    self.core.send(Command::AcceptHandoff(parse_source(a)));
                }
                self.ask = Ask::Command;
                self.prompt();
            }
            Ask::StreamSource => {
                let a = line.trim();
                if a.eq_ignore_ascii_case("q") || a.is_empty() {
                    say("cancelled");
                } else if a == "?" {
                    self.core.send(Command::ListApps);
                    return true;
                } else {
                    self.core.send(Command::StartStream(parse_source(a)));
                }
                self.ask = Ask::Command;
                self.prompt();
            }
            Ask::Answer => {
                if line.trim().is_empty() {
                    self.core.send(Command::CancelInvite);
                } else {
                    self.core.send(Command::SubmitAnswer(line));
                }
                self.ask = Ask::Command;
                self.prompt();
            }
            Ask::Command => {
                if !self.command(&line) {
                    return false;
                }
                if self.ask == Ask::Command && !self.starting_host {
                    self.prompt();
                }
            }
        }
        true
    }

    fn command(&mut self, line: &str) -> bool {
        if line.trim().is_empty() {
            return true;
        }
        let s = line.trim_start();
        let s = s.strip_prefix('/').unwrap_or(s);
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.is_empty() {
            return true;
        }
        let (cmd, rest) = (parts[0].to_lowercase(), &parts[1..]);
        let num = |i: usize| rest.get(i).and_then(|v| v.parse::<u32>().ok());
        let host = self.role == Role::Host;
        match (cmd.as_str(), host) {
            ("quit" | "exit" | "q", _) => {
                self.core.send(Command::Quit);
            }
            ("playpause", _) => self.core.send(Command::PlayPause),
            ("next", _) => self.core.send(Command::NextTrack),
            ("prev" | "previous", _) => self.core.send(Command::PrevTrack),
            ("vol", _) => {
                if let Some(v) = num(0) {
                    self.core.send(Command::SetVolume(v.min(100) as u8));
                }
            }
            ("lock", true) => self.core.send(Command::SetRoomLocked(true)),
            ("unlock", true) => self.core.send(Command::SetRoomLocked(false)),
            ("newcode", true) => self.core.send(Command::RegenerateRoomCode),
            ("invite" | "i", true) => self.core.send(Command::NewInvite),
            ("peers", true) => self.core.send(Command::ListPeers),
            ("kick", true) => {
                if let Some(id) = num(0) {
                    self.core.send(Command::Kick(id));
                }
            }
            ("allow" | "deny", true) => {
                let perm = rest.get(1).and_then(|p| Permission::parse(p));
                match (num(0), perm) {
                    (Some(peer), Some(permission)) if rest.len() == 2 => self.core.send(if cmd == "allow" {
                        Command::Allow { peer, permission }
                    } else {
                        Command::Deny { peer, permission }
                    }),
                    _ => say(format!("usage: {cmd} <id> <stream|media>")),
                }
            }
            ("handoff", true) => match num(0) {
                Some(id) => self.core.send(Command::Handoff(id)),
                None => say("usage: handoff <id>   (see: peers)"),
            },
            ("status", false) => {
                self.want_status = true;
                self.core.send(Command::Status);
            }
            ("trim", false) => match rest.first().and_then(|v| v.parse::<i32>().ok()) {
                Some(ms) => self.core.send(Command::SetTrim(ms)),
                None => say("usage: /trim <ms>"),
            },
            ("stream", false) => {
                if rest.first().map(|r| r.eq_ignore_ascii_case("stop")).unwrap_or(false) {
                    self.core.send(Command::StopStream);
                } else {
                    self.ask_source(Ask::StreamSource);
                }
            }
            _ => say(if host { HOST_HELP } else { GUEST_HELP }),
        }
        true
    }

    /// Returns false when the program should end.
    fn event(&mut self, ev: Event) -> bool {
        match ev {
            Event::Hosting { app, delay_ms, monitored, note } => {
                if let Some(n) = note {
                    say(format!("({n})"));
                }
                say(format!(
                    "\nRoom open. Broadcasting ONLY: {app}   (delay {delay_ms} ms, {})",
                    if monitored { "you hear it in sync with everyone" } else { "host not monitored" }
                ));
                say(HOST_HELP);
                self.role = Role::Host;
                self.starting_host = false;
                self.ask = Ask::Command;
                self.prompt();
            }
            Event::RoomCode { code, locked } => {
                if locked {
                    say(format!(
                        "\n=== ROOM CODE: {code} [LOCKED] (type /unlock to accept joins again) ==="
                    ));
                } else {
                    say(format!("\n=== ROOM CODE: {code} (share this code with friends to join) ==="));
                }
                self.prompt();
            }
            Event::InviteReady { code, stun } => {
                say("\n=== INVITE CODE (send this one line to your friend) ===");
                say(code);
                if !stun && !self.stun {
                    say("(pure mode: works on the same LAN/VPN/IPv6 only. Friend on another network? Quit and restart BOTH sides with --stun)");
                }
                say("=== then paste the ANSWER code they send back ===");
                self.ask = Ask::Answer;
                self.prompt();
            }
            Event::AnswerReady { code } => {
                say("\n=== ANSWER CODE (send this one line back to the host) ===");
                say(code);
                say("waiting for the host to paste it ...");
            }
            Event::Connected { app } => {
                self.waiting_start = false;
                self.role = Role::Guest;
                say(format!("\nConnected. Listening to: {app}"));
                say(GUEST_HELP);
                self.ask = Ask::Command;
                self.prompt();
            }
            Event::PeerJoined { id, name } => {
                say(format!("\n[+] {name} joined (peer {id})"));
                self.prompt();
            }
            Event::PeerLeft { name, reason, .. } => {
                say(format!("\n[-] {name} left ({reason})"));
                self.prompt();
            }
            Event::Peers(list) => {
                for p in &list {
                    let mut tags = String::new();
                    if p.can_stream {
                        tags += " [stream]";
                    }
                    if p.can_media {
                        tags += " [media]";
                    }
                    say(format!("  {}: {}  [{}]{tags}", p.id, p.name, p.state));
                }
                if list.is_empty() {
                    say("  (nobody yet - type /invite)");
                }
            }
            Event::Latency(l) => {
                if std::mem::take(&mut self.want_status) {
                    let f = |v: Option<f64>| v.map(|x| format!("{x:.1}")).unwrap_or_else(|| "?".into());
                    say(format!(
                        "  app={} delay={}ms trim={}ms rtt={}ms sync-error={:+.1}ms buffered={:.0}ms resyncs={} gaps={}",
                        l.app, l.delay_ms, l.trim_ms, f(l.rtt_ms), l.sync_error_ms, l.buffered_ms, l.resyncs, l.gaps
                    ));
                }
            }
            Event::AudioLevel(_) | Event::NowPlaying(_) => {}
            Event::PermissionChanged { stream, media } => {
                let yn = |b| if b { "yes" } else { "no" };
                say(format!(
                    "\n[host] you may stream: {}, you may control play/pause: {}",
                    yn(stream),
                    yn(media)
                ));
            }
            Event::MediaResult { ok, message } => {
                say(format!("\n[host] {message}{}", if ok { "" } else { " (failed)" }));
            }
            Event::Apps(list) => {
                for a in &list {
                    say(format!("  {a}"));
                }
                if list.is_empty() && cfg!(target_os = "linux") {
                    say("  (nothing is playing audio right now)");
                }
                if matches!(self.ask, Ask::HostSource | Ask::HandoffSource | Ask::StreamSource) {
                    prompt(source_prompt());
                }
            }
            Event::HandoffRequested { from } => {
                say(format!(
                    "\n[!] {from} wants YOU to be the party host. Pick the app you will broadcast (or q to decline)."
                ));
                self.ask_source(Ask::HandoffSource);
            }
            Event::HandoffStatus(s) => {
                say(s);
                self.prompt();
            }
            Event::RoleChanged(r) => {
                self.role = r;
                self.ask = Ask::Command;
            }
            Event::Info(s) => {
                say(s);
                self.prompt();
            }
            Event::ConnectFailed { diagnosis } => {
                say(if self.waiting_start { "[!] no connection." } else { "[!] could not connect." });
                say(format!("\n{diagnosis}"));
                self.prompt();
            }
            Event::Error(e) => {
                say(format!("[!] {e}"));
                if self.waiting_start {
                    // joining failed (bad invite code): same as the Python tool, give up
                    self.core.send(Command::Quit);
                    return true;
                }
                if self.starting_host {
                    self.starting_host = false;
                    self.ask = Ask::HostSource;
                    prompt(source_prompt());
                } else if self.ask == Ask::HostSource {
                    prompt(source_prompt());
                } else if self.ask == Ask::Command || self.ask == Ask::Answer {
                    self.prompt();
                }
            }
            Event::Ended { reason } => {
                if reason != "bye" {
                    say(format!("\n[{reason}]"));
                }
                return false;
            }
        }
        true
    }
}

fn main() {
    let cli = Cli::parse();
    let (mut ui, intro) = match cli.mode {
        Mode::Devices => {
            for d in audio::list_devices() {
                say(d);
            }
            return;
        }
        Mode::Host { common, bitrate, direct, mute_host, monitor, input, name } => {
            let mut o = HostOptions::new(Source::App(String::new()), name);
            o.net = common.to_net_options();
            o.bitrate_kbps = bitrate;
            o.direct = direct;
            o.mute_host = mute_host;
            o.monitor = monitor;
            let stun = o.net.stun.is_some();
            let ui = Ui {
                core: Arc::new(spawn()),
                ask: Ask::HostSource,
                role: Role::Host,
                join: None,
                host: Some(o),
                input_dev: input,
                stun,
                want_status: false,
                waiting_start: false,
                starting_host: false,
            };
            (ui, true)
        }
        Mode::Join { common, trim, name } => {
            let mut o = JoinOptions::new(name);
            o.net = common.to_net_options();
            o.trim_ms = trim;
            let stun = o.net.stun.is_some();
            let ui = Ui {
                core: Arc::new(spawn()),
                ask: Ask::InviteCode,
                role: Role::Guest,
                join: Some(o),
                host: None,
                input_dev: None,
                stun,
                want_status: false,
                waiting_start: false,
                starting_host: false,
            };
            (ui, false)
        }
    };

    let (tx, rx) = mpsc::channel::<In>();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for l in stdin.lock().lines() {
                match l {
                    Ok(l) => {
                        if tx.send(In::Line(Some(l))).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(In::Line(None));
        });
    }
    {
        let (tx, core) = (tx.clone(), ui.core.clone());
        std::thread::spawn(move || {
            while let Some(ev) = core.recv() {
                if tx.send(In::Ev(ev)).is_err() {
                    break;
                }
            }
        });
    }
    {
        let core = ui.core.clone();
        let _ = ctrlc::set_handler(move || core.send(Command::Quit));
    }

    if intro {
        // `--input N` skips the question (device capture)
        if let Some(dev) = ui.input_dev {
            let mut o = ui.host.clone().unwrap();
            o.source = Source::Device(dev);
            ui.starting_host = true;
            ui.ask = Ask::Command;
            ui.core.send(Command::Host(o));
        } else {
            ui.ask_source(Ask::HostSource);
        }
    } else {
        prompt("Enter room code (e.g. K7M-4QP) or paste an O-... invite code: ");
    }

    while let Ok(msg) = rx.recv() {
        let keep = match msg {
            In::Line(l) => ui.line(l),
            In::Ev(e) => ui.event(e),
        };
        if !keep {
            break;
        }
    }
}
