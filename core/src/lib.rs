//! soundlane-core: serverless peer-to-peer shared listening.
//!
//! Frontends use exactly this surface:
//!
//! ```no_run
//! use soundlane_core::{spawn, Command, Event, HostOptions, Source};
//! let core = spawn();
//! core.send(Command::Host(HostOptions::new(Source::App("spotify.exe".into()), "me")));
//! while let Some(ev) = core.recv() {
//!     if let Event::Ended { .. } = ev { break; }
//! }
//! ```
//!
//! No networking or audio logic belongs in a frontend.

pub mod api;
pub mod audio;
pub mod capture;
pub mod code;
mod guest;
mod host;
pub mod media;
pub mod protocol;
mod rtc;
pub mod signal;
pub mod sync;
pub mod update;

#[cfg(test)]
mod e2e;

pub use api::*;

/// Version shown by every frontend. CI stamps it through the `SOUNDLANE_VERSION`
/// environment variable (release tag, or `<version>-<commit>` for the rolling build);
/// local builds fall back to the crate version.
pub const VERSION: &str = match option_env!("SOUNDLANE_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

use guest::Guest;
use host::Host;
use std::sync::mpsc as std_mpsc;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// Core -> frontend event sink (cheap to clone).
#[derive(Clone)]
pub struct Emitter(std_mpsc::Sender<Event>);

impl Emitter {
    pub fn emit(&self, e: Event) {
        let _ = self.0.send(e);
    }
    pub fn error(&self, s: String) {
        self.emit(Event::Error(s));
    }
}

#[doc(hidden)]
pub enum Internal {
    SwitchGuest(Arc<Guest>),
    SwitchHost(Arc<Host>),
    /// (guest address, reason)
    GuestDone(usize, String),
    /// Broker join failed before connecting; reset role to Idle so frontend can retry.
    JoinFailed(usize),
    /// Host source resolution and startup finished.
    HostReady(Arc<Host>, Event),
    HostFailed(String),
}

/// The two channel ends a frontend holds.
pub struct CoreHandle {
    cmd: std_mpsc::Sender<Command>,
    events: parking_lot::Mutex<std_mpsc::Receiver<Event>>,
}

impl CoreHandle {
    pub fn from_channels(cmd: std_mpsc::Sender<Command>, events: std_mpsc::Receiver<Event>) -> Self {
        Self { cmd, events: parking_lot::Mutex::new(events) }
    }
    pub fn send(&self, c: Command) {
        let _ = self.cmd.send(c);
    }
    /// Non-blocking.
    pub fn try_recv(&self) -> Option<Event> {
        self.events.lock().try_recv().ok()
    }
    /// Blocks. `None` once the core has shut down.
    pub fn recv(&self) -> Option<Event> {
        self.events.lock().recv().ok()
    }
    pub fn recv_timeout(&self, d: Duration) -> Option<Event> {
        self.events.lock().recv_timeout(d).ok()
    }
}

enum RoleState {
    Idle,
    Starting,
    Host(Arc<Host>),
    Guest(Arc<Guest>),
}

/// Start the real core on its own thread.
pub fn spawn() -> CoreHandle {
    let (cmd_tx, cmd_rx) = std_mpsc::channel::<Command>();
    let (ev_tx, ev_rx) = std_mpsc::channel::<Event>();
    std::thread::Builder::new()
        .name("soundlane-core".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(run(cmd_rx, Emitter(ev_tx)));
            rt.shutdown_timeout(Duration::from_millis(500));
        })
        .expect("core thread");
    CoreHandle::from_channels(cmd_tx, ev_rx)
}

