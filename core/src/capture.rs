//! Audio capture backends. Every backend delivers exactly one 20 ms frame of
//! interleaved stereo i16 per `read()`.
//!
//! * Windows : per-process WASAPI loopback (only that app + its children)
//! * Linux   : PulseAudio / PipeWire per-app capture through a private null sink
//! * anywhere: an input device (virtual cable, BlackHole, Stereo Mix...)

use crate::audio::{start_input, StreamHandle};
use crate::sync::{CH, FRAME, FRAME_DUR, RATE};
use crate::Source;
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const FRAME_SAMPLES: usize = FRAME * CH;

pub trait Capture: Send + Sync {
    fn label(&self) -> String;
    /// The captured app already plays on the user's speakers by itself.
    fn audible_locally(&self) -> bool {
        false
    }
    fn start(&self) -> Result<()>;
    /// Blocks for the next frame (`FRAME_SAMPLES` samples). `None` = the source ended / was stopped.
    fn read(&self) -> Option<Vec<i16>>;
    fn stop(&self);
}

// ---- input device -----------------------------------------------------------------

pub struct DeviceCapture {
    device: u32,
    label: String,
    rx: Mutex<Option<Receiver<Vec<i16>>>>,
    stream: Mutex<Option<StreamHandle>>,
    stopped: AtomicBool,
}

impl DeviceCapture {
    pub fn new(device: u32) -> Self {
        let label = crate::audio::list_input_devices()
            .into_iter()
            .find(|(i, _)| *i == device)
            .map(|(_, n)| n)
            .unwrap_or_else(|| "device".into());
        Self {
            device,
            label,
            rx: Mutex::new(None),
            stream: Mutex::new(None),
            stopped: AtomicBool::new(false),
        }
    }
}

impl Capture for DeviceCapture {
    fn label(&self) -> String {
        self.label.clone()
    }
    fn start(&self) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(200);
        *self.stream.lock() = Some(start_input(self.device, tx)?);
        *self.rx.lock() = Some(rx);
        Ok(())
    }
    fn read(&self) -> Option<Vec<i16>> {
        let guard = self.rx.lock();
        let rx = guard.as_ref()?;
        while !self.stopped.load(Ordering::Relaxed) {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(f) => return Some(f),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(mut s) = self.stream.lock().take() {
            s.stop();
        }
    }
}

// ---- synthetic source (tests, demos) -----------------------------------------------

/// A real-time sine generator. Used by tests and the demo/mock core.
pub struct SineCapture {
    freq: f32,
    phase: Mutex<f32>,
    next: Mutex<Option<Instant>>,
    stopped: AtomicBool,
}

impl SineCapture {
    pub fn new(freq: f32) -> Self {
        Self { freq, phase: Mutex::new(0.0), next: Mutex::new(None), stopped: AtomicBool::new(false) }
    }
}

