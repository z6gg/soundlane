use crate::apps::{describe_app, AppDescriptor};
use crate::config::{default_system_name, GuiConfig};
use soundlane_core::api::{
    Command, Event, HostOptions, JoinOptions, LatencyInfo, NetOptions, PeerInfo, Permission, Role,
    Source, TrackInfo, UpdateInfo, UpdateStatus,
};

pub const WAVE_BAR_COUNT: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Welcome = 0,
    HostSetup = 1,
    JoinSetup = 2,
    Starting = 3,
    ExchangeHost = 4,
    ExchangeGuest = 5,
    Dashboard = 6,
    Ended = 7,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModalKind {
    None,
    AddInvite,
    ConfirmKick { peer_id: u32, peer_name: String },
    ConfirmLeave,
    ConfirmClose,
    SwitchApp,
    ConfirmHandoff { peer_id: u32, peer_name: String },
    IncomingHandoff { from: String },
}

impl ModalKind {
    pub fn id(&self) -> i32 {
        match self {
            Self::None => 0,
            Self::AddInvite => 1,
            Self::ConfirmKick { .. } => 2,
            Self::ConfirmLeave => 3,
            Self::ConfirmClose => 4,
            Self::SwitchApp => 5,
            Self::ConfirmHandoff { .. } => 6,
            Self::IncomingHandoff { .. } => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info = 0,
    Success = 1,
    Warning = 2,
    Error = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub ticks_remaining: u32,
}

impl Toast {
    const DEFAULT_TICKS: u32 = 260;

    pub fn new(text: impl Into<String>, kind: ToastKind) -> Self {
        Self {
            text: text.into(),
            kind,
            ticks_remaining: Self::DEFAULT_TICKS,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Out {
    Core(Command),
    CopyClipboard(String),
    SaveConfig(GuiConfig),
    RespawnCore,
    RestartApp,
    ExitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle = 0,
    Checking = 1,
    Available = 2,
    Downloading = 3,
    Installing = 4,
    ReadyToRestart = 5,
    Failed = 6,
}

pub fn parse_source(raw: &str) -> Option<Source> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("device:") {
        let idx = rest.trim().parse::<u32>().ok()?;
        return Some(Source::Device(idx));
    }
    Some(Source::App(trimmed.to_string()))
}

pub fn short_code_preview(code: &str) -> String {
    let trimmed = code.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 24 {
        return trimmed.to_string();
    }
    let head: String = chars[..12].iter().collect();
    let tail: String = chars[chars.len() - 8..].iter().collect();
    format!("{head}…{tail}")
}

/// Maps a raw linear `AudioLevel` (`0.0..=1.0`) to a perceptually balanced waveform energy.
/// Gently lifts moderate listening volumes while gating silence and keeping loud tracks dynamic.
pub fn shape_audio_energy(raw_level: f32) -> f32 {
    const NOISE_FLOOR: f32 = 0.008;
    let raw = raw_level.clamp(0.0, 1.0);
    if raw <= NOISE_FLOOR {
        return 0.0;
    }
    let normalized = (raw - NOISE_FLOOR) / (1.0 - NOISE_FLOOR);
    normalized.powf(0.75).clamp(0.0, 1.0)
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn strip_trailing_parenthetical(s: &str) -> &str {
    let trimmed = s.trim();
    if let Some(without_close) = trimmed.strip_suffix(')') {
        if let Some(open_idx) = without_close.rfind('(') {
            let head = without_close[..open_idx].trim();
            if !head.is_empty() {
                return head;
            }
        }
    }
    trimmed
}

enum MediaActionKind {
    PlayPause,
    NextTrack,
    PrevTrack,
}

fn classify_media_action(lower: &str) -> Option<MediaActionKind> {
    if lower.contains("play/pause") || lower.contains("play-pause") {
        Some(MediaActionKind::PlayPause)
    } else if lower.contains("next track") || lower.contains("to next") {
        Some(MediaActionKind::NextTrack)
    } else if lower.contains("previous track") || lower.contains("to previous") {
        Some(MediaActionKind::PrevTrack)
    } else {
        None
    }
}

fn prettify_media_failure(raw: &str, on_host: bool) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("permission") {
        return Some("Ask the host to enable Media control".into());
    }
    if lower.contains("playerctl") && lower.contains("not installed") {
        return Some(if on_host {
            "Host needs playerctl for media controls".into()
        } else {
            "Install playerctl for media controls".into()
        });
    }
    if lower.contains("no controllable media player") {
        return Some(if on_host {
            "No media player found on host".into()
        } else {
            "No media player found".into()
        });
    }
    if lower.contains("not supported") {
        return Some(if on_host {
            "Media controls aren't supported on host".into()
        } else {
            "Media controls aren't supported on this OS".into()
        });
    }
    if lower.contains("media control failed") {
        return Some("Media control failed".into());
    }
    None
}

pub fn prettify_media_result(ok: bool, raw: &str) -> (String, ToastKind) {
    let cleaned = strip_trailing_parenthetical(raw);
    let lower = cleaned.to_ascii_lowercase();

    if !ok {
        let msg = prettify_media_failure(&lower, true).unwrap_or_else(|| {
            if cleaned.is_empty() {
                "Media control failed".into()
            } else {
                capitalize_first(cleaned)
            }
        });
        return (msg, ToastKind::Warning);
    }

    if let Some(fail) = prettify_media_failure(&lower, true) {
        return (fail, ToastKind::Warning);
    }

    let msg = match classify_media_action(&lower) {
        Some(MediaActionKind::PlayPause) => "Toggled play/pause".into(),
        Some(MediaActionKind::NextTrack) => "Skipped to next track".into(),
        Some(MediaActionKind::PrevTrack) => "Skipped to previous track".into(),
        None => {
            if cleaned.is_empty() {
                "Media control sent".into()
            } else {
                capitalize_first(cleaned)
            }
        }
    };
    (msg, ToastKind::Success)
}

pub fn prettify_info_toast(raw: &str) -> (String, ToastKind) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("[media]") {
        let body = rest.trim();
        let (actor, payload) = match body.split_once(": ") {
            Some((name, msg)) if !name.trim().is_empty() => (Some(name.trim()), msg.trim()),
            _ => (None, body),
        };
        let cleaned = strip_trailing_parenthetical(payload);
        let lower = cleaned.to_ascii_lowercase();

        if let Some(fail) = prettify_media_failure(&lower, false) {
            let msg = match actor {
                Some(peer) => format!("{peer}: {fail}"),
                None => fail,
            };
            return (msg, ToastKind::Warning);
        }

        if let Some(action) = classify_media_action(&lower) {
            return match actor {
                Some(peer) => {
                    let verb = match action {
                        MediaActionKind::PlayPause => "toggled play/pause",
                        MediaActionKind::NextTrack => "skipped to next track",
                        MediaActionKind::PrevTrack => "skipped to previous track",
                    };
                    (format!("{peer} {verb}"), ToastKind::Info)
                }
                None => {
                    let text = match action {
                        MediaActionKind::PlayPause => "Toggled play/pause",
                        MediaActionKind::NextTrack => "Skipped to next track",
                        MediaActionKind::PrevTrack => "Skipped to previous track",
                    };
                    (text.into(), ToastKind::Success)
                }
            };
        }

        let fallback = if cleaned.is_empty() {
            "Media control sent".into()
        } else {
            capitalize_first(cleaned)
        };
        let msg = match actor {
            Some(peer) => format!("{peer}: {fallback}"),
            None => fallback,
        };
        return (msg, ToastKind::Info);
    }

    if let Some(rest) = trimmed.strip_prefix("asked the host for ") {
        let what = rest.trim().trim_end_matches('.').trim();
        let lower = what.to_ascii_lowercase();
        let msg = match classify_media_action(&lower) {
            Some(MediaActionKind::PlayPause) => "Requesting play/pause…".into(),
            Some(MediaActionKind::NextTrack) => "Requesting next track…".into(),
            Some(MediaActionKind::PrevTrack) => "Requesting previous track…".into(),
            None if !what.is_empty() => format!("Requesting {what}…"),
            None => "Sending media request…".into(),
        };
        return (msg, ToastKind::Info);
    }

    if let Some(rest) = trimmed.strip_prefix("switching to the new party host:") {
        let host_name = rest.trim();
        let msg = if host_name.is_empty() || host_name == "?" {
            "Switching to new host…".into()
        } else {
            format!("Switching to {host_name} as host…")
        };
        return (msg, ToastKind::Info);
    }

    (raw.to_string(), ToastKind::Info)
}

pub fn prettify_handoff_status(raw: &str) -> (String, ToastKind, bool) {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    if lower.starts_with("asking ") {
        let cleaned = strip_trailing_parenthetical(trimmed);
        let name = cleaned
            .strip_prefix("asking ")
            .and_then(|r| r.split(" to become").next())
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let msg = match name {
            Some(n) => format!("Waiting for {n} to accept…"),
            None => "Waiting for guest to accept…".into(),
        };
        return (msg, ToastKind::Info, true);
    }

    if let Some(name) = trimmed.strip_suffix(" declined") {
        let name = name.trim();
        let msg = if name.is_empty() {
            "Host handoff declined".into()
        } else {
            format!("{name} declined host handoff")
        };
        return (msg, ToastKind::Warning, false);
    }

    if lower == "declined" {
        return ("Declined host handoff".into(), ToastKind::Info, false);
    }

    if lower.contains("still the host") {
        return (
            "Host handoff cancelled — you're still host".into(),
            ToastKind::Warning,
            false,
        );
    }

    if lower.contains("cancelled") {
        return ("Host handoff cancelled".into(), ToastKind::Warning, false);
    }

    if lower.contains("you are now the party host") {
        return ("You're now the host".into(), ToastKind::Success, false);
    }

    if let Some(rest) = trimmed.strip_prefix("handoff done:") {
        let cleaned = rest.trim();
        let name = cleaned
            .strip_suffix(" is now the party host")
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let msg = match name {
            Some(n) => format!("{n} is now the host"),
            None => "Host handoff complete".into(),
        };
        return (msg, ToastKind::Success, false);
    }

    if lower.starts_with("handoff done") {
        return ("Host handoff complete".into(), ToastKind::Success, false);
    }

    (capitalize_first(trimmed), ToastKind::Info, false)
}

pub struct GuiState {
    pub mock: bool,
    pub stun: Option<String>,
    pub signal: Option<String>,
    pub room_code: String,
    pub room_locked: bool,
    pub room_code_copied_ticks: u32,
    pub screen: Screen,
    pub starting_from_host: bool,
    pub starting_message: String,
    pub ended_reason: String,

    pub role: Option<Role>,
    pub display_name: String,

    // Host setup
    pub apps: Vec<String>,
    pub selected_app_idx: i32,
    pub host_source_text: String,
    pub host_bitrate: String,
    pub host_mute: bool,
    pub host_monitor: bool,
    pub host_direct: bool,
    pub host_advanced_open: bool,
    pub host_error: Option<String>,

    // Join setup
    pub join_invite_code: String,
    pub join_trim_ms: i32,
    pub join_error: Option<String>,

    // Exchange / Add invite
    pub invite_code: String,
    pub invite_stun: bool,
    pub host_answer_input: String,
    pub answer_code: String,
    pub exchange_error: Option<String>,
    pub code_copied_ticks: u32,

    // Dashboard
    pub sync_drawer_open: bool,
    pub active_app: String,
    pub host_monitored: bool,
    pub broadcast_muted: bool,
    pub track: Option<TrackInfo>,
    pub delay_ms: u32,
    pub volume: u8,
    pub trim_ms: i32,
    pub can_media: bool,
    pub can_stream: bool,
    pub peers: Vec<PeerInfo>,
    pub latency: Option<LatencyInfo>,

    // Live Switch App modal
    pub switch_source_text: String,
    pub switch_selected_idx: i32,
    pub switch_error: Option<String>,

    // Host Handoff state
    pub handoff_pending: bool,
    pub handoff_target_name: String,
    pub handoff_source_text: String,
    pub handoff_selected_idx: i32,
    pub handoff_error: Option<String>,

    // Real sound-reactive waveform state
    pub audio_level: f32,
    pub audio_stale_ticks: u8,
    pub audio_avg: f32,
    pub audio_sustained: f32,
    pub audio_prev_energy: f32,
    pub audio_flux: f32,
    pub wave_bars: [f32; WAVE_BAR_COUNT],
    pub live_wave_bar: f32,
    pub wave_tick: u32,

    pub modal: ModalKind,
    pub toast: Option<Toast>,
    /// Debounced disk-save countdown (~450ms after volume drag stops).
    pub config_save_ticks: u32,

    // Dirty flags so Slint VecModels / decoded cover art are only updated when data changes.
    pub dirty_apps: bool,
    pub dirty_peers: bool,
    pub dirty_track: bool,

    // Self-update state
    pub update_phase: UpdatePhase,
    pub update_info: Option<UpdateInfo>,
    pub update_label: String,
    pub update_progress: i32,
    pub manual_update_check: bool,
}

impl GuiState {
    pub fn new(
        config: GuiConfig,
        cli_name: Option<String>,
        stun: Option<String>,
        mock: bool,
    ) -> Self {
        let config = config.sanitized();
        let display_name = cli_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(config.display_name)
            .unwrap_or_else(default_system_name);

        Self {
            mock,
            stun,
            signal: None,
            room_code: String::new(),
            room_locked: false,
            room_code_copied_ticks: 0,
            screen: Screen::Welcome,
            starting_from_host: true,
            starting_message: String::new(),
            ended_reason: String::new(),
            role: None,
            display_name,
            apps: Vec::new(),
            selected_app_idx: -1,
            host_source_text: String::new(),
            host_bitrate: "128".to_string(),
            host_mute: false,
            host_monitor: false,
            host_direct: false,
            host_advanced_open: false,
            host_error: None,
            join_invite_code: String::new(),
            join_trim_ms: config.trim_ms,
            join_error: None,
            invite_code: String::new(),
            invite_stun: false,
            host_answer_input: String::new(),
            answer_code: String::new(),
            exchange_error: None,
            code_copied_ticks: 0,
            sync_drawer_open: false,
            active_app: String::new(),
            host_monitored: false,
            broadcast_muted: false,
            track: None,
            delay_ms: 400,
            volume: config.volume,
            trim_ms: config.trim_ms,
            can_media: false,
            can_stream: false,
            peers: Vec::new(),
            latency: None,
            switch_source_text: String::new(),
            switch_selected_idx: -1,
            switch_error: None,
            handoff_pending: false,
            handoff_target_name: String::new(),
            handoff_source_text: String::new(),
            handoff_selected_idx: -1,
            handoff_error: None,
            audio_level: 0.0,
            audio_stale_ticks: 0,
            audio_avg: 0.0,
            audio_sustained: 0.0,
            audio_prev_energy: 0.0,
            audio_flux: 0.0,
            wave_bars: [0.08; WAVE_BAR_COUNT],
            live_wave_bar: 0.08,
            wave_tick: 0,
            modal: ModalKind::None,
            toast: None,
            config_save_ticks: 0,
            update_phase: UpdatePhase::Idle,
            update_info: None,
            update_label: String::new(),
            update_progress: 0,
            manual_update_check: false,
            dirty_apps: true,
            dirty_peers: true,
            dirty_track: true,
        }
    }

    pub fn with_signal(mut self, signal: Option<String>) -> Self {
        self.signal = signal;
        self
    }

    pub fn active_app_descriptor(&self) -> AppDescriptor {
        describe_app(&self.active_app)
    }

    pub fn code_recently_copied(&self) -> bool {
        self.code_copied_ticks > 0
    }

    pub fn room_code_recently_copied(&self) -> bool {
        self.room_code_copied_ticks > 0
    }

    pub fn snapshot_config(&self) -> GuiConfig {
        GuiConfig {
            display_name: Some(self.display_name.clone()),
            volume: self.volume,
            trim_ms: self.trim_ms,
        }
        .sanitized()
    }

    pub fn is_session_active(&self) -> bool {
        matches!(
            self.screen,
            Screen::Starting | Screen::ExchangeHost | Screen::ExchangeGuest | Screen::Dashboard
        )
    }

    pub fn is_host(&self) -> bool {
        self.role == Some(Role::Host)
    }

    pub fn can_use_media_controls(&self) -> bool {
        self.is_host() || self.can_media
    }

    pub fn set_toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast::new(text, kind));
    }

    fn reset_session_fields(&mut self) {
        self.role = None;
        self.starting_message.clear();
        self.ended_reason.clear();
        self.invite_code.clear();
        self.invite_stun = false;
        self.host_answer_input.clear();
        self.answer_code.clear();
        self.exchange_error = None;
        self.code_copied_ticks = 0;
        self.room_code.clear();
        self.room_locked = false;
        self.room_code_copied_ticks = 0;
        self.host_error = None;
        self.join_error = None;
        self.sync_drawer_open = false;
        self.active_app.clear();
        self.host_monitored = false;
        self.broadcast_muted = false;
        self.track = None;
        self.switch_source_text.clear();
        self.switch_selected_idx = -1;
        self.switch_error = None;
        self.handoff_pending = false;
        self.handoff_target_name.clear();
        self.handoff_source_text.clear();
        self.handoff_selected_idx = -1;
        self.handoff_error = None;
        self.can_media = false;
        self.can_stream = false;
        self.peers.clear();
        self.latency = None;
        self.audio_level = 0.0;
        self.audio_stale_ticks = 0;
        self.audio_avg = 0.0;
        self.audio_sustained = 0.0;
        self.audio_prev_energy = 0.0;
        self.audio_flux = 0.0;
        self.wave_bars = [0.08; WAVE_BAR_COUNT];
        self.live_wave_bar = 0.08;
        self.modal = ModalKind::None;
        self.dirty_peers = true;
        self.dirty_track = true;
    }

    pub fn open_host_setup(&mut self) -> Vec<Out> {
        self.host_error = None;
        self.screen = Screen::HostSetup;
        vec![
            Out::SaveConfig(self.snapshot_config()),
            Out::Core(Command::ListApps),
        ]
    }

    pub fn open_join_setup(&mut self) -> Vec<Out> {
        self.join_error = None;
        self.join_trim_ms = self.trim_ms;
        self.screen = Screen::JoinSetup;
        vec![Out::SaveConfig(self.snapshot_config())]
    }

    pub fn back_to_welcome(&mut self) {
        self.host_error = None;
        self.join_error = None;
        self.screen = Screen::Welcome;
    }

    pub fn refresh_apps(&mut self) -> Vec<Out> {
        vec![Out::Core(Command::ListApps)]
    }

    pub fn select_app(&mut self, idx: i32) {
        if idx >= 0 && (idx as usize) < self.apps.len() {
            self.selected_app_idx = idx;
            self.host_source_text = self.apps[idx as usize].clone();
            self.host_error = None;
        }
    }

    pub fn set_host_source_text(&mut self, text: String) {
        self.host_source_text = text;
        self.selected_app_idx = self
            .apps
            .iter()
            .position(|a| a == self.host_source_text.trim())
            .map(|i| i as i32)
            .unwrap_or(-1);
        self.host_error = None;
    }

    pub fn submit_host(&mut self) -> Vec<Out> {
        let source_raw = if !self.host_source_text.trim().is_empty() {
            self.host_source_text.clone()
        } else if self.selected_app_idx >= 0 && (self.selected_app_idx as usize) < self.apps.len() {
            self.apps[self.selected_app_idx as usize].clone()
        } else {
            String::new()
        };

        let Some(source) = parse_source(&source_raw) else {
            self.host_error =
                Some("Pick a playing app or enter a process name, PID, or device:<index>.".into());
            return Vec::new();
        };

        let bitrate = match self.host_bitrate.trim().parse::<u32>() {
            Ok(b) if (16..=510).contains(&b) => b,
            _ => {
                self.host_error = Some("Bitrate must be between 16 and 510 kbps.".into());
                return Vec::new();
            }
        };

        let name = self.effective_name();
        let mut opts = HostOptions::new(source, name);
        opts.net = NetOptions {
            stun: self.stun.clone(),
            signal: self.signal.clone(),
            ..NetOptions::default()
        };
        opts.bitrate_kbps = bitrate;
        opts.mute_host = self.host_mute;
        opts.monitor = self.host_monitor;
        opts.direct = self.host_direct;

        self.host_error = None;
        self.starting_from_host = true;
        self.starting_message = "Starting room...".into();
        self.screen = Screen::Starting;

        vec![
            Out::SaveConfig(self.snapshot_config()),
            Out::Core(Command::Host(opts)),
        ]
    }

    pub fn adjust_join_trim(&mut self, delta_ms: i32) {
        self.join_trim_ms = (self.join_trim_ms + delta_ms).clamp(-2000, 2000);
        self.trim_ms = self.join_trim_ms;
    }

    pub fn submit_join(&mut self) -> Vec<Out> {
        let invite = self.join_invite_code.trim().to_string();
        if invite.is_empty() {
            self.join_error = Some("Paste an invite code from the host first.".into());
            return Vec::new();
        }

        let name = self.effective_name();
        let mut opts = JoinOptions::new(name);
        opts.net = NetOptions {
            stun: self.stun.clone(),
            signal: self.signal.clone(),
            ..NetOptions::default()
        };
        opts.trim_ms = self.join_trim_ms;
        self.trim_ms = self.join_trim_ms;

        self.join_error = None;
        self.starting_from_host = false;
        self.starting_message = if soundlane_core::signal::is_manual_invite(&invite) {
            "Creating reply code...".into()
        } else {
            "Joining room...".into()
        };
        self.screen = Screen::Starting;

        vec![
            Out::SaveConfig(self.snapshot_config()),
            Out::Core(Command::Join {
                invite,
                options: opts,
            }),
        ]
    }

    pub fn submit_answer(&mut self) -> Vec<Out> {
        let answer = self.host_answer_input.trim().to_string();
        if answer.is_empty() {
            self.exchange_error = Some("Paste your friend's reply code first.".into());
            return Vec::new();
        }
        self.exchange_error = None;
        vec![Out::Core(Command::SubmitAnswer(answer))]
    }

    pub fn cancel_exchange(&mut self) -> Vec<Out> {
        if self.screen == Screen::Dashboard && self.modal == ModalKind::AddInvite {
            self.modal = ModalKind::None;
            self.invite_code.clear();
            self.host_answer_input.clear();
            self.exchange_error = None;
            self.code_copied_ticks = 0;
            return vec![Out::Core(Command::CancelInvite)];
        }

        self.reset_session_fields();
        self.screen = Screen::Welcome;
        vec![Out::Core(Command::Quit), Out::RespawnCore]
    }

    pub fn copy_active_code(&mut self) -> Vec<Out> {
        let code = match self.screen {
            Screen::ExchangeGuest => self.answer_code.clone(),
            _ => self.invite_code.clone(),
        };
        if code.is_empty() {
            self.set_toast("No code available yet", ToastKind::Warning);
            return Vec::new();
        }
        self.code_copied_ticks = 120;
        vec![Out::CopyClipboard(code)]
    }

    pub fn copy_room_code(&mut self) -> Vec<Out> {
        if self.room_code.is_empty() {
            self.set_toast("No room code yet", ToastKind::Warning);
            return Vec::new();
        }
        self.room_code_copied_ticks = 120;
        self.set_toast(format!("Copied {}", self.room_code), ToastKind::Success);
        vec![Out::CopyClipboard(self.room_code.clone())]
    }

    pub fn toggle_room_lock(&mut self) -> Vec<Out> {
        if self.room_code.is_empty() {
            return Vec::new();
        }
        vec![Out::Core(Command::SetRoomLocked(!self.room_locked))]
    }

    pub fn regenerate_room_code(&mut self) -> Vec<Out> {
        if self.signal.is_none() {
            return Vec::new();
        }
        vec![Out::Core(Command::RegenerateRoomCode)]
    }

    pub fn check_for_updates(&mut self, manual: bool) -> Vec<Out> {
        if matches!(
            self.update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Installing
        ) {
            return Vec::new();
        }
        self.manual_update_check = manual;
        self.update_phase = UpdatePhase::Checking;
        vec![Out::Core(Command::CheckForUpdates)]
    }

    pub fn install_update(&mut self) -> Vec<Out> {
        let Some(info) = self.update_info.clone() else {
            return Vec::new();
        };
        if matches!(
            self.update_phase,
            UpdatePhase::Downloading | UpdatePhase::Installing
        ) {
            return Vec::new();
        }
        self.manual_update_check = true;
        self.update_phase = UpdatePhase::Downloading;
        self.update_progress = 0;
        vec![Out::Core(Command::InstallUpdate(info))]
    }

    pub fn restart_after_update(&mut self) -> Vec<Out> {
        if self.update_phase != UpdatePhase::ReadyToRestart {
            return Vec::new();
        }
        vec![
            Out::SaveConfig(self.snapshot_config()),
            Out::Core(Command::Quit),
            Out::RestartApp,
        ]
    }

    pub fn toggle_sync_drawer(&mut self) -> Vec<Out> {
        self.sync_drawer_open = !self.sync_drawer_open;
        if self.sync_drawer_open {
            vec![Out::Core(Command::Status)]
        } else {
            Vec::new()
        }
    }

    pub fn set_volume(&mut self, vol: i32) -> Vec<Out> {
        let clamped = vol.clamp(0, 100) as u8;
        if clamped == self.volume {
            return Vec::new();
        }
        self.volume = clamped;
        // Debounce config disk write so dragging never blocks the UI thread
        self.config_save_ticks = 28;
        let mut outs = Vec::new();
        if self.is_session_active() {
            outs.push(Out::Core(Command::SetVolume(clamped)));
        }
        outs
    }

    pub fn flush_debounced_save(&mut self) -> Vec<Out> {
        if self.config_save_ticks > 0 {
            self.config_save_ticks -= 1;
            if self.config_save_ticks == 0 {
                return vec![Out::SaveConfig(self.snapshot_config())];
            }
        }
        Vec::new()
    }

    pub fn play_pause(&mut self) -> Vec<Out> {
        if !self.can_use_media_controls() {
            self.set_toast("Ask the host to enable Media control", ToastKind::Warning);
            return Vec::new();
        }
        vec![Out::Core(Command::PlayPause)]
    }

    pub fn next_track(&mut self) -> Vec<Out> {
        if !self.can_use_media_controls() {
            self.set_toast("Ask the host to enable Media control", ToastKind::Warning);
            return Vec::new();
        }
        vec![Out::Core(Command::NextTrack)]
    }

    pub fn prev_track(&mut self) -> Vec<Out> {
        if !self.can_use_media_controls() {
            self.set_toast("Ask the host to enable Media control", ToastKind::Warning);
            return Vec::new();
        }
        vec![Out::Core(Command::PrevTrack)]
    }

    pub fn adjust_trim(&mut self, delta_ms: i32) -> Vec<Out> {
        let next = (self.trim_ms + delta_ms).clamp(-2000, 2000);
        self.trim_ms = next;
        self.join_trim_ms = next;
        let mut outs = vec![Out::SaveConfig(self.snapshot_config())];
        if self.screen == Screen::Dashboard && !self.is_host() {
            outs.push(Out::Core(Command::SetTrim(next)));
            outs.push(Out::Core(Command::Status));
        }
        outs
    }

    pub fn refresh_sync(&mut self) -> Vec<Out> {
        vec![Out::Core(Command::Status)]
    }

    pub fn open_add_invite(&mut self) -> Vec<Out> {
        if !self.is_host() {
            return Vec::new();
        }
        self.invite_code.clear();
        self.host_answer_input.clear();
        self.exchange_error = None;
        self.code_copied_ticks = 0;
        self.modal = ModalKind::AddInvite;
        vec![Out::Core(Command::NewInvite)]
    }

    pub fn open_switch_app(&mut self) -> Vec<Out> {
        if !self.is_host() {
            return Vec::new();
        }
        self.switch_source_text = self.active_app.clone();
        self.switch_selected_idx = self
            .apps
            .iter()
            .position(|a| a.eq_ignore_ascii_case(self.switch_source_text.trim()))
            .map(|i| i as i32)
            .unwrap_or(-1);
        self.switch_error = None;
        self.modal = ModalKind::SwitchApp;
        vec![Out::Core(Command::ListApps)]
    }

    pub fn select_switch_app(&mut self, index: i32) {
        if index >= 0 {
            if let Some(app) = self.apps.get(index as usize) {
                self.switch_selected_idx = index;
                self.switch_source_text = app.clone();
                self.switch_error = None;
            }
        }
    }

    pub fn set_switch_source_text(&mut self, text: String) {
        self.switch_source_text = text;
        self.switch_error = None;
        self.switch_selected_idx = self
            .apps
            .iter()
            .position(|a| a.eq_ignore_ascii_case(self.switch_source_text.trim()))
            .map(|i| i as i32)
            .unwrap_or(-1);
    }

    pub fn submit_switch_app(&mut self) -> Vec<Out> {
        if !self.is_host() {
            return Vec::new();
        }
        let Some(source) = parse_source(&self.switch_source_text) else {
            self.switch_error = Some("Pick an app or enter a source (e.g. spotify.exe)".into());
            return Vec::new();
        };
        self.switch_error = None;
        vec![Out::Core(Command::SwitchSource(source))]
    }

    pub fn toggle_broadcast_mute(&mut self) -> Vec<Out> {
        if !self.is_host() {
            return Vec::new();
        }
        let next = !self.broadcast_muted;
        self.broadcast_muted = next;
        if next {
            self.audio_level = 0.0;
            self.audio_sustained = 0.0;
            self.audio_flux = 0.0;
            self.audio_prev_energy = 0.0;
        }
        vec![Out::Core(Command::SetBroadcastMuted(next))]
    }

    pub fn toggle_peer_media(&mut self, peer_id: u32) -> Vec<Out> {
        if !self.is_host() {
            return Vec::new();
        }
        let Some(peer) = self.peers.iter_mut().find(|p| p.id == peer_id) else {
            return Vec::new();
        };
        let next = !peer.can_media;
        peer.can_media = next;
        self.dirty_peers = true;

        let cmd = if next {
            Command::Allow {
                peer: peer_id,
                permission: Permission::Media,
            }
        } else {
            Command::Deny {
                peer: peer_id,
                permission: Permission::Media,
            }
        };
        vec![Out::Core(cmd), Out::Core(Command::ListPeers)]
    }

    pub fn request_kick(&mut self, peer_id: u32) {
        if !self.is_host() {
            return;
        }
        if let Some(peer) = self.peers.iter().find(|p| p.id == peer_id) {
            self.modal = ModalKind::ConfirmKick {
                peer_id,
                peer_name: peer.name.clone(),
            };
        }
    }

    pub fn confirm_kick(&mut self) -> Vec<Out> {
        if let ModalKind::ConfirmKick { peer_id, .. } = self.modal.clone() {
            self.modal = ModalKind::None;
            return vec![Out::Core(Command::Kick(peer_id))];
        }
        Vec::new()
    }

    pub fn request_handoff(&mut self, peer_id: u32) {
        if !self.is_host() || self.handoff_pending {
            return;
        }
        if let Some(peer) = self.peers.iter().find(|p| p.id == peer_id) {
            self.modal = ModalKind::ConfirmHandoff {
                peer_id,
                peer_name: peer.name.clone(),
            };
        }
    }

    pub fn confirm_handoff(&mut self) -> Vec<Out> {
        if !self.is_host() || self.handoff_pending {
            return Vec::new();
        }
        if let ModalKind::ConfirmHandoff { peer_id, peer_name } = self.modal.clone() {
            self.modal = ModalKind::None;
            self.handoff_pending = true;
            self.handoff_target_name = peer_name.clone();
            self.set_toast(
                format!("Waiting for {peer_name} to accept…"),
                ToastKind::Info,
            );
            return vec![Out::Core(Command::Handoff(peer_id))];
        }
        Vec::new()
    }

    pub fn select_handoff_app(&mut self, index: i32) {
        if index >= 0 {
            if let Some(app) = self.apps.get(index as usize) {
                self.handoff_selected_idx = index;
                self.handoff_source_text = app.clone();
                self.handoff_error = None;
            }
        }
    }

    pub fn set_handoff_source_text(&mut self, text: String) {
        self.handoff_source_text = text;
        self.handoff_error = None;
        self.handoff_selected_idx = self
            .apps
            .iter()
            .position(|a| a.eq_ignore_ascii_case(self.handoff_source_text.trim()))
            .map(|i| i as i32)
            .unwrap_or(-1);
    }

    pub fn accept_handoff(&mut self) -> Vec<Out> {
        if !matches!(self.modal, ModalKind::IncomingHandoff { .. }) || self.handoff_pending {
            return Vec::new();
        }
        let Some(source) = parse_source(&self.handoff_source_text) else {
            self.handoff_error = Some("Pick an app or enter a source (e.g. spotify.exe)".into());
            return Vec::new();
        };
        self.handoff_error = None;
        self.handoff_pending = true;
        self.set_toast("Switching host…", ToastKind::Info);
        vec![Out::Core(Command::AcceptHandoff(source))]
    }

    pub fn decline_handoff(&mut self) -> Vec<Out> {
        if !matches!(self.modal, ModalKind::IncomingHandoff { .. }) || self.handoff_pending {
            return Vec::new();
        }
        self.modal = ModalKind::None;
        self.handoff_error = None;
        vec![Out::Core(Command::DeclineHandoff)]
    }

    pub fn request_leave(&mut self) {
        if self.is_session_active() {
            self.modal = ModalKind::ConfirmLeave;
        }
    }

    pub fn confirm_leave(&mut self) -> Vec<Out> {
        self.modal = ModalKind::None;
        vec![
            Out::SaveConfig(self.snapshot_config()),
            Out::Core(Command::Quit),
        ]
    }

    /// Returns `(allow_immediate_close, side_effects)`.
    pub fn request_close(&mut self) -> (bool, Vec<Out>) {
        if self.is_session_active() {
            self.modal = ModalKind::ConfirmClose;
            (false, Vec::new())
        } else {
            (true, vec![Out::SaveConfig(self.snapshot_config())])
        }
    }

    pub fn confirm_close(&mut self) -> Vec<Out> {
        self.modal = ModalKind::None;
        vec![
            Out::SaveConfig(self.snapshot_config()),
            Out::Core(Command::Quit),
            Out::ExitApp,
        ]
    }

    pub fn close_modal(&mut self) -> Vec<Out> {
        if self.modal == ModalKind::AddInvite {
            self.modal = ModalKind::None;
            self.invite_code.clear();
            self.host_answer_input.clear();
            self.exchange_error = None;
            self.code_copied_ticks = 0;
            return vec![Out::Core(Command::CancelInvite)];
        }
        if matches!(self.modal, ModalKind::IncomingHandoff { .. }) {
            if self.handoff_pending {
                return Vec::new();
            }
            return self.decline_handoff();
        }
        self.modal = ModalKind::None;
        Vec::new()
    }

    pub fn return_to_welcome_from_ended(&mut self) -> Vec<Out> {
        self.reset_session_fields();
        self.screen = Screen::Welcome;
        vec![Out::RespawnCore]
    }

    /// Runs every ~16ms (~60Hz): updates toast TTL, copied checkmark TTL, and instant waveform ballistics.
    pub fn on_tick(&mut self) -> bool {
        let mut ui_changed = false;

        if let Some(toast) = &mut self.toast {
            if toast.ticks_remaining <= 1 {
                self.toast = None;
                ui_changed = true;
            } else {
                toast.ticks_remaining -= 1;
            }
        }

        if self.code_copied_ticks > 0 {
            self.code_copied_ticks -= 1;
            if self.code_copied_ticks == 0 {
                ui_changed = true;
            }
        }
        if self.room_code_copied_ticks > 0 {
            self.room_code_copied_ticks -= 1;
            if self.room_code_copied_ticks == 0 {
                ui_changed = true;
            }
        }

        if self.screen == Screen::Dashboard {
            self.wave_tick = self.wave_tick.wrapping_add(1);
            let t = self.wave_tick as f32 * 0.14;

            self.audio_stale_ticks = self.audio_stale_ticks.saturating_add(1);
            if self.audio_stale_ticks > 4 {
                // Smooth decay only once audio actually pauses/stops (~64ms without a fresh sample)
                self.audio_level *= 0.84;
            }

            let energy = shape_audio_energy(self.audio_level);
            // Continuous body responds to vocals, melodies, synths, and steady sound (not just kicks)
            self.audio_sustained += (energy - self.audio_sustained) * 0.55;
            // Adaptive baseline for percussive accents without starving non-beat content
            self.audio_avg += (energy - self.audio_avg) * 0.06;
            let punch = ((energy - self.audio_avg).max(0.0) * 1.45).clamp(0.0, 1.0);
            let flux = self.audio_flux;
            self.audio_flux *= 0.84;

            let calc_target = |idx: usize| -> f32 {
                if energy < 0.01 && self.audio_sustained < 0.01 {
                    return 0.08;
                }
                let pos = idx as f32 / WAVE_BAR_COUNT as f32;
                let dist = (pos - 0.5).abs() * 2.0;
                let arch = 1.0 - dist * 0.28;

                // Blend sustained body, rapid modulation (flux), and percussive punch differently across bars
                let bass_w = (1.0 - dist).clamp(0.0, 1.0);
                let mid_w = (1.0 - (dist - 0.45).abs() * 2.0).clamp(0.0, 1.0);
                let detail_w = dist.clamp(0.0, 1.0);

                let body = self.audio_sustained * (0.58 + 0.16 * mid_w) + energy * 0.22;
                let detail = flux * (0.28 + 0.34 * detail_w);
                let beat = punch * (0.20 + 0.32 * bass_w);
                let combined = (body + detail + beat).clamp(0.0, 1.0);

                let harmonic = 0.82
                    + 0.12 * (t * 1.3 + idx as f32 * 0.85).sin()
                    + 0.06 * (t * 2.7 - idx as f32 * 1.45).cos();
                (0.08 + combined * 0.90 * arch * harmonic).clamp(0.08, 1.0)
            };

            for (i, bar) in self.wave_bars.iter_mut().enumerate() {
                let target = calc_target(i);
                // Instant attack, smooth studio release at 60Hz
                let alpha = if target > *bar { 0.90 } else { 0.24 };
                *bar += (target - *bar) * alpha;
            }

            let live_target = calc_target(WAVE_BAR_COUNT);
            let live_alpha = if live_target > self.live_wave_bar {
                0.90
            } else {
                0.24
            };
            self.live_wave_bar += (live_target - self.live_wave_bar) * live_alpha;
        }

        ui_changed
    }

    pub fn on_core_event(&mut self, ev: Event) -> Vec<Out> {
        match ev {
            Event::Hosting {
                app,
                delay_ms,
                monitored,
                note,
            } => {
                let promoted_in_room = self.screen == Screen::Dashboard;
                self.role = Some(Role::Host);
                self.active_app = app;
                self.host_monitored = monitored;
                self.broadcast_muted = false;
                self.delay_ms = delay_ms;
                self.handoff_pending = false;
                self.handoff_target_name.clear();
                self.handoff_error = None;
                if promoted_in_room {
                    self.can_media = false;
                    self.can_stream = false;
                    self.latency = None;
                    self.track = None;
                    self.dirty_track = true;
                    if matches!(self.modal, ModalKind::IncomingHandoff { .. }) {
                        self.modal = ModalKind::None;
                    }
                }
                if let Some(n) = note {
                    self.set_toast(n, ToastKind::Info);
                }
                if promoted_in_room {
                    vec![
                        Out::Core(Command::SetVolume(self.volume)),
                        Out::Core(Command::ListPeers),
                    ]
                } else if self.signal.is_some() {
                    self.screen = Screen::Dashboard;
                    vec![Out::Core(Command::SetVolume(self.volume))]
                } else {
                    self.screen = Screen::ExchangeHost;
                    vec![
                        Out::Core(Command::SetVolume(self.volume)),
                        Out::Core(Command::NewInvite),
                    ]
                }
            }
            Event::RoomCode { code, locked } => {
                let changed = self.room_code != code;
                self.room_code = code.clone();
                self.room_locked = locked;
                if locked {
                    self.set_toast("Room locked — new joins paused", ToastKind::Warning);
                    Vec::new()
                } else if changed {
                    self.room_code_copied_ticks = 120;
                    self.set_toast(format!("Room code {code} copied"), ToastKind::Success);
                    vec![Out::CopyClipboard(code)]
                } else {
                    self.set_toast(format!("Room {code} unlocked"), ToastKind::Success);
                    Vec::new()
                }
            }
            Event::InviteReady { code, stun } => {
                self.invite_code = code.clone();
                self.invite_stun = stun;
                self.host_answer_input.clear();
                self.exchange_error = None;
                self.code_copied_ticks = 120;
                vec![Out::CopyClipboard(code)]
            }
            Event::AnswerReady { code } => {
                self.answer_code = code.clone();
                self.exchange_error = None;
                self.code_copied_ticks = 120;
                if self.screen == Screen::Starting {
                    self.screen = Screen::ExchangeGuest;
                }
                vec![Out::CopyClipboard(code)]
            }
            Event::Connected { app } => {
                let was_host = self.role == Some(Role::Host);
                self.role = Some(Role::Guest);
                self.active_app = app;
                self.screen = Screen::Dashboard;
                self.handoff_pending = false;
                self.handoff_target_name.clear();
                self.can_media = false;
                self.can_stream = false;
                self.track = None;
                self.dirty_track = true;
                if was_host {
                    self.peers.clear();
                    self.dirty_peers = true;
                    self.room_code.clear();
                    self.room_locked = false;
                    self.room_code_copied_ticks = 0;
                    self.host_monitored = false;
                    self.broadcast_muted = false;
                    self.latency = None;
                    if matches!(
                        self.modal,
                        ModalKind::AddInvite
                            | ModalKind::ConfirmKick { .. }
                            | ModalKind::SwitchApp
                            | ModalKind::ConfirmHandoff { .. }
                    ) {
                        self.modal = ModalKind::None;
                    }
                }
                vec![
                    Out::Core(Command::SetVolume(self.volume)),
                    Out::Core(Command::Status),
                ]
            }
            Event::PeerJoined { id, name } => {
                if self.screen == Screen::ExchangeHost {
                    self.screen = Screen::Dashboard;
                }
                if self.modal == ModalKind::AddInvite {
                    self.modal = ModalKind::None;
                }
                self.invite_code.clear();
                self.host_answer_input.clear();
                self.exchange_error = None;
                self.code_copied_ticks = 0;
                if !self.peers.iter().any(|p| p.id == id) {
                    self.peers.push(PeerInfo {
                        id,
                        name: name.clone(),
                        state: "connected".into(),
                        can_stream: false,
                        can_media: false,
                    });
                    self.dirty_peers = true;
                }
                self.set_toast(format!("{name} joined"), ToastKind::Success);
                vec![Out::Core(Command::ListPeers)]
            }
            Event::PeerLeft { id, name, .. } => {
                self.peers.retain(|p| p.id != id);
                self.dirty_peers = true;
                self.set_toast(format!("{name} left"), ToastKind::Info);
                if self.is_host() {
                    vec![Out::Core(Command::ListPeers)]
                } else {
                    Vec::new()
                }
            }
            Event::Peers(list) => {
                self.peers = list;
                self.dirty_peers = true;
                Vec::new()
            }
            Event::Latency(info) => {
                self.trim_ms = info.trim_ms;
                self.latency = Some(info);
                Vec::new()
            }
            Event::AudioLevel(level) => {
                let clamped = level.clamp(0.0, 1.0);
                let next_energy = shape_audio_energy(clamped);
                let delta = (next_energy - self.audio_prev_energy).abs();
                self.audio_prev_energy = next_energy;
                self.audio_flux = self.audio_flux.max((delta * 3.0).clamp(0.0, 1.0));
                self.audio_level = clamped;
                self.audio_stale_ticks = 0;
                Vec::new()
            }
            Event::NowPlaying(track) => {
                self.track = track;
                self.dirty_track = true;
                Vec::new()
            }
            Event::SourceChanged { app } => {
                let desc = describe_app(&app);
                self.active_app = app;
                self.track = None;
                self.dirty_track = true;
                if self.modal == ModalKind::SwitchApp {
                    self.modal = ModalKind::None;
                    self.switch_error = None;
                }
                self.set_toast(
                    format!("Switched to {}", desc.display_name),
                    ToastKind::Success,
                );
                Vec::new()
            }
            Event::BroadcastMuted(muted) => {
                self.broadcast_muted = muted;
                if muted {
                    self.audio_level = 0.0;
                    self.audio_sustained = 0.0;
                    self.audio_flux = 0.0;
                    self.audio_prev_energy = 0.0;
                }
                self.set_toast(
                    if muted {
                        "Broadcast muted"
                    } else {
                        "Broadcast unmuted"
                    },
                    if muted {
                        ToastKind::Warning
                    } else {
                        ToastKind::Success
                    },
                );
                Vec::new()
            }
            Event::PermissionChanged { stream, media } => {
                self.can_stream = stream;
                self.can_media = media;
                let msg = if media {
                    "Media controls enabled"
                } else {
                    "Media controls disabled"
                };
                self.set_toast(msg, ToastKind::Info);
                Vec::new()
            }
            Event::MediaResult { ok, message } => {
                let (pretty, kind) = prettify_media_result(ok, &message);
                self.set_toast(pretty, kind);
                Vec::new()
            }
            Event::Apps(list) => {
                self.apps = list;
                self.dirty_apps = true;
                if self.apps.is_empty() {
                    self.selected_app_idx = -1;
                    self.switch_selected_idx = -1;
                    self.handoff_selected_idx = -1;
                } else {
                    if self.host_source_text.trim().is_empty() {
                        self.selected_app_idx = 0;
                        self.host_source_text = self.apps[0].clone();
                    } else {
                        self.selected_app_idx = self
                            .apps
                            .iter()
                            .position(|a| a.eq_ignore_ascii_case(self.host_source_text.trim()))
                            .map(|i| i as i32)
                            .unwrap_or(-1);
                    }
                    self.switch_selected_idx = self
                        .apps
                        .iter()
                        .position(|a| a.eq_ignore_ascii_case(self.switch_source_text.trim()))
                        .map(|i| i as i32)
                        .unwrap_or(-1);
                    if matches!(self.modal, ModalKind::IncomingHandoff { .. })
                        && self.handoff_source_text.trim().is_empty()
                    {
                        self.handoff_selected_idx = 0;
                        self.handoff_source_text = self.apps[0].clone();
                    } else {
                        self.handoff_selected_idx = self
                            .apps
                            .iter()
                            .position(|a| a.eq_ignore_ascii_case(self.handoff_source_text.trim()))
                            .map(|i| i as i32)
                            .unwrap_or(-1);
                    }
                }
                Vec::new()
            }
            Event::Update(status) => self.on_update_status(status),
            Event::HandoffRequested { from } => {
                self.handoff_pending = false;
                self.handoff_source_text.clear();
                self.handoff_selected_idx = -1;
                self.handoff_error = None;
                self.modal = ModalKind::IncomingHandoff { from };
                vec![Out::Core(Command::ListApps)]
            }
            Event::HandoffStatus(msg) => {
                let (pretty, kind, still_pending) = prettify_handoff_status(&msg);
                self.handoff_pending = still_pending;
                if !still_pending {
                    self.handoff_target_name.clear();
                    if matches!(self.modal, ModalKind::IncomingHandoff { .. }) {
                        self.modal = ModalKind::None;
                    }
                }
                self.set_toast(pretty, kind);
                Vec::new()
            }
            Event::Info(msg) => {
                let (pretty, kind) = prettify_info_toast(&msg);
                self.set_toast(pretty, kind);
                Vec::new()
            }
            Event::RoleChanged(role) => {
                let prev = self.role.replace(role.clone());
                self.handoff_pending = false;
                self.handoff_target_name.clear();
                self.handoff_error = None;
                match role {
                    Role::Host => {
                        if matches!(
                            self.modal,
                            ModalKind::IncomingHandoff { .. } | ModalKind::ConfirmHandoff { .. }
                        ) {
                            self.modal = ModalKind::None;
                        }
                        if self.screen == Screen::Dashboard {
                            return vec![Out::Core(Command::ListPeers)];
                        }
                        Vec::new()
                    }
                    Role::Guest => {
                        if prev == Some(Role::Host) {
                            self.peers.clear();
                            self.dirty_peers = true;
                            self.room_code.clear();
                            self.room_locked = false;
                            self.room_code_copied_ticks = 0;
                            self.host_monitored = false;
                            self.broadcast_muted = false;
                            self.can_media = false;
                            self.can_stream = false;
                            self.latency = None;
                            self.track = None;
                            self.dirty_track = true;
                            if matches!(
                                self.modal,
                                ModalKind::AddInvite
                                    | ModalKind::ConfirmKick { .. }
                                    | ModalKind::SwitchApp
                                    | ModalKind::ConfirmHandoff { .. }
                            ) {
                                self.modal = ModalKind::None;
                            }
                            if self.screen == Screen::Dashboard {
                                return vec![
                                    Out::Core(Command::SetVolume(self.volume)),
                                    Out::Core(Command::Status),
                                ];
                            }
                        }
                        Vec::new()
                    }
                }
            }
            Event::ConnectFailed { diagnosis } => {
                match self.screen {
                    Screen::ExchangeHost | Screen::ExchangeGuest => {
                        self.exchange_error = Some(diagnosis.clone());
                    }
                    Screen::Starting => {
                        if self.starting_from_host {
                            self.host_error = Some(diagnosis.clone());
                            self.screen = Screen::HostSetup;
                        } else {
                            self.join_error = Some(diagnosis.clone());
                            self.screen = Screen::JoinSetup;
                        }
                    }
                    Screen::Dashboard if self.modal == ModalKind::AddInvite => {
                        self.exchange_error = Some(diagnosis.clone());
                    }
                    _ => {}
                }
                self.set_toast(diagnosis, ToastKind::Error);
                Vec::new()
            }
            Event::Error(msg) => {
                if msg
                    .to_ascii_lowercase()
                    .contains("permission to control media")
                {
                    self.set_toast("Ask the host to enable Media control", ToastKind::Warning);
                    return Vec::new();
                }
                match self.screen {
                    Screen::Starting => {
                        if self.starting_from_host {
                            self.host_error = Some(msg.clone());
                            self.screen = Screen::HostSetup;
                        } else {
                            self.join_error = Some(msg.clone());
                            self.screen = Screen::JoinSetup;
                        }
                    }
                    Screen::ExchangeHost | Screen::ExchangeGuest => {
                        self.exchange_error = Some(msg.clone());
                    }
                    Screen::Dashboard if self.modal == ModalKind::AddInvite => {
                        self.exchange_error = Some(msg.clone());
                    }
                    Screen::Dashboard if self.modal == ModalKind::SwitchApp => {
                        self.switch_error = Some(msg.clone());
                    }
                    Screen::Dashboard
                        if matches!(self.modal, ModalKind::IncomingHandoff { .. }) =>
                    {
                        self.handoff_pending = false;
                        self.handoff_error = Some(msg.clone());
                    }
                    _ => {
                        if msg.to_ascii_lowercase().contains("handoff") {
                            self.handoff_pending = false;
                            self.handoff_target_name.clear();
                        }
                    }
                }
                self.set_toast(msg, ToastKind::Error);
                Vec::new()
            }
            Event::Ended { reason } => {
                self.modal = ModalKind::None;
                self.ended_reason = if reason.trim().is_empty() {
                    "Session ended".into()
                } else {
                    reason
                };
                self.screen = Screen::Ended;
                Vec::new()
            }
        }
    }

    fn on_update_status(&mut self, status: UpdateStatus) -> Vec<Out> {
        match status {
            UpdateStatus::Checking => {
                self.update_phase = UpdatePhase::Checking;
                Vec::new()
            }
            UpdateStatus::UpToDate { current_version } => {
                self.update_phase = UpdatePhase::Idle;
                self.update_info = None;
                self.update_label.clear();
                self.update_progress = 0;
                if std::mem::take(&mut self.manual_update_check) {
                    self.set_toast(
                        format!("You're up to date (v{current_version})"),
                        ToastKind::Success,
                    );
                }
                Vec::new()
            }
            UpdateStatus::Available(info) => {
                self.update_phase = UpdatePhase::Available;
                self.update_label = info.latest_version.clone();
                self.update_info = Some(info);
                self.update_progress = 0;
                self.manual_update_check = false;
                Vec::new()
            }
            UpdateStatus::Downloading { percent, .. } => {
                self.update_phase = UpdatePhase::Downloading;
                self.update_progress = percent as i32;
                Vec::new()
            }
            UpdateStatus::Installing => {
                self.update_phase = UpdatePhase::Installing;
                self.update_progress = 100;
                Vec::new()
            }
            UpdateStatus::ReadyToRestart { version } => {
                self.update_phase = UpdatePhase::ReadyToRestart;
                self.update_label = version.clone();
                self.update_progress = 100;
                self.manual_update_check = false;
                // Never interrupt a live listening session: only auto-restart when idle.
                if !self.mock && !self.is_session_active() {
                    self.set_toast(
                        format!("Updated to {version} — restarting..."),
                        ToastKind::Success,
                    );
                    vec![
                        Out::SaveConfig(self.snapshot_config()),
                        Out::Core(Command::Quit),
                        Out::RestartApp,
                    ]
                } else {
                    self.set_toast(
                        format!("Updated to {version} — restart when you're done"),
                        ToastKind::Success,
                    );
                    Vec::new()
                }
            }
            UpdateStatus::Failed(err) => {
                let was_installing = matches!(
                    self.update_phase,
                    UpdatePhase::Downloading | UpdatePhase::Installing
                );
                let was_manual = std::mem::take(&mut self.manual_update_check);
                if was_installing {
                    // Keep the update offered so the user can retry.
                    self.update_phase = if self.update_info.is_some() {
                        UpdatePhase::Available
                    } else {
                        UpdatePhase::Failed
                    };
                    self.update_progress = 0;
                    self.set_toast(format!("Update failed: {err}"), ToastKind::Error);
                } else if was_manual {
                    self.update_phase = UpdatePhase::Failed;
                    self.set_toast(format!("Update check failed: {err}"), ToastKind::Warning);
                } else {
                    // Silent background startup check (e.g. offline): stay unobtrusive.
                    self.update_phase = UpdatePhase::Idle;
                }
                Vec::new()
            }
        }
    }

    fn effective_name(&self) -> String {
        let trimmed = self.display_name.trim();
        if trimmed.is_empty() {
            default_system_name()
        } else {
            trimmed.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_state() -> GuiState {
        GuiState::new(
            GuiConfig {
                display_name: Some("tester".into()),
                volume: 80,
                trim_ms: 10,
            },
            None,
            Some(soundlane_core::api::DEFAULT_STUN.into()),
            true,
        )
    }

    #[test]
    fn parse_source_handles_app_pid_and_device() {
        assert_eq!(parse_source("  "), None);
        assert_eq!(
            parse_source("spotify.exe"),
            Some(Source::App("spotify.exe".into()))
        );
        assert_eq!(parse_source("1234"), Some(Source::App("1234".into())));
        assert_eq!(parse_source("device:2"), Some(Source::Device(2)));
        assert_eq!(parse_source("DEVICE: 5"), Some(Source::Device(5)));
        assert_eq!(parse_source("device:abc"), None);
    }

    #[test]
    fn short_code_preview_truncates_long_codes() {
        assert_eq!(short_code_preview("O-SHORT123"), "O-SHORT123");
        let long = "O-ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890";
        let preview = short_code_preview(long);
        assert!(preview.starts_with("O-ABCDEFGHIJ"));
        assert!(preview.ends_with("34567890"));
        assert!(preview.contains('…'));
    }

    #[test]
    fn host_flow_auto_copies_invite_and_enters_dashboard_on_join() {
        let mut s = make_state();
        let outs = s.open_host_setup();
        assert_eq!(s.screen, Screen::HostSetup);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListApps))));

