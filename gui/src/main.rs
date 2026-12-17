#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod config;
mod state;

use apps::describe_app;
use clap::Parser;
use config::GuiConfig;
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use soundlane_core::api::{Event, DEFAULT_SIGNAL, DEFAULT_STUN};
use soundlane_core::{CoreHandle, VERSION};
use state::{short_code_preview, GuiState, ModalKind, Out, Screen, ToastKind, WAVE_BAR_COUNT};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::include_modules!();

#[derive(Parser, Debug)]
#[command(
    name = "soundlane-gui",
    version = VERSION,
    about = "Serverless P2P shared listening — Slint desktop GUI"
)]
struct Cli {
    /// Use mock core with simulated audio and dummy peers (no networking/soundcard needed)
    #[arg(long)]
    mock: bool,

    /// Initial display name (overrides saved config for this session)
    #[arg(long)]
    name: Option<String>,

    /// Public STUN server URL for NAT traversal (default: Google STUN)
    #[arg(long)]
    stun: Option<String>,

    /// Disable STUN and use pure P2P only (for completely offline LAN/VPN/IPv6)
    #[arg(long, conflicts_with = "stun")]
    no_stun: bool,

    /// Signalling broker URL for short room codes (default: https://ntfy.sh)
    #[arg(long)]
    signal: Option<String>,

    /// Disable short room-code signalling and use manual O-/A- invite codes only
    #[arg(long, conflicts_with = "signal")]
    no_signal: bool,

    /// Skip automatic check for updates on startup
    #[arg(long)]
    no_update_check: bool,
}

struct AppRuntime {
    core: CoreHandle,
    state: GuiState,
    apps_model: Rc<VecModel<AppRow>>,
    peers_model: Rc<VecModel<PeerRow>>,
    wave_model: Rc<VecModel<f32>>,
    clipboard: Option<arboard::Clipboard>,
}

impl AppRuntime {
    fn decode_slint_image(bytes: &[u8]) -> Option<slint::Image> {
        let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let buf =
            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
        Some(slint::Image::from_rgba8(buf))
    }

    fn spawn_core(mock: bool) -> CoreHandle {
        if mock {
            soundlane_core::mock::spawn()
        } else {
            soundlane_core::spawn()
        }
    }

    fn ensure_clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    fn copy_text(&mut self, text: &str) {
        if let Some(cb) = self.ensure_clipboard() {
            if cb.set_text(text.to_string()).is_err() {
                self.state
                    .set_toast("Clipboard copy unavailable", ToastKind::Warning);
            }
        } else {
            self.state
                .set_toast("Clipboard unavailable", ToastKind::Warning);
        }
    }