impl Capture for SineCapture {
    fn label(&self) -> String {
        format!("sine {} Hz", self.freq)
    }
    fn start(&self) -> Result<()> {
        *self.next.lock() = Some(Instant::now());
        Ok(())
    }
    fn read(&self) -> Option<Vec<i16>> {
        if self.stopped.load(Ordering::Relaxed) {
            return None;
        }
        let wait = {
            let mut n = self.next.lock();
            let t = n.unwrap_or_else(Instant::now);
            *n = Some(t + Duration::from_secs_f64(FRAME_DUR));
            t
        };
        let d = wait.saturating_duration_since(Instant::now());
        std::thread::sleep(d);
        let mut ph = self.phase.lock();
        let mut out = Vec::with_capacity(FRAME_SAMPLES);
        for _ in 0..FRAME {
            let v = (*ph * std::f32::consts::TAU).sin() * 0.3;
            *ph = (*ph + self.freq / RATE as f32).fract();
            let s = (v * 32767.0) as i16;
            out.push(s);
            out.push(s);
        }
        Some(out)
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

// ---- Windows: per-process loopback ----------------------------------------------------

/// Resolve `spotify.exe` / `spotify` / `1234` to `(pid, exe name, number of root instances)`.
/// With several matches (browsers etc.) the ROOT of the process tree is used because
/// per-process loopback includes that process's children (where the audio usually lives).
pub fn find_process(spec: &str) -> Option<(u32, String, usize)> {
    use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};
    let spec = spec.trim().trim_matches('"');
    let sys = System::new_with_specifics(RefreshKind::nothing().with_processes(ProcessRefreshKind::everything())).ok()?;
    if !spec.is_empty() && spec.chars().all(|c| c.is_ascii_digit()) {
        let pid: u32 = spec.parse().ok()?;
        return sys
            .process(Pid::from_u32(pid))
            .map(|p| (pid, p.name().to_string_lossy().into_owned(), 1));
    }
    let mut want = spec.to_lowercase();
    if cfg!(windows) && !want.ends_with(".exe") {
        want.push_str(".exe");
    }
    let procs: Vec<(u32, Option<u32>, String)> = sys
        .processes()
        .values()
        .filter(|p| p.name().to_string_lossy().to_lowercase() == want)
        .map(|p| (p.pid().as_u32(), p.parent().map(|x| x.as_u32()), p.name().to_string_lossy().into_owned()))
        .collect();
    if procs.is_empty() {
        return None;
    }
    let pids: Vec<u32> = procs.iter().map(|p| p.0).collect();
    let mut roots: Vec<&(u32, Option<u32>, String)> =
        procs.iter().filter(|p| p.1.is_none_or(|pp| !pids.contains(&pp))).collect();
    if roots.is_empty() {
        roots = procs.iter().collect();
    }
    let root = roots.iter().min_by_key(|p| p.0)?;
    Some((root.0, root.2.clone(), roots.len()))
}

fn pid_exists(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else { return true };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(Pid::from_u32(pid)).is_some()
}

struct ProcReader {
    rx: Receiver<Vec<i16>>,
    buf: Vec<i16>,
    last: Instant,
    alive_check: Instant,
}

pub struct ProcessCapture {
    pid: u32,
    name: String,
    reader: Mutex<Option<ProcReader>>,
    stop: Arc<AtomicBool>,
}

impl ProcessCapture {
    pub fn new(pid: u32, name: String) -> Self {
        Self { pid, name, reader: Mutex::new(None), stop: Arc::new(AtomicBool::new(false)) }
    }
}

#[cfg(windows)]
fn wasapi_loop(pid: u32, tx: mpsc::SyncSender<Vec<i16>>, stop: Arc<AtomicBool>, ready: mpsc::Sender<Result<(), String>>) {
    use std::collections::VecDeque;
    use wasapi::{initialize_mta, AudioClient, Direction, SampleType, StreamMode, WaveFormat};
    let setup = || -> Result<_, Box<dyn std::error::Error>> {
        let _ = initialize_mta();
        let fmt = WaveFormat::new(32, 32, &SampleType::Float, RATE as usize, CH, None);
        let mut client = AudioClient::new_application_loopback_client(pid, true)?;
        let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
        client.initialize_client(&fmt, &Direction::Capture, &mode)?;
        let ev = client.set_get_eventhandle()?;
        let cap = client.get_audiocaptureclient()?;
        client.start_stream()?;
        Ok((client, ev, cap))
    };
    let (client, ev, cap) = match setup() {
        Ok(v) => {
            let _ = ready.send(Ok(()));
            v
        }
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };
    let mut q: VecDeque<u8> = VecDeque::new();
    while !stop.load(Ordering::Relaxed) {
        let frames = cap.get_next_packet_size().ok().flatten().unwrap_or(0);
        if frames > 0 && cap.read_from_device_to_deque(&mut q).is_err() {
            break;
        }
        let n = q.len() / 4 * 4;
        if n > 0 {
            let bytes: Vec<u8> = q.drain(..n).collect();
            let samples: Vec<i16> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| (f32::from_le_bytes(*b).clamp(-1.0, 1.0) * 32767.0) as i16)
                .collect();
            if tx.try_send(samples).is_err() && stop.load(Ordering::Relaxed) {
                break;
            }
        }
        // a silent app delivers no events: just time out and poll again
        let _ = ev.wait_for_event(50);
    }
    let _ = client.stop_stream();
}

