//! GUEST role: plays the host's stream through the clock-synchronised playout
//! buffer and (with permission) controls media playback.
//! Also takes part in handoffs (becoming the new host, or following one).

use crate::api::*;
use crate::audio::{start_output, OpusDec, StreamHandle};
use crate::capture::resolve_source;
use crate::code::{diagnose, pack_code, split_sdp_candidates, unpack_code};
use crate::host::Host;
use crate::protocol::*;
use crate::rtc::*;
use crate::signal::{self, NtfyBroker, SignalMsg};
use crate::sync::{now, ClockSync, SyncPlayer, RATE};
use crate::{Emitter, Internal};
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::RTCIceCandidateInit;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

pub struct Guest {
    pub opts: JoinOptions,
    ev: Emitter,
    int: mpsc::UnboundedSender<Internal>,
    player: Arc<SyncPlayer>,
    sync: Mutex<ClockSync>,
    dec: Mutex<Option<OpusDec>>,
    audio: Mutex<Option<Arc<RTCDataChannel>>>,
    ctl: Mutex<Option<Arc<RTCDataChannel>>>,
    pc: Mutex<Option<Arc<RTCPeerConnection>>>,
    app: Mutex<String>,
    hello: watch::Sender<bool>,
    go: AtomicBool,
    done: AtomicBool,
    pub new_host_name: Mutex<Option<String>>,
    offer_sdp: Mutex<Option<String>>,
    my_sdp: Mutex<Option<String>>,
    promote: Mutex<Option<Value>>,
    answers: Mutex<HashMap<u32, String>>,
    handoff_aborted: AtomicBool,
    next: Mutex<Option<Arc<Guest>>>,
    can_media: AtomicBool,
    roster: Mutex<Vec<PeerInfo>>,
    track: Mutex<Option<TrackInfo>>,
    out: Mutex<Option<StreamHandle>>,
    started: AtomicBool,
    cancel: CancellationToken,
}

impl Guest {
    pub fn new(opts: JoinOptions, ev: Emitter, int: mpsc::UnboundedSender<Internal>) -> Arc<Self> {
        let player = Arc::new(SyncPlayer::new());
        let (hello, _) = watch::channel(false);
        Arc::new(Self {
            opts,
            ev,
            int,
            player,
            sync: Mutex::new(ClockSync::default()),
            dec: Mutex::new(OpusDec::new().ok()),
            audio: Mutex::new(None),
            ctl: Mutex::new(None),
            pc: Mutex::new(None),
            app: Mutex::new("?".into()),
            hello,
            go: AtomicBool::new(false),
            done: AtomicBool::new(false),
            new_host_name: Mutex::new(None),
            offer_sdp: Mutex::new(None),
            my_sdp: Mutex::new(None),
            promote: Mutex::new(None),
            answers: Mutex::new(HashMap::new()),
            handoff_aborted: AtomicBool::new(false),
            next: Mutex::new(None),
            can_media: AtomicBool::new(false),
            roster: Mutex::new(Vec::new()),
            track: Mutex::new(None),
            out: Mutex::new(None),
            started: AtomicBool::new(false),
            cancel: CancellationToken::new(),
        })
    }

