//! HOST role: captures one app, Opus-encodes it, timestamps it on the host
//! clock and broadcasts it to every guest. Also relays permissions and drives
//! the handoff.

use crate::api::*;
use crate::audio::{start_output, OpusEnc, StreamHandle};
use crate::capture::{resolve_source, Capture, FRAME_SAMPLES};
use crate::code::{diagnose, pack_code, unpack_code};
use crate::guest::Guest;
use crate::media::{current_track, media_control, MediaAction};
use crate::protocol::*;
use crate::rtc::*;
use crate::signal::{self, NtfyBroker, SignalMsg};
use crate::sync::{now, SyncPlayer, FRAME_DUR, PLAYOUT_DELAY};
use crate::{Emitter, Internal};
use anyhow::Result;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::RTCDataChannel;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

pub struct Peer {
    pub id: u32,
    pub pc: Arc<RTCPeerConnection>,
    pub ctl: Arc<RTCDataChannel>,
    pub audio: Arc<RTCDataChannel>,
    pub name: Mutex<String>,
    pub ready: watch::Sender<bool>,
    pub can_media: AtomicBool,
}

impl Peer {
    fn name(&self) -> String {
        self.name.lock().clone()
    }
    pub fn is_ready(&self) -> bool {
        *self.ready.borrow()
    }
}

#[derive(Default)]
pub struct HandoffState {
    pub peer_id: u32,
    reply: Mutex<Option<bool>>,
    abort: AtomicBool,
    pub next_guest: Mutex<Option<Arc<Guest>>>,
}

struct PendingInvite {
    peer: Arc<Peer>,
    local_sdp: String,
}

struct PendingBrokerPeer {
    peer: Arc<Peer>,
    offer_code: String,
    local_sdp: String,
    created_at: Instant,
}

#[derive(Default)]
struct RoomSignalState {
    code: Option<String>,
    locked: bool,
    cancel: Option<CancellationToken>,
}

const MAX_PENDING_BROKER_PEERS: usize = 8;
const BROKER_PEER_TTL: Duration = Duration::from_secs(45);

pub struct Host {
    pub opts: HostOptions,
    cap: Mutex<Arc<dyn Capture>>,
    cap_gen: AtomicU64,
    broadcast_muted: AtomicBool,
    ev: Emitter,
    int: mpsc::UnboundedSender<Internal>,
    peers: Mutex<HashMap<u32, Arc<Peer>>>,
    next_id: AtomicU32,
    delay: f64,
    t0: f64,
    player: Arc<SyncPlayer>,
    player_on: AtomicBool,
    out: Mutex<Option<StreamHandle>>,
    stopping: AtomicBool,
    quiet: AtomicBool,
    ho: Mutex<Option<Arc<HandoffState>>>,
    pub pending: Mutex<Vec<Arc<Peer>>>,
    invite: Mutex<Option<PendingInvite>>,
    signal: Mutex<RoomSignalState>,
    broker_peers: Mutex<HashMap<String, PendingBrokerPeer>>,
    knocks_in_flight: Mutex<HashSet<String>>,
    track: Mutex<Option<TrackInfo>>,
}

impl Host {
    pub fn new(
        opts: HostOptions,
        cap: Arc<dyn Capture>,
        ev: Emitter,
        int: mpsc::UnboundedSender<Internal>,
    ) -> Arc<Self> {
        Arc::new(Self {
            opts,
            cap: Mutex::new(cap),
            cap_gen: AtomicU64::new(0),
            broadcast_muted: AtomicBool::new(false),
            ev,
            int,
            peers: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            delay: PLAYOUT_DELAY,
            t0: now(),
            player: Arc::new(SyncPlayer::new()),
            player_on: AtomicBool::new(false),
            out: Mutex::new(None),
            stopping: AtomicBool::new(false),
            quiet: AtomicBool::new(false),
            ho: Mutex::new(None),
            pending: Mutex::new(Vec::new()),
            invite: Mutex::new(None),
            signal: Mutex::new(RoomSignalState::default()),
            broker_peers: Mutex::new(HashMap::new()),
            knocks_in_flight: Mutex::new(HashSet::new()),
            track: Mutex::new(None),
        })
    }

    pub fn name(&self) -> String {
        self.opts.name.clone()
    }