#[cfg(not(windows))]
fn wasapi_loop(_: u32, _: mpsc::SyncSender<Vec<i16>>, _: Arc<AtomicBool>, ready: mpsc::Sender<Result<(), String>>) {
    let _ = ready.send(Err("per-process capture is only available on Windows".into()));
}

impl Capture for ProcessCapture {
    fn label(&self) -> String {
        self.name.clone()
    }
    fn audible_locally(&self) -> bool {
        true
    }
    fn start(&self) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(500);
        let (rtx, rrx) = mpsc::channel();
        let (pid, stop) = (self.pid, self.stop.clone());
        std::thread::Builder::new().name("capture-wasapi".into()).spawn(move || wasapi_loop(pid, tx, stop, rtx))?;
        match rrx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => bail!("could not capture {} (PID {}): {e}", self.name, self.pid),
            Err(_) => bail!("capture thread died"),
        }
        *self.reader.lock() = Some(ProcReader {
            rx,
            buf: Vec::new(),
            last: Instant::now(),
            alive_check: Instant::now(),
        });
        Ok(())
    }
    fn read(&self) -> Option<Vec<i16>> {
        let mut g = self.reader.lock();
        let r = g.as_mut()?;
        while !self.stop.load(Ordering::Relaxed) {
            if r.buf.len() >= FRAME_SAMPLES {
                let out: Vec<i16> = r.buf.drain(..FRAME_SAMPLES).collect();
                r.last = Instant::now();
                return Some(out);
            }
            match r.rx.recv_timeout(Duration::from_millis(20)) {
                Ok(c) => {
                    r.buf.extend(c);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            if now.duration_since(r.alive_check) > Duration::from_secs(1) {
                r.alive_check = now;
                if !pid_exists(self.pid) {
                    return None; // target app closed
                }
            }
            if now.duration_since(r.last).as_secs_f64() >= FRAME_DUR {
                // app is silent: keep the clock ticking
                r.buf.resize(FRAME_SAMPLES, 0);
            }
        }
        None
    }
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

// ---- Linux: PulseAudio / PipeWire-pulse ---------------------------------------------------

fn pactl(args: &[&str]) -> Result<String> {
    let r = std::process::Command::new("pactl").args(args).env("LC_ALL", "C").output()?;
    if !r.status.success() {
        bail!("pactl {}: {}", args.join(" "), String::from_utf8_lossy(&r.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&r.stdout).into_owned())
}

pub fn have_tool(name: &str) -> bool {
    let probe = if cfg!(windows) { "where" } else { "which" };
    std::process::Command::new(probe)
        .arg(name)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[derive(Debug, Clone)]
pub struct SinkInput {
    pub index: u32,
    pub sink: Option<String>,
    pub props: HashMap<String, String>,
}

impl SinkInput {
    fn prop(&self, k: &str) -> &str {
        self.props.get(k).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn app_key(&self) -> String {
        for k in ["application.name", "application.process.binary", "media.name"] {
            if !self.prop(k).is_empty() {
                return self.prop(k).to_string();
            }
        }
        "unknown".into()
    }
}

pub fn list_sink_inputs() -> Result<Vec<SinkInput>> {
    let out = pactl(&["list", "sink-inputs"])?;
    let mut res = Vec::new();
    for block in out.split("Sink Input #").skip(1) {
        let idx: u32 = block.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
        let mut sink = None;
        let mut props = HashMap::new();
        for line in block.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("Sink:") {
                sink = rest.split_whitespace().next().map(|s| s.to_string());
            } else if let Some((k, v)) = t.split_once(" = \"") {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
                    if let Some(v) = v.strip_suffix('"') {
                        props.insert(k.to_string(), v.to_string());
                    }
                }
            }
        }
        res.push(SinkInput { index: idx, sink, props });
    }
    Ok(res)
}

/// Apps with active or open audio sessions (Windows via WASAPI, Linux via PulseAudio/PipeWire).
pub fn list_apps() -> Vec<String> {
    #[cfg(windows)]
    {
        list_windows_audio_apps()
    }
    #[cfg(not(windows))]
    {
        if !(cfg!(unix) && have_tool("pactl")) {
            return Vec::new();
        }
        list_apps_from(&list_sink_inputs().unwrap_or_default(), &std::process::id().to_string())
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn list_apps_from(inputs: &[SinkInput], own_pid: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    for s in inputs {
        if s.prop("application.process.id") == own_pid {
            continue;
        }
        let key = if s.prop("application.process.binary").is_empty() {
            s.app_key()
        } else {
            s.prop("application.process.binary").to_string()
        };
        seen.insert(key);
    }
    seen.into_iter().collect()
}

#[cfg(windows)]
fn list_windows_audio_apps() -> Vec<String> {
    use std::collections::BTreeMap;
    use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};
    use windows::core::Interface;
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Media::Audio::{
        eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
        IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let _ = wasapi::initialize_mta();

    let Ok(sys) = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
    ) else {
        return Vec::new();
    };
    let my_pid = std::process::id();

    // Map lowercase exe name -> (priority, display_exe_name)
    // priority: 2 = currently playing WASAPI session, 1 = open/paused WASAPI session, 0 = running known audio/browser app
    let mut found: BTreeMap<String, (u8, String)> = BTreeMap::new();

    unsafe {
        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            if let Ok(devices) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                let dev_count = devices.GetCount().unwrap_or(0);
                for d in 0..dev_count {
                    let Ok(device) = devices.Item(d) else {
                        continue;
                    };
                    let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                        continue;
                    };
                    let Ok(sessions) = mgr.GetSessionEnumerator() else {
                        continue;
                    };
                    let sess_count = sessions.GetCount().unwrap_or(0);
                    for i in 0..sess_count {
                        let Ok(ctrl) = sessions.GetSession(i) else {
                            continue;
                        };
                        let state = match ctrl.GetState() {
                            Ok(s) => s,
                            Err(_) => continue,
                        };
                        if state == AudioSessionStateExpired {
                            continue;
                        }
                        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                            continue;
                        };
                        if ctrl2.IsSystemSoundsSession() == S_OK {
                            continue;
                        }
                        let Ok(pid) = ctrl2.GetProcessId() else {
                            continue;
                        };
                        if pid == 0 || pid == my_pid {
                            continue;
                        }
                        let Some(proc) = sys.process(Pid::from_u32(pid)) else {
                            continue;
                        };
                        let name = proc.name().to_string_lossy().into_owned();
                        if name.is_empty() {
                            continue;
                        }
                        let key = name.to_ascii_lowercase();
                        let prio = if state == AudioSessionStateActive { 2 } else { 1 };
                        found
                            .entry(key)
                            .and_modify(|e| {
                                if prio > e.0 {
                                    e.0 = prio;
                                }
                            })
                            .or_insert((prio, name));
                    }
                }
            }
        }
    }

    // Also include currently running well-known music/media/browser apps even if they
    // have not started playing audio yet (so users can pick Spotify, Chrome, etc. before hitting Play).
    for (pid, proc) in sys.processes() {
        if pid.as_u32() == 0 || pid.as_u32() == my_pid {
            continue;
        }
        let name = proc.name().to_string_lossy().into_owned();
        let key = name.to_ascii_lowercase();
        let stem = key.strip_suffix(".exe").unwrap_or(&key);
        if is_known_media_app(stem) {
            found.entry(key).or_insert((0, name));
        }
    }

    // Active playing sessions first, then open/paused audio sessions, then running media apps; alphabetical within each group.
    let mut list: Vec<(u8, String)> = found.into_values().collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    list.into_iter().map(|(_, name)| name).collect()
}

