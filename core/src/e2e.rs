//! End-to-end tests: several real cores in one process, talking over real
//! WebRTC on this machine's own network address, driven ONLY through the
//! public Command/Event API (exactly what a frontend does).
//! The audio source is a synthetic sine ("@sine"), the host does not play it.

use crate::*;
use std::time::{Duration, Instant};

fn wait_for<T>(core: &CoreHandle, secs: u64, mut f: impl FnMut(&Event) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(secs);
    let mut seen = Vec::new();
    while Instant::now() < end {
        if let Some(ev) = core.recv_timeout(Duration::from_millis(200)) {
            if std::env::var("SL_TRACE").is_ok() { eprintln!("[{:?}] {ev:?}", std::thread::current().id()); }
            if let Some(v) = f(&ev) {
                return v;
            }
            seen.push(format!("{ev:?}"));
        }
    }
    panic!("timed out; events seen meanwhile:\n{}", seen.join("\n"));
}

fn start_host(name: &str) -> CoreHandle {
    let core = spawn();
    let mut o = HostOptions::new(Source::App("@sine".into()), name);
    o.mute_host = true;
    core.send(Command::Host(o));
    wait_for(&core, 10, |e| matches!(e, Event::Hosting { .. }).then_some(()));
    core
}

/// invite -> join -> answer; returns the guest's core and the host-side peer id.
fn connect(host: &CoreHandle, name: &str) -> (CoreHandle, u32) {
    host.send(Command::NewInvite);
    let invite = wait_for(host, 20, |e| match e {
        Event::InviteReady { code, .. } => Some(code.clone()),
        _ => None,
    });
    let guest = spawn();
    guest.send(Command::Join { invite, options: JoinOptions::new(name) });
    let answer = wait_for(&guest, 20, |e| match e {
        Event::AnswerReady { code } => Some(code.clone()),
        _ => None,
    });
    host.send(Command::SubmitAnswer(answer));
    let id = wait_for(host, 60, |e| match e {
        Event::PeerJoined { id, name: n } if n == name => Some(*id),
        Event::ConnectFailed { diagnosis } => panic!("connect failed:\n{diagnosis}"),
        _ => None,
    });
    wait_for(&guest, 30, |e| matches!(e, Event::Connected { .. }).then_some(()));
    (guest, id)
}

#[test]
fn host_and_guest_audio_permissions() {
    let host = start_host("hosty");
    let (guest, id) = connect(&host, "gus");
    assert_eq!(id, 1);

    // audio flows and the clock syncs
    let lat = wait_for(&guest, 20, |e| match e {
        Event::Latency(l) if l.frames > 30 && l.rtt_ms.is_some() => Some(l.clone()),
        _ => None,
    });
    assert_eq!(lat.delay_ms, 400);
    assert!(lat.rtt_ms.unwrap() < 1000.0);

    // permissions
    guest.send(Command::NextTrack);
    wait_for(&guest, 5, |e| matches!(e, Event::Error(m) if m.contains("permission")).then_some(()));
    host.send(Command::Allow { peer: id, permission: Permission::Media });
    wait_for(&guest, 10, |e| match e {
        Event::PermissionChanged { media: true } => Some(()),
        _ => None,
    });
    host.send(Command::ListPeers);
    wait_for(&host, 10, |e| match e {
        Event::Peers(p) if p.len() == 1 && p[0].can_media => Some(()),
        _ => None,
    });

    // host quits -> guest ends
    host.send(Command::Quit);
    wait_for(&guest, 20, |e| matches!(e, Event::Ended { .. }).then_some(()));
}

