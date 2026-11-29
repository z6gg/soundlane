use crate::input::TextField;
use crate::screens::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use soundlane_core::{
    Command, Event, HostOptions, JoinOptions, LatencyInfo, NetOptions, PeerInfo, Permission, Role,
    Source,
};

#[derive(Debug, Clone)]
pub enum Out {
    Core(Command),
    CopyToClipboard(String),
    PasteFromClipboard,
    Quit,
}

pub struct App {
    pub screen: Screen,
    pub name: TextField,
    pub stun: bool,
    pub stun_url: Option<String>,
    pub is_mock: bool,
    pub role: Role,
    pub host_setup: HostSetupState,
    pub join_setup: JoinSetupState,
    pub running_apps: Vec<String>,
    pub invite_code: String,
    pub answer_code_input: TextField,
    pub guest_answer_code: String,
    pub connect_diagnosis: Option<String>,
    pub hosting_app: String,
    pub hosting_delay_ms: u32,
    pub hosting_monitored: bool,
    pub peers: Vec<PeerInfo>,
    pub selected_peer_idx: usize,
    pub chat: Vec<ChatMessage>,
    pub chat_input: TextField,
    pub chat_scroll: usize,
    pub latency: Option<LatencyInfo>,
    pub volume: u8,
    pub trim_ms: i32,
    pub can_stream: bool,
    pub can_media: bool,
    pub dashboard_focus: DashboardFocus,
    pub modal: Modal,
    pub source_modal_text: TextField,
    pub source_modal_selected_idx: usize,
    pub toasts: Vec<Toast>,
    pub logs: Vec<String>,
    pub log_scroll: usize,
    pub should_quit: bool,
    pub welcome_editing_name: bool,
    pub terminal_width: u16,
    pub layout: DashboardLayout,
    pub awaiting_answer_result: bool,
    last_screen_before_starting: Screen,
}