#[cfg(windows)]
fn is_known_media_app(stem: &str) -> bool {
    matches!(
        stem,
        "spotify"
            | "applemusic"
            | "itunes"
            | "music.ui"
            | "anghami"
            | "deezer"
            | "tidal"
            | "soundcloud"
            | "youtube music"
            | "youtube-music"
            | "ytmusic"
            | "vlc"
            | "foobar2000"
            | "musicbee"
            | "aimp"
            | "winamp"
            | "discord"
            | "vesktop"
            | "chrome"
            | "firefox"
            | "msedge"
            | "brave"
            | "opera"
            | "vivaldi"
            | "zen"
            | "librewolf"
    )
}

pub struct PulseAppCapture {
    app: String,
    q: String,
    direct: bool,
    null: String,
    target: Mutex<String>,
    moved: Arc<Mutex<HashMap<u32, String>>>,
    mods: Mutex<Vec<String>>,
    child: Mutex<Option<std::process::Child>>,
    stdout: Mutex<Option<std::process::ChildStdout>>,
    stop: Arc<AtomicBool>,
    stopped: AtomicBool,
}

impl PulseAppCapture {
    pub fn new(app: &str, direct: bool) -> Self {
        Self {
            app: app.to_string(),
            q: app.to_lowercase(),
            direct,
            null: format!("soundlane_{}", std::process::id()),
            target: Mutex::new(String::new()),
            moved: Arc::new(Mutex::new(HashMap::new())),
            mods: Mutex::new(Vec::new()),
            child: Mutex::new(None),
            stdout: Mutex::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            stopped: AtomicBool::new(false),
        }
    }

