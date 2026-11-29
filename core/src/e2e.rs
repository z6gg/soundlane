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

fn chat_from(core: &CoreHandle, who: &str, text: &str) {
    wait_for(core, 15, |e| match e {
        Event::ChatMessage { from, text: t, own: false } if from == who && t == text => Some(()),
        _ => None,
    });
}

#[test]
fn host_and_guest_chat_audio_permissions() {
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

    // chat both ways
    guest.send(Command::SendChat("hello host".into()));
    wait_for(&guest, 10, |e| match e {
        Event::ChatMessage { from, text, own: true } if from == "gus" && text == "hello host" => {
            Some(())
        }
        _ => None,
    });
    chat_from(&host, "gus", "hello host");
    host.send(Command::SendChat("hello guest".into()));
    chat_from(&guest, "hosty", "hello guest");

    // permissions
    guest.send(Command::NextTrack);
    wait_for(&guest, 5, |e| matches!(e, Event::Error(m) if m.contains("permission")).then_some(()));
    host.send(Command::Allow { peer: id, permission: Permission::Media });
    wait_for(&guest, 10, |e| match e {
        Event::PermissionChanged { media: true, stream: false } => Some(()),
        _ => None,
    });
    host.send(Command::ListPeers);
    wait_for(&host, 10, |e| match e {
        Event::Peers(p) if p.len() == 1 && p[0].can_media && !p[0].can_stream => Some(()),
        _ => None,
    });

    // host quits -> guest ends
    host.send(Command::Quit);
    wait_for(&guest, 20, |e| matches!(e, Event::Ended { .. }).then_some(()));
}

#[test]
fn guest_streams_to_the_room_when_allowed() {
    let host = start_host("hosty");
    let (a, a_id) = connect(&host, "alice");
    let (b, _) = connect(&host, "bob");
    wait_for(&a, 20, |e| matches!(e, Event::Latency(l) if l.rtt_ms.is_some()).then_some(()));
    a.send(Command::StartStream(Source::App("@sine".into())));
    wait_for(&a, 5, |e| matches!(e, Event::Error(m) if m.contains("permission")).then_some(()));
    host.send(Command::Allow { peer: a_id, permission: Permission::Stream });
    wait_for(&a, 10, |e| matches!(e, Event::PermissionChanged { stream: true, .. }).then_some(()));

    // frames/second bob receives, measured on fresh Latency reports only
    let rate = |secs: u64| -> f64 {
        std::thread::sleep(Duration::from_millis(1200));
        while b.try_recv().is_some() {}
        let t1 = Instant::now();
        let f1 = wait_for(&b, 10, |e| match e {
            Event::Latency(l) => Some(l.frames),
            _ => None,
        });
        std::thread::sleep(Duration::from_secs(secs));
        let mut f2 = f1;
        while let Some(e) = b.try_recv() {
            if let Event::Latency(l) = e {
                f2 = l.frames;
            }
        }
        (f2 - f1) as f64 / t1.elapsed().as_secs_f64()
    };
    let base = rate(3);
    a.send(Command::StartStream(Source::App("@sine".into())));
    wait_for(&a, 10, |e| matches!(e, Event::Info(m) if m.starts_with("streaming")).then_some(()));
    let with = rate(3);
    // bob now gets the broadcast PLUS alice's relayed stream
    assert!(with > base * 1.5, "base={base:.0}/s with-stream={with:.0}/s");
    host.send(Command::Quit);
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

    // the new party works: bob and the old host chat with alice (new host) and each other
    b.send(Command::SendChat("hi from bob".into()));
    chat_from(&a, "bob", "hi from bob");
    chat_from(&host, "bob", "hi from bob");
    a.send(Command::SendChat("alice runs this".into()));
    chat_from(&b, "alice", "alice runs this");
    chat_from(&host, "alice", "alice runs this");

    // and audio now comes from alice
    wait_for(&b, 20, |e| match e {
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
    host.send(Command::SendChat("still here".into()));
    chat_from(&a, "hosty", "still here");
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