    // ---- capture thread ---------------------------------------------------------
    fn spawn_capture(self: &Arc<Self>, rt: tokio::runtime::Handle) {
        let me = self.clone();
        let (tx, mut rx) = mpsc::channel::<(u32, Vec<u8>)>(32);
        // async fan-out task
        let me2 = self.clone();
        rt.spawn(async move {
            while let Some((idx, pkt)) = rx.recv().await {
                me2.broadcast(idx, &pkt).await;
            }
        });
        std::thread::Builder::new()
            .name("host-capture".into())
            .spawn(move || {
                let mut enc = match OpusEnc::new(me.opts.bitrate_kbps as i32 * 1000) {
                    Ok(e) => e,
                    Err(e) => {
                        me.ev.error(format!("opus encoder: {e}"));
                        return;
                    }
                };
                let mut next_idx: i64 = 0;
                let silence_i16 = vec![0i16; FRAME_SAMPLES];
                let silence_f32 = vec![0.0f32; FRAME_SAMPLES];
                while !me.stopping.load(Ordering::Relaxed) {
                    let my_gen = me.cap_gen.load(Ordering::SeqCst);
                    let cap = me.cap.lock().clone();
                    let mut switched = false;
                    while !me.stopping.load(Ordering::Relaxed) {
                        let Some(raw) = cap.read() else {
                            switched = me.cap_gen.load(Ordering::SeqCst) != my_gen;
                            break;
                        };
                        if me.cap_gen.load(Ordering::SeqCst) != my_gen {
                            switched = true;
                            break;
                        }
                        if raw.len() != FRAME_SAMPLES {
                            break;
                        }
                        let expected = ((now() - me.t0) / FRAME_DUR) as i64;
                        let diff = next_idx - expected;
                        if diff > 3 {
                            continue; // source clock running fast / start-up burst: drop
                        }
                        if diff < -5 {
                            next_idx = expected; // stall: jump the timeline forward (gap = silence)
                        }
                        let idx = next_idx as u32;
                        next_idx += 1;
                        let muted = me.broadcast_muted.load(Ordering::Relaxed);
                        if muted {
                            if idx.is_multiple_of(2) {
                                me.ev.emit(Event::AudioLevel(0.0));
                            }
                            if me.player_on.load(Ordering::Relaxed) {
                                me.player.add(idx, &silence_f32);
                            }
                            match enc.encode(&silence_i16) {
                                Ok(pkt) => {
                                    let _ = tx.try_send((idx, pkt));
                                }
                                Err(_) => continue,
                            }
                        } else {
                            if idx.is_multiple_of(2) {
                                let mut sum_sq = 0.0_f64;
                                let mut peak = 0.0_f32;
                                let mut count = 0_usize;
                                for &s in raw.iter().step_by(4) {
                                    let v = (s as f32 / 32768.0).abs();
                                    if v > peak {
                                        peak = v;
                                    }
                                    sum_sq += (v as f64) * (v as f64);
                                    count += 1;
                                }
                                let rms = (sum_sq / count.max(1) as f64).sqrt() as f32;
                                // Blend RMS body + transient peak without flat-clipping loud music
                                let level = (rms * 1.85 + peak * 0.35).clamp(0.0, 1.0);
                                me.ev.emit(Event::AudioLevel(level));
                            }
                            if me.player_on.load(Ordering::Relaxed) {
                                let pcm: Vec<f32> = raw.iter().map(|s| *s as f32 / 32768.0).collect();
                                me.player.add(idx, &pcm);
                            }
                            match enc.encode(&raw) {
                                Ok(pkt) => {
                                    let _ = tx.try_send((idx, pkt));
                                }
                                Err(_) => continue,
                            }
                        }
                    }
                    if switched {
                        continue;
                    }
                    break;
                }
                if !me.stopping.load(Ordering::Relaxed) {
                    me.ev.error("audio source ended".into());
                }
            })
            .ok();
    }

    async fn broadcast(&self, idx: u32, pkt: &[u8]) {
        let msg = frame_a(idx, pkt);
        let peers: Vec<Arc<Peer>> = self.peers.lock().values().cloned().collect();
        futures_util::future::join_all(peers.into_iter().map(|p| {
            let msg = &msg;
            async move {
                let _ = tokio::time::timeout(
                    Duration::from_millis(100),
                    send_audio(&p.audio, msg),
                )
                .await;
            }
        }))
        .await;
    }

    async fn ctl_all(&self, text: String) {
        let peers: Vec<Arc<Peer>> = self.peers.lock().values().cloned().collect();
        for p in peers {
            send_text(&p.ctl, text.clone()).await;
        }
    }

    async fn broadcast_peers(&self) {
        let snapshot: Vec<(u32, String, bool)> = self
            .peers
            .lock()
            .values()
            .map(|p| (p.id, p.name(), p.can_media.load(Ordering::Relaxed)))
            .collect();
        self.ctl_all(peers_msg(&self.opts.name, &snapshot)).await;
    }

    fn ensure_player(&self) {
        if self.player_on.swap(true, Ordering::SeqCst) {
            return;
        }
        self.player.set_t0(self.t0);
        self.player.set_offset(Some(0.0));
        self.player.set_delay(self.delay);
        self.player.set_volume(1.0);
        match start_output(self.player.clone(), self.opts.net.output) {
            Ok(h) => *self.out.lock() = Some(h),
            Err(e) => self.ev.error(format!("{e}")),
        }
    }