        s.on_core_event(Event::Apps(vec!["spotify.exe".into(), "firefox".into()]));
        assert_eq!(s.host_source_text, "spotify.exe");
        assert_eq!(s.selected_app_idx, 0);

        let outs = s.submit_host();
        assert_eq!(s.screen, Screen::Starting);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::Host(_)))));

        let outs = s.on_core_event(Event::Hosting {
            app: "spotify.exe".into(),
            delay_ms: 400,
            monitored: true,
            note: None,
        });
        assert_eq!(s.screen, Screen::ExchangeHost);
        assert_eq!(s.active_app_descriptor().kind, "spotify");
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::SetVolume(80)))));
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::NewInvite))));

        let outs = s.on_core_event(Event::InviteReady {
            code: "O-TEST123".into(),
            stun: true,
        });
        assert_eq!(s.invite_code, "O-TEST123");
        assert!(s.code_recently_copied());
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::CopyClipboard(c) if c == "O-TEST123")));

        s.host_answer_input = "A-GUEST1".into();
        let outs = s.submit_answer();
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::SubmitAnswer(a)) if a == "A-GUEST1")));

        let outs = s.on_core_event(Event::PeerJoined {
            id: 1,
            name: "alice".into(),
        });
        assert_eq!(s.screen, Screen::Dashboard);
        assert_eq!(s.peers.len(), 1);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListPeers))));
    }

    #[test]
    fn audio_level_drives_waveform_bars_and_sync_drawer_toggles() {
        let mut s = make_state();
        s.role = Some(Role::Host);
        s.screen = Screen::Dashboard;

        let baseline = s.wave_bars[WAVE_BAR_COUNT / 2];
        s.on_core_event(Event::AudioLevel(0.95));
        s.on_tick();
        assert!(s.wave_bars[WAVE_BAR_COUNT / 2] > baseline);

        assert!(!s.sync_drawer_open);
        let outs = s.toggle_sync_drawer();
        assert!(s.sync_drawer_open);
        assert!(outs.iter().any(|o| matches!(o, Out::Core(Command::Status))));

        let outs = s.toggle_sync_drawer();
        assert!(!s.sync_drawer_open);
        assert!(outs.is_empty());
    }

    #[test]
    fn guest_flow_media_gate_trim_and_handoff_decline() {
        let mut s = make_state();
        s.open_join_setup();
        assert_eq!(s.join_trim_ms, 10);
        s.join_invite_code = "O-HOST".into();

        let outs = s.submit_join();
        assert_eq!(s.screen, Screen::Starting);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::Join { .. }))));

        let outs = s.on_core_event(Event::AnswerReady {
            code: "A-RESP".into(),
        });
        assert_eq!(s.screen, Screen::ExchangeGuest);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::CopyClipboard(c) if c == "A-RESP")));

        s.on_core_event(Event::Connected {
            app: "spotify.exe".into(),
        });
        assert_eq!(s.screen, Screen::Dashboard);
        assert!(!s.can_use_media_controls());

        assert!(s.play_pause().is_empty());
        assert!(s.toast.is_some());

        s.on_core_event(Event::PermissionChanged {
            stream: false,
            media: true,
        });
        assert!(s.can_use_media_controls());
        assert!(s
            .next_track()
            .iter()
            .any(|o| matches!(o, Out::Core(Command::NextTrack))));

        let outs = s.adjust_trim(20);
        assert_eq!(s.trim_ms, 30);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::SetTrim(30)))));
        assert!(outs.iter().any(|o| matches!(o, Out::SaveConfig(_))));

        let outs = s.on_core_event(Event::HandoffRequested {
            from: "host".into(),
        });
        assert_eq!(
            s.modal,
            ModalKind::IncomingHandoff {
                from: "host".into()
            }
        );
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListApps))));

        let outs = s.decline_handoff();
        assert_eq!(s.modal, ModalKind::None);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::DeclineHandoff))));
    }

    #[test]
    fn host_peer_media_toggle_and_kick_confirmation() {
        let mut s = make_state();
        s.role = Some(Role::Host);
        s.screen = Screen::Dashboard;
        s.peers = vec![PeerInfo {
            id: 7,
            name: "bob".into(),
            state: "connected".into(),
            can_stream: false,
            can_media: false,
        }];

        let outs = s.toggle_peer_media(7);
        assert!(s.peers[0].can_media);
        assert!(outs.iter().any(|o| matches!(
            o,
            Out::Core(Command::Allow {
                peer: 7,
                permission: Permission::Media
            })
        )));

        let outs = s.toggle_peer_media(7);
        assert!(!s.peers[0].can_media);
        assert!(outs.iter().any(|o| matches!(
            o,
            Out::Core(Command::Deny {
                peer: 7,
                permission: Permission::Media
            })
        )));

        s.request_kick(7);
        assert_eq!(
            s.modal,
            ModalKind::ConfirmKick {
                peer_id: 7,
                peer_name: "bob".into()
            }
        );
        let outs = s.confirm_kick();
        assert_eq!(s.modal, ModalKind::None);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::Kick(7)))));
    }

    #[test]
    fn close_guard_blocks_during_active_session_and_respawns_after_end() {
        let mut s = make_state();
        let (allow, outs) = s.request_close();
        assert!(allow);
        assert!(outs.iter().any(|o| matches!(o, Out::SaveConfig(_))));

        s.screen = Screen::Dashboard;
        let (allow, outs) = s.request_close();
        assert!(!allow);
        assert!(outs.is_empty());
        assert_eq!(s.modal, ModalKind::ConfirmClose);

        let outs = s.confirm_close();
        assert!(outs.iter().any(|o| matches!(o, Out::Core(Command::Quit))));
        assert!(outs.iter().any(|o| matches!(o, Out::ExitApp)));

        s.on_core_event(Event::Ended {
            reason: "bye".into(),
        });
        assert_eq!(s.screen, Screen::Ended);
        let outs = s.return_to_welcome_from_ended();
        assert_eq!(s.screen, Screen::Welcome);
        assert!(outs.iter().any(|o| matches!(o, Out::RespawnCore)));
    }

    #[test]
    fn error_during_starting_returns_to_setup_screen() {
        let mut s = make_state();
        s.open_host_setup();
        s.set_host_source_text("spotify.exe".into());
        s.submit_host();
        assert_eq!(s.screen, Screen::Starting);

        s.on_core_event(Event::Error("process not found".into()));
        assert_eq!(s.screen, Screen::HostSetup);
        assert_eq!(s.host_error.as_deref(), Some("process not found"));
    }

    #[test]
    fn signalled_host_enters_dashboard_and_controls_room_code() {
        let mut s = make_state().with_signal(Some(soundlane_core::api::DEFAULT_SIGNAL.into()));
        s.open_host_setup();
        s.set_host_source_text("spotify.exe".into());
        let outs = s.submit_host();
        assert!(outs.iter().any(|o| matches!(
            o,
            Out::Core(Command::Host(h)) if h.net.signal.as_deref() == Some(soundlane_core::api::DEFAULT_SIGNAL)
        )));

        let outs = s.on_core_event(Event::Hosting {
            app: "spotify.exe".into(),
            delay_ms: 400,
            monitored: true,
            note: None,
        });
        assert_eq!(s.screen, Screen::Dashboard);
        assert!(!outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::NewInvite))));

        let outs = s.on_core_event(Event::RoomCode {
            code: "K7M-4QP".into(),
            locked: false,
        });
        assert_eq!(s.room_code, "K7M-4QP");
        assert!(!s.room_locked);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::CopyClipboard(c) if c == "K7M-4QP")));

        let outs = s.toggle_room_lock();
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::SetRoomLocked(true)))));

        let outs = s.regenerate_room_code();
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::RegenerateRoomCode))));
    }

    #[test]
    fn signalled_guest_joins_directly_with_short_room_code() {
        let mut s = make_state().with_signal(Some(soundlane_core::api::DEFAULT_SIGNAL.into()));
        s.open_join_setup();
        s.join_invite_code = "k7m4qp".into();
        let outs = s.submit_join();
        assert_eq!(s.screen, Screen::Starting);
        assert_eq!(s.starting_message, "Joining room...");
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::Join { invite, .. }) if invite == "k7m4qp")));

        let _ = s.on_core_event(Event::Connected {
            app: "spotify.exe".into(),
        });
        assert_eq!(s.screen, Screen::Dashboard);
    }

    #[test]
    fn now_playing_updates_track_and_resets_on_return() {
        let mut s = make_state();
        s.dirty_track = false;
        let tr = TrackInfo {
            title: "Midnight City".into(),
            artist: "M83".into(),
            art: Some(vec![1, 2, 3]),
        };
        let _ = s.on_core_event(Event::NowPlaying(Some(tr.clone())));
        assert_eq!(s.track, Some(tr));
        assert!(s.dirty_track);

        s.dirty_track = false;
        let _ = s.on_core_event(Event::NowPlaying(None));
        assert!(s.track.is_none());
        assert!(s.dirty_track);
    }

    fn sample_update() -> UpdateInfo {
        UpdateInfo {
            current_version: "0.1.0".into(),
            latest_version: "v0.2.0".into(),
            asset_name: "soundlane-gui-windows-x64.exe".into(),
            download_url: "https://example.invalid/bin".into(),
            checksum_url: None,
            release_url: "https://example.invalid/rel".into(),
            size_bytes: Some(1024),
            notes: "Notes".into(),
        }
    }

    fn real_state() -> GuiState {
        GuiState::new(
            GuiConfig::default(),
            Some("tester".into()),
            Some(soundlane_core::api::DEFAULT_STUN.into()),
            false,
        )
    }

    #[test]
    fn silent_startup_update_failure_stays_unobtrusive() {
        let mut s = real_state();
        let outs = s.check_for_updates(false);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::CheckForUpdates))));
        let _ = s.on_core_event(Event::Update(UpdateStatus::Failed("offline".into())));
        assert_eq!(s.update_phase, UpdatePhase::Idle);
        assert!(s.toast.is_none());
    }

    #[test]
    fn manual_check_reports_up_to_date() {
        let mut s = real_state();
        let _ = s.check_for_updates(true);
        let _ = s.on_core_event(Event::Update(UpdateStatus::UpToDate {
            current_version: "0.1.0".into(),
        }));
        assert_eq!(s.update_phase, UpdatePhase::Idle);
        assert!(s
            .toast
            .as_ref()
            .is_some_and(|t| t.text.contains("up to date")));
    }

    #[test]
    fn update_download_then_auto_restart_on_welcome() {
        let mut s = real_state();
        let _ = s.check_for_updates(true);
        let info = sample_update();
        let _ = s.on_core_event(Event::Update(UpdateStatus::Available(info.clone())));
        assert_eq!(s.update_phase, UpdatePhase::Available);
        assert_eq!(s.update_label, "v0.2.0");

        let outs = s.install_update();
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::InstallUpdate(u)) if u == &info)));

        let _ = s.on_core_event(Event::Update(UpdateStatus::Downloading {
            downloaded: 512,
            total: Some(1024),
            percent: 50,
        }));
        assert_eq!(s.update_progress, 50);

        let outs = s.on_core_event(Event::Update(UpdateStatus::ReadyToRestart {
            version: "v0.2.0".into(),
        }));
        assert_eq!(s.update_phase, UpdatePhase::ReadyToRestart);
        assert!(outs.iter().any(|o| matches!(o, Out::RestartApp)));
    }

    #[test]
    fn update_never_force_restarts_during_active_session() {
        let mut s = real_state();
        s.update_info = Some(sample_update());
        s.update_phase = UpdatePhase::Available;
        let _ = s.install_update();
        s.screen = Screen::Dashboard;
        let outs = s.on_core_event(Event::Update(UpdateStatus::ReadyToRestart {
            version: "v0.2.0".into(),
        }));
        assert!(!outs.iter().any(|o| matches!(o, Out::RestartApp)));
        assert_eq!(s.update_phase, UpdatePhase::ReadyToRestart);

        // Restart only happens when the user asks for it
        let outs = s.restart_after_update();
        assert!(outs.iter().any(|o| matches!(o, Out::RestartApp)));
    }

    #[test]
    fn failed_download_keeps_update_retryable() {
        let mut s = real_state();
        s.update_info = Some(sample_update());
        s.update_phase = UpdatePhase::Available;
        let _ = s.install_update();
        let _ = s.on_core_event(Event::Update(UpdateStatus::Failed(
            "SHA-256 checksum mismatch".into(),
        )));
        assert_eq!(s.update_phase, UpdatePhase::Available);
        assert!(!s.install_update().is_empty());
    }

    #[test]
    fn host_switch_app_modal_and_broadcast_mute_flow() {
        let mut s = make_state();
        let _ = s.on_core_event(Event::Hosting {
            app: "spotify.exe".into(),
            delay_ms: 400,
            monitored: false,
            note: None,
        });
        s.screen = Screen::Dashboard;
        assert!(!s.host_monitored);
        assert!(!s.broadcast_muted);

        // Toggle broadcast mute
        let outs = s.toggle_broadcast_mute();
        assert!(s.broadcast_muted);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::SetBroadcastMuted(true)))));
        let _ = s.on_core_event(Event::BroadcastMuted(false));
        assert!(!s.broadcast_muted);

        // Open Switch App modal -> refreshes apps -> pick another -> submit -> SourceChanged closes modal
        let outs = s.open_switch_app();
        assert_eq!(s.modal, ModalKind::SwitchApp);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListApps))));

        let _ = s.on_core_event(Event::Apps(vec!["spotify.exe".into(), "chrome.exe".into()]));
        s.select_switch_app(1);
        assert_eq!(s.switch_source_text, "chrome.exe");

        let outs = s.submit_switch_app();
        assert!(outs.iter().any(|o| matches!(
            o,
            Out::Core(Command::SwitchSource(Source::App(a))) if a == "chrome.exe"
        )));

        let _ = s.on_core_event(Event::SourceChanged {
            app: "chrome.exe".into(),
        });
        assert_eq!(s.active_app, "chrome.exe");
        assert_eq!(s.modal, ModalKind::None);
    }

    #[test]
    fn media_control_alerts_are_prettified_for_host_and_guest() {
        let mut s = make_state();

        // Windows host local media info
        let _ = s.on_core_event(Event::Info(
            "[media] sent the media play/pause key (Windows applies it to whichever player is current)".into(),
        ));
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("Toggled play/pause", ToastKind::Success))
        );

        let _ = s.on_core_event(Event::Info(
            "[media] sent the media next track key (Windows applies it to whichever player is current)".into(),
        ));
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("Skipped to next track", ToastKind::Success))
        );

        // Host notification when a peer triggers media control
        let _ = s.on_core_event(Event::Info(
            "[media] alice: sent the media previous track key (Windows applies it to whichever player is current)".into(),
        ));
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("alice skipped to previous track", ToastKind::Info))
        );

        // Guest pending media request
        let _ = s.on_core_event(Event::Info("asked the host for play/pause ...".into()));
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("Requesting play/pause…", ToastKind::Info))
        );

        // Guest media result (Windows + mock + failure)
        let _ = s.on_core_event(Event::MediaResult {
            ok: true,
            message:
                "sent the media next track key (Windows applies it to whichever player is current)"
                    .into(),
        });
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("Skipped to next track", ToastKind::Success))
        );

        let _ = s.on_core_event(Event::MediaResult {
            ok: false,
            message: "you do not have permission".into(),
        });
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("Ask the host to enable Media control", ToastKind::Warning))
        );

        let _ = s.on_core_event(Event::Info(
            "[media] no controllable media player found".into(),
        ));
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("No media player found", ToastKind::Warning))
        );
    }

    #[test]
    fn waveform_sensitivity_is_balanced_instant_and_reacts_beyond_beats() {
        assert_eq!(shape_audio_energy(0.0), 0.0);
        assert_eq!(shape_audio_energy(0.006), 0.0);

        // Moderate sensitivity: gently above raw linear at low volume without over-saturating
        let low = shape_audio_energy(0.08);
        assert!(
            low > 0.11 && low < 0.20,
            "expected balanced low energy, got {low}"
        );

        // Loud audio retains dynamic headroom for peaks
        let loud = shape_audio_energy(0.60);
        assert!(
            loud > 0.62 && loud < 0.76,
            "expected headroom at 0.60, got {loud}"
        );

        // Instant reaction on tick 1 across BOTH center, outer bars, and the Live waveform blob
        let mut s = make_state();
        s.role = Some(Role::Host);
        s.screen = Screen::Dashboard;
        let idle = s.wave_bars[0];
        s.on_core_event(Event::AudioLevel(0.25));
        s.on_tick();
        assert!(
            s.wave_bars[0] > idle + 0.08,
            "outer bar should react on first tick without ripple lag, got {}",
            s.wave_bars[0]
        );
        assert!(
            s.live_wave_bar > idle + 0.08,
            "live waveform blob should react on first tick, got {}",
            s.live_wave_bar
        );

        // Steady sustained audio (no kick transient) still drives visible movement
        for _ in 0..25 {
            s.on_core_event(Event::AudioLevel(0.22));
            s.on_tick();
        }
        assert!(
            s.wave_bars[WAVE_BAR_COUNT / 2] > 0.22,
            "steady non-beat audio should stay visibly active, got {}",
            s.wave_bars[WAVE_BAR_COUNT / 2]
        );
    }

    #[test]
    fn host_passes_host_and_transitions_cleanly_to_guest() {
        let mut s = make_state().with_signal(Some(soundlane_core::api::DEFAULT_SIGNAL.into()));
        s.role = Some(Role::Host);
        s.screen = Screen::Dashboard;
        s.room_code = "K7M-4QP".into();
        s.peers = vec![PeerInfo {
            id: 3,
            name: "alice".into(),
            state: "connected".into(),
            can_stream: false,
            can_media: true,
        }];

        s.request_handoff(3);
        assert_eq!(
            s.modal,
            ModalKind::ConfirmHandoff {
                peer_id: 3,
                peer_name: "alice".into()
            }
        );

        let outs = s.confirm_handoff();
        assert_eq!(s.modal, ModalKind::None);
        assert!(s.handoff_pending);
        assert_eq!(s.handoff_target_name, "alice");
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::Handoff(3)))));

        // Status updates prettify and maintain pending state until done/declined
        let _ = s.on_core_event(Event::HandoffStatus(
            "asking alice to become the party host ... (waiting for them)".into(),
        ));
        assert!(s.handoff_pending);
        assert_eq!(
            s.toast.as_ref().map(|t| t.text.as_str()),
            Some("Waiting for alice to accept…")
        );

        // Role swap to Guest clears host-only state and applies guest volume/sync
        let outs = s.on_core_event(Event::RoleChanged(Role::Guest));
        assert_eq!(s.role, Some(Role::Guest));
        assert!(!s.handoff_pending);
        assert!(s.peers.is_empty());
        assert!(s.room_code.is_empty());
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::SetVolume(80)))));
        assert!(outs.iter().any(|o| matches!(o, Out::Core(Command::Status))));
    }

    #[test]
    fn guest_accepts_handoff_and_becomes_host_staying_on_dashboard() {
        // Test with signal = None to ensure promoted host does NOT jump back to ExchangeHost
        let mut s = make_state();
        assert!(s.signal.is_none());
        let _ = s.on_core_event(Event::Connected {
            app: "spotify.exe".into(),
        });
        assert_eq!(s.screen, Screen::Dashboard);
        assert_eq!(s.role, Some(Role::Guest));

        let outs = s.on_core_event(Event::HandoffRequested {
            from: "alex".into(),
        });
        assert_eq!(
            s.modal,
            ModalKind::IncomingHandoff {
                from: "alex".into()
            }
        );
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListApps))));

        // Apps list auto-selects first app for quick 1-click acceptance
        let _ = s.on_core_event(Event::Apps(vec!["chrome.exe".into(), "spotify.exe".into()]));
        assert_eq!(s.handoff_selected_idx, 0);
        assert_eq!(s.handoff_source_text, "chrome.exe");

        s.select_handoff_app(1);
        assert_eq!(s.handoff_source_text, "spotify.exe");

        let outs = s.accept_handoff();
        assert!(s.handoff_pending);
        assert!(outs.iter().any(|o| matches!(
            o,
            Out::Core(Command::AcceptHandoff(Source::App(a))) if a == "spotify.exe"
        )));

        // Backdrop click must NOT cancel an in-flight accepted handoff
        assert!(s.close_modal().is_empty());
        assert!(matches!(s.modal, ModalKind::IncomingHandoff { .. }));

        // Core promotes us to Host while staying on Dashboard
        let outs = s.on_core_event(Event::Hosting {
            app: "spotify.exe".into(),
            delay_ms: 400,
            monitored: false,
            note: None,
        });
        assert_eq!(s.screen, Screen::Dashboard);
        assert_eq!(s.role, Some(Role::Host));
        assert_eq!(s.modal, ModalKind::None);
        assert!(!s.handoff_pending);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListPeers))));
        assert!(!outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::NewInvite))));

        let outs = s.on_core_event(Event::RoleChanged(Role::Host));
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::ListPeers))));
    }

    #[test]
    fn handoff_decline_and_cancel_recover_cleanly() {
        let mut s = make_state();
        s.role = Some(Role::Host);
        s.screen = Screen::Dashboard;
        s.peers = vec![PeerInfo {
            id: 2,
            name: "bob".into(),
            state: "connected".into(),
            can_stream: false,
            can_media: false,
        }];
        s.request_handoff(2);
        let _ = s.confirm_handoff();
        assert!(s.handoff_pending);

        let _ = s.on_core_event(Event::HandoffStatus("bob declined".into()));
        assert!(!s.handoff_pending);
        assert!(s.handoff_target_name.is_empty());
        assert_eq!(
            s.toast.as_ref().map(|t| (t.text.as_str(), t.kind)),
            Some(("bob declined host handoff", ToastKind::Warning))
        );

        // Backdrop click on an unaccepted IncomingHandoff cleanly declines
        let mut g = make_state();
        g.role = Some(Role::Guest);
        g.screen = Screen::Dashboard;
        let _ = g.on_core_event(Event::HandoffRequested {
            from: "alex".into(),
        });
        let outs = g.close_modal();
        assert_eq!(g.modal, ModalKind::None);
        assert!(outs
            .iter()
            .any(|o| matches!(o, Out::Core(Command::DeclineHandoff))));
    }
}