    pub fn is_go(&self) -> bool {
        self.go.load(Ordering::SeqCst)
    }
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }
    pub fn app(&self) -> String {
        self.app.lock().clone()
    }
    pub fn new_host_name(&self) -> Option<String> {
        self.new_host_name.lock().clone()
    }

    // ---- connection setup ------------------------------------------------------------
    /// Apply the host's invite and return our answer code.
    pub fn prepare_pc<'a>(
        self: &'a Arc<Self>,
        offer_code: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String>> + Send + 'a>> {
        // boxed: handlers created here can themselves start another Guest (handoff)
        Box::pin(self.prepare_pc_impl(offer_code))
    }

    async fn prepare_pc_impl(self: &Arc<Self>, offer_code: &str) -> Result<String> {
        let (answer_code, pc, remote_cands) = self.prepare_pc_deferred(offer_code).await?;
        Self::apply_remote_candidates(&pc, remote_cands).await;
        Ok(answer_code)
    }

    /// Build the PeerConnection and gather local ICE candidates WITHOUT adding the
    /// host's remote candidates yet, so ICE connectivity checks don't burn their
    /// 7-attempt budget before the answer reaches the host.
    async fn prepare_pc_deferred(
        self: &Arc<Self>,
        offer_code: &str,
    ) -> Result<(String, Arc<RTCPeerConnection>, Vec<String>)> {
        let pc = make_pc(&self.opts.net).await?;
        *self.pc.lock() = Some(pc.clone());

        {
            let me = self.clone();
            pc.on_data_channel(Box::new(move |ch: Arc<RTCDataChannel>| {
                let me = me.clone();
                Box::pin(async move {
                    match ch.label() {
                        "ctl" => {
                            *me.ctl.lock() = Some(ch.clone());
                            let m2 = me.clone();
                            ch.on_message(Box::new(move |m| {
                                let m2 = m2.clone();
                                Box::pin(async move {
                                    if let Ok(t) = String::from_utf8(m.data.to_vec()) {
                                        m2.on_ctl(&t).await;
                                    }
                                })
                            }));
                            let (m3, c3) = (me.clone(), ch.clone());
                            ch.on_open(Box::new(move || {
                                let (m3, c3) = (m3.clone(), c3.clone());
                                Box::pin(async move {
                                    send_text(&c3, hi(&m3.opts.name)).await;
                                })
                            }));
                            if ch.ready_state() == webrtc::data_channel::data_channel_state::RTCDataChannelState::Open {
                                send_text(&ch, hi(&me.opts.name)).await;
                            }
                        }
                        "audio" => {
                            *me.audio.lock() = Some(ch.clone());
                            let m2 = me.clone();
                            ch.on_message(Box::new(move |m| {
                                let m2 = m2.clone();
                                Box::pin(async move { m2.on_audio(&m.data) })
                            }));
                        }
                        _ => {}
                    }
                })
            }));
        }
        {
            let me = self.clone();
            pc.on_peer_connection_state_change(Box::new(move |st| {
                let me = me.clone();
                Box::pin(async move {
                    if matches!(st, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed)
                        && me.next.lock().is_none()
                    {
                        me.mark_done(format!("connection {st}"));
                    }
                })
            }));
        }

        let sdp = unpack_code(offer_code, 'O')?;
        *self.offer_sdp.lock() = Some(sdp.clone());
        let (offer_no_cands, remote_cands) = split_sdp_candidates(&sdp);
        pc.set_remote_description(RTCSessionDescription::offer(offer_no_cands)?).await?;
        let answer = pc.create_answer(None).await?;
        let my = gathered_local_sdp(&pc, answer).await?;
        *self.my_sdp.lock() = Some(my.clone());
        let answer_code = pack_code(&my, 'A')?;
        Ok((answer_code, pc, remote_cands))
    }

    async fn apply_remote_candidates(pc: &RTCPeerConnection, cands: Vec<String>) {
        for cand in cands {
            let _ = pc
                .add_ice_candidate(RTCIceCandidateInit {
                    candidate: format!("candidate:{cand}"),
                    sdp_mid: Some("0".into()),
                    sdp_mline_index: Some(0),
                    ..Default::default()
                })
                .await;
        }
        let _ = pc
            .add_ice_candidate(RTCIceCandidateInit {
                candidate: String::new(),
                sdp_mid: Some("0".into()),
                sdp_mline_index: Some(0),
                ..Default::default()
            })
            .await;
    }

    /// Join a room using a short room code (`XXXXX-XXXXX`) via the signalling broker.
    pub async fn join_via_broker(
        self: &Arc<Self>,
        signal_url: String,
        room_code: String,
    ) -> Result<()> {
        let topic = signal::topic_for_code(&room_code)?;
        let broker = NtfyBroker::new(signal_url)?;

        let mut sub = tokio::select! {
            _ = self.cancel.cancelled() => bail!("cancelled"),
            res = broker.subscribe(&topic) => res?,
        };

        let g_nonce = signal::random_guest_nonce();
        let knock_env = signal::seal(&room_code, &SignalMsg::Knock { g: g_nonce.clone() })?;

        let mut offer_code: Option<String> = None;
        for attempt in 0..3 {
            tokio::select! {
                _ = self.cancel.cancelled() => {
                    sub.cancel();
                    bail!("cancelled");
                }
                res = broker.publish(&topic, &knock_env) => res?,
            }

            let wait = if attempt < 2 { Duration::from_secs(4) } else { Duration::from_secs(6) };
            let deadline = tokio::time::Instant::now() + wait;
            while tokio::time::Instant::now() < deadline {
                let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
                let next = tokio::select! {
                    _ = self.cancel.cancelled() => {
                        sub.cancel();
                        bail!("cancelled");
                    }
                    msg = tokio::time::timeout(rem, sub.rx.recv()) => msg,
                };
                match next {
                    Ok(Some(raw)) => {
                        if let Some(sig) = signal::open(&room_code, &raw) {
                            match sig {
                                SignalMsg::Offer { g, code } if g == g_nonce => {
                                    offer_code = Some(code);
                                    break;
                                }
                                SignalMsg::Reject { g, reason } if g == g_nonce => {
                                    sub.cancel();
                                    return Err(anyhow!(reason));
                                }
                                _ => {}
                            }
                        }
                    }
                    Ok(None) => {
                        sub.cancel();
                        bail!("signalling connection closed");
                    }
                    Err(_) => break, // retry knock
                }
            }
            if offer_code.is_some() {
                break;
            }
        }

        let Some(offer_code) = offer_code else {
            sub.cancel();
            bail!("room {room_code} not found or host is not accepting joins");
        };

        let (answer_code, pc, remote_cands) = tokio::select! {
            _ = self.cancel.cancelled() => {
                sub.cancel();
                bail!("cancelled");
            }
            res = self.prepare_pc_deferred(&offer_code) => res?,
        };

        let answer_env =
            signal::seal(&room_code, &SignalMsg::Answer { g: g_nonce, code: answer_code })?;
        tokio::select! {
            _ = self.cancel.cancelled() => {
                sub.cancel();
                bail!("cancelled");
            }
            res = broker.publish(&topic, &answer_env) => res?,
        }
        sub.cancel();
        // Start ICE probing right after the answer is sent so host and guest punch
        // through their NATs in the same window.
        Self::apply_remote_candidates(&pc, remote_cands).await;
        Ok(())
    }

    /// Wait for the host's hello (up to 120 s). Emits `ConnectFailed` with a diagnosis on timeout.
    pub async fn wait_connected(self: &Arc<Self>) -> bool {
        let mut rx = self.hello.subscribe();
        let ok = tokio::time::timeout(Duration::from_secs(120), async {
            while !*rx.borrow_and_update() {
                if rx.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
        .is_ok();
        if !ok {
            let mine = self.my_sdp.lock().clone().unwrap_or_default();
            let theirs = self.offer_sdp.lock().clone().unwrap_or_default();
            self.ev.emit(Event::ConnectFailed {
                diagnosis: diagnose(&mine, &theirs, self.opts.net.stun.is_some()),
            });
        }
        ok
    }

    /// Start playback, the clock pinger and the periodic latency report.
    pub fn begin_session(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        match start_output(self.player.clone(), self.opts.net.output) {
            Ok(h) => *self.out.lock() = Some(h),
            Err(e) => self.ev.error(format!("{e}")),
        }
        let me = self.clone();
        tokio::spawn(async move {
            let mut n = 0u32;
            while !me.is_done() {
                let a = me.audio.lock().clone();
                if let Some(a) = a {
                    send_raw(&a, &frame_ping(now())).await;
                }
                n += 1;
                tokio::time::sleep(Duration::from_millis(if n <= 12 { 100 } else { 1000 })).await;
            }
        });
        let me = self.clone();
        tokio::spawn(async move {
            while !me.is_done() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                me.ev.emit(Event::Latency(me.latency()));
            }
        });
        self.ev.emit(Event::Connected { app: self.app() });
        let roster = self.roster.lock().clone();
        if !roster.is_empty() {
            self.ev.emit(Event::Peers(roster));
        }
        let track = self.track.lock().clone();
        if let Some(tr) = track {
            self.ev.emit(Event::NowPlaying(Some(tr)));
        }
    }

    pub fn latency(&self) -> LatencyInfo {
        let st = self.player.stats();
        let s = self.sync.lock();
        LatencyInfo {
            app: self.app(),
            delay_ms: (st.delay * 1000.0) as i32,
            rtt_ms: s.rtt.map(|r| r * 1000.0),
            offset_ms: s.offset.map(|o| o * 1000.0),
            sync_error_ms: st.err_samples / RATE as f64 * 1000.0,
            buffered_ms: st.buffered_ms,
            resyncs: st.resyncs,
            gaps: st.gaps,
            frames: st.received,
        }
    }

    fn mark_done(&self, reason: String) {
        if !self.done.swap(true, Ordering::SeqCst) {
            let _ = self.int.send(Internal::GuestDone(self.self_ptr(), reason));
        }
    }

    fn self_ptr(&self) -> usize {
        self as *const Guest as usize
    }
    pub fn ptr(&self) -> usize {
        self.self_ptr()
    }

    // ---- incoming ------------------------------------------------------------------------
    async fn on_ctl(self: &Arc<Self>, text: &str) {
        let Ok(o) = serde_json::from_str::<Value>(text) else { return };
        match o.get("t").and_then(|v| v.as_str()).unwrap_or("") {
            "hello" => {
                if let (Some(t0), Some(d)) = (o.get("T0").and_then(|v| v.as_f64()), o.get("delay").and_then(|v| v.as_f64())) {
                    self.player.set_t0(t0);
                    self.player.set_delay(d);
                }
                *self.app.lock() = o.get("app").and_then(|v| v.as_str()).unwrap_or("?").to_string();
                self.hello.send_replace(true);
            }
            "bye" => {
                self.ev.emit(Event::Info("host ended the session".into()));
                self.mark_done("host ended the session".into());
            }
            "kicked" => {
                self.ev.emit(Event::Info("removed by host".into()));
                self.mark_done("removed by host".into());
            }
            "relay" => {
                let Some(msg) = o.get("msg").filter(|m| m.is_object()) else { return };
                match msg.get("k").and_then(|v| v.as_str()) {
                    Some("answer") => {
                        if let (Some(from), Some(code)) =
                            (o.get("from").and_then(|v| v.as_u64()), msg.get("code").and_then(|v| v.as_str()))
                        {
                            self.answers.lock().insert(from as u32, code.to_string());
                        }
                    }
                    Some("offer") if self.next.lock().is_none() => {
                        let from = o.get("from").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let (me, m) = (self.clone(), msg.clone());
                        tokio::spawn(async move { me.member_offer(from, &m).await });
                    }
                    _ => {}
                }
            }
            "go" => self.go.store(true, Ordering::SeqCst),
            "handoff_abort" => {
                self.ev.emit(Event::HandoffStatus("handoff cancelled".into()));
                let n = self.next.lock().take();
                if let Some(n) = n {
                    tokio::spawn(async move { n.close().await });
                }
                self.handoff_aborted.store(true, Ordering::SeqCst);
            }
            "promote" => {
                let from = o.get("from").and_then(|v| v.as_str()).unwrap_or("?").to_string();
                *self.promote.lock() = Some(o);
                self.ev.emit(Event::HandoffRequested { from });
            }
            "perm" => {
                let m = o.get("media").and_then(|v| v.as_bool()).unwrap_or(false);
                self.can_media.store(m, Ordering::Relaxed);
                self.ev.emit(Event::PermissionChanged { media: m });
            }
            "media_result" => {
                self.ev.emit(Event::MediaResult {
                    ok: o.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
                    message: o.get("msg").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                });
            }
            "track" => {
                let track = parse_track_msg(&o);
                *self.track.lock() = track.clone();
                self.ev.emit(Event::NowPlaying(track));
            }
            "app" => {
                if let Some(app) = o.get("app").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    let app = app.to_string();
                    *self.app.lock() = app.clone();
                    self.ev.emit(Event::SourceChanged { app });
                }
            }
            "peers" => {
                let roster = parse_peers_msg(&o);
                *self.roster.lock() = roster.clone();
                self.ev.emit(Event::Peers(roster));
            }
            _ => {}
        }
    }

    fn on_audio(&self, m: &[u8]) {
        if m.is_empty() {
            return;
        }
        match m[0] {
            b'A' if m.len() > 5 => {
                let idx = be_u32(&m[1..5]);
                let mut g = self.dec.lock();
                if let Some(d) = g.as_mut() {
                    if let Ok(pcm) = d.decode(&m[5..]) {
                        if idx.is_multiple_of(2) {
                            let mut sum_sq = 0.0_f32;
                            let mut peak = 0.0_f32;
                            let mut count = 0_usize;
                            for &v in pcm.iter().step_by(4) {
                                let a = v.abs();
                                if a > peak {
                                    peak = a;
                                }
                                sum_sq += a * a;
                                count += 1;
                            }
                            let rms = (sum_sq / count.max(1) as f32).sqrt();
                            let level = (rms * 1.85 + peak * 0.35).clamp(0.0, 1.0);
                            self.ev.emit(Event::AudioLevel(level));
                        }
                        self.player.add(idx, pcm);
                    }
                }
            }
            b'R' if m.len() >= 17 => {
                let (t1, t2) = (be_f64(&m[1..9]), be_f64(&m[9..17]));
                let mut s = self.sync.lock();
                s.add(t1, t2, now());
                self.player.set_offset(s.offset);
            }
            _ => {}
        }
    }

    // ---- handoff (as a member who has to follow the new host) -----------------------------------
    async fn member_offer(self: &Arc<Self>, from_id: u32, msg: &Value) {
        let res: Result<()> = async {
            let g2 = Guest::new(self.opts.clone(), self.ev.clone(), self.int.clone());
            *g2.new_host_name.lock() = msg.get("host_name").and_then(|v| v.as_str()).map(|s| s.to_string());
            let ans = g2.prepare_pc(msg.get("code").and_then(|v| v.as_str()).unwrap_or("")).await?;
            *self.next.lock() = Some(g2.clone());
            let ctl = self.ctl.lock().clone();
            if let Some(c) = ctl {
                send_text(&c, relay_to(from_id, json!({"k": "answer", "code": ans}))).await;
            }
            // switch as soon as the new host says "go"
            let me = self.clone();
            tokio::spawn(async move {
                while !me.done.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let n = me.next.lock().clone();
                    match n {
                        None => break,
                        Some(n) if n.is_go() => {
                            let _ = me.int.send(Internal::SwitchGuest(n));
                            break;
                        }
                        _ => {}
                    }
                }
            });
            Ok(())
        }
        .await;
        if let Err(e) = res {
            self.ev.error(format!("handoff problem: {e}"));
        }
    }

    pub async fn decline_handoff(&self) {
        let c = self.ctl.lock().clone();
        if let Some(c) = c {
            send_text(&c, promote_reply(false)).await;
        }
        *self.promote.lock() = None;
        self.ev.emit(Event::HandoffStatus("declined".into()));
    }

    /// We were asked to become the host and accepted: build the new host and
    /// connect every other member to it through the old host's relay.
    pub async fn do_promote(self: &Arc<Self>, source: Source) {
        let Some(req) = self.promote.lock().clone() else {
            self.ev.error("nobody asked you to become the host".into());
            return;
        };
        self.answers.lock().clear();
        self.handoff_aborted.store(false, Ordering::SeqCst);
        let ctl = self.ctl.lock().clone();
        let Some(ctl) = ctl else { return };

        let source_for_cap = source.clone();
        let resolved = tokio::task::spawn_blocking(move || resolve_source(&source_for_cap, false)).await;
        let cap = match resolved {
            Ok(Ok((c, note))) => {
                if let Some(n) = note {
                    self.ev.emit(Event::Info(n));
                }
                c
            }
            Ok(Err(e)) => {
                self.ev.error(format!("{e}"));
                self.decline_handoff().await;
                return;
            }
            Err(e) => {
                self.ev.error(format!("failed to resolve source: {e}"));
                self.decline_handoff().await;
                return;
            }
        };
        send_text(&ctl, promote_reply(true)).await;

        let mut hopts = HostOptions::new(source, self.opts.name.clone());
        hopts.net = self.opts.net.clone();
        let h = Host::new(hopts, cap.clone(), self.ev.clone(), self.int.clone());
        let members: Vec<(u32, String)> = req["members"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| Some((m.get("id")?.as_u64()? as u32, m.get("name")?.as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default();

        let mut pend = Vec::new();
        let setup: Result<()> = async {
            for (mid, name) in &members {
                let (peer, code, _sdp) = h.new_peer().await?;
                *peer.name.lock() = clean_name(name);
                h.pending.lock().push(peer.clone());
                pend.push((*mid, peer));
                send_text(
                    &ctl,
                    relay_to(*mid, json!({"k": "offer", "code": code, "host_name": self.opts.name})),
                )
                .await;
            }
            Ok(())
        }
        .await;
        let mut ok = setup.is_ok();
        if let Err(e) = setup {
            self.ev.error(format!("handoff problem: {e}"));
        }
        if ok {
            ok = false;
            for _ in 0..180 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if self.handoff_aborted.load(Ordering::SeqCst) {
                    break;
                }
                let a = self.answers.lock();
                if pend.iter().all(|(mid, _)| a.contains_key(mid)) {
                    ok = true;
                    break;
                }
            }
        }
        if ok && !self.handoff_aborted.load(Ordering::SeqCst) {
            for (mid, peer) in &pend {
                let code = self.answers.lock().get(mid).cloned().unwrap_or_default();
                if h.finish_peer(peer, &code).await.is_err() {
                    ok = false;
                    break;
                }
            }
        }
        if ok && !self.handoff_aborted.load(Ordering::SeqCst) {
            ok = h.wait_all_ready(45).await && !self.handoff_aborted.load(Ordering::SeqCst);
        } else {
            ok = false;
        }
        if !ok || self.handoff_aborted.load(Ordering::SeqCst) {
            h.shutdown_pending().await;
            cap.stop();
            if !self.handoff_aborted.load(Ordering::SeqCst) {
                send_text(&ctl, simple("promote_abort")).await;
            }
            self.ev.emit(Event::HandoffStatus("handoff cancelled".into()));
            *self.promote.lock() = None;
            return;
        }
        h.send_go().await;
        *self.promote.lock() = None;
        self.ev.emit(Event::HandoffStatus("You are now the party host.".into()));
        let _ = self.int.send(Internal::SwitchHost(h));
    }

    // ---- commands ---------------------------------------------------------------------------------
    pub async fn handle(self: &Arc<Self>, cmd: Command) {
        match cmd {
            Command::SetVolume(v) => self.player.set_volume(v.min(100) as f32 / 100.0),
            Command::ListPeers => {
                let roster = self.roster.lock().clone();
                self.ev.emit(Event::Peers(roster));
            }
            Command::Status => self.ev.emit(Event::Latency(self.latency())),
            Command::PlayPause => self.request_media("media", "play/pause").await,
            Command::NextTrack => self.request_media("media_next", "next track").await,
            Command::PrevTrack => self.request_media("media_prev", "previous track").await,
            Command::AcceptHandoff(src) => {
                let me = self.clone();
                tokio::spawn(async move { me.do_promote(src).await });
            }
            Command::DeclineHandoff => self.decline_handoff().await,
            other => self.ev.error(format!("not available while listening: {other:?}")),
        }
    }

    async fn request_media(&self, msg_type: &str, label: &str) {
        if !self.can_media.load(Ordering::Relaxed) {
            self.ev.error("the host has not given you permission to control media".into());
            return;
        }
        let ctl = self.ctl.lock().clone();
        if let Some(c) = ctl {
            send_text(&c, simple(msg_type)).await;
            self.ev.emit(Event::Info(format!("asked the host for {label} ...")));
        }
    }

    pub async fn close(&self) {
        self.cancel.cancel();
        self.done.store(true, Ordering::SeqCst);
        if let Some(mut h) = self.out.lock().take() {
            h.stop();
        }
        let pc = self.pc.lock().clone();
        if let Some(pc) = pc {
            let _ = pc.close().await;
        }
    }
}