    // ---- peers ---------------------------------------------------------------------
    /// Create a peer + its offer. Returns `(peer, invite code, local sdp)`.
    pub async fn new_peer(self: &Arc<Self>) -> Result<(Arc<Peer>, String, String)> {
        let pc = make_pc(&self.opts.net).await?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let audio = pc
            .create_data_channel(
                "audio",
                Some(RTCDataChannelInit { ordered: Some(false), max_packet_life_time: Some(250), ..Default::default() }),
            )
            .await?;
        let ctl = pc.create_data_channel("ctl", None).await?;
        let (ready, _) = watch::channel(false);
        let peer = Arc::new(Peer {
            id,
            pc: pc.clone(),
            ctl: ctl.clone(),
            audio: audio.clone(),
            name: Mutex::new(format!("peer{id}")),
            ready,
            can_media: AtomicBool::new(false),
        });

        {
            let (me, p) = (self.clone(), peer.clone());
            ctl.on_open(Box::new(move || {
                let (me, p) = (me.clone(), p.clone());
                Box::pin(async move {
                    send_text(&p.ctl, hello(me.t0, me.delay, &me.cap_label())).await;
                    p.ready.send_replace(true);
                })
            }));
        }
        {
            let (me, p) = (self.clone(), peer.clone());
            ctl.on_message(Box::new(move |m| {
                let (me, p) = (me.clone(), p.clone());
                Box::pin(async move {
                    if let Ok(text) = String::from_utf8(m.data.to_vec()) {
                        me.on_ctl(&p, &text).await;
                    }
                })
            }));
        }
        {
            let (me, p) = (self.clone(), peer.clone());
            audio.on_message(Box::new(move |m| {
                let (me, p) = (me.clone(), p.clone());
                Box::pin(async move {
                    me.on_audio(&p, &m.data).await;
                })
            }));
        }
        {
            let (me, p) = (self.clone(), peer.clone());
            pc.on_peer_connection_state_change(Box::new(move |st| {
                let (me, p) = (me.clone(), p.clone());
                Box::pin(async move {
                    if matches!(
                        st,
                        RTCPeerConnectionState::Failed
                            | RTCPeerConnectionState::Closed
                            | RTCPeerConnectionState::Disconnected
                    ) {
                        let removed = me.peers.lock().remove(&p.id).is_some();
                        if removed {
                            if let Some(ho) = me.ho.lock().clone() {
                                if ho.peer_id == p.id {
                                    ho.abort.store(true, Ordering::SeqCst);
                                }
                            }
                            if !me.quiet.load(Ordering::Relaxed) {
                                me.ev.emit(Event::PeerLeft { id: p.id, name: p.name(), reason: st.to_string() });
                                me.broadcast_peers().await;
                            }
                            let _ = p.pc.close().await;
                        }
                    }
                })
            }));
        }

        let offer = pc.create_offer(None).await?;
        let local_sdp = gathered_local_sdp(&pc, offer).await?;
        let code = pack_code(&local_sdp, 'O')?;
        Ok((peer, code, local_sdp))
    }

    /// Apply the guest's answer and register the peer. Returns the remote SDP.
    pub async fn finish_peer(&self, peer: &Arc<Peer>, answer_code: &str) -> Result<String> {
        let sdp = unpack_code(answer_code, 'A')?;
        peer.pc.set_remote_description(RTCSessionDescription::answer(sdp.clone())?).await?;
        self.peers.lock().insert(peer.id, peer.clone());
        Ok(sdp)
    }

    async fn on_ctl(self: &Arc<Self>, peer: &Arc<Peer>, text: &str) {
        let Ok(o) = serde_json::from_str::<Value>(text) else { return };
        match o.get("t").and_then(|v| v.as_str()).unwrap_or("") {
            "hi" => {
                let name = clean_name(o.get("name").and_then(|v| v.as_str()).unwrap_or(&peer.name()));
                *peer.name.lock() = name.clone();
                self.ev.emit(Event::PeerJoined { id: peer.id, name });
                let cur_track = self.track.lock().clone();
                if let Some(tr) = cur_track {
                    send_text(&peer.ctl, track_msg(Some(&tr))).await;
                }
                self.broadcast_peers().await;
            }
            "promote_reply" => {
                if let Some(ho) = self.ho.lock().clone() {
                    if ho.peer_id == peer.id {
                        *ho.reply.lock() = Some(o.get("ok").and_then(|v| v.as_bool()).unwrap_or(false));
                    }
                }
            }
            "promote_abort" => {
                if let Some(ho) = self.ho.lock().clone() {
                    if ho.peer_id == peer.id {
                        ho.abort.store(true, Ordering::SeqCst);
                    }
                }
            }
            "media" => self.handle_peer_media(peer, MediaAction::PlayPause).await,
            "media_next" => self.handle_peer_media(peer, MediaAction::Next).await,
            "media_prev" => self.handle_peer_media(peer, MediaAction::Prev).await,
            "relay" => self.on_relay(peer, &o).await,
            _ => {}
        }
    }

    async fn on_relay(self: &Arc<Self>, peer: &Arc<Peer>, o: &Value) {
        let Some(ho) = self.ho.lock().clone() else { return };
        let (Some(to), Some(msg)) = (o.get("to").and_then(|v| v.as_u64()), o.get("msg")) else { return };
        if !msg.is_object() {
            return;
        }
        let to = to as u32;
        if !(peer.id == ho.peer_id || to == ho.peer_id) {
            return;
        }
        if to == 0 {
            let (me, p, m) = (self.clone(), peer.clone(), msg.clone());
            tokio::spawn(async move { me.own_offer(&p, &m, &ho).await });
        } else {
            let target = self.peers.lock().get(&to).cloned();
            if let Some(t) = target {
                send_text(&t.ctl, relay_from(peer.id, msg.clone())).await;
            }
        }
    }

