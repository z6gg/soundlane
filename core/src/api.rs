//! The frozen public API of soundlane-core.
//!
//! Frontends (cli / gui) talk to the core ONLY through these types:
//! they send [`Command`]s in and receive [`Event`]s out over channels.
//! Frontends must never touch WebRTC or audio.
//!
//! Rules for changing this file: it goes through a pull request that every
//! frontend owner reviews. Adding a variant is fine; renaming/removing one is
//! a breaking change for everybody.

use std::fmt;

/// What the host broadcasts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// An application by name / process name / PID (`spotify.exe`, `firefox`, `1234`).
    App(String),
    /// An audio input device by index (virtual cable, BlackHole, Stereo Mix...).
    Device(u32),
}

/// Network / audio settings shared by both roles.
#[derive(Debug, Clone, Default)]
pub struct NetOptions {
    /// Public STUN server url (`stun:host:port`). `None` = pure P2P (LAN / VPN / IPv6 only).
    pub stun: Option<String>,
    /// `"url,user,pass"` (several urls separated by `|`).
    pub turn: Option<String>,
    /// Signalling broker base URL (e.g. [`DEFAULT_SIGNAL`]). `None` = manual `O-...` / `A-...` codes only.
    pub signal: Option<String>,
    /// Output device index. `None` = default device.
    pub output: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct HostOptions {
    pub net: NetOptions,
    pub source: Source,
    pub name: String,
    /// Opus kbit/s.
    pub bitrate_kbps: u32,
    /// Linux: mirror the app to the real speakers so the host hears it undelayed.
    pub direct: bool,
    /// Do not play the stream on the host.
    pub mute_host: bool,
    /// Windows: also play the delayed, synced copy on the host.
    pub monitor: bool,
}

impl HostOptions {
    pub fn new(source: Source, name: impl Into<String>) -> Self {
        Self {
            net: NetOptions::default(),
            source,
            name: name.into(),
            bitrate_kbps: 128,
            direct: false,
            mute_host: false,
            monitor: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct JoinOptions {
    pub net: NetOptions,
    pub name: String,
    /// Fine tune in ms (positive = later), e.g. Bluetooth latency.
    pub trim_ms: i32,
}

impl JoinOptions {
    pub fn new(name: impl Into<String>) -> Self {
        Self { net: NetOptions::default(), name: name.into(), trim_ms: 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Stream,
    Media,
}

impl Permission {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "stream" => Some(Self::Stream),
            "media" => Some(Self::Media),
            _ => None,
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stream => "stream",
            Self::Media => "media",
        })
    }
}

/// Frontend -> core.
#[derive(Debug, Clone)]
pub enum Command {
    // ----- start a session (first command) -----
    /// `host(app)`: open a room broadcasting `options.source`.
    Host(HostOptions),
    /// `join(invite)`: join a room from either a short room code (`K7M-4QP`) via the
    /// signalling broker or a manual `O-...` invite code. Manual invites reply with
    /// [`Event::AnswerReady`] that the user must send back to the host; short room codes
    /// connect directly to [`Event::Connected`].
    Join { invite: String, options: JoinOptions },

    // ----- host -----
    /// Lock or unlock the host's reusable short room code (stops/resumes new joins).
    SetRoomLocked(bool),
    /// Replace the host's reusable short room code with a fresh one (and unlock it).
    RegenerateRoomCode,
    /// Create one more manual invite (`InviteReady` follows).
    NewInvite,
    /// The host pastes the answer code the guest sent back.
    SubmitAnswer(String),
    /// Abandon the pending invite (empty answer).
    CancelInvite,
    Kick(u32),
    Allow { peer: u32, permission: Permission },
    Deny { peer: u32, permission: Permission },
    ListPeers,
    /// `handoff(id)`: pass the party to another peer.
    Handoff(u32),
    /// Switch the hosted audio source live without closing the room or dropping peers.
    SwitchSource(Source),
    /// Mute or unmute outgoing broadcast audio on the host without ending the room.
    SetBroadcastMuted(bool),

    // ----- guest -----
    /// Fine tune playout (ms, positive = later).
    SetTrim(i32),
    /// Start streaming your own app to the room (needs the host's permission).
    StartStream(Source),
    StopStream,
    /// Reply to [`Event::HandoffRequested`]: accept and broadcast this source.
    AcceptHandoff(Source),
    DeclineHandoff,

    // ----- both -----
    /// `set_volume(0..=100)`
    SetVolume(u8),
    /// Toggle play/pause on the host's player (host: locally; guest: needs permission).
    PlayPause,
    /// Skip to the next track on the host's player (host: locally; guest: needs permission).
    NextTrack,
    /// Skip to the previous track on the host's player (host: locally; guest: needs permission).
    PrevTrack,
    /// Emit [`Event::Latency`] now.
    Status,
    /// List apps that currently play audio ([`Event::Apps`]).
    ListApps,
    /// Check GitHub Releases for a newer version ([`Event::Update`]).
    CheckForUpdates,
    /// Download, verify, and install the given update ([`Event::Update`]).
    InstallUpdate(UpdateInfo),
    /// `quit`
    Quit,
}

/// Information about an available application update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Currently running version (`soundlane_core::VERSION`).
    pub current_version: String,
    /// Display version or build label of the new release (e.g. `v0.2.0` or `latest (9537b63)`).
    pub latest_version: String,
    /// Binary asset filename on GitHub Releases.
    pub asset_name: String,
    /// Direct download URL for the binary asset.
    pub download_url: String,
    /// Optional `SHA256SUMS.txt` asset URL for integrity verification.
    pub checksum_url: Option<String>,
    /// Release page URL on GitHub.
    pub release_url: String,
    /// Expected download size in bytes, if reported.
    pub size_bytes: Option<u64>,
    /// Short summary from release notes.
    pub notes: String,
}

/// Progress and result states for update checks and self-updating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Checking,
    UpToDate { current_version: String },
    Available(UpdateInfo),
    Downloading { downloaded: u64, total: Option<u64>, percent: u8 },
    Installing,
    ReadyToRestart { version: String },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub id: u32,
    pub name: String,
    /// Connection state text (`connected`, `connecting`...).
    pub state: String,
    pub can_stream: bool,
    pub can_media: bool,
}

/// Sync / playout health, emitted about once a second on guests and by `Status`.
#[derive(Debug, Clone, Default)]
pub struct LatencyInfo {
    pub app: String,
    pub delay_ms: i32,
    pub trim_ms: i32,
    pub rtt_ms: Option<f64>,
    pub offset_ms: Option<f64>,
    pub sync_error_ms: f64,
    pub buffered_ms: f64,
    pub resyncs: u64,
    pub gaps: u64,
    /// 20 ms audio frames received so far
    pub frames: u64,
}

/// Currently playing track metadata (from Windows SMTC or Linux MPRIS/playerctl),
/// also relayed from host to guests over the control channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub title: String,
    pub artist: String,
    /// Small JPEG/PNG cover art thumbnail bytes, if available.
    pub art: Option<Vec<u8>>,
}