#[test]
fn handoff_moves_the_party_to_another_peer() {
    let host = start_host("hosty");
    let (a, a_id) = connect(&host, "alice");
    let (b, _) = connect(&host, "bob");

    host.send(Command::Handoff(a_id));
    let from = wait_for(&a, 20, |e| match e {
        Event::HandoffRequested { from } => Some(from.clone()),
        _ => None,
    });
    assert_eq!(from, "hosty");
    a.send(Command::AcceptHandoff(Source::App("@sine".into())));

    wait_for(&a, 60, |e| matches!(e, Event::RoleChanged(Role::Host)).then_some(()));
    wait_for(&host, 60, |e| matches!(e, Event::RoleChanged(Role::Guest)).then_some(()));
    wait_for(&b, 60, |e| matches!(e, Event::RoleChanged(Role::Guest)).then_some(()));

    // the new party works: alice (new host) has both bob and the old host connected
    a.send(Command::ListPeers);
    wait_for(&a, 15, |e| match e {
        Event::Peers(p) if p.len() == 2 => Some(()),
        _ => None,
    });

    // and audio now comes from alice to both guests
    wait_for(&b, 20, |e| match e {
        Event::Latency(l) if l.frames > 30 && l.rtt_ms.is_some() => Some(()),
        _ => None,
    });
    wait_for(&host, 20, |e| match e {
        Event::Latency(l) if l.frames > 30 && l.rtt_ms.is_some() => Some(()),
        _ => None,
    });
    a.send(Command::Quit);
    wait_for(&b, 20, |e| matches!(e, Event::Ended { .. }).then_some(()));
}

#[test]
fn declined_handoff_keeps_the_host() {
    let host = start_host("hosty");
    let (a, a_id) = connect(&host, "alice");
    host.send(Command::Handoff(a_id));
    wait_for(&a, 20, |e| matches!(e, Event::HandoffRequested { .. }).then_some(()));
    a.send(Command::DeclineHandoff);
    wait_for(&host, 20, |e| match e {
        Event::HandoffStatus(s) if s.contains("still the host") => Some(()),
        _ => None,
    });
    host.send(Command::ListPeers);
    wait_for(&host, 10, |e| match e {
        Event::Peers(p) if p.len() == 1 && p[0].name == "alice" => Some(()),
        _ => None,
    });
    host.send(Command::Quit);
}

#[test]
fn handoff_aborts_when_target_disconnects_and_allows_retry() {
    let host = start_host("hosty");
    let (a, a_id) = connect(&host, "alice");
    let (b, b_id) = connect(&host, "bob");

    host.send(Command::Handoff(a_id));
    wait_for(&a, 20, |e| matches!(e, Event::HandoffRequested { .. }).then_some(()));
    a.send(Command::Quit);

    // The host must abort promptly instead of waiting for the 120 s reply timeout.
    wait_for(&host, 10, |e| match e {
        Event::HandoffStatus(s) if s.contains("still the host") => Some(()),
        _ => None,
    });

    // A stale HandoffState must not block retrying with another guest.
    host.send(Command::Handoff(b_id));
    wait_for(&b, 20, |e| matches!(e, Event::HandoffRequested { .. }).then_some(()));
    b.send(Command::DeclineHandoff);
    wait_for(&host, 10, |e| match e {
        Event::HandoffStatus(s) if s.contains("declined") => Some(()),
        _ => None,
    });
    host.send(Command::Quit);
}

#[test]
fn bad_codes_are_rejected() {
    let guest = spawn();
    guest.send(Command::Join { invite: "O-garbage".into(), options: JoinOptions::new("x") });
    wait_for(&guest, 10, |e| matches!(e, Event::Error(m) if m.contains("bad invite")).then_some(()));
    let host = start_host("h");
    host.send(Command::NewInvite);
    wait_for(&host, 20, |e| matches!(e, Event::InviteReady { .. }).then_some(()));
    host.send(Command::SubmitAnswer("A-garbage".into()));
    wait_for(&host, 10, |e| matches!(e, Event::Error(m) if m.contains("bad answer")).then_some(()));
    host.send(Command::Quit);
    guest.send(Command::Quit);
}

// ---- Local fake ntfy HTTP server for offline room-code E2E tests ----------------

struct FakeNtfy {
    url: String,
    stop: tokio_util::sync::CancellationToken,
}