    /// The new host sent US (the old host) an offer: prepare to follow it as a guest.
    async fn own_offer(self: &Arc<Self>, from: &Arc<Peer>, msg: &Value, ho: &Arc<HandoffState>) {
        if msg.get("k").and_then(|v| v.as_str()) != Some("offer") {
            return;
        }
        let res: Result<()> = async {
            let g2 = Guest::new(
                JoinOptions { net: self.opts.net.clone(), name: self.opts.name.clone() },
                self.ev.clone(),
                self.int.clone(),
            );
            *g2.new_host_name.lock() = msg.get("host_name").and_then(|v| v.as_str()).map(|s| s.to_string());
            let code = msg.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let ans = g2.prepare_pc(code).await?;
            if self.ho.lock().is_none() {
                g2.close().await;
                return Ok(());
            }
            *ho.next_guest.lock() = Some(g2);
            send_text(&from.ctl, relay_from(0, json!({"k": "answer", "code": ans}))).await;
            Ok(())
        }
        .await;
        if let Err(e) = res {
            self.ev.error(format!("handoff problem: {e}"));
            ho.abort.store(true, Ordering::SeqCst);
        }
    }

    async fn on_audio(self: &Arc<Self>, peer: &Arc<Peer>, m: &[u8]) {
        if m.len() >= 9 && m[0] == b'P' {
            let t1 = be_f64(&m[1..9]);
            send_raw(&peer.audio, &frame_pong(t1, now())).await;
        }
    }

    // ---- lifecycle ---------------------------------------------------------------------
    pub fn start(self: &Arc<Self>) -> Result<Event> {
        let cap = self.cap.lock().clone();
        cap.start()?;
        let local = cap.audible_locally();
        let o = &self.opts;
        let monitor = !(o.mute_host || o.direct) && (o.monitor || !local);
        let note = if local && !monitor {
            Some("you hear the app live; listeners hear it a fraction of a second later. Use --monitor only if you muted the app and want the synced copy.".to_string())
        } else {
            None
        };
        if monitor {
            self.ensure_player();
        }
        self.spawn_capture(tokio::runtime::Handle::current());
        self.spawn_track_poller();
        Ok(Event::Hosting {
            app: cap.label(),
            delay_ms: (self.delay * 1000.0) as u32,
            monitored: monitor,
            note,
        })
    }

    pub fn start_signalling(self: &Arc<Self>) {
        if self.opts.net.signal.is_some() {
            let me = self.clone();
            tokio::spawn(async move {
                me.open_room_code(None).await;
            });
        }
    }