async fn run(cmd_rx: std_mpsc::Receiver<Command>, ev: Emitter) {
    let (acmd_tx, mut acmd_rx) = mpsc::unbounded_channel::<Command>();
    std::thread::spawn(move || {
        for c in cmd_rx {
            if acmd_tx.send(c).is_err() {
                break;
            }
        }
    });
    let (int_tx, mut int_rx) = mpsc::unbounded_channel::<Internal>();
    let mut role = RoleState::Idle;
    let mut reason = String::from("bye");

    loop {
        tokio::select! {
            cmd = acmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                if matches!(cmd, Command::Quit) { break; }
                dispatch(cmd, &mut role, &ev, &int_tx).await;
            }
            Some(int) = int_rx.recv() => {
                match int {
                    Internal::SwitchGuest(g2) => {
                        ev.emit(Event::Info(format!(
                            "switching to the new party host: {}",
                            g2.new_host_name().unwrap_or_else(|| "?".into())
                        )));
                        retire(std::mem::replace(&mut role, RoleState::Guest(g2.clone())));
                        g2.begin_session();
                        ev.emit(Event::RoleChanged(Role::Guest));
                    }
                    Internal::SwitchHost(h) => {
                        retire(std::mem::replace(&mut role, RoleState::Idle));
                        match h.start() {
                            Ok(hosting) => {
                                role = RoleState::Host(h.clone());
                                ev.emit(hosting);
                                h.start_signalling();
                                ev.emit(Event::RoleChanged(Role::Host));
                            }
                            Err(e) => ev.error(format!("could not start hosting: {e}")),
                        }
                    }
                    Internal::GuestDone(ptr, why) => {
                        if let RoleState::Guest(g) = &role {
                            if g.ptr() == ptr {
                                reason = why;
                                break;
                            }
                        }
                    }
                    Internal::JoinFailed(ptr) => {
                        if let RoleState::Guest(g) = &role {
                            if g.ptr() == ptr {
                                role = RoleState::Idle;
                            }
                        }
                    }
                    Internal::HostReady(h, hosting) => {
                        if matches!(role, RoleState::Starting) {
                            role = RoleState::Host(h.clone());
                            ev.emit(hosting);
                            h.start_signalling();
                            ev.emit(Event::RoleChanged(Role::Host));
                        } else {
                            tokio::spawn(async move { h.shutdown(false).await });
                        }
                    }
                    Internal::HostFailed(e) => {
                        if matches!(role, RoleState::Starting) {
                            role = RoleState::Idle;
                            ev.error(e);
                        }
                    }
                }
            }
        }
    }
    match std::mem::replace(&mut role, RoleState::Idle) {
        RoleState::Host(h) => h.shutdown(true).await,
        RoleState::Guest(g) => g.close().await,
        RoleState::Idle | RoleState::Starting => {}
    }
    int_rx.close();
    while let Some(int) = int_rx.recv().await {
        if let Internal::HostReady(h, _) = int {
            tokio::spawn(async move { h.shutdown(false).await });
        }
    }
    ev.emit(Event::Ended { reason });
}

/// Tear down the previous role in the background (a quiet host waits ~1.5 s).
fn retire(old: RoleState) {
    tokio::spawn(async move {
        match old {
            RoleState::Host(h) => h.shutdown(false).await,
            RoleState::Guest(g) => g.close().await,
            RoleState::Idle | RoleState::Starting => {}
        }
    });
}