impl Drop for FakeNtfy {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

fn spawn_fake_ntfy() -> FakeNtfy {
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tokio::sync::broadcast;

    let stop = tokio_util::sync::CancellationToken::new();
    let stop_bg = stop.clone();
    let (addr_tx, addr_rx) = std::sync::mpsc::channel::<std::net::SocketAddr>();

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let _ = addr_tx.send(addr);
            let topics: Arc<Mutex<HashMap<String, broadcast::Sender<String>>>> =
                Arc::new(Mutex::new(HashMap::new()));

            loop {
                let accept = tokio::select! {
                    _ = stop_bg.cancelled() => break,
                    res = listener.accept() => res,
                };
                let Ok((stream, _)) = accept else { break };
                let topics = topics.clone();
                let stop_conn = stop_bg.clone();
                tokio::spawn(async move {
                    let (r, mut w) = stream.into_split();
                    let mut reader = BufReader::new(r);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let parts: Vec<&str> = req_line.split_whitespace().collect();
                    if parts.len() < 2 {
                        return;
                    }
                    let (method, path) = (parts[0].to_string(), parts[1].to_string());
                    let mut content_len = 0usize;
                    loop {
                        let mut hdr = String::new();
                        if reader.read_line(&mut hdr).await.unwrap_or(0) == 0 {
                            return;
                        }
                        let trimmed = hdr.trim();
                        if trimmed.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = trimmed.split_once(':') {
                            if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }

                    let get_tx = |topic: &str| {
                        let mut map = topics.lock();
                        map.entry(topic.to_string())
                            .or_insert_with(|| broadcast::channel(64).0)
                            .clone()
                    };

                    if method == "GET" && path.ends_with("/json") {
                        let topic = path
                            .trim_start_matches('/')
                            .trim_end_matches("/json")
                            .to_string();
                        let mut rx = get_tx(&topic).subscribe();
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\n\r\n";
                        if w.write_all(hdr.as_bytes()).await.is_err() {
                            return;
                        }
                        let open = format!("{{\"event\":\"open\",\"topic\":\"{topic}\"}}\n");
                        let chunk = format!("{:x}\r\n{open}\r\n", open.len());
                        if w.write_all(chunk.as_bytes()).await.is_err() {
                            return;
                        }
                        let _ = w.flush().await;
                        loop {
                            let msg = tokio::select! {
                                _ = stop_conn.cancelled() => break,
                                res = rx.recv() => match res {
                                    Ok(m) => m,
                                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                    Err(_) => break,
                                }
                            };
                            let line = format!(
                                "{}\n",
                                serde_json::json!({
                                    "event": "message",
                                    "topic": topic,
                                    "message": msg,
                                })
                            );
                            let chunk = format!("{:x}\r\n{line}\r\n", line.len());
                            if w.write_all(chunk.as_bytes()).await.is_err() {
                                break;
                            }
                            let _ = w.flush().await;
                        }
                    } else if method == "POST" {
                        let topic = path.trim_start_matches('/').to_string();
                        let mut body = vec![0u8; content_len];
                        if content_len > 0 && reader.read_exact(&mut body).await.is_err() {
                            return;
                        }
                        let text = String::from_utf8_lossy(&body).to_string();
                        let tx = get_tx(&topic);
                        let _ = tx.send(text);
                        let _ = w
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                            .await;
                        let _ = w.flush().await;
                    }
                });
            }
        });
    });

    let addr = addr_rx.recv_timeout(Duration::from_secs(5)).expect("fake ntfy addr");
    FakeNtfy { url: format!("http://{addr}"), stop }
}

fn start_signalled_host(name: &str, signal_url: &str) -> (CoreHandle, String) {
    let core = spawn();
    let mut o = HostOptions::new(Source::App("@sine".into()), name);
    o.mute_host = true;
    o.net.signal = Some(signal_url.into());
    core.send(Command::Host(o));
    wait_for(&core, 10, |e| matches!(e, Event::Hosting { .. }).then_some(()));
    let code = wait_for(&core, 10, |e| match e {
        Event::RoomCode { code, locked: false } => Some(code.clone()),
        _ => None,
    });
    (core, code)
}