impl App {
    pub fn new(name: String, stun_url: Option<String>, is_mock: bool) -> Self {
        let stun = stun_url.is_some();
        let mut app = Self {
            screen: Screen::Welcome,
            name: TextField::with_value(name.clone()),
            stun,
            stun_url,
            is_mock,
            role: Role::Host,
            host_setup: HostSetupState::default(),
            join_setup: JoinSetupState::default(),
            running_apps: Vec::new(),
            invite_code: String::new(),
            answer_code_input: TextField::new(),
            guest_answer_code: String::new(),
            connect_diagnosis: None,
            hosting_app: String::new(),
            hosting_delay_ms: 0,
            hosting_monitored: false,
            peers: Vec::new(),
            selected_peer_idx: 0,
            chat: Vec::new(),
            chat_input: TextField::new(),
            chat_scroll: 0,
            latency: None,
            volume: 100,
            trim_ms: 0,
            can_stream: false,
            can_media: false,
            dashboard_focus: DashboardFocus::Peers,
            modal: Modal::None,
            source_modal_text: TextField::new(),
            source_modal_selected_idx: 0,
            toasts: Vec::new(),
            logs: Vec::new(),
            log_scroll: 0,
            should_quit: false,
            welcome_editing_name: false,
            terminal_width: 100,
            layout: DashboardLayout::default(),
            awaiting_answer_result: false,
            last_screen_before_starting: Screen::Welcome,
        };
        app.join_setup.name = TextField::with_value(name);
        app
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast::new(text, kind));
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    fn push_system_chat(&mut self, text: impl Into<String>) {
        self.chat.push(ChatMessage {
            from: String::new(),
            text: text.into(),
            own: false,
            system: true,
            timestamp: local_hhmmss(),
        });
        if self.chat.len() > 500 {
            self.chat.remove(0);
        }
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) -> Vec<Out> {
        let pos = Position::new(mouse.column, mouse.row);

        if self.modal == Modal::ViewLogs {
            let max_scroll = self
                .layout
                .log_max_scroll
                .max(self.logs.len().saturating_sub(1));
            match mouse.kind {
                MouseEventKind::ScrollUp => {
                    self.log_scroll = self.log_scroll.saturating_add(3).min(max_scroll);
                }
                MouseEventKind::ScrollDown => {
                    self.log_scroll = self.log_scroll.saturating_sub(3);
                }
                _ => {}
            }
            return Vec::new();
        }

        if self.modal != Modal::None || self.screen != Screen::Dashboard {
            return Vec::new();
        }

        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.layout.peers_area.contains(pos) {
                    self.dashboard_focus = DashboardFocus::Peers;
                    if self.role == Role::Host && self.layout.peers_inner.contains(pos) {
                        let row = (mouse.row - self.layout.peers_inner.y) as usize;
                        if row < self.peers.len() {
                            self.selected_peer_idx = row;
                        }
                    }
                } else if self.layout.chat_area.contains(pos) {
                    self.dashboard_focus = DashboardFocus::Chat;
                } else if self.layout.health_area.contains(pos) {
                    self.dashboard_focus = DashboardFocus::Health;
                }
            }
            MouseEventKind::ScrollUp if self.layout.chat_area.contains(pos) => {
                let max_scroll = self
                    .layout
                    .chat_max_scroll
                    .max(self.chat.len().saturating_sub(1));
                self.chat_scroll = self.chat_scroll.saturating_add(3).min(max_scroll);
            }
            MouseEventKind::ScrollDown if self.layout.chat_area.contains(pos) => {
                self.chat_scroll = self.chat_scroll.saturating_sub(3);
            }
            _ => {}
        }
        Vec::new()
    }

    pub fn on_tick(&mut self) -> Vec<Out> {
        for t in &mut self.toasts {
            if t.ticks_remaining > 0 {
                t.ticks_remaining -= 1;
            }
        }
        self.toasts.retain(|t| t.ticks_remaining > 0);
        Vec::new()
    }

    pub fn on_paste(&mut self, text: String) -> Vec<Out> {
        let clean = text.trim().to_string();
        if self.modal != Modal::None {
            if matches!(self.modal, Modal::SelectSource { .. }) {
                self.source_modal_text.insert_str(&clean);
            }
            return Vec::new();
        }

        match &self.screen {
            Screen::Welcome if self.welcome_editing_name => {
                self.name.insert_str(&clean);
                self.join_setup.name.set(self.name.value());
            }
            Screen::ExchangeHost => {
                self.answer_code_input.insert_str(&clean);
            }
            Screen::JoinSetup => {
                if self.join_setup.active_field == JoinField::InviteCode {
                    self.join_setup.invite_code.insert_str(&clean);
                } else if self.join_setup.active_field == JoinField::Name {
                    self.join_setup.name.insert_str(&clean);
                } else if self.join_setup.active_field == JoinField::Turn {
                    self.join_setup.turn.insert_str(&clean);
                }
            }
            Screen::HostSetup => {
                if self.host_setup.active_field == HostField::SourceText {
                    self.host_setup.source_text.insert_str(&clean);
                } else if self.host_setup.active_field == HostField::Turn {
                    self.host_setup.turn.insert_str(&clean);
                }
            }
            Screen::Dashboard if self.dashboard_focus == DashboardFocus::Chat => {
                self.chat_input.insert_str(&clean);
            }
            _ => {}
        }
        Vec::new()
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Out> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            match self.screen {
                Screen::Welcome | Screen::Ended { .. } => return vec![Out::Quit],
                _ => {
                    self.modal = Modal::ConfirmQuit;
                    return Vec::new();
                }
            }
        }

        if self.modal != Modal::None {
            return self.handle_modal_key(key);
        }

        match &self.screen {
            Screen::Welcome => self.handle_welcome_key(key),
            Screen::HostSetup => self.handle_host_setup_key(key),
            Screen::JoinSetup => self.handle_join_setup_key(key),
            Screen::Starting { .. } => {
                if key.code == KeyCode::Esc {
                    self.modal = Modal::ConfirmQuit;
                }
                Vec::new()
            }
            Screen::ExchangeHost => self.handle_exchange_host_key(key),
            Screen::ExchangeGuest => self.handle_exchange_guest_key(key),
            Screen::Dashboard => self.handle_dashboard_key(key),
            Screen::Ended { .. } => match key.code {
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') => {
                    vec![Out::Quit]
                }
                _ => Vec::new(),
            },
        }
    }

    fn handle_modal_key(&mut self, key: KeyEvent) -> Vec<Out> {
        match &self.modal {
            Modal::Help => {
                if key.code == KeyCode::Esc
                    || key.code == KeyCode::Enter
                    || key.code == KeyCode::Char('?')
                {
                    self.modal = Modal::None;
                }
                Vec::new()
            }
            Modal::ConfirmQuit => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    self.modal = Modal::None;
                    vec![Out::Quit]
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.modal = Modal::None;
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Modal::ConfirmKick { peer_id, .. } => {
                let id = *peer_id;
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                        self.modal = Modal::None;
                        vec![Out::Core(Command::Kick(id))]
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        self.modal = Modal::None;
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Modal::ConfirmHandoff { peer_id, .. } => {
                let id = *peer_id;
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                        self.modal = Modal::None;
                        vec![Out::Core(Command::Handoff(id))]
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        self.modal = Modal::None;
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Modal::HandoffRequested { .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    self.open_select_source_modal(true, false);
                    vec![Out::Core(Command::ListApps)]
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.modal = Modal::None;
                    vec![Out::Core(Command::DeclineHandoff)]
                }
                _ => Vec::new(),
            },
            Modal::SelectSource {
                for_handoff,
                for_guest_stream,
            } => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
                    return vec![Out::PasteFromClipboard];
                }
                let for_h = *for_handoff;
                let for_g = *for_guest_stream;
                match key.code {
                    KeyCode::Esc => {
                        self.modal = Modal::None;
                        if for_h {
                            vec![Out::Core(Command::DeclineHandoff)]
                        } else {
                            Vec::new()
                        }
                    }
                    KeyCode::Up => {
                        if self.source_modal_selected_idx > 0 {
                            self.source_modal_selected_idx -= 1;
                        }
                        Vec::new()
                    }
                    KeyCode::Down => {
                        if !self.running_apps.is_empty()
                            && self.source_modal_selected_idx + 1 < self.running_apps.len()
                        {
                            self.source_modal_selected_idx += 1;
                        }
                        Vec::new()
                    }
                    KeyCode::Enter => {
                        let source = if !self.source_modal_text.is_empty() {
                            parse_source(self.source_modal_text.value())
                        } else if !self.running_apps.is_empty()
                            && self.source_modal_selected_idx < self.running_apps.len()
                        {
                            parse_source(&self.running_apps[self.source_modal_selected_idx])
                        } else {
                            parse_source("spotify.exe")
                        };

                        self.modal = Modal::None;
                        if for_h {
                            vec![Out::Core(Command::AcceptHandoff(source))]
                        } else if for_g {
                            vec![Out::Core(Command::StartStream(source))]
                        } else {
                            Vec::new()
                        }
                    }
                    _ => {
                        self.source_modal_text.handle_key(&key);
                        Vec::new()
                    }
                }
            }
            Modal::ViewLogs => {
                let max_scroll = self
                    .layout
                    .log_max_scroll
                    .max(self.logs.len().saturating_sub(1));
                match key.code {
                    KeyCode::Esc | KeyCode::Char('l') | KeyCode::Char('L') => {
                        self.modal = Modal::None;
                    }
                    KeyCode::Up => {
                        self.log_scroll = self.log_scroll.saturating_add(1).min(max_scroll);
                    }
                    KeyCode::Down => {
                        self.log_scroll = self.log_scroll.saturating_sub(1);
                    }
                    KeyCode::PageUp => {
                        self.log_scroll = self.log_scroll.saturating_add(10).min(max_scroll);
                    }
                    KeyCode::PageDown => {
                        self.log_scroll = self.log_scroll.saturating_sub(10);
                    }
                    _ => {}
                }
                Vec::new()
            }
            Modal::None => Vec::new(),
        }
    }

    fn open_select_source_modal(&mut self, for_handoff: bool, for_guest_stream: bool) {
        self.source_modal_text.clear();
        self.source_modal_selected_idx = 0;
        self.modal = Modal::SelectSource {
            for_handoff,
            for_guest_stream,
        };
    }

    fn handle_welcome_key(&mut self, key: KeyEvent) -> Vec<Out> {
        if self.welcome_editing_name {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
                return vec![Out::PasteFromClipboard];
            }
            match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Tab => {
                    self.welcome_editing_name = false;
                }
                _ => {
                    self.name.handle_key(&key);
                    self.join_setup.name.set(self.name.value());
                }
            }
            return Vec::new();
        }

        match key.code {
            KeyCode::Char('e') | KeyCode::Char('E') | KeyCode::Tab | KeyCode::Enter => {
                self.welcome_editing_name = true;
                Vec::new()
            }
            KeyCode::Char('h') | KeyCode::Char('H') => {
                self.screen = Screen::HostSetup;
                vec![Out::Core(Command::ListApps)]
            }
            KeyCode::Char('j') | KeyCode::Char('J') => {
                self.screen = Screen::JoinSetup;
                Vec::new()
            }
            KeyCode::Char('q') | KeyCode::Char('Q') => vec![Out::Quit],
            KeyCode::Char('?') => {
                self.modal = Modal::Help;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn handle_host_setup_key(&mut self, key: KeyEvent) -> Vec<Out> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
            return vec![Out::PasteFromClipboard];
        }

        match key.code {
            KeyCode::Esc => {
                self.screen = Screen::Welcome;
                Vec::new()
            }
            KeyCode::Tab | KeyCode::Down => {
                self.host_setup.active_field = self.host_setup.active_field.next();
                Vec::new()
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.host_setup.active_field = self.host_setup.active_field.prev();
                Vec::new()
            }
            KeyCode::F(5) => self.submit_host(),
            KeyCode::Enter => {
                if self.host_setup.active_field == HostField::Submit {
                    self.submit_host()
                } else {
                    self.host_setup.active_field = self.host_setup.active_field.next();
                    Vec::new()
                }
            }
            KeyCode::Char('m') if self.host_setup.active_field == HostField::MuteHost => {
                self.host_setup.mute_host = !self.host_setup.mute_host;
                Vec::new()
            }
            KeyCode::Char('o') if self.host_setup.active_field == HostField::Monitor => {
                self.host_setup.monitor = !self.host_setup.monitor;
                Vec::new()
            }
            #[cfg(target_os = "linux")]
            KeyCode::Char('d') if self.host_setup.active_field == HostField::Direct => {
                self.host_setup.direct = !self.host_setup.direct;
                Vec::new()
            }
            KeyCode::Char(' ') => match self.host_setup.active_field {
                HostField::MuteHost => {
                    self.host_setup.mute_host = !self.host_setup.mute_host;
                    Vec::new()
                }
                HostField::Monitor => {
                    self.host_setup.monitor = !self.host_setup.monitor;
                    Vec::new()
                }
                #[cfg(target_os = "linux")]
                HostField::Direct => {
                    self.host_setup.direct = !self.host_setup.direct;
                    Vec::new()
                }
                _ => {
                    self.handle_host_field_input(key);
                    Vec::new()
                }
            },
            KeyCode::Char('r') if self.host_setup.active_field == HostField::SourceApp => {
                vec![Out::Core(Command::ListApps)]
            }
            _ => {
                self.handle_host_field_input(key);
                Vec::new()
            }
        }
    }

    fn handle_host_field_input(&mut self, key: KeyEvent) {
        match self.host_setup.active_field {
            HostField::SourceApp => {
                if key.code == KeyCode::Left && self.host_setup.selected_app_idx > 0 {
                    self.host_setup.selected_app_idx -= 1;
                } else if key.code == KeyCode::Right
                    && !self.running_apps.is_empty()
                    && self.host_setup.selected_app_idx + 1 < self.running_apps.len()
                {
                    self.host_setup.selected_app_idx += 1;
                }
            }
            HostField::SourceText => {
                self.host_setup.source_text.handle_key(&key);
            }
            HostField::Bitrate => {
                if let KeyCode::Char(c) = key.code {
                    if c.is_ascii_digit() {
                        self.host_setup.bitrate.insert_char(c);
                    }
                } else {
                    self.host_setup.bitrate.handle_key(&key);
                }
            }
            HostField::Turn => {
                self.host_setup.turn.handle_key(&key);
            }
            _ => {}
        }
    }

    pub fn submit_host(&mut self) -> Vec<Out> {
        let source = if !self.host_setup.source_text.is_empty() {
            parse_source(self.host_setup.source_text.value())
        } else if !self.running_apps.is_empty()
            && self.host_setup.selected_app_idx < self.running_apps.len()
        {
            parse_source(&self.running_apps[self.host_setup.selected_app_idx])
        } else {
            parse_source("spotify.exe")
        };

        let name = if self.name.is_empty() {
            "me".to_string()
        } else {
            self.name.value().to_string()
        };

        let mut opts = HostOptions::new(source, name);
        opts.net = NetOptions {
            stun: if self.stun {
                self.stun_url
                    .clone()
                    .or_else(|| Some(soundlane_core::DEFAULT_STUN.into()))
            } else {
                None
            },
            turn: if self.host_setup.turn.is_empty() {
                None
            } else {
                Some(self.host_setup.turn.value().to_string())
            },
            output: None,
        };

        let bp: u32 = self.host_setup.bitrate.value().parse().unwrap_or(128);
        opts.bitrate_kbps = bp.clamp(16, 510);
        opts.mute_host = self.host_setup.mute_host;
        opts.monitor = self.host_setup.monitor;
        opts.direct = self.host_setup.direct;

        self.last_screen_before_starting = Screen::HostSetup;
        self.screen = Screen::Starting {
            message: "Opening broadcast room...".into(),
        };
        self.host_setup.error = None;
        vec![Out::Core(Command::Host(opts))]
    }

    fn handle_join_setup_key(&mut self, key: KeyEvent) -> Vec<Out> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
            return vec![Out::PasteFromClipboard];
        }

        match key.code {
            KeyCode::Esc => {
                self.screen = Screen::Welcome;
                Vec::new()
            }
            KeyCode::Tab | KeyCode::Down => {
                self.join_setup.active_field = self.join_setup.active_field.next();
                Vec::new()
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.join_setup.active_field = self.join_setup.active_field.prev();
                Vec::new()
            }
            KeyCode::F(5) => self.submit_join(),
            KeyCode::Enter => {
                if self.join_setup.active_field == JoinField::Submit {
                    self.submit_join()
                } else {
                    self.join_setup.active_field = self.join_setup.active_field.next();
                    Vec::new()
                }
            }
            _ => {
                match self.join_setup.active_field {
                    JoinField::InviteCode => {
                        self.join_setup.invite_code.handle_key(&key);
                    }
                    JoinField::Name => {
                        self.join_setup.name.handle_key(&key);
                    }
                    JoinField::Trim => {
                        if let KeyCode::Char(c) = key.code {
                            if c.is_ascii_digit() || (c == '-' && self.join_setup.trim.is_empty()) {
                                self.join_setup.trim.insert_char(c);
                            }
                        } else {
                            self.join_setup.trim.handle_key(&key);
                        }
                    }
                    JoinField::Turn => {
                        self.join_setup.turn.handle_key(&key);
                    }
                    JoinField::Submit => {}
                }
                Vec::new()
            }
        }
    }

    pub fn submit_join(&mut self) -> Vec<Out> {
        let invite = self.join_setup.invite_code.value().trim().to_string();
        if invite.is_empty() {
            self.join_setup.error = Some("Invite code cannot be empty".into());
            return Vec::new();
        }

        let name = if self.join_setup.name.is_empty() {
            "guest".to_string()
        } else {
            self.join_setup.name.value().to_string()
        };

        let mut opts = JoinOptions::new(name);
        opts.net = NetOptions {
            stun: if self.stun {
                self.stun_url
                    .clone()
                    .or_else(|| Some(soundlane_core::DEFAULT_STUN.into()))
            } else {
                None
            },
            turn: if self.join_setup.turn.is_empty() {
                None
            } else {
                Some(self.join_setup.turn.value().to_string())
            },
            output: None,
        };

        let trim: i32 = self.join_setup.trim.value().parse().unwrap_or(0);
        opts.trim_ms = trim;
        self.trim_ms = trim;

        self.last_screen_before_starting = Screen::JoinSetup;
        self.screen = Screen::Starting {
            message: "Connecting to host...".into(),
        };
        self.join_setup.error = None;
        vec![Out::Core(Command::Join {
            invite,
            options: opts,
        })]
    }

    fn handle_exchange_host_key(&mut self, key: KeyEvent) -> Vec<Out> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
            return vec![Out::PasteFromClipboard];
        }

        match key.code {
            KeyCode::Char('c') | KeyCode::Char('C')
                if self.answer_code_input.is_empty()
                    || key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if !self.invite_code.is_empty() {
                    self.toast("Invite code copied to clipboard", ToastKind::Success);
                    vec![Out::CopyToClipboard(self.invite_code.clone())]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Esc => {
                self.awaiting_answer_result = false;
                self.screen = Screen::Dashboard;
                vec![Out::Core(Command::CancelInvite)]
            }
            KeyCode::Enter => {
                let code = self.answer_code_input.value().trim().to_string();
                if !code.is_empty() {
                    self.answer_code_input.clear();
                    self.awaiting_answer_result = true;
                    self.connect_diagnosis = None;
                    vec![Out::Core(Command::SubmitAnswer(code))]
                } else {
                    Vec::new()
                }
            }
            _ => {
                self.answer_code_input.handle_key(&key);
                Vec::new()
            }
        }
    }

    fn handle_exchange_guest_key(&mut self, key: KeyEvent) -> Vec<Out> {
        match key.code {
            KeyCode::Char('c') | KeyCode::Char('C') => {
                if !self.guest_answer_code.is_empty() {
                    self.toast("Answer code copied to clipboard", ToastKind::Success);
                    vec![Out::CopyToClipboard(self.guest_answer_code.clone())]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Esc => {
                self.modal = Modal::ConfirmQuit;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn visible_dashboard_panels(&self) -> &'static [DashboardFocus] {
        if self.terminal_width >= 85 {
            &[
                DashboardFocus::Chat,
                DashboardFocus::Peers,
                DashboardFocus::Health,
            ]
        } else if self.terminal_width >= 60 {
            &[DashboardFocus::Chat, DashboardFocus::Peers]
        } else {
            &[DashboardFocus::Chat]
        }
    }

    fn handle_dashboard_key(&mut self, key: KeyEvent) -> Vec<Out> {
        if key.code == KeyCode::Tab || key.code == KeyCode::BackTab {
            let panels = self.visible_dashboard_panels();
            let pos = panels.iter().position(|&p| p == self.dashboard_focus);
            self.dashboard_focus = match (pos, key.code == KeyCode::Tab) {
                (Some(i), true) => panels[(i + 1) % panels.len()],
                (Some(i), false) => panels[(i + panels.len() - 1) % panels.len()],
                (None, _) => panels[0],
            };
            return Vec::new();
        }

        if self.dashboard_focus == DashboardFocus::Chat {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
                return vec![Out::PasteFromClipboard];
            }

            match key.code {
                KeyCode::Esc => {
                    let panels = self.visible_dashboard_panels();
                    self.dashboard_focus = if panels.contains(&DashboardFocus::Peers) {
                        DashboardFocus::Peers
                    } else {
                        DashboardFocus::Chat
                    };
                    Vec::new()
                }
                KeyCode::Enter => {
                    let msg = self.chat_input.value().trim().to_string();
                    if !msg.is_empty() {
                        self.chat_input.clear();
                        self.chat_scroll = 0;
                        vec![Out::Core(Command::SendChat(msg))]
                    } else {
                        Vec::new()
                    }
                }
                KeyCode::PageUp => {
                    let max_scroll = self
                        .layout
                        .chat_max_scroll
                        .max(self.chat.len().saturating_sub(1));
                    self.chat_scroll = self.chat_scroll.saturating_add(5).min(max_scroll);
                    Vec::new()
                }
                KeyCode::PageDown => {
                    self.chat_scroll = self.chat_scroll.saturating_sub(5);
                    Vec::new()
                }
                _ => {
                    self.chat_input.handle_key(&key);
                    Vec::new()
                }
            }
        } else {
            // Hotkeys when Chat input is not focused
            match key.code {
                KeyCode::Char('?') => {
                    self.modal = Modal::Help;
                    Vec::new()
                }
                KeyCode::Char('l') | KeyCode::Char('L') => {
                    self.modal = Modal::ViewLogs;
                    Vec::new()
                }
                KeyCode::Char('q') | KeyCode::Char('Q') => {
                    self.modal = Modal::ConfirmQuit;
                    Vec::new()
                }
                KeyCode::Char(' ') => vec![Out::Core(Command::PlayPause)],
                KeyCode::Char('p') | KeyCode::Char('<') => vec![Out::Core(Command::PrevTrack)],
                KeyCode::Char('n') | KeyCode::Char('>') => vec![Out::Core(Command::NextTrack)],
                KeyCode::Char('+') | KeyCode::Char('=') => {
                    self.volume = self.volume.saturating_add(5).min(100);
                    vec![Out::Core(Command::SetVolume(self.volume))]
                }
                KeyCode::Char('-') | KeyCode::Char('_') => {
                    self.volume = self.volume.saturating_sub(5);
                    vec![Out::Core(Command::SetVolume(self.volume))]
                }
                KeyCode::Char('/') => {
                    self.dashboard_focus = DashboardFocus::Chat;
                    Vec::new()
                }
                _ => {
                    if self.role == Role::Host {
                        self.handle_host_dashboard_key(key)
                    } else {
                        self.handle_guest_dashboard_key(key)
                    }
                }
            }
        }
    }

    fn handle_host_dashboard_key(&mut self, key: KeyEvent) -> Vec<Out> {
        match key.code {
            KeyCode::Char('i') | KeyCode::Char('I') => {
                vec![Out::Core(Command::NewInvite)]
            }
            KeyCode::Char('r') | KeyCode::Char('R') => {
                vec![Out::Core(Command::ListPeers)]
            }
            KeyCode::Up => {
                if self.selected_peer_idx > 0 {
                    self.selected_peer_idx -= 1;
                }
                Vec::new()
            }
            KeyCode::Down => {
                if !self.peers.is_empty() && self.selected_peer_idx + 1 < self.peers.len() {
                    self.selected_peer_idx += 1;
                }
                Vec::new()
            }
            KeyCode::Char('a') => {
                if let Some(peer) = self.peers.get(self.selected_peer_idx) {
                    let id = peer.id;
                    vec![
                        Out::Core(Command::Allow {
                            peer: id,
                            permission: Permission::Stream,
                        }),
                        Out::Core(Command::ListPeers),
                    ]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Char('d') => {
                if let Some(peer) = self.peers.get(self.selected_peer_idx) {
                    let id = peer.id;
                    vec![
                        Out::Core(Command::Deny {
                            peer: id,
                            permission: Permission::Stream,
                        }),
                        Out::Core(Command::ListPeers),
                    ]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Char('A') => {
                if let Some(peer) = self.peers.get(self.selected_peer_idx) {
                    let id = peer.id;
                    vec![
                        Out::Core(Command::Allow {
                            peer: id,
                            permission: Permission::Media,
                        }),
                        Out::Core(Command::ListPeers),
                    ]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Char('D') => {
                if let Some(peer) = self.peers.get(self.selected_peer_idx) {
                    let id = peer.id;
                    vec![
                        Out::Core(Command::Deny {
                            peer: id,
                            permission: Permission::Media,
                        }),
                        Out::Core(Command::ListPeers),
                    ]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Char('k') | KeyCode::Char('K') => {
                if let Some(peer) = self.peers.get(self.selected_peer_idx) {
                    self.modal = Modal::ConfirmKick {
                        peer_id: peer.id,
                        peer_name: peer.name.clone(),
                    };
                }
                Vec::new()
            }
            KeyCode::Char('h') | KeyCode::Char('H') => {
                if let Some(peer) = self.peers.get(self.selected_peer_idx) {
                    self.modal = Modal::ConfirmHandoff {
                        peer_id: peer.id,
                        peer_name: peer.name.clone(),
                    };
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn handle_guest_dashboard_key(&mut self, key: KeyEvent) -> Vec<Out> {
        match key.code {
            KeyCode::Char('s') => {
                self.open_select_source_modal(false, true);
                vec![Out::Core(Command::ListApps)]
            }
            KeyCode::Char('S') => vec![Out::Core(Command::StopStream)],
            KeyCode::Char('[') => {
                self.trim_ms -= 10;
                vec![Out::Core(Command::SetTrim(self.trim_ms))]
            }
            KeyCode::Char(']') => {
                self.trim_ms += 10;
                vec![Out::Core(Command::SetTrim(self.trim_ms))]
            }
            KeyCode::Char('r') | KeyCode::Char('R') => vec![Out::Core(Command::Status)],
            _ => Vec::new(),
        }
    }

    pub fn on_core(&mut self, ev: Event) -> Vec<Out> {
        match ev {
            Event::Hosting {
                app,
                delay_ms,
                monitored,
                note,
            } => {
                self.hosting_app = app.clone();
                self.hosting_delay_ms = delay_ms;
                self.hosting_monitored = monitored;
                self.role = Role::Host;
                self.screen = Screen::ExchangeHost;
                if let Some(n) = note {
                    self.toast(n, ToastKind::Info);
                }
                self.toast(
                    format!("Room open! Broadcasting: {app}"),
                    ToastKind::Success,
                );
                vec![Out::Core(Command::NewInvite)]
            }
            Event::InviteReady { code, stun } => {
                self.invite_code = code.clone();
                self.awaiting_answer_result = false;
                self.connect_diagnosis = None;
                self.screen = Screen::ExchangeHost;
                if !stun && !self.stun {
                    self.toast(
                        "Invite auto-copied (pure P2P LAN/VPN/IPv6 mode)",
                        ToastKind::Warning,
                    );
                } else {
                    self.toast("Invite code auto-copied to clipboard", ToastKind::Success);
                }
                vec![Out::CopyToClipboard(code)]
            }
            Event::AnswerReady { code } => {
                self.guest_answer_code = code.clone();
                self.screen = Screen::ExchangeGuest;
                self.toast("Answer code auto-copied — send to host", ToastKind::Success);
                vec![Out::CopyToClipboard(code)]
            }
            Event::Connected { app } => {
                self.hosting_app = app.clone();
                self.role = Role::Guest;
                self.screen = Screen::Dashboard;
                self.toast(format!("Connected! Listening to {app}"), ToastKind::Success);
                self.push_system_chat(format!("Connected to {app}"));
                vec![Out::Core(Command::Status)]
            }
            Event::PeerJoined { id, name } => {
                self.awaiting_answer_result = false;
                self.connect_diagnosis = None;
                let msg = format!("{name} joined (peer {id})");
                self.toast(format!("[+] {msg}"), ToastKind::Success);
                self.push_system_chat(msg);
                if self.screen == Screen::ExchangeHost {
                    self.screen = Screen::Dashboard;
                }
                vec![Out::Core(Command::ListPeers)]
            }
            Event::PeerLeft { id, name, reason } => {
                let msg = format!("{name} (peer {id}) left: {reason}");
                self.toast(format!("[-] {msg}"), ToastKind::Info);
                self.push_system_chat(msg);
                vec![Out::Core(Command::ListPeers)]
            }
            Event::Peers(list) => {
                self.peers = list;
                if self.selected_peer_idx >= self.peers.len() && !self.peers.is_empty() {
                    self.selected_peer_idx = self.peers.len() - 1;
                }
                Vec::new()
            }
            Event::ChatMessage { from, text, own } => {
                let msg = ChatMessage {
                    from,
                    text,
                    own,
                    system: false,
                    timestamp: local_hhmmss(),
                };
                self.chat.push(msg);
                if self.chat.len() > 500 {
                    self.chat.remove(0);
                }
                Vec::new()
            }
            Event::Latency(info) => {
                self.latency = Some(info);
                Vec::new()
            }
            Event::PermissionChanged { stream, media } => {
                self.can_stream = stream;
                self.can_media = media;
                let yn = |b| if b { "granted" } else { "revoked" };
                self.toast(
                    format!(
                        "Permissions updated: stream={}, media={}",
                        yn(stream),
                        yn(media)
                    ),
                    ToastKind::Info,
                );
                Vec::new()
            }
            Event::MediaResult { ok, message } => {
                self.toast(
                    message,
                    if ok {
                        ToastKind::Success
                    } else {
                        ToastKind::Error
                    },
                );
                Vec::new()
            }
            Event::Apps(apps) => {
                self.running_apps = apps;
                let max_idx = self.running_apps.len().saturating_sub(1);
                self.host_setup.selected_app_idx = self.host_setup.selected_app_idx.min(max_idx);
                self.source_modal_selected_idx = self.source_modal_selected_idx.min(max_idx);
                Vec::new()
            }
            Event::HandoffRequested { from } => {
                self.modal = Modal::HandoffRequested { from };
                Vec::new()
            }
            Event::HandoffStatus(s) => {
                self.push_system_chat(s.clone());
                self.toast(s, ToastKind::Info);
                Vec::new()
            }
            Event::RoleChanged(role) => {
                self.role = role.clone();
                if role == Role::Host {
                    self.latency = None;
                } else {
                    self.peers.clear();
                    self.selected_peer_idx = 0;
                }
                let role_msg = format!(
                    "Role changed: you are now {}",
                    if role == Role::Host { "Host" } else { "Guest" }
                );
                self.push_system_chat(role_msg.clone());
                self.toast(role_msg, ToastKind::Success);
                vec![if role == Role::Host {
                    Out::Core(Command::ListPeers)
                } else {
                    Out::Core(Command::Status)
                }]
            }
            Event::Info(s) => {
                self.logs.push(format!("[info] {s}"));
                if self.logs.len() > 200 {
                    self.logs.remove(0);
                }
                self.toast(s, ToastKind::Info);
                Vec::new()
            }
            Event::ConnectFailed { diagnosis } => {
                self.awaiting_answer_result = false;
                self.connect_diagnosis = Some(diagnosis.clone());
                self.logs.push(format!("[connect failed] {diagnosis}"));
                if self.logs.len() > 200 {
                    self.logs.remove(0);
                }
                let msg = if self.role == Role::Host {
                    "Could not connect to peer"
                } else {
                    "Could not connect to host"
                };
                self.toast(msg, ToastKind::Error);
                Vec::new()
            }
            Event::Error(e) => {
                self.logs.push(format!("[error] {e}"));
                if self.logs.len() > 200 {
                    self.logs.remove(0);
                }
                if matches!(self.screen, Screen::Starting { .. }) {
                    if self.last_screen_before_starting == Screen::HostSetup {
                        self.host_setup.error = Some(e.clone());
                        self.screen = Screen::HostSetup;
                    } else {
                        self.join_setup.error = Some(e.clone());
                        self.screen = Screen::JoinSetup;
                    }
                    self.toast(e, ToastKind::Error);
                    Vec::new()
                } else if self.screen == Screen::ExchangeHost && self.awaiting_answer_result {
                    self.awaiting_answer_result = false;
                    self.invite_code.clear();
                    self.toast(e, ToastKind::Error);
                    vec![Out::Core(Command::NewInvite)]
                } else {
                    self.toast(e, ToastKind::Error);
                    Vec::new()
                }
            }
            Event::Ended { reason } => {
                self.screen = Screen::Ended { reason };
                Vec::new()
            }
        }
    }
}

fn parse_source(s: &str) -> Source {
    match s.trim().parse::<u32>() {
        Ok(n) if !cfg!(windows) && !cfg!(target_os = "linux") => Source::Device(n),
        _ => Source::App(s.trim().to_string()),
    }
}

pub fn local_hhmmss() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Tm {
            tm_sec: i32,
            tm_min: i32,
            tm_hour: i32,
            tm_mday: i32,
            tm_mon: i32,
            tm_year: i32,
            tm_wday: i32,
            tm_yday: i32,
            tm_isdst: i32,
        }
        extern "C" {
            fn _time64(t: *mut i64) -> i64;
            fn _localtime64_s(tm: *mut Tm, time: *const i64) -> i32;
        }
        unsafe {
            let t = _time64(std::ptr::null_mut());
            let mut tm: Tm = std::mem::zeroed();
            if t >= 0
                && _localtime64_s(&mut tm, &t) == 0
                && (0..=23).contains(&tm.tm_hour)
                && (0..=59).contains(&tm.tm_min)
                && (0..=60).contains(&tm.tm_sec)
            {
                return format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
            }
        }
    }

    #[cfg(unix)]
    {
        #[repr(C)]
        struct Tm {
            tm_sec: std::os::raw::c_int,
            tm_min: std::os::raw::c_int,
            tm_hour: std::os::raw::c_int,
            tm_mday: std::os::raw::c_int,
            tm_mon: std::os::raw::c_int,
            tm_year: std::os::raw::c_int,
            tm_wday: std::os::raw::c_int,
            tm_yday: std::os::raw::c_int,
            tm_isdst: std::os::raw::c_int,
            tm_gmtoff: std::os::raw::c_long,
            tm_zone: *const std::os::raw::c_char,
        }
        extern "C" {
            fn time(t: *mut i64) -> i64;
            fn localtime_r(time: *const i64, tm: *mut Tm) -> *mut Tm;
        }
        unsafe {
            let t = time(std::ptr::null_mut());
            let mut tm: Tm = std::mem::zeroed();
            if t >= 0
                && !localtime_r(&t, &mut tm).is_null()
                && (0..=23).contains(&tm.tm_hour)
                && (0..=59).contains(&tm.tm_min)
                && (0..=60).contains(&tm.tm_sec)
            {
                return format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
            }
        }
    }

    use std::time::SystemTime;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let sec = now % 60;
    let min = (now / 60) % 60;
    let hour = (now / 3600) % 24;
    format!("{:02}:{:02}:{:02}", hour, min, sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_welcome_navigation() {
        let mut app = App::new("test_user".into(), None, true);
        assert_eq!(app.screen, Screen::Welcome);

        let outs = app.on_key(KeyEvent::from(KeyCode::Char('h')));
        assert_eq!(app.screen, Screen::HostSetup);
        assert!(matches!(outs[0], Out::Core(Command::ListApps)));

        let _ = app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Welcome);

        let _ = app.on_key(KeyEvent::from(KeyCode::Char('j')));
        assert_eq!(app.screen, Screen::JoinSetup);

        let _ = app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Welcome);

        let outs = app.on_key(KeyEvent::from(KeyCode::Char('q')));
        assert!(matches!(outs[0], Out::Quit));
    }

    #[test]
    fn test_submit_host_creates_command() {
        let mut app = App::new("alice".into(), Some("stun:my-stun:1234".into()), true);
        app.screen = Screen::HostSetup;
        app.host_setup.source_text.set("firefox.exe");
        app.host_setup.bitrate.set("192");
        app.host_setup.mute_host = true;

        let outs = app.submit_host();
        assert_eq!(outs.len(), 1);
        if let Out::Core(Command::Host(opts)) = &outs[0] {
            assert_eq!(opts.name, "alice");
            assert_eq!(opts.source, Source::App("firefox.exe".into()));
            assert_eq!(opts.bitrate_kbps, 192);
            assert!(opts.mute_host);
            assert_eq!(opts.net.stun, Some("stun:my-stun:1234".into()));
        } else {
            panic!("Expected Command::Host");
        }
        assert!(matches!(app.screen, Screen::Starting { .. }));
    }

    #[test]
    fn test_error_while_starting_returns_to_setup() {
        let mut app = App::new("bob".into(), None, true);
        app.screen = Screen::HostSetup;
        let _ = app.submit_host();
        assert!(matches!(app.screen, Screen::Starting { .. }));

        let _ = app.on_core(Event::Error("Device not available".into()));
        assert_eq!(app.screen, Screen::HostSetup);
        assert_eq!(app.host_setup.error, Some("Device not available".into()));
    }

    #[test]
    fn test_join_submit_parses_trim() {
        let mut app = App::new("carol".into(), None, true);
        app.screen = Screen::JoinSetup;
        app.join_setup.invite_code.set("O-TESTINVITECODE");
        app.join_setup.trim.set("-50");

        let outs = app.submit_join();
        assert_eq!(outs.len(), 1);
        if let Out::Core(Command::Join { invite, options }) = &outs[0] {
            assert_eq!(invite, "O-TESTINVITECODE");
            assert_eq!(options.name, "carol");
            assert_eq!(options.trim_ms, -50);
        } else {
            panic!("Expected Command::Join");
        }
    }

    #[test]
    fn test_hosting_event_sends_new_invite() {
        let mut app = App::new("host".into(), None, true);
        let outs = app.on_core(Event::Hosting {
            app: "spotify.exe".into(),
            delay_ms: 400,
            monitored: true,
            note: None,
        });

        assert_eq!(app.screen, Screen::ExchangeHost);
        assert_eq!(outs.len(), 1);
        assert!(matches!(outs[0], Out::Core(Command::NewInvite)));
    }

    #[test]
    fn test_dashboard_chat_and_volume() {
        let mut app = App::new("guest".into(), None, true);
        let _ = app.on_core(Event::Connected {
            app: "spotify.exe".into(),
        });
        assert_eq!(app.screen, Screen::Dashboard);
        assert_eq!(app.role, Role::Guest);

        // Chat typing and sending
        app.dashboard_focus = DashboardFocus::Chat;
        app.chat_input.set("Hello soundlane!");
        let outs = app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(outs.len(), 1);
        if let Out::Core(Command::SendChat(msg)) = &outs[0] {
            assert_eq!(msg, "Hello soundlane!");
        } else {
            panic!("Expected Command::SendChat");
        }
        assert_eq!(app.chat_input.value(), "");

        // Volume control
        app.dashboard_focus = DashboardFocus::Peers;
        let outs = app.on_key(KeyEvent::from(KeyCode::Char('-')));
        assert_eq!(app.volume, 95);
        if let Out::Core(Command::SetVolume(vol)) = &outs[0] {
            assert_eq!(*vol, 95);
        } else {
            panic!("Expected Command::SetVolume");
        }
    }

    #[test]
    fn test_welcome_name_editing_allows_hotkey_letters() {
        let mut app = App::new("me".into(), None, true);
        let _ = app.on_key(KeyEvent::from(KeyCode::Char('e')));
        assert!(app.welcome_editing_name);

        for c in ['j', 'o', 's', 'h', 'q', '?'] {
            let outs = app.on_key(KeyEvent::from(KeyCode::Char(c)));
            assert!(outs.is_empty());
            assert_eq!(app.screen, Screen::Welcome);
            assert_eq!(app.modal, Modal::None);
        }
        assert_eq!(app.name.value(), "mejoshq?");
        assert_eq!(app.join_setup.name.value(), "mejoshq?");

        let _ = app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(!app.welcome_editing_name);
        let outs = app.on_key(KeyEvent::from(KeyCode::Char('q')));
        assert!(matches!(outs[0], Out::Quit));
    }

    #[test]
    fn test_exchange_host_c_copies_only_when_empty() {
        let mut app = App::new("host".into(), None, true);
        app.screen = Screen::ExchangeHost;
        app.invite_code = "O-INVITE".into();

        // When answer input is empty, 'c' copies invite
        let outs = app.on_key(KeyEvent::from(KeyCode::Char('c')));
        assert!(matches!(&outs[0], Out::CopyToClipboard(s) if s == "O-INVITE"));

        // When typing an answer code, 'c' and 'C' are inserted into input
        let _ = app.on_key(KeyEvent::from(KeyCode::Char('A')));
        let _ = app.on_key(KeyEvent::from(KeyCode::Char('-')));
        let outs_c = app.on_key(KeyEvent::from(KeyCode::Char('c')));
        let outs_cap = app.on_key(KeyEvent::from(KeyCode::Char('C')));
        assert!(outs_c.is_empty());
        assert!(outs_cap.is_empty());
        assert_eq!(app.answer_code_input.value(), "A-cC");
    }

    #[test]
    fn test_exchange_host_bad_answer_requests_new_invite() {
        let mut app = App::new("host".into(), None, true);
        app.screen = Screen::ExchangeHost;
        app.invite_code = "O-OLD".into();
        app.answer_code_input.set("A-BAD");

        let outs = app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(outs[0], Out::Core(Command::SubmitAnswer(_))));

        let outs = app.on_core(Event::Error("bad answer code".into()));
        assert!(app.invite_code.is_empty());
        assert!(matches!(outs[0], Out::Core(Command::NewInvite)));
    }

    #[test]
    fn test_role_changed_clears_stale_role_state() {
        let mut app = App::new("user".into(), None, true);
        app.screen = Screen::Dashboard;
        app.role = Role::Guest;
        app.latency = Some(LatencyInfo::default());

        let _ = app.on_core(Event::RoleChanged(Role::Host));
        assert_eq!(app.role, Role::Host);
        assert!(app.latency.is_none());

        app.peers.push(PeerInfo {
            id: 1,
            name: "alice".into(),
            state: "connected".into(),
            can_stream: false,
            can_media: false,
        });
        let _ = app.on_core(Event::RoleChanged(Role::Guest));
        assert_eq!(app.role, Role::Guest);
        assert!(app.peers.is_empty());
    }

    #[test]
    fn test_select_source_modal_resets_state_on_open() {
        let mut app = App::new("guest".into(), None, true);
        app.screen = Screen::Dashboard;
        app.role = Role::Guest;
        app.dashboard_focus = DashboardFocus::Peers;
        app.source_modal_text.set("old.exe");
        app.source_modal_selected_idx = 2;

        let _ = app.on_key(KeyEvent::from(KeyCode::Char('s')));
        assert!(matches!(
            app.modal,
            Modal::SelectSource {
                for_guest_stream: true,
                ..
            }
        ));
        assert!(app.source_modal_text.is_empty());
        assert_eq!(app.source_modal_selected_idx, 0);
    }

    #[test]
    fn test_narrow_terminal_tab_skips_hidden_health_panel() {
        let mut app = App::new("guest".into(), None, true);
        app.screen = Screen::Dashboard;
        app.terminal_width = 70;
        app.dashboard_focus = DashboardFocus::Peers;

        let _ = app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(app.dashboard_focus, DashboardFocus::Chat);

        let _ = app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(app.dashboard_focus, DashboardFocus::Peers);
    }

    #[test]
    fn test_chat_and_log_scroll_clamping() {
        let mut app = App::new("guest".into(), None, true);
        app.screen = Screen::Dashboard;
        app.dashboard_focus = DashboardFocus::Chat;
        for i in 0..3 {
            let _ = app.on_core(Event::ChatMessage {
                from: "alice".into(),
                text: format!("msg {i}"),
                own: false,
            });
            let _ = app.on_core(Event::Info(format!("log {i}")));
        }

        let _ = app.on_key(KeyEvent::from(KeyCode::PageUp));
        assert_eq!(app.chat_scroll, 2);

        app.modal = Modal::ViewLogs;
        let _ = app.on_key(KeyEvent::from(KeyCode::PageUp));
        assert_eq!(app.log_scroll, 2);
    }

    #[test]
    fn test_local_hhmmss_format() {
        let ts = local_hhmmss();
        assert_eq!(ts.len(), 8);
        assert_eq!(&ts[2..3], ":");
        assert_eq!(&ts[5..6], ":");
        let h: u32 = ts[0..2].parse().unwrap();
        let m: u32 = ts[3..5].parse().unwrap();
        let s: u32 = ts[6..8].parse().unwrap();
        assert!(h <= 23 && m <= 59 && s <= 60);
    }

    #[test]
    fn test_auto_copy_on_invite_and_answer_ready() {
        let mut host = App::new(
            "host".into(),
            Some(soundlane_core::DEFAULT_STUN.into()),
            true,
        );
        let outs = host.on_core(Event::InviteReady {
            code: "O-AUTO-INV".into(),
            stun: true,
        });
        assert!(matches!(&outs[0], Out::CopyToClipboard(c) if c == "O-AUTO-INV"));

        let mut guest = App::new(
            "guest".into(),
            Some(soundlane_core::DEFAULT_STUN.into()),
            true,
        );
        let outs = guest.on_core(Event::AnswerReady {
            code: "A-AUTO-ANS".into(),
        });
        assert!(matches!(&outs[0], Out::CopyToClipboard(c) if c == "A-AUTO-ANS"));
    }

    #[test]
    fn test_inline_system_notices_in_chat() {
        let mut app = App::new("host".into(), None, true);
        let _ = app.on_core(Event::PeerJoined {
            id: 1,
            name: "alice".into(),
        });
        let _ = app.on_core(Event::HandoffStatus("asking alice...".into()));
        let _ = app.on_core(Event::PeerLeft {
            id: 1,
            name: "alice".into(),
            reason: "bye".into(),
        });
        let _ = app.on_core(Event::RoleChanged(Role::Guest));

        assert_eq!(app.chat.len(), 4);
        assert!(app.chat.iter().all(|m| m.system));
        assert!(app.chat[0].text.contains("alice joined"));
        assert!(app.chat[2].text.contains("alice (peer 1) left"));
        assert!(app.chat[3].text.contains("Guest"));
    }

    #[test]
    fn test_mouse_focus_peer_select_and_scroll() {
        use ratatui::layout::Rect;
        let mut app = App::new("host".into(), None, true);
        app.screen = Screen::Dashboard;
        app.role = Role::Host;
        app.peers = vec![
            PeerInfo {
                id: 1,
                name: "alice".into(),
                state: "connected".into(),
                can_stream: false,
                can_media: false,
            },
            PeerInfo {
                id: 2,
                name: "bob".into(),
                state: "connected".into(),
                can_stream: false,
                can_media: false,
            },
        ];
        app.layout = DashboardLayout {
            peers_area: Rect::new(0, 3, 26, 20),
            peers_inner: Rect::new(1, 4, 24, 18),
            chat_area: Rect::new(26, 3, 46, 20),
            health_area: Rect::new(72, 3, 28, 20),
            chat_max_scroll: 10,
            log_max_scroll: 5,
        };

        let _ = app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 30,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.dashboard_focus, DashboardFocus::Chat);

        let _ = app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 5,
            row: 5, // peers_inner.y (4) + 1 -> index 1 ("bob")
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.dashboard_focus, DashboardFocus::Peers);
        assert_eq!(app.selected_peer_idx, 1);

        let _ = app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 30,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.chat_scroll, 3);
    }

    #[test]
    fn test_wrap_chat_lines_splits_long_messages() {
        let msgs = vec![ChatMessage {
            from: "alice".into(),
            text: "hello world this is a long message".into(),
            own: false,
            system: false,
            timestamp: "12:00:00".into(),
        }];
        let wrapped = crate::ui::dashboard::wrap_chat_lines(&msgs, 15);
        assert!(wrapped.len() >= 3);
    }

    #[test]
    fn test_dashboard_media_track_keys() {
        let mut app = App::new("guest".into(), None, true);
        app.screen = Screen::Dashboard;
        app.dashboard_focus = DashboardFocus::Peers;

        assert!(matches!(
            app.on_key(KeyEvent::from(KeyCode::Char('p')))[0],
            Out::Core(Command::PrevTrack)
        ));
        assert!(matches!(
            app.on_key(KeyEvent::from(KeyCode::Char('<')))[0],
            Out::Core(Command::PrevTrack)
        ));
        assert!(matches!(
            app.on_key(KeyEvent::from(KeyCode::Char('n')))[0],
            Out::Core(Command::NextTrack)
        ));
        assert!(matches!(
            app.on_key(KeyEvent::from(KeyCode::Char('>')))[0],
            Out::Core(Command::NextTrack)
        ));

        app.dashboard_focus = DashboardFocus::Chat;
        assert!(app.on_key(KeyEvent::from(KeyCode::Char('p'))).is_empty());
        assert!(app.on_key(KeyEvent::from(KeyCode::Char('n'))).is_empty());
        assert_eq!(app.chat_input.value(), "pn");
    }
}
