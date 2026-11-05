use soundlane_core::{Command, Event, Source};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    HostSetup,
    JoinSetup,
    Starting,
    HostingPlaceholder { app: String },
    AnswerPlaceholder { code: String },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct App {
    pub screen: Screen,
    pub name: String,
    pub stun: bool,
    pub stun_url: Option<String>,
    pub turn: String,
    pub source_text: String,
    pub apps: Vec<String>,
    pub selected_app: usize,
    pub bitrate: String,
    pub mute_host: bool,
    pub monitor: bool,
    pub direct: bool,
    pub invite: String,
    pub trim: String,
    pub field: usize,
    pub host_error: Option<String>,
    pub join_error: Option<String>,
    pub starting: bool,
}

impl App {
    pub fn new(name: String, stun_url: Option<String>) -> Self {
        Self {
            screen: Screen::Welcome,
            name,
            stun: stun_url.is_some(),
            stun_url,
            turn: String::new(),
            source_text: String::new(),
            apps: Vec::new(),
            selected_app: 0,
            bitrate: "128".into(),
            mute_host: false,
            monitor: false,
            direct: false,
            invite: String::new(),
            trim: "0".into(),
            field: 0,
            host_error: None,
            join_error: None,
            starting: false,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum Out {
    Core(Command),
    CopyToClipboard(String),
    PasteFromClipboard,
    Quit,
}

impl App {
    pub fn on_key(&mut self, key: &str) -> Vec<Out> {
        match self.screen {
            Screen::Welcome => match key {
                "n" => {
                    self.screen = Screen::HostSetup;
                    vec![]
                }
                "s" => {
                    self.stun = !self.stun;
                    vec![]
                }
                "H" => {
                    self.screen = Screen::HostSetup;
                    vec![]
                }
                "J" => {
                    self.screen = Screen::JoinSetup;
                    vec![]
                }
                "Q" => {
                    vec![Out::Quit]
                }
                _ => vec![],
            },
            Screen::HostSetup => {
                if key == "Esc" {
                    self.screen = Screen::Welcome;
                    return vec![];
                }
                if key == "F5" || key == "Enter" {
                    return self.submit_host();
                }
                vec![]
            }
            Screen::JoinSetup => {
                if key == "Esc" {
                    self.screen = Screen::Welcome;
                    return vec![];
                }
                if key == "F5" || key == "Enter" {
                    return self.submit_join();
                }
                vec![]
            }
            _ => vec![],
        }
    }

    fn submit_host(&mut self) -> Vec<Out> {
        let source = if !self.apps.is_empty() && self.selected_app < self.apps.len() {
            Source::App(self.apps[self.selected_app].clone())
        } else if !self.source_text.is_empty() {
            Source::App(self.source_text.clone())
        } else {
            Source::App("".into())
        };
        let mut opts = soundlane_core::HostOptions::new(source, self.name.clone());
        opts.net.stun = if self.stun {
            self.stun_url.clone()
        } else {
            None
        };
        opts.net.turn = if self.turn.is_empty() {
            None
        } else {
            Some(self.turn.clone())
        };
        let bp: u32 = self.bitrate.parse().unwrap_or(128);
        opts.bitrate_kbps = bp.clamp(16, 510);
        opts.mute_host = self.mute_host;
        opts.monitor = self.monitor;
        opts.direct = self.direct;
        self.screen = Screen::Starting;
        self.starting = true;
        self.host_error = None;
        vec![Out::Core(Command::Host(opts))]
    }

    fn submit_join(&mut self) -> Vec<Out> {
        let mut opts = soundlane_core::JoinOptions::new(self.name.clone());
        opts.net.stun = if self.stun {
            self.stun_url.clone()
        } else {
            None
        };
        opts.net.turn = if self.turn.is_empty() {
            None
        } else {
            Some(self.turn.clone())
        };
        let trim: i32 = self.trim.parse().unwrap_or(0);
        opts.trim_ms = trim;
        vec![Out::Core(Command::Join {
            invite: self.invite.clone(),
            options: opts,
        })]
    }

    pub fn on_core(&mut self, ev: Event) -> Vec<Out> {
        match ev {
            Event::Apps(apps) => {
                self.apps = apps;
                vec![]
            }
            Event::Error(e) => {
                if self.starting {
                    self.starting = false;
                    self.screen = Screen::HostSetup;
                    self.host_error = Some(e);
                } else {
                    self.join_error = Some(e);
                }
                vec![]
            }
            Event::Hosting { app, .. } => {
                self.starting = false;
                self.screen = Screen::HostingPlaceholder { app };
                vec![]
            }
            Event::AnswerReady { code } => {
                self.screen = Screen::AnswerPlaceholder { code };
                vec![]
            }
            _ => vec![],
        }
    }
    #[allow(dead_code)]
    pub fn on_tick(&mut self) -> Vec<Out> {
        vec![]
    }
}