    fn paste_text(&mut self) -> Option<String> {
        let Some(cb) = self.ensure_clipboard() else {
            self.state
                .set_toast("Clipboard unavailable", ToastKind::Warning);
            return None;
        };
        match cb.get_text() {
            Ok(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
            _ => {
                self.state
                    .set_toast("Clipboard is empty", ToastKind::Warning);
                None
            }
        }
    }

    fn run_outs(&mut self, outs: Vec<Out>, window: &MainWindow) {
        for out in outs {
            match out {
                Out::Core(cmd) => self.core.send(cmd),
                Out::CopyClipboard(code) => self.copy_text(&code),
                Out::SaveConfig(cfg) => cfg.save(),
                Out::RespawnCore => {
                    self.core = Self::spawn_core(self.state.mock);
                }
                Out::RestartApp => {
                    if self.state.mock {
                        self.state
                            .set_toast("Mock mode: restart skipped", ToastKind::Info);
                    } else {
                        match soundlane_core::update::relaunch_after_update() {
                            Ok(()) => {
                                let _ = window.hide();
                                let _ = slint::quit_event_loop();
                            }
                            Err(e) => {
                                self.state
                                    .set_toast(format!("Restart failed: {e}"), ToastKind::Error);
                            }
                        }
                    }
                }
                Out::ExitApp => {
                    let _ = window.hide();
                    let _ = slint::quit_event_loop();
                }
            }
        }
    }

    fn sync_wave(&self, window: &MainWindow) {
        for (i, &amp) in self.state.wave_bars.iter().enumerate() {
            if i < self.wave_model.row_count() {
                self.wave_model.set_row_data(i, amp);
            }
        }
        window.set_live_wave_bar(self.state.live_wave_bar);
    }

    fn sync_ui(&mut self, window: &MainWindow) {
        let s = &mut self.state;

        window.set_screen_id(s.screen as i32);
        window.set_starting_message(s.starting_message.clone().into());
        window.set_ended_reason(s.ended_reason.clone().into());
        window.set_update_state(s.update_phase as i32);
        window.set_update_label(s.update_label.clone().into());
        window.set_update_progress(s.update_progress);

        // Only push editable text fields back when state differs (preserves caret position)
        if window.get_display_name().as_str() != s.display_name {
            window.set_display_name(s.display_name.clone().into());
        }
        if window.get_host_source_text().as_str() != s.host_source_text {
            window.set_host_source_text(s.host_source_text.clone().into());
        }
        if window.get_host_bitrate_text().as_str() != s.host_bitrate {
            window.set_host_bitrate_text(s.host_bitrate.clone().into());
        }
        if window.get_join_invite_code().as_str() != s.join_invite_code {
            window.set_join_invite_code(s.join_invite_code.clone().into());
        }
        if window.get_host_answer_input().as_str() != s.host_answer_input {
            window.set_host_answer_input(s.host_answer_input.clone().into());
        }
        if window.get_switch_source_text().as_str() != s.switch_source_text {
            window.set_switch_source_text(s.switch_source_text.clone().into());
        }
        if window.get_handoff_source_text().as_str() != s.handoff_source_text {
            window.set_handoff_source_text(s.handoff_source_text.clone().into());
        }

        // Host setup
        window.set_selected_app_idx(s.selected_app_idx);
        window.set_host_mute(s.host_mute);
        window.set_host_monitor(s.host_monitor);
        window.set_host_direct(s.host_direct);
        window.set_host_advanced_open(s.host_advanced_open);
        window.set_host_error(s.host_error.clone().unwrap_or_default().into());

        // Join setup
        window.set_join_trim_ms(s.join_trim_ms);
        window.set_join_error(s.join_error.clone().unwrap_or_default().into());

        // Exchange & Invite modal
        window.set_invite_code(s.invite_code.clone().into());
        window.set_invite_preview(short_code_preview(&s.invite_code).into());
        window.set_answer_code(s.answer_code.clone().into());
        window.set_answer_preview(short_code_preview(&s.answer_code).into());
        window.set_code_copied(s.code_recently_copied());
        window.set_exchange_error(s.exchange_error.clone().unwrap_or_default().into());

        // Dashboard
        let app_desc = s.active_app_descriptor();
        window.set_is_host(s.is_host());
        window.set_host_monitored(s.host_monitored);
        window.set_broadcast_muted(s.broadcast_muted);
        window.set_room_code(s.room_code.clone().into());
        window.set_room_locked(s.room_locked);
        window.set_room_code_copied(s.room_code_recently_copied());
        window.set_active_app_name(app_desc.display_name.into());
        window.set_active_app_kind(app_desc.kind.into());
        if s.dirty_track {
            if let Some(tr) = &s.track {
                window.set_track_title(tr.title.clone().into());
                window.set_track_artist(tr.artist.clone().into());
                if let Some(img) = tr.art.as_deref().and_then(Self::decode_slint_image) {
                    window.set_track_art(img);
                    window.set_has_track_art(true);
                } else {
                    window.set_track_art(slint::Image::default());
                    window.set_has_track_art(false);
                }
            } else {
                window.set_track_title("".into());
                window.set_track_artist("".into());
                window.set_track_art(slint::Image::default());
                window.set_has_track_art(false);
            }
            s.dirty_track = false;
        }
        window.set_sync_drawer_open(s.sync_drawer_open);
        window.set_volume(s.volume as i32);
        window.set_can_media_control(s.can_use_media_controls());
        window.set_trim_ms(s.trim_ms);

        // Sync metrics
        if let Some(lat) = &s.latency {
            window.set_rtt_text(
                lat.rtt_ms
                    .map(|v| format!("{v:.0} ms"))
                    .unwrap_or_else(|| "--".into())
                    .into(),
            );
            window.set_offset_text(
                lat.offset_ms
                    .map(|v| format!("{v:+.1} ms"))
                    .unwrap_or_else(|| "--".into())
                    .into(),
            );
            window.set_sync_error_text(format!("{:+.1} ms", lat.sync_error_ms).into());
            window.set_buffer_text(format!("{:.0} ms", lat.buffered_ms).into());
            window.set_counters_text(
                format!(
                    "Frames {} · Resyncs {} · Gaps {}",
                    lat.frames, lat.resyncs, lat.gaps
                )
                .into(),
            );
        } else {
            window.set_rtt_text("--".into());
            window.set_offset_text("--".into());
            window.set_sync_error_text("--".into());
            window.set_buffer_text(format!("{} ms", s.delay_ms).into());
            window.set_counters_text("Frames 0 · Resyncs 0 · Gaps 0".into());
        }

        // Modal
        window.set_modal_id(s.modal.id());
        window.set_switch_selected_idx(s.switch_selected_idx);
        window.set_switch_error(s.switch_error.clone().unwrap_or_default().into());
        window.set_handoff_pending(s.handoff_pending);
        window.set_handoff_selected_idx(s.handoff_selected_idx);
        window.set_handoff_error(s.handoff_error.clone().unwrap_or_default().into());
        match &s.modal {
            ModalKind::ConfirmKick { peer_name, .. } => {
                window.set_kick_peer_name(peer_name.clone().into());
                window.set_handoff_target_name(s.handoff_target_name.clone().into());
                window.set_handoff_from_name("".into());
            }
            ModalKind::ConfirmHandoff { peer_name, .. } => {
                window.set_kick_peer_name("".into());
                window.set_handoff_target_name(peer_name.clone().into());
                window.set_handoff_from_name("".into());
            }
            ModalKind::IncomingHandoff { from } => {
                window.set_kick_peer_name("".into());
                window.set_handoff_target_name(s.handoff_target_name.clone().into());
                window.set_handoff_from_name(from.clone().into());
            }
            _ => {
                window.set_kick_peer_name("".into());
                window.set_handoff_target_name(s.handoff_target_name.clone().into());
                window.set_handoff_from_name("".into());
            }
        }

        // Toast
        if let Some(toast) = &s.toast {
            window.set_toast_text(toast.text.clone().into());
            window.set_toast_kind(toast.kind as i32);
        } else {
            window.set_toast_text("".into());
        }

        // Models (updated only when dirty)
        if s.dirty_apps {
            let items: Vec<AppRow> = s
                .apps
                .iter()
                .map(|raw| {
                    let d = describe_app(raw);
                    AppRow {
                        kind: d.kind.into(),
                        display_name: d.display_name.into(),
                        raw: d.raw.into(),
                    }
                })
                .collect();
            self.apps_model.set_vec(items);
            s.dirty_apps = false;
        }
        if s.dirty_peers {
            let items: Vec<PeerRow> = s
                .peers
                .iter()
                .map(|p| PeerRow {
                    id: p.id as i32,
                    name: p.name.clone().into(),
                    state: p.state.clone().into(),
                    can_media: p.can_media,
                })
                .collect();
            self.peers_model.set_vec(items);
            s.dirty_peers = false;
        }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    soundlane_core::update::cleanup_old_binary();
    let cli = Cli::parse();
    let stun = if cli.no_stun {
        None
    } else {
        Some(cli.stun.unwrap_or_else(|| DEFAULT_STUN.to_string()))
    };
    let signal = if cli.no_signal {
        None
    } else {
        Some(cli.signal.unwrap_or_else(|| DEFAULT_SIGNAL.to_string()))
    };

    let saved = GuiConfig::load();
    let state = GuiState::new(saved, cli.name, stun, cli.mock).with_signal(signal);
    let core = AppRuntime::spawn_core(cli.mock);

    let window = MainWindow::new()?;
    window.set_mock_mode(cli.mock);
    window.set_is_linux(cfg!(target_os = "linux"));
    window.set_app_version(VERSION.into());

    let apps_model = Rc::new(VecModel::<AppRow>::default());
    let peers_model = Rc::new(VecModel::<PeerRow>::default());
    let wave_model = Rc::new(VecModel::from(vec![0.16f32; WAVE_BAR_COUNT]));

    window.set_apps(ModelRc::from(apps_model.clone()));
    window.set_peers(ModelRc::from(peers_model.clone()));
    window.set_wave_bars(ModelRc::from(wave_model.clone()));

    let rt = Rc::new(RefCell::new(AppRuntime {
        core,
        state,
        apps_model,
        peers_model,
        wave_model,
        clipboard: None,
    }));

    rt.borrow_mut().sync_ui(&window);
    if !cli.no_update_check && !cli.mock {
        let mut r = rt.borrow_mut();
        let outs = r.state.check_for_updates(false);
        r.run_outs(outs, &window);
        r.sync_ui(&window);
    }

    macro_rules! bind {
        ($cb:ident, |$r:ident, $w:ident| $body:block) => {{
            let rt_c = rt.clone();
            let weak = window.as_weak();
            window.$cb(move || {
                if let Some($w) = weak.upgrade() {
                    let mut $r = rt_c.borrow_mut();
                    $body
                    $r.sync_ui(&$w);
                }
            });
        }};
        ($cb:ident, |$r:ident, $w:ident, $arg:ident| $body:block) => {{
            let rt_c = rt.clone();
            let weak = window.as_weak();
            window.$cb(move |$arg| {
                if let Some($w) = weak.upgrade() {
                    let mut $r = rt_c.borrow_mut();
                    $body
                    $r.sync_ui(&$w);
                }
            });
        }};
    }

    // Frameless window controls
    {
        let weak = window.as_weak();
        window.on_minimize_window(move || {
            if let Some(w) = weak.upgrade() {
                w.window().set_minimized(true);
            }
        });
    }
    bind!(on_close_window, |r, w| {
        let (allow, outs) = r.state.request_close();
        r.run_outs(outs, &w);
        if allow {
            let _ = w.hide();
            let _ = slint::quit_event_loop();
        }
    });

    bind!(on_name_edited, |r, _w, text| {
        r.state.display_name = text.to_string();
    });
    bind!(on_open_host_setup, |r, w| {
        let outs = r.state.open_host_setup();
        r.run_outs(outs, &w);
    });
    bind!(on_open_join_setup, |r, w| {
        let outs = r.state.open_join_setup();
        r.run_outs(outs, &w);
    });
    bind!(on_check_updates, |r, w| {
        let outs = r.state.check_for_updates(true);
        r.run_outs(outs, &w);
    });
    bind!(on_install_update, |r, w| {
        let outs = r.state.install_update();
        r.run_outs(outs, &w);
    });
    bind!(on_restart_app, |r, w| {
        let outs = r.state.restart_after_update();
        r.run_outs(outs, &w);
    });
    bind!(on_back_to_welcome, |r, _w| {
        r.state.back_to_welcome();
    });
    bind!(on_refresh_apps, |r, w| {
        let outs = r.state.refresh_apps();
        r.run_outs(outs, &w);
    });
    bind!(on_select_app, |r, _w, idx| {
        r.state.select_app(idx);
    });
    bind!(on_host_source_edited, |r, _w, text| {
        r.state.set_host_source_text(text.to_string());
    });
    bind!(on_host_bitrate_edited, |r, _w, text| {
        r.state.host_bitrate = text.to_string();
        r.state.host_error = None;
    });
    bind!(on_host_mute_toggled, |r, _w, v| {
        r.state.host_mute = v;
    });
    bind!(on_host_monitor_toggled, |r, _w, v| {
        r.state.host_monitor = v;
    });
    bind!(on_host_direct_toggled, |r, _w, v| {
        r.state.host_direct = v;
    });
    bind!(on_toggle_host_advanced, |r, _w| {
        r.state.host_advanced_open = !r.state.host_advanced_open;
    });
    bind!(on_submit_host, |r, w| {
        let outs = r.state.submit_host();
        r.run_outs(outs, &w);
    });

    bind!(on_join_invite_edited, |r, _w, text| {
        r.state.join_invite_code = text.to_string();
        r.state.join_error = None;
    });
    bind!(on_paste_join_invite, |r, _w| {
        if let Some(pasted) = r.paste_text() {
            r.state.join_invite_code = pasted;
            r.state.join_error = None;
        }
    });
    bind!(on_adjust_join_trim, |r, _w, delta| {
        r.state.adjust_join_trim(delta);
    });
    bind!(on_submit_join, |r, w| {
        let outs = r.state.submit_join();
        r.run_outs(outs, &w);
    });

    bind!(on_copy_code, |r, w| {
        let outs = r.state.copy_active_code();
        r.run_outs(outs, &w);
    });
    bind!(on_host_answer_edited, |r, _w, text| {
        r.state.host_answer_input = text.to_string();
        r.state.exchange_error = None;
    });
    bind!(on_paste_host_answer, |r, _w| {
        if let Some(pasted) = r.paste_text() {
            r.state.host_answer_input = pasted;
            r.state.exchange_error = None;
        }
    });
    bind!(on_submit_answer, |r, w| {
        let outs = r.state.submit_answer();
        r.run_outs(outs, &w);
    });
    bind!(on_cancel_exchange, |r, w| {
        let outs = r.state.cancel_exchange();
        r.run_outs(outs, &w);
    });

    bind!(on_toggle_sync_drawer, |r, w| {
        let outs = r.state.toggle_sync_drawer();
        r.run_outs(outs, &w);
    });
    // Fast path for volume drags: update only the volume property (zero full UI re-sync / disk I/O)
    {
        let rt_c = rt.clone();
        let weak = window.as_weak();
        window.on_volume_changed(move |vol| {
            if let Some(w) = weak.upgrade() {
                let mut r = rt_c.borrow_mut();
                let outs = r.state.set_volume(vol);
                r.run_outs(outs, &w);
                w.set_volume(r.state.volume as i32);
            }
        });
    }
    bind!(on_toggle_broadcast_mute, |r, w| {
        let outs = r.state.toggle_broadcast_mute();
        r.run_outs(outs, &w);
    });
    bind!(on_open_switch_app, |r, w| {
        let outs = r.state.open_switch_app();
        r.run_outs(outs, &w);
    });
    bind!(on_select_switch_app, |r, _w, idx| {
        r.state.select_switch_app(idx);
    });
    bind!(on_switch_source_edited, |r, _w, text| {
        r.state.set_switch_source_text(text.to_string());
    });
    bind!(on_submit_switch_app, |r, w| {
        let outs = r.state.submit_switch_app();
        r.run_outs(outs, &w);
    });
    bind!(on_prev_track, |r, w| {
        let outs = r.state.prev_track();
        r.run_outs(outs, &w);
    });
    bind!(on_play_pause, |r, w| {
        let outs = r.state.play_pause();
        r.run_outs(outs, &w);
    });
    bind!(on_next_track, |r, w| {
        let outs = r.state.next_track();
        r.run_outs(outs, &w);
    });
    bind!(on_open_add_invite, |r, w| {
        let outs = r.state.open_add_invite();
        r.run_outs(outs, &w);
    });
    bind!(on_copy_room_code, |r, w| {
        let outs = r.state.copy_room_code();
        r.run_outs(outs, &w);
    });
    bind!(on_toggle_room_lock, |r, w| {
        let outs = r.state.toggle_room_lock();
        r.run_outs(outs, &w);
    });
    bind!(on_regenerate_room_code, |r, w| {
        let outs = r.state.regenerate_room_code();
        r.run_outs(outs, &w);
    });
    bind!(on_request_leave, |r, _w| {
        r.state.request_leave();
    });
    bind!(on_toggle_peer_media, |r, w, peer_id| {
        if peer_id >= 0 {
            let outs = r.state.toggle_peer_media(peer_id as u32);
            r.run_outs(outs, &w);
        }
    });
    bind!(on_request_handoff, |r, _w, peer_id| {
        if peer_id >= 0 {
            r.state.request_handoff(peer_id as u32);
        }
    });
    bind!(on_request_kick, |r, _w, peer_id| {
        if peer_id >= 0 {
            r.state.request_kick(peer_id as u32);
        }
    });
    bind!(on_refresh_sync, |r, w| {
        let outs = r.state.refresh_sync();
        r.run_outs(outs, &w);
    });
    bind!(on_adjust_trim, |r, w, delta| {
        let outs = r.state.adjust_trim(delta);
        r.run_outs(outs, &w);
    });

    bind!(on_close_modal, |r, w| {
        let outs = r.state.close_modal();
        r.run_outs(outs, &w);
    });
    bind!(on_confirm_kick, |r, w| {
        let outs = r.state.confirm_kick();
        r.run_outs(outs, &w);
    });
    bind!(on_confirm_handoff, |r, w| {
        let outs = r.state.confirm_handoff();
        r.run_outs(outs, &w);
    });
    bind!(on_select_handoff_app, |r, _w, idx| {
        r.state.select_handoff_app(idx);
    });
    bind!(on_handoff_source_edited, |r, _w, text| {
        r.state.set_handoff_source_text(text.to_string());
    });
    bind!(on_accept_handoff, |r, w| {
        let outs = r.state.accept_handoff();
        r.run_outs(outs, &w);
    });
    bind!(on_decline_handoff, |r, w| {
        let outs = r.state.decline_handoff();
        r.run_outs(outs, &w);
    });
    bind!(on_confirm_leave, |r, w| {
        let outs = r.state.confirm_leave();
        r.run_outs(outs, &w);
    });
    bind!(on_confirm_close, |r, w| {
        let outs = r.state.confirm_close();
        r.run_outs(outs, &w);
    });
    bind!(on_return_to_welcome_from_ended, |r, w| {
        let outs = r.state.return_to_welcome_from_ended();
        r.run_outs(outs, &w);
    });

    // OS close guard (Alt+F4 / taskbar close)
    {
        let rt_c = rt.clone();
        let weak = window.as_weak();
        window.window().on_close_requested(move || {
            if let Some(w) = weak.upgrade() {
                let mut r = rt_c.borrow_mut();
                let (allow, outs) = r.state.request_close();
                r.run_outs(outs, &w);
                r.sync_ui(&w);
                if !allow {
                    return CloseRequestResponse::KeepWindowShown;
                }
            }
            CloseRequestResponse::HideWindow
        });
    }

    // 16ms (~60Hz) polling timer draining CoreHandle events FIRST so waveform reacts immediately
    let timer = Timer::default();
    {
        let rt_c = rt.clone();
        let weak = window.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut r = rt_c.borrow_mut();
            let mut ui_changed = false;

            while let Some(ev) = r.core.try_recv() {
                let is_level = matches!(ev, Event::AudioLevel(_));
                let outs = r.state.on_core_event(ev);
                r.run_outs(outs, &w);
                if !is_level {
                    ui_changed = true;
                }
            }

            if r.state.on_tick() {
                ui_changed = true;
            }
            let save_outs = r.state.flush_debounced_save();
            if !save_outs.is_empty() {
                r.run_outs(save_outs, &w);
            }

            if r.state.screen == Screen::Dashboard {
                r.sync_wave(&w);
            }

            if ui_changed {
                r.sync_ui(&w);
            }
        });
    }

    window.run()
}
