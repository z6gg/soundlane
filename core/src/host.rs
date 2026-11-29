//! HOST role: captures one app, Opus-encodes it, timestamps it on the host
//! clock and broadcasts it to every guest. Also relays chat / permissions /
//! guest streams and drives the handoff.

use crate::api::*;
use crate::audio::{start_output, OpusDec, OpusEnc, StreamHandle};
use crate::capture::{Capture, FRAME_SAMPLES};
use crate::code::{diagnose, pack_code, unpack_code};
use crate::guest::Guest;
use crate::media::{media_control, MediaAction};
use crate::protocol::*;
use crate::rtc::*;
use crate::sync::{now, SyncPlayer, FRAME_DUR, PLAYOUT_DELAY};
use crate::{Emitter, Internal};
use anyhow::Result;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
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
    pub perm: Mutex<(bool, bool)>, // (stream, media)
    dec: Mutex<Option<OpusDec>>,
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

pub struct Host {
    pub opts: HostOptions,
    cap: Arc<dyn Capture>,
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
            cap,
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
        })
    }

    pub fn name(&self) -> String {
        self.opts.name.clone()
    }

    // ---- capture thread ---------------------------------------------------------
    fn spawn_capture(self: &Arc<Self>, rt: tokio::runtime::Handle) {
        let me = self.clone();
        let (tx, mut rx) = mpsc::unbounded_channel::<(u32, Vec<u8>)>();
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
                while !me.stopping.load(Ordering::Relaxed) {
                    let Some(raw) = me.cap.read() else { break };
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
                    if me.player_on.load(Ordering::Relaxed) {
                        let pcm: Vec<f32> = raw.iter().map(|s| *s as f32 / 32768.0).collect();
                        me.player.add(idx, &pcm);
                    }
                    match enc.encode(&raw) {
                        Ok(pkt) => {
                            let _ = tx.send((idx, pkt));
                        }
                        Err(_) => continue,
                    }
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
        for p in peers {
            send_audio(&p.audio, &msg).await;
        }
    }

    async fn ctl_all(&self, text: String) {
        let peers: Vec<Arc<Peer>> = self.peers.lock().values().cloned().collect();
        for p in peers {
            send_text(&p.ctl, text.clone()).await;
        }
    }

    async fn chat_out(&self, sender: &str, text: &str, skip: Option<u32>) {
        let msg = chat_from(sender, text);
        let peers: Vec<Arc<Peer>> = self.peers.lock().values().cloned().collect();
        for p in peers {
            if Some(p.id) != skip {
                send_text(&p.ctl, msg.clone()).await;
            }
        }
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
            perm: Mutex::new((false, false)),
            dec: Mutex::new(None),
        });

        {
            let (me, p) = (self.clone(), peer.clone());
            ctl.on_open(Box::new(move || {
                let (me, p) = (me.clone(), p.clone());
                Box::pin(async move {
                    send_text(&p.ctl, hello(me.t0, me.delay, &me.cap.label())).await;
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
                            if !me.quiet.load(Ordering::Relaxed) {
                                me.ev.emit(Event::PeerLeft { id: p.id, name: p.name(), reason: st.to_string() });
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
            }
            "chat" => {
                let t = clean_chat(o.get("text").and_then(|v| v.as_str()).unwrap_or(""));
                if t.is_empty() {
                    return;
                }
                self.ev.emit(Event::ChatMessage { from: peer.name(), text: t.clone(), own: false });
                self.chat_out(&peer.name(), &t, Some(peer.id)).await;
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
                JoinOptions { net: self.opts.net.clone(), name: self.opts.name.clone(), trim_ms: 0 },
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
        } else if m.len() > 5 && m[0] == b'S' {
            if !peer.perm.lock().0 {
                return;
            }
            let idx_bytes = &m[1..5];
            let opus = &m[5..];
            let fwd = frame_b(peer.id as u8, idx_bytes, opus);
            let others: Vec<Arc<Peer>> = self.peers.lock().values().filter(|p| p.id != peer.id).cloned().collect();
            for p in others {
                send_audio(&p.audio, &fwd).await;
            }
            if !self.opts.mute_host {
                self.ensure_player();
                let mut g = peer.dec.lock();
                if g.is_none() {
                    *g = OpusDec::new().ok();
                }
                if let Some(d) = g.as_mut() {
                    if let Ok(pcm) = d.decode(opus) {
                        self.player.add(be_u32(idx_bytes), &pcm);
                    }
                }
            }
        }
    }

    // ---- lifecycle ---------------------------------------------------------------------
    pub fn start(self: &Arc<Self>) -> Result<()> {
        self.cap.start()?;
        let local = self.cap.audible_locally();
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
        self.ev.emit(Event::Hosting {
            app: self.cap.label(),
            delay_ms: (self.delay * 1000.0) as u32,
            monitored: monitor,
            note,
        });
        Ok(())
    }

    pub async fn shutdown(&self, send_bye: bool) {
        self.stopping.store(true, Ordering::SeqCst);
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
        if let Some(mut h) = self.out.lock().take() {
            h.stop();
        }
        self.cap.stop();
    }

    // ---- commands ------------------------------------------------------------------------
    pub async fn handle(self: &Arc<Self>, cmd: Command) {
        match cmd {
            Command::NewInvite => self.new_invite().await,
            Command::SubmitAnswer(code) => self.submit_answer(code).await,
            Command::CancelInvite => {
                if let Some(p) = self.invite.lock().take() {
                    let _ = p.peer.pc.close().await;
                }
            }
            Command::ListPeers => {
                let mut v: Vec<PeerInfo> = self
                    .peers
                    .lock()
                    .values()
                    .map(|p| {
                        let (can_stream, can_media) = *p.perm.lock();
                        PeerInfo {
                            id: p.id,
                            name: p.name(),
                            state: p.pc.connection_state().to_string(),
                            can_stream,
                            can_media,
                        }
                    })
                    .collect();
                v.sort_by_key(|p| p.id);
                self.ev.emit(Event::Peers(v));
            }
            Command::SetVolume(v) => self.player.set_volume(v.min(100) as f32 / 100.0),
            Command::Kick(id) => {
                let p = self.peers.lock().remove(&id);
                if let Some(p) = p {
                    let _ = p.pc.close().await;
                    self.ev.emit(Event::Info(format!("kicked {}", p.name())));
                }
            }
            Command::Allow { peer, permission } => self.set_perm(peer, permission, true).await,
            Command::Deny { peer, permission } => self.set_perm(peer, permission, false).await,
            Command::PlayPause => self.handle_local_media(MediaAction::PlayPause).await,
            Command::NextTrack => self.handle_local_media(MediaAction::Next).await,
            Command::PrevTrack => self.handle_local_media(MediaAction::Prev).await,
            Command::SendChat(text) => {
                let t = clean_chat(&text);
                if t.is_empty() {
                    return;
                }
                self.chat_out(&self.opts.name, &t, None).await;
                self.ev.emit(Event::ChatMessage { from: self.opts.name.clone(), text: t, own: true });
            }
            Command::Handoff(id) => {
                let me = self.clone();
                tokio::spawn(async move { me.handoff(id).await });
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
        if on && perm == Permission::Stream && p.id > 255 {
            self.ev.error("this peer id is too large to stream (max 255)".into());
            return;
        }
        let (s, m) = {
            let mut g = p.perm.lock();
            match perm {
                Permission::Stream => g.0 = on,
                Permission::Media => g.1 = on,
            }
            *g
        };
        send_text(&p.ctl, crate::protocol::perm(s, m)).await;
        self.ev.emit(Event::Info(format!(
            "{} may {}{}",
            p.name(),
            if on { "now " } else { "no longer " },
            perm
        )));
    }

    async fn handle_local_media(&self, action: MediaAction) {
        let hint = cfg!(target_os = "linux").then(|| self.cap.label());
        let (_, msg) = tokio::task::spawn_blocking(move || media_control(action, hint.as_deref()))
            .await
            .unwrap_or((false, "media control failed".into()));
        self.ev.emit(Event::Info(format!("[media] {msg}")));
    }

    async fn handle_peer_media(self: &Arc<Self>, peer: &Arc<Peer>, action: MediaAction) {
        if !peer.perm.lock().1 {
            send_text(&peer.ctl, media_result(false, "you do not have permission")).await;
        } else {
            let me = self.clone();
            let p = peer.clone();
            tokio::spawn(async move {
                let hint = cfg!(target_os = "linux").then(|| me.cap.label());
                let (ok, msg) = tokio::task::spawn_blocking(move || media_control(action, hint.as_deref()))
                    .await
                    .unwrap_or((false, "media control failed".into()));
                me.ev.emit(Event::Info(format!("[media] {}: {msg}", p.name())));
                send_text(&p.ctl, media_result(ok, &msg)).await;
            });
        }
    }

    async fn new_invite(self: &Arc<Self>) {
        if let Some(old) = self.invite.lock().take() {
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
        self.cap.label()
    }
}