    /// Periodically poll OS media metadata (Windows SMTC / Linux playerctl) for the hosted app,
    /// emit `Event::NowPlaying` locally, and relay changes to all connected guests.
    fn spawn_track_poller(self: &Arc<Self>) {
        if self.cap_label().starts_with("sine") {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let mut last_gen = me.cap_gen.load(Ordering::SeqCst);
            let mut last_key: Option<(String, String)> = None;
            let mut last_had_art = false;
            let mut art_retries = 0u8;
            while !me.stopping.load(Ordering::Relaxed) {
                if me.peers.lock().is_empty() {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                let cur_gen = me.cap_gen.load(Ordering::SeqCst);
                if cur_gen != last_gen {
                    last_gen = cur_gen;
                    last_key = None;
                    last_had_art = false;
                    art_retries = 0;
                }
                let lbl = me.cap_label();
                let hint = (!lbl.is_empty()).then_some(lbl);
                let h = hint.clone();
                let peek = tokio::task::spawn_blocking(move || current_track(h.as_deref(), false))
                    .await
                    .ok()
                    .flatten();
                let next_key = peek.as_ref().map(|t| (t.title.clone(), t.artist.clone()));
                let key_changed = next_key != last_key;
                let retry_art =
                    !key_changed && next_key.is_some() && !last_had_art && art_retries < 2;

                if key_changed || retry_art {
                    let next = if next_key.is_some() {
                        let h2 = hint.clone();
                        tokio::task::spawn_blocking(move || current_track(h2.as_deref(), true))
                            .await
                            .ok()
                            .flatten()
                    } else {
                        None
                    };
                    if key_changed {
                        art_retries = 0;
                    } else {
                        art_retries = art_retries.saturating_add(1);
                    }
                    let has_art = next.as_ref().and_then(|t| t.art.as_ref()).is_some();
                    if key_changed || has_art != last_had_art {
                        last_key = next.as_ref().map(|t| (t.title.clone(), t.artist.clone()));
                        last_had_art = has_art;
                        *me.track.lock() = next.clone();
                        me.ev.emit(Event::NowPlaying(next.clone()));
                        me.ctl_all(track_msg(next.as_ref())).await;
                    }
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
            }
        });
    }

    pub async fn shutdown(&self, send_bye: bool) {
        self.stopping.store(true, Ordering::SeqCst);
        self.stop_signal_listener().await;
        if send_bye {
            self.ctl_all(simple("bye")).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        } else {
            self.quiet.store(true, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
        let peers: Vec<Arc<Peer>> = self.peers.lock().values().cloned().collect();
        for p in peers {
            let _ = p.pc.close().await;
        }
        let pend: Vec<Arc<Peer>> = self.pending.lock().drain(..).collect();
        for p in pend {
            let _ = p.pc.close().await;
        }
        let inv = self.invite.lock().take();
        if let Some(inv) = inv {
            let _ = inv.peer.pc.close().await;
        }
        if let Some(mut h) = self.out.lock().take() {
            h.stop();
        }
        let cap = self.cap.lock().clone();
        cap.stop();
    }

    // ---- commands ------------------------------------------------------------------------
    pub async fn handle(self: &Arc<Self>, cmd: Command) {
        match cmd {
            Command::SetRoomLocked(locked) => self.set_room_locked(locked).await,
            Command::RegenerateRoomCode => self.regenerate_room_code().await,
            Command::NewInvite => self.new_invite().await,
            Command::SubmitAnswer(code) => self.submit_answer(code).await,
            Command::CancelInvite => {
                let pending = self.invite.lock().take();
                if let Some(p) = pending {
                    let _ = p.peer.pc.close().await;
                }
            }
            Command::ListPeers => {
                let mut v: Vec<PeerInfo> = self
                    .peers
                    .lock()
                    .values()
                    .map(|p| PeerInfo {
                        id: p.id,
                        name: p.name(),
                        state: p.pc.connection_state().to_string(),
                        can_media: p.can_media.load(Ordering::Relaxed),
                    })
                    .collect();
                v.sort_by_key(|p| p.id);
                self.ev.emit(Event::Peers(v));
            }
            Command::SetVolume(v) => self.player.set_volume(v.min(100) as f32 / 100.0),
            Command::Kick(id) => {
                let p = self.peers.lock().remove(&id);
                if let Some(p) = p {
                    let name = p.name();
                    send_text(&p.ctl, simple("kicked")).await;
                    self.ev.emit(Event::PeerLeft {
                        id: p.id,
                        name: name.clone(),
                        reason: "kicked".into(),
                    });
                    self.ev.emit(Event::Info(format!("kicked {name}")));
                    self.broadcast_peers().await;
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        let _ = p.pc.close().await;
                    });
                }
            }
            Command::Allow { peer, permission } => self.set_perm(peer, permission, true).await,
            Command::Deny { peer, permission } => self.set_perm(peer, permission, false).await,
            Command::PlayPause => self.handle_local_media(MediaAction::PlayPause).await,
            Command::NextTrack => self.handle_local_media(MediaAction::Next).await,
            Command::PrevTrack => self.handle_local_media(MediaAction::Prev).await,
            Command::Handoff(id) => {
                let me = self.clone();
                tokio::spawn(async move { me.handoff(id).await });
            }
            Command::SwitchSource(source) => self.switch_source(source).await,
            Command::SetBroadcastMuted(muted) => {
                self.broadcast_muted.store(muted, Ordering::Relaxed);
                self.ev.emit(Event::BroadcastMuted(muted));
                if muted {
                    self.ev.emit(Event::AudioLevel(0.0));
                }
            }
            Command::Status => {}
            other => self.ev.error(format!("not available while hosting: {other:?}")),
        }
    }

    async fn set_perm(&self, id: u32, perm: Permission, on: bool) {
        let Some(p) = self.peers.lock().get(&id).cloned() else {
            self.ev.error(format!("no peer {id}"));
            return;
        };
        match perm {
            Permission::Media => p.can_media.store(on, Ordering::Relaxed),
        }
        send_text(&p.ctl, crate::protocol::perm(p.can_media.load(Ordering::Relaxed))).await;
        self.ev.emit(Event::Info(format!(
            "{} may {}{}",
            p.name(),
            if on { "now " } else { "no longer " },
            perm
        )));
        self.broadcast_peers().await;
    }

    async fn switch_source(self: &Arc<Self>, source: Source) {
        let direct = self.opts.direct;
        let resolved = tokio::task::spawn_blocking(move || {
            let (cap, note) = resolve_source(&source, direct)?;
            cap.start()?;
            Ok::<_, anyhow::Error>((cap, note))
        })
        .await;

        let (new_cap, note) = match resolved {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                self.ev.error(format!("{e}"));
                return;
            }
            Err(e) => {
                self.ev.error(format!("failed to switch source: {e}"));
                return;
            }
        };

        let label = new_cap.label();
        let old_cap = {
            let mut g = self.cap.lock();
            std::mem::replace(&mut *g, new_cap)
        };
        self.cap_gen.fetch_add(1, Ordering::SeqCst);
        tokio::task::spawn_blocking(move || old_cap.stop());

        *self.track.lock() = None;
        if let Some(n) = note {
            self.ev.emit(Event::Info(n));
        }
        self.ev.emit(Event::SourceChanged { app: label.clone() });
        self.ev.emit(Event::NowPlaying(None));
        self.ctl_all(app_msg(&label)).await;
        self.ctl_all(track_msg(None)).await;
    }