    pub fn matches(&self, s: &SinkInput) -> bool {
        let n = s.prop("application.name").to_lowercase();
        let b = s.prop("application.process.binary").to_lowercase();
        n == self.q || b == self.q
    }

    pub fn is_playing(&self) -> bool {
        list_sink_inputs().map(|v| v.iter().any(|s| self.matches(s))).unwrap_or(false)
    }

    fn grab(&self) {
        grab_into(&self.q, &self.target.lock().clone(), &self.moved);
    }
}

fn grab_into(q: &str, target: &str, moved: &Mutex<HashMap<u32, String>>) {
    let me = std::process::id().to_string();
    let Ok(list) = list_sink_inputs() else { return };
    for s in list {
        if moved.lock().contains_key(&s.index) || s.prop("application.process.id") == me {
            continue;
        }
        let n = s.prop("application.name").to_lowercase();
        let b = s.prop("application.process.binary").to_lowercase();
        if n != q && b != q {
            continue;
        }
        if pactl(&["move-sink-input", &s.index.to_string(), target]).is_ok() {
            moved.lock().insert(s.index, s.sink.clone().unwrap_or_else(|| "@DEFAULT_SINK@".into()));
        }
    }
}

impl Capture for PulseAppCapture {
    fn label(&self) -> String {
        self.app.clone()
    }
    fn start(&self) -> Result<()> {
        for tool in ["pactl", "parec"] {
            if !have_tool(tool) {
                bail!("`{tool}` not found (install pulseaudio-utils)");
            }
        }
        let sink_arg = format!("sink_name={}", self.null);
        let m = pactl(&[
            "load-module",
            "module-null-sink",
            &sink_arg,
            "sink_properties=device.description=Soundlane",
            "rate=48000",
            "channels=2",
        ])?;
        self.mods.lock().push(m.trim().to_string());
        let mut target = self.null.clone();
        if self.direct {
            let default = pactl(&["get-default-sink"])?.trim().to_string();
            let combo = format!("soundlane_mix_{}", std::process::id());
            let name = format!("sink_name={combo}");
            let slaves = format!("slaves={default},{}", self.null);
            let m = pactl(&["load-module", "module-combine-sink", &name, &slaves])?;
            self.mods.lock().push(m.trim().to_string());
            target = combo;
        }
        *self.target.lock() = target;
        let mut child = std::process::Command::new("parec")
            .arg(format!("--device={}.monitor", self.null))
            .args(["--format=s16le", "--rate=48000", "--channels=2", "--latency-msec=20"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        *self.stdout.lock() = child.stdout.take();
        *self.child.lock() = Some(child);
        self.grab();
        let (q, target, moved, stop) =
            (self.q.clone(), self.target.lock().clone(), self.moved.clone(), self.stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                grab_into(&q, &target, &moved);
            }
        });
        Ok(())
    }
    fn read(&self) -> Option<Vec<i16>> {
        use std::io::Read;
        let mut g = self.stdout.lock();
        let out = g.as_mut()?;
        let mut buf = vec![0u8; FRAME_SAMPLES * 2];
        out.read_exact(&mut buf).ok()?;
        Some(buf.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect())
    }
    fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop.store(true, Ordering::Relaxed);
        if let Some(mut c) = self.child.lock().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        for (idx, sink) in self.moved.lock().iter() {
            for dest in [sink.as_str(), "@DEFAULT_SINK@"] {
                if pactl(&["move-sink-input", &idx.to_string(), dest]).is_ok() {
                    break;
                }
            }
        }
        for m in self.mods.lock().iter().rev() {
            let _ = pactl(&["unload-module", m]);
        }
    }
}

