use crate::input::TextField;
use ratatui::layout::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    HostSetup,
    JoinSetup,
    Starting { message: String },
    ExchangeHost,
    ExchangeGuest,
    Dashboard,
    Ended { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashboardFocus {
    Chat,
    Peers,
    Health,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    None,
    Help,
    ConfirmQuit,
    SelectSource {
        for_handoff: bool,
        for_guest_stream: bool,
    },
    ConfirmKick {
        peer_id: u32,
        peer_name: String,
    },
    ConfirmHandoff {
        peer_id: u32,
        peer_name: String,
    },
    HandoffRequested {
        from: String,
    },
    ViewLogs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostField {
    SourceApp,
    SourceText,
    Bitrate,
    MuteHost,
    Monitor,
    #[cfg(target_os = "linux")]
    Direct,
    Turn,
    Submit,
}

impl HostField {
    pub fn all() -> &'static [HostField] {
        #[cfg(target_os = "linux")]
        {
            &[
                HostField::SourceApp,
                HostField::SourceText,
                HostField::Bitrate,
                HostField::MuteHost,
                HostField::Monitor,
                HostField::Direct,
                HostField::Turn,
                HostField::Submit,
            ]
        }
        #[cfg(not(target_os = "linux"))]
        {
            &[
                HostField::SourceApp,
                HostField::SourceText,
                HostField::Bitrate,
                HostField::MuteHost,
                HostField::Monitor,
                HostField::Turn,
                HostField::Submit,
            ]
        }
    }

    pub fn next(&self) -> Self {
        let fields = Self::all();
        let idx = fields.iter().position(|f| f == self).unwrap_or(0);
        fields[(idx + 1) % fields.len()]
    }

    pub fn prev(&self) -> Self {
        let fields = Self::all();
        let idx = fields.iter().position(|f| f == self).unwrap_or(0);
        if idx == 0 {
            fields[fields.len() - 1]
        } else {
            fields[idx - 1]
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinField {
    InviteCode,
    Name,
    Trim,
    Turn,
    Submit,
}

impl JoinField {
    pub fn all() -> &'static [JoinField] {
        &[
            JoinField::InviteCode,
            JoinField::Name,
            JoinField::Trim,
            JoinField::Turn,
            JoinField::Submit,
        ]
    }

    pub fn next(&self) -> Self {
        let fields = Self::all();
        let idx = fields.iter().position(|f| f == self).unwrap_or(0);
        fields[(idx + 1) % fields.len()]
    }

    pub fn prev(&self) -> Self {
        let fields = Self::all();
        let idx = fields.iter().position(|f| f == self).unwrap_or(0);
        if idx == 0 {
            fields[fields.len() - 1]
        } else {
            fields[idx - 1]
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub from: String,
    pub text: String,
    pub own: bool,
    pub system: bool,
    pub timestamp: String,
}

#[derive(Debug, Clone, Default)]
pub struct DashboardLayout {
    pub peers_area: Rect,
    pub peers_inner: Rect,
    pub chat_area: Rect,
    pub health_area: Rect,
    pub chat_max_scroll: usize,
    pub log_max_scroll: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub ticks_remaining: u32,
}

impl Toast {
    pub fn new(text: impl Into<String>, kind: ToastKind) -> Self {
        Self {
            text: text.into(),
            kind,
            ticks_remaining: 120, // ~6 seconds at 20 ticks/sec
        }
    }
}

#[derive(Debug, Clone)]
pub struct HostSetupState {
    pub active_field: HostField,
    pub source_text: TextField,
    pub selected_app_idx: usize,
    pub bitrate: TextField,
    pub mute_host: bool,
    pub monitor: bool,
    pub direct: bool,
    pub turn: TextField,
    pub error: Option<String>,
}

impl Default for HostSetupState {
    fn default() -> Self {
        Self {
            active_field: HostField::SourceApp,
            source_text: TextField::new(),
            selected_app_idx: 0,
            bitrate: TextField::with_value("128"),
            mute_host: false,
            monitor: false,
            direct: false,
            turn: TextField::new(),
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct JoinSetupState {
    pub active_field: JoinField,
    pub invite_code: TextField,
    pub name: TextField,
    pub trim: TextField,
    pub turn: TextField,
    pub error: Option<String>,
}

impl Default for JoinSetupState {
    fn default() -> Self {
        Self {
            active_field: JoinField::InviteCode,
            invite_code: TextField::new(),
            name: TextField::new(),
            trim: TextField::with_value("0"),
            turn: TextField::new(),
            error: None,
        }
    }
}