    async fn handle_local_media(&self, action: MediaAction) {
        let hint = cfg!(target_os = "linux").then(|| self.cap_label());
        let (_, msg) = tokio::task::spawn_blocking(move || media_control(action, hint.as_deref()))
            .await
            .unwrap_or((false, "media control failed".into()));
        self.ev.emit(Event::Info(format!("[media] {msg}")));
    }

    async fn handle_peer_media(self: &Arc<Self>, peer: &Arc<Peer>, action: MediaAction) {
        if !peer.can_media.load(Ordering::Relaxed) {
            send_text(&peer.ctl, media_result(false, "you do not have permission")).await;
        } else {
            let me = self.clone();
            let p = peer.clone();
            tokio::spawn(async move {
                let hint = cfg!(target_os = "linux").then(|| me.cap_label());
                let (ok, msg) = tokio::task::spawn_blocking(move || media_control(action, hint.as_deref()))
                    .await
                    .unwrap_or((false, "media control failed".into()));
                me.ev.emit(Event::Info(format!("[media] {}: {msg}", p.name())));
                send_text(&p.ctl, media_result(ok, &msg)).await;
            });
        }
    }

    // ---- broker room-code signalling ---------------------------------------------------
    async fn stop_signal_listener(&self) {
        let cancel = {
            let mut st = self.signal.lock();
            st.cancel.take()
        };
        if let Some(c) = cancel {
            c.cancel();
        }
        self.knocks_in_flight.lock().clear();
        let stale: Vec<PendingBrokerPeer> = self.broker_peers.lock().drain().map(|(_, v)| v).collect();
        for entry in stale {
            let _ = entry.peer.pc.close().await;
        }
    }