impl Drop for PulseAppCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---- picking ------------------------------------------------------------------------------

/// Turn a [`Source`] into a ready-to-start capture backend (the non-interactive
/// part of the Python `pick_source`). `direct` is the Linux "mirror to speakers" flag.
pub fn resolve_source(source: &Source, direct: bool) -> Result<(Arc<dyn Capture>, Option<String>)> {
    #[cfg(test)]
    if matches!(source, Source::App(a) if a == "@sine") {
        return Ok((Arc::new(SineCapture::new(440.0)), None));
    }
    match source {
        Source::Device(i) => Ok((Arc::new(DeviceCapture::new(*i)), None)),
        Source::App(spec) => {
            if cfg!(windows) {
                let (pid, name, n) = find_process(spec).ok_or_else(|| {
                    anyhow!("no running process with that name - is it open? (Task Manager > Details tab shows exact names)")
                })?;
                let mut note = format!("capturing {name} (PID {pid}) only");
                if n > 1 {
                    note = format!(
                        "{n} separate {name} instances; using PID {pid} (type a PID to pick another)\n{note}"
                    );
                }
                Ok((Arc::new(ProcessCapture::new(pid, name)), Some(note)))
            } else if cfg!(target_os = "linux") && have_tool("pactl") && have_tool("parec") {
                let name = spec.strip_suffix(".exe").unwrap_or(spec);
                let cap = PulseAppCapture::new(name, direct);
                let note = (!cap.is_playing())
                    .then(|| "no audio stream from that app yet - I'll attach as soon as it starts playing".to_string());
                Ok((Arc::new(cap), note))
            } else {
                bail!("No native per-process capture on this OS: route the app to a virtual device (e.g. BlackHole) and use a device index")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_gives_full_frames_in_real_time() {
        let c = SineCapture::new(440.0);
        c.start().unwrap();
        let t = Instant::now();
        for _ in 0..5 {
            let f = c.read().unwrap();
            assert_eq!(f.len(), FRAME_SAMPLES);
        }
        assert!(t.elapsed() >= Duration::from_millis(60));
        c.stop();
        assert!(c.read().is_none());
    }

    #[test]
    fn find_own_process() {
        let me = std::process::id();
        let (pid, _, n) = find_process(&me.to_string()).unwrap();
        assert_eq!(pid, me);
        assert_eq!(n, 1);
        assert!(find_process("definitely-not-a-process-xyz").is_none());
    }

    #[test]
    fn list_apps_does_not_panic_and_returns_valid_names() {
        let apps = list_apps();
        assert!(apps.iter().all(|a| !a.trim().is_empty()));
        // Case-insensitively deduplicated
        let mut lower: Vec<String> = apps.iter().map(|a| a.to_ascii_lowercase()).collect();
        lower.sort();
        lower.dedup();
        assert_eq!(lower.len(), apps.len());
    }

    #[test]
    fn linux_list_apps_keys_match_pulse_capture() {
        let props = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
        };
        let inputs = vec![
            SinkInput {
                index: 1,
                sink: None,
                props: props(&[
                    ("application.name", "Spotify"),
                    ("application.process.binary", "spotify"),
                    ("application.process.id", "123"),
                    ("media.name", "Track Title"),
                ]),
            },
            SinkInput {
                index: 2,
                sink: None,
                props: props(&[
                    ("application.name", "Firefox"),
                    ("application.process.id", "124"),
                ]),
            },
            SinkInput {
                index: 3,
                sink: None,
                props: props(&[
                    ("application.name", "Self"),
                    ("application.process.id", "999"),
                ]),
            },
        ];
        let apps = list_apps_from(&inputs, "999");
        assert_eq!(apps, vec!["Firefox".to_string(), "spotify".to_string()]);
        let cap = PulseAppCapture::new(&apps[1], false);
        assert!(cap.matches(&inputs[0]));
    }
}