/// Core -> frontend.
#[derive(Debug, Clone)]
pub enum Event {
    /// The room is open (host).
    Hosting { app: String, delay_ms: u32, monitored: bool, note: Option<String> },
    /// The host's reusable short room code is active (or updated via lock/regenerate).
    RoomCode { code: String, locked: bool },
    /// An invite code the host must send to a friend. The core now waits for [`Command::SubmitAnswer`].
    InviteReady { code: String, stun: bool },
    /// The answer code the guest must send back to the host.
    AnswerReady { code: String },
    /// Guest is connected and listening.
    Connected { app: String },
    PeerJoined { id: u32, name: String },
    PeerLeft { id: u32, name: String, reason: String },
    Peers(Vec<PeerInfo>),
    Latency(LatencyInfo),
    /// Real-time normalized audio energy level (`0.0..=1.0`) for visualizers.
    AudioLevel(f32),
    /// Currently playing track title, artist, and optional album art (`None` when unknown/cleared).
    NowPlaying(Option<TrackInfo>),
    /// The host switched the active audio source mid-session (emitted on both host and guests).
    SourceChanged { app: String },
    /// Host broadcast mute state changed.
    BroadcastMuted(bool),
    /// Your permissions changed (guest).
    PermissionChanged { stream: bool, media: bool },
    /// Result of a play/pause request.
    MediaResult { ok: bool, message: String },
    /// Apps playing audio right now.
    Apps(Vec<String>),
    /// Update check / self-update progress or result.
    Update(UpdateStatus),
    /// The host asks YOU to become host. Reply with AcceptHandoff / DeclineHandoff.
    HandoffRequested { from: String },
    /// Progress text of a handoff.
    HandoffStatus(String),
    /// Your role changed (after a successful handoff).
    RoleChanged(Role),
    /// Informational line.
    Info(String),
    /// Could not connect; contains the human readable diagnosis.
    ConnectFailed { diagnosis: String },
    Error(String),
    /// The session is over; the core is shutting down.
    Ended { reason: String },
}

/// Public STUN server used by `--stun` when no url is given.
pub const DEFAULT_STUN: &str = "stun:stun.l.google.com:19302";

/// Default public signalling broker used for short reusable room codes (`XXX-XXX`).
pub const DEFAULT_SIGNAL: &str = "https://ntfy.sh";