    async fn prune_expired_broker_peers(&self) {
        let now = Instant::now();
        let expired: Vec<PendingBrokerPeer> = {
            let mut map = self.broker_peers.lock();
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, v)| now.duration_since(v.created_at) > BROKER_PEER_TTL)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        for entry in expired {
            let _ = entry.peer.pc.close().await;
        }
    }

    async fn set_room_locked(self: &Arc<Self>, locked: bool) {
        if self.opts.net.signal.is_none() {
            self.ev.error("signalling is not enabled for this room".into());
            return;
        }
        if locked {
            let code = {
                let mut st = self.signal.lock();
                st.locked = true;
                st.code.clone()
            };
            self.stop_signal_listener().await;
            if let Some(code) = code {
                self.ev.emit(Event::RoomCode { code, locked: true });
            } else {
                self.ev.error("no active room code yet".into());
            }
        } else {
            let (code, already_open) = {
                let st = self.signal.lock();
                (st.code.clone(), !st.locked && st.cancel.is_some())
            };
            if already_open {
                if let Some(code) = code {
                    self.ev.emit(Event::RoomCode { code, locked: false });
                }
                return;
            }
            self.open_room_code(code).await;
        }
    }

    async fn regenerate_room_code(self: &Arc<Self>) {
        if self.opts.net.signal.is_none() {
            self.ev.error("signalling is not enabled for this room".into());
            return;
        }
        self.open_room_code(None).await;
    }

    async fn open_room_code(self: &Arc<Self>, reuse_code: Option<String>) {
        let Some(url) = self.opts.net.signal.clone() else {
            return;
        };
        self.stop_signal_listener().await;
        if self.stopping.load(Ordering::Relaxed) {
            return;
        }
        let code = reuse_code.unwrap_or_else(signal::generate_room_code);
        let topic = match signal::topic_for_code(&code) {
            Ok(t) => t,
            Err(e) => {
                self.ev.error(format!("could not open room code: {e}"));
                return;
            }
        };
        let broker = match NtfyBroker::new(url) {
            Ok(b) => b,
            Err(e) => {
                self.ev.error(format!("could not open room code: {e}"));
                return;
            }
        };
        let mut sub = match broker.subscribe(&topic).await {
            Ok(s) => s,
            Err(e) => {
                self.ev.error(format!(
                    "could not open room code ({e}) — you can still use manual invites"
                ));
                return;
            }
        };
        if self.stopping.load(Ordering::Relaxed) {
            sub.cancel();
            return;
        }

        let task_cancel = CancellationToken::new();
        {
            let mut st = self.signal.lock();
            st.code = Some(code.clone());
            st.locked = false;
            st.cancel = Some(task_cancel.clone());
        }
        self.ev.emit(Event::RoomCode { code: code.clone(), locked: false });

        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let raw = tokio::select! {
                    _ = task_cancel.cancelled() => break,
                    msg = sub.rx.recv() => match msg {
                        Some(m) => m,
                        None => break,
                    }
                };
                let Some(sig) = signal::open(&code, &raw) else {
                    continue;
                };
                match sig {
                    SignalMsg::Knock { g } => {
                        let (me, broker, code, topic) =
                            (me.clone(), broker.clone(), code.clone(), topic.clone());
                        tokio::spawn(async move {
                            me.on_broker_knock(broker, &code, &topic, g).await;
                        });
                    }
                    SignalMsg::Answer { g, code: answer_code } => {
                        let entry = me.broker_peers.lock().remove(&g);
                        if let Some(entry) = entry {
                            let me = me.clone();
                            tokio::spawn(async move {
                                me.on_broker_answer(entry, answer_code).await;
                            });
                        }
                    }
                    SignalMsg::Offer { .. } | SignalMsg::Reject { .. } => {}
                }
            }
            sub.cancel();
        });
    }

    async fn on_broker_knock(
        self: &Arc<Self>,
        broker: Arc<NtfyBroker>,
        room_code: &str,
        topic: &str,
        g: String,
    ) {
        self.prune_expired_broker_peers().await;
        if self.stopping.load(Ordering::Relaxed) || self.signal.lock().locked {
            if let Ok(env) = signal::seal(
                room_code,
                &SignalMsg::Reject { g, reason: "room is locked".into() },
            ) {
                let _ = broker.publish(topic, &env).await;
            }
            return;
        }

        // Deduplicate retries from the same guest nonce.
        let existing_offer = self.broker_peers.lock().get(&g).map(|p| p.offer_code.clone());
        if let Some(existing_offer) = existing_offer {
            if let Ok(env) =
                signal::seal(room_code, &SignalMsg::Offer { g, code: existing_offer })
            {
                let _ = broker.publish(topic, &env).await;
            }
            return;
        }

        // Avoid spinning up duplicate PeerConnections if a retry arrives while gathering.
        {
            let mut in_flight = self.knocks_in_flight.lock();
            if !in_flight.insert(g.clone()) {
                return;
            }
        }

        let too_busy = {
            let pending = self.broker_peers.lock().len();
            let in_flight = self.knocks_in_flight.lock().len();
            pending + in_flight > MAX_PENDING_BROKER_PEERS
        };
        if too_busy {
            self.knocks_in_flight.lock().remove(&g);
            if let Ok(env) = signal::seal(
                room_code,
                &SignalMsg::Reject { g, reason: "room is busy, try again".into() },
            ) {
                let _ = broker.publish(topic, &env).await;
            }
            return;
        }

        let created = self.new_peer().await;

        let (peer, offer_code, local_sdp) = match created {
            Ok(v) => v,
            Err(e) => {
                self.knocks_in_flight.lock().remove(&g);
                self.ev.error(format!("could not create offer for guest: {e}"));
                return;
            }
        };

        // Re-check lock/shutdown after async ICE gathering.
        if self.stopping.load(Ordering::Relaxed) || self.signal.lock().locked {
            self.knocks_in_flight.lock().remove(&g);
            let _ = peer.pc.close().await;
            return;
        }

        self.broker_peers.lock().insert(
            g.clone(),
            PendingBrokerPeer {
                peer,
                offer_code: offer_code.clone(),
                local_sdp,
                created_at: Instant::now(),
            },
        );
        self.knocks_in_flight.lock().remove(&g);
        if let Ok(env) = signal::seal(room_code, &SignalMsg::Offer { g, code: offer_code }) {
            let _ = broker.publish(topic, &env).await;
        }
    }

    async fn on_broker_answer(self: &Arc<Self>, entry: PendingBrokerPeer, answer_code: String) {
        let remote = match self.finish_peer(&entry.peer, &answer_code).await {
            Ok(r) => r,
            Err(e) => {
                self.ev.error(format!("bad answer from guest: {e}"));
                let _ = entry.peer.pc.close().await;
                return;
            }
        };
        let mut rx = entry.peer.ready.subscribe();
        let ok = tokio::time::timeout(Duration::from_secs(45), async {
            while !*rx.borrow_and_update() {
                if rx.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
        .is_ok();
        if !ok {
            self.peers.lock().remove(&entry.peer.id);
            let _ = entry.peer.pc.close().await;
            self.ev.emit(Event::ConnectFailed {
                diagnosis: diagnose(&entry.local_sdp, &remote, self.opts.net.stun.is_some()),
            });
        }
    }

    async fn new_invite(self: &Arc<Self>) {
        let old = self.invite.lock().take();
        if let Some(old) = old {
            let _ = old.peer.pc.close().await;
        }
        match self.new_peer().await {
            Ok((peer, code, local_sdp)) => {
                *self.invite.lock() = Some(PendingInvite { peer, local_sdp });
                self.ev.emit(Event::InviteReady { code, stun: self.opts.net.stun.is_some() });
            }
            Err(e) => self.ev.error(format!("could not create invite: {e}")),
        }
    }

    async fn submit_answer(self: &Arc<Self>, code: String) {
        let Some(inv) = self.invite.lock().take() else {
            self.ev.error("no invite is waiting for an answer - create one first".into());
            return;
        };
        if code.trim().is_empty() {
            let _ = inv.peer.pc.close().await;
            return;
        }
        let remote = match self.finish_peer(&inv.peer, &code).await {
            Ok(r) => r,
            Err(e) => {
                self.ev.error(format!("bad answer code: {e}"));
                let _ = inv.peer.pc.close().await;
                return;
            }
        };
        self.ev.emit(Event::Info("connecting directly to peer ...".into()));
        let me = self.clone();
        tokio::spawn(async move {
            let mut rx = inv.peer.ready.subscribe();
            let ok = tokio::time::timeout(Duration::from_secs(45), async {
                while !*rx.borrow_and_update() {
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
            })
            .await
            .is_ok();
            if !ok {
                me.peers.lock().remove(&inv.peer.id);
                let _ = inv.peer.pc.close().await;
                me.ev.emit(Event::ConnectFailed {
                    diagnosis: diagnose(&inv.local_sdp, &remote, me.opts.net.stun.is_some()),
                });
            }
        });
    }

    // ---- handoff ---------------------------------------------------------------------------
    async fn handoff(self: &Arc<Self>, nid: u32) {
        let Some(n) = self.peers.lock().get(&nid).cloned() else {
            self.ev.error("usage: handoff <id>   (see: peers)".into());
            return;
        };
        if self.ho.lock().is_some() {
            self.ev.error("a handoff is already in progress".into());
            return;
        }
        let ho = Arc::new(HandoffState { peer_id: n.id, ..Default::default() });
        *self.ho.lock() = Some(ho.clone());
        let mut members: Vec<(u32, String)> = vec![(0, self.opts.name.clone())];
        for p in self.peers.lock().values() {
            if p.id != n.id {
                members.push((p.id, p.name()));
            }
        }
        if n.ctl.ready_state() != webrtc::data_channel::data_channel_state::RTCDataChannelState::Open {
            *self.ho.lock() = None;
            self.ev.emit(Event::HandoffStatus("handoff cancelled - you are still the host".into()));
            return;
        }
        send_text(&n.ctl, promote(&members, &self.opts.name)).await;
        self.ev.emit(Event::HandoffStatus(format!(
            "asking {} to become the party host ... (waiting for them)",
            n.name()
        )));

        let mut ok = false;
        for _ in 0..480 {
            if !self.handoff_target_alive(&n) {
                ho.abort.store(true, Ordering::SeqCst);
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.ho.lock().is_none() || ho.abort.load(Ordering::SeqCst) {
                break;
            }
            if let Some(r) = *ho.reply.lock() {
                ok = r;
                break;
            }
        }
        if !ok || ho.abort.load(Ordering::SeqCst) {
            if matches!(*ho.reply.lock(), Some(false)) {
                self.ev.emit(Event::HandoffStatus(format!("{} declined", n.name())));
            }
            self.abort_handoff(&ho).await;
            return;
        }
        let mut done = false;
        for _ in 0..360 {
            if !self.handoff_target_alive(&n) {
                ho.abort.store(true, Ordering::SeqCst);
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.ho.lock().is_none() || ho.abort.load(Ordering::SeqCst) {
                break;
            }
            let g = ho.next_guest.lock().clone();
            if let Some(g) = g {
                if g.is_go() {
                    done = true;
                    break;
                }
            }
        }
        if !done || ho.abort.load(Ordering::SeqCst) {
            self.abort_handoff(&ho).await;
            return;
        }
        self.ev.emit(Event::HandoffStatus(format!("handoff done: {} is now the party host", n.name())));
        let g2 = ho.next_guest.lock().clone().unwrap();
        *self.ho.lock() = None;
        let _ = self.int.send(Internal::SwitchGuest(g2));
    }

    fn handoff_target_alive(&self, peer: &Arc<Peer>) -> bool {
        self.peers.lock().contains_key(&peer.id)
            && peer.ctl.ready_state()
                == webrtc::data_channel::data_channel_state::RTCDataChannelState::Open
    }

    async fn abort_handoff(&self, ho: &Arc<HandoffState>) {
        self.ctl_all(simple("handoff_abort")).await;
        let g = ho.next_guest.lock().take();
        if let Some(g) = g {
            g.close().await;
        }
        *self.ho.lock() = None;
        self.ev.emit(Event::HandoffStatus("handoff cancelled - you are still the host".into()));
    }

    /// Used by the guest side of a handoff while it builds this host.
    pub async fn wait_all_ready(&self, timeout_s: u64) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_s);
        loop {
            if self.peers.lock().values().all(|p| p.is_ready()) {
                return true;
            }
            if tokio::time::Instant::now() > deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub async fn send_go(&self) {
        self.ctl_all(simple("go")).await;
    }

    /// Abort a handoff that never went live: close the half-built peers.
    pub async fn shutdown_pending(&self) {
        let pend: Vec<Arc<Peer>> = self.pending.lock().drain(..).collect();
        for p in pend {
            let _ = p.pc.close().await;
        }
    }

    pub fn cap_label(&self) -> String {
        self.cap.lock().label()
    }
}