fn join_by_room_code(host: &CoreHandle, signal_url: &str, room_code: &str, name: &str) -> (CoreHandle, u32) {
    let guest = spawn();
    let mut opts = JoinOptions::new(name);
    opts.net.signal = Some(signal_url.into());
    guest.send(Command::Join { invite: room_code.into(), options: opts });
    let id = wait_for(host, 30, |e| match e {
        Event::PeerJoined { id, name: n } if n == name => Some(*id),
        Event::ConnectFailed { diagnosis } => panic!("connect failed:\n{diagnosis}"),
        _ => None,
    });
    wait_for(&guest, 20, |e| match e {
        Event::AnswerReady { .. } => panic!("short room code must not emit AnswerReady"),
        Event::Connected { .. } => Some(()),
        _ => None,
    });
    (guest, id)
}

#[test]
fn room_code_multi_guest_join_and_audio() {
    let ntfy = spawn_fake_ntfy();
    let (host, code) = start_signalled_host("hosty", &ntfy.url);
    assert_eq!(code.len(), 11);

    // Join first guest using lowercase, no-dash form
    let messy_code = code.replace('-', "").to_lowercase();
    let (alice, alice_id) = join_by_room_code(&host, &ntfy.url, &messy_code, "alice");
    assert_eq!(alice_id, 1);

    // Join second guest using the exact same reusable room code
    let (bob, bob_id) = join_by_room_code(&host, &ntfy.url, &code, "bob");
    assert_eq!(bob_id, 2);

    // Guests receive the full room roster (host as id 0 + alice + bob)
    let has_full_roster = |p: &[PeerInfo], alice_media: bool| {
        p.len() == 3
            && p[0].id == 0
            && p[0].name == "hosty"
            && p[0].state == "host"
            && p[0].can_media
            && p[1].id == alice_id
            && p[1].name == "alice"
            && p[1].state == "connected"
            && p[1].can_media == alice_media
            && p[2].id == bob_id
            && p[2].name == "bob"
            && p[2].state == "connected"
            && !p[2].can_media
    };

    // Last-joined guest receives the full roster right after Event::Connected
    // without requesting ListPeers or waiting for another guest to join.
    wait_for(&bob, 10, |e| match e {
        Event::Peers(p) if has_full_roster(p, false) => Some(()),
        _ => None,
    });

    // Audio flows to both guests
    wait_for(&alice, 20, |e| {
        matches!(e, Event::Latency(l) if l.frames > 20 && l.rtt_ms.is_some()).then_some(())
    });
    wait_for(&bob, 20, |e| {
        matches!(e, Event::Latency(l) if l.frames > 20 && l.rtt_ms.is_some()).then_some(())
    });

    // Both guests are registered on the host (host's ListPeers returns guests only, no id 0)
    host.send(Command::ListPeers);
    wait_for(&host, 10, |e| match e {
        Event::Peers(p) if p.len() == 2 && p.iter().all(|m| m.id != 0) => Some(()),
        _ => None,
    });

    // Cached ListPeers on guest also returns the full roster
    alice.send(Command::ListPeers);
    wait_for(&alice, 10, |e| match e {
        Event::Peers(p) if has_full_roster(p, false) => Some(()),
        _ => None,
    });

    // Permission toggle broadcasts updated roster to all guests
    host.send(Command::Allow { peer: alice_id, permission: Permission::Media });
    wait_for(&bob, 10, |e| match e {
        Event::Peers(p) if has_full_roster(p, true) => Some(()),
        _ => None,
    });

    // Kicking immediately emits PeerLeft on host, updates remaining guests' roster,
    // and ends the kicked guest with "removed by host".
    host.send(Command::Kick(bob_id));
    wait_for(&host, 10, |e| match e {
        Event::PeerLeft { id, name, reason }
            if *id == bob_id && name == "bob" && reason == "kicked" =>
        {
            Some(())
        }
        _ => None,
    });
    wait_for(&alice, 10, |e| match e {
        Event::Peers(p)
            if p.len() == 2
                && p[0].id == 0
                && p[0].name == "hosty"
                && p[1].id == alice_id
                && p[1].name == "alice"
                && p[1].can_media =>
        {
            Some(())
        }
        _ => None,
    });
    wait_for(&bob, 10, |e| match e {
        Event::Ended { reason } if reason == "removed by host" => Some(()),
        _ => None,
    });

    host.send(Command::Quit);
    wait_for(&alice, 15, |e| matches!(e, Event::Ended { .. }).then_some(()));
}