async fn dispatch(cmd: Command, role: &mut RoleState, ev: &Emitter, int_tx: &mpsc::UnboundedSender<Internal>) {
    match cmd {
        Command::ListApps => {
            let ev = ev.clone();
            tokio::spawn(async move {
                let apps = tokio::task::spawn_blocking(capture::list_apps).await.unwrap_or_default();
                ev.emit(Event::Apps(apps));
            });
        }
        Command::CheckForUpdates => {
            let ev = ev.clone();
            ev.emit(Event::Update(UpdateStatus::Checking));
            tokio::spawn(async move {
                match update::check_for_updates().await {
                    Ok(status) => ev.emit(Event::Update(status)),
                    Err(e) => ev.emit(Event::Update(UpdateStatus::Failed(e.to_string()))),
                }
            });
        }
        Command::InstallUpdate(info) => {
            let ev = ev.clone();
            tokio::spawn(async move {
                let ev_progress = ev.clone();
                if let Err(e) = update::install_update(&info, move |st| {
                    ev_progress.emit(Event::Update(st));
                })
                .await
                {
                    ev.emit(Event::Update(UpdateStatus::Failed(e.to_string())));
                }
            });
        }
        Command::Host(opts) => {
            if !matches!(role, RoleState::Idle) {
                return ev.error("a session is already running".into());
            }
            *role = RoleState::Starting;
            let ev = ev.clone();
            let tx = int_tx.clone();
            tokio::spawn(async move {
                let direct = opts.direct;
                let source = opts.source.clone();
                let resolved =
                    tokio::task::spawn_blocking(move || capture::resolve_source(&source, direct)).await;
                let (cap, note) = match resolved {
                    Ok(Ok(pair)) => pair,
                    Ok(Err(e)) => {
                        let _ = tx.send(Internal::HostFailed(e.to_string()));
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(Internal::HostFailed(format!("failed to resolve source: {e}")));
                        return;
                    }
                };
                if tx.is_closed() {
                    cap.stop();
                    return;
                }
                if let Some(n) = note {
                    ev.emit(Event::Info(n));
                }
                let h = Host::new(opts, cap, ev, tx.clone());
                match h.start() {
                    Ok(hosting) => {
                        if let Err(err) = tx.send(Internal::HostReady(h, hosting)) {
                            if let Internal::HostReady(h, _) = err.0 {
                                tokio::spawn(async move { h.shutdown(false).await });
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Internal::HostFailed(e.to_string()));
                    }
                }
            });
        }
        Command::Join { invite, options } => {
            if !matches!(role, RoleState::Idle) {
                return ev.error("a session is already running".into());
            }
            if signal::is_manual_invite(&invite) {
                let g = Guest::new(options, ev.clone(), int_tx.clone());
                *role = RoleState::Guest(g.clone());
                let ev = ev.clone();
                let tx = int_tx.clone();
                tokio::spawn(async move {
                    match g.prepare_pc(&invite).await {
                        Ok(ans) => {
                            if g.is_done() {
                                return;
                            }
                            ev.emit(Event::AnswerReady { code: ans });
                            if g.wait_connected().await {
                                g.begin_session();
                            } else if !g.is_done() {
                                let _ =
                                    tx.send(Internal::GuestDone(g.ptr(), "could not connect".into()));
                            }
                        }
                        Err(e) => {
                            if !g.is_done() {
                                ev.error(format!("bad invite code: {e}"));
                                g.close().await;
                                let _ = tx.send(Internal::JoinFailed(g.ptr()));
                            }
                        }
                    }
                });
            } else {
                let code = match signal::parse_room_code(&invite) {
                    Ok(c) => c,
                    Err(e) => {
                        ev.error(format!("bad room code: {e}"));
                        return;
                    }
                };
                let Some(signal_url) = options.net.signal.clone() else {
                    ev.error(
                        "short room codes require signalling (enable signalling or paste an O-... invite code)"
                            .into(),
                    );
                    return;
                };
                let g = Guest::new(options, ev.clone(), int_tx.clone());
                *role = RoleState::Guest(g.clone());
                let ev = ev.clone();
                let tx = int_tx.clone();
                tokio::spawn(async move {
                    match g.join_via_broker(signal_url, code).await {
                        Ok(()) => {
                            if g.wait_connected().await {
                                g.begin_session();
                            } else if !g.is_done() {
                                let _ = tx.send(Internal::GuestDone(
                                    g.ptr(),
                                    "could not connect".into(),
                                ));
                            }
                        }
                        Err(e) => {
                            if !g.is_done() {
                                ev.error(format!("could not join room: {e}"));
                                g.close().await;
                                let _ = tx.send(Internal::JoinFailed(g.ptr()));
                            }
                        }
                    }
                });
            }
        }
        other => match role {
            RoleState::Host(h) => h.handle(other).await,
            RoleState::Guest(g) => g.handle(other).await,
            RoleState::Starting => ev.error("a session is starting - please wait".into()),
            RoleState::Idle => ev.error("no session yet - host or join first".into()),
        },
    }
}