#[test]
fn room_code_lock_unlock_regenerate_and_invalid_retry() {
    let ntfy = spawn_fake_ntfy();
    let (host, code1) = start_signalled_host("hosty", &ntfy.url);

    // Lock and unlock same code
    host.send(Command::SetRoomLocked(true));
    let locked_code = wait_for(&host, 10, |e| match e {
        Event::RoomCode { code, locked: true } => Some(code.clone()),
        _ => None,
    });
    assert_eq!(locked_code, code1);

    host.send(Command::SetRoomLocked(false));
    let unlocked_code = wait_for(&host, 10, |e| match e {
        Event::RoomCode { code, locked: false } => Some(code.clone()),
        _ => None,
    });
    assert_eq!(unlocked_code, code1);

    // Regenerate produces a fresh code
    host.send(Command::RegenerateRoomCode);
    let code2 = wait_for(&host, 10, |e| match e {
        Event::RoomCode { code, locked: false } => Some(code.clone()),
        _ => None,
    });
    assert_ne!(code2, code1);

    // Invalid code emits Error without ending core, allowing retry with valid code2 on same handle
    let guest = spawn();
    let mut bad_opts = JoinOptions::new("carol");
    bad_opts.net.signal = Some(ntfy.url.clone());
    guest.send(Command::Join { invite: "BAD-0O1".into(), options: bad_opts.clone() });
    wait_for(&guest, 5, |e| matches!(e, Event::Error(m) if m.contains("bad room code")).then_some(()));

    guest.send(Command::Join { invite: code2, options: bad_opts });
    wait_for(&host, 30, |e| matches!(e, Event::PeerJoined { name, .. } if name == "carol").then_some(()));
    wait_for(&guest, 20, |e| matches!(e, Event::Connected { .. }).then_some(()));

    host.send(Command::Quit);
    wait_for(&guest, 15, |e| matches!(e, Event::Ended { .. }).then_some(()));
}

#[test]
fn host_live_switch_source_and_broadcast_mute() {
    let host = start_host("dj");
    let (guest, _) = connect(&host, "listener");

    // Broadcast mute & unmute
    host.send(Command::SetBroadcastMuted(true));
    wait_for(&host, 5, |e| matches!(e, Event::BroadcastMuted(true)).then_some(()));
    host.send(Command::SetBroadcastMuted(false));
    wait_for(&host, 5, |e| matches!(e, Event::BroadcastMuted(false)).then_some(()));

    // Live source switch notifies both host and connected guest without dropping session
    host.send(Command::SwitchSource(Source::App("@sine".into())));
    wait_for(&host, 10, |e| matches!(e, Event::SourceChanged { app } if app.starts_with("sine")).then_some(()));
    wait_for(&guest, 10, |e| matches!(e, Event::SourceChanged { app } if app.starts_with("sine")).then_some(()));

    // Audio continues flowing after the live switch
    std::thread::sleep(Duration::from_millis(600));
    guest.send(Command::Status);
    let frames = wait_for(&guest, 5, |e| match e {
        Event::Latency(l) => Some(l.frames),
        _ => None,
    });
    assert!(frames > 5, "expected audio frames after switch, got {frames}");

    // Failed switch emits an error without tearing down the room
    host.send(Command::SwitchSource(Source::Device(999_999)));
    wait_for(&host, 5, |e| matches!(e, Event::Error(_)).then_some(()));

    host.send(Command::Quit);
    wait_for(&guest, 15, |e| matches!(e, Event::Ended { .. }).then_some(()));
}
