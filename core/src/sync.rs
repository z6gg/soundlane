//! Clock sync + the synchronised playout buffer (the heart of the app).
//!
//! packet `idx` is audible at local time  `T0 + idx*20ms - offset + delay (+trim)`.
//! The audio callback computes, from the sound card's own timestamp, which host
//! sample *should* be playing right now and steers a read pointer to it:
//! tiny error -> untouched, small error -> imperceptible speed nudge (<=0.8%),
//! big error (>150 ms, e.g. after a network stall) -> hard re-sync.

use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::Instant;

pub const RATE: u32 = 48000;
pub const CH: usize = 2;
/// 20 ms @ 48 kHz
pub const FRAME: usize = 960;
pub const FRAME_BYTES: usize = FRAME * CH * 2;
pub const FRAME_DUR: f64 = FRAME as f64 / RATE as f64;
pub const PLAYOUT_DELAY: f64 = 0.4;

/// Process-wide monotonic clock in seconds (like Python's `time.monotonic()`).
pub fn now() -> f64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_secs_f64() + 1.0
}

/// NTP-style offset estimation, min-RTT filtered. `offset = host_clock - local_clock`.
#[derive(Default)]
pub struct ClockSync {
    samples: VecDeque<(f64, f64)>,
    pub offset: Option<f64>,
    pub rtt: Option<f64>,
}

impl ClockSync {
    pub fn add(&mut self, t1: f64, t2: f64, t3: f64) {
        if !t1.is_finite() || !t2.is_finite() || !t3.is_finite() {
            return;
        }
        let rtt = t3 - t1;
        let offset = t2 - (t1 * 0.5 + t3 * 0.5);
        if !rtt.is_finite() || !offset.is_finite() || rtt < 0.0 {
            return;
        }
        self.samples.push_back((rtt, offset));
        if self.samples.len() > 12 {
            self.samples.pop_front();
        }
        let (best_rtt, best_off) = self
            .samples
            .iter()
            .copied()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        self.offset = Some(match self.offset {
            None => best_off,
            Some(o) => o + 0.25 * (best_off - o),
        });
        self.rtt = Some(best_rtt);
    }
}

struct Inner {
    packets: HashMap<i64, Vec<f32>>,
    max_idx: i64,
    t0: Option<f64>,
    offset: Option<f64>,
    delay: f64,
    volume: f32,
    pos: Option<f64>,
    resyncs: u64,
    gaps: u64,
    err: f64,
    received: u64,
}

pub struct SyncPlayer {
    inner: Mutex<Inner>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerStats {
    pub resyncs: u64,
    pub gaps: u64,
    /// samples; >0 means we are behind
    pub err_samples: f64,
    pub buffered_ms: f64,
    pub delay: f64,
    /// frames received so far
    pub received: u64,
}

impl Default for SyncPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncPlayer {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                packets: HashMap::new(),
                max_idx: -1,
                t0: None,
                offset: None,
                delay: PLAYOUT_DELAY,
                volume: 1.0,
                pos: None,
                resyncs: 0,
                gaps: 0,
                err: 0.0,
                received: 0,
            }),
        }
    }

    pub fn set_t0(&self, v: f64) {
        self.inner.lock().t0 = Some(v);
    }
    pub fn t0(&self) -> Option<f64> {
        self.inner.lock().t0
    }
    pub fn set_offset(&self, v: Option<f64>) {
        self.inner.lock().offset = v;
    }
    pub fn set_delay(&self, v: f64) {
        self.inner.lock().delay = v;
    }
    pub fn set_volume(&self, v: f32) {
        self.inner.lock().volume = v;
    }

    pub fn stats(&self) -> PlayerStats {
        let g = self.inner.lock();
        let buffered_ms = match g.pos {
            Some(p) if g.max_idx >= 0 => ((g.max_idx + 1) as f64 * FRAME as f64 - p) / RATE as f64 * 1000.0,
            _ => 0.0,
        };
        PlayerStats {
            resyncs: g.resyncs,
            gaps: g.gaps,
            err_samples: g.err,
            buffered_ms,
            delay: g.delay,
            received: g.received,
        }
    }

    /// Add one decoded 20 ms frame (interleaved f32 stereo). Overlapping frames are mixed.
    pub fn add(&self, idx: u32, pcm: &[f32]) {
        let idx = idx as i64;
        let mut fixed = vec![0f32; FRAME * CH];
        let n = pcm.len().min(FRAME * CH);
        fixed[..n].copy_from_slice(&pcm[..n]);
        let mut g = self.inner.lock();
        g.received += 1;
        match g.packets.get_mut(&idx) {
            Some(existing) => {
                for (a, b) in existing.iter_mut().zip(fixed.iter()) {
                    *a += *b;
                }
            }
            None => {
                g.packets.insert(idx, fixed);
            }
        }
        if idx > g.max_idx {
            g.max_idx = idx;
        }
        if g.packets.len() > 700 {
            let lo = g.max_idx - 600;
            g.packets.retain(|k, _| *k >= lo);
        }
    }

    fn gather(packets: &HashMap<i64, Vec<f32>>, i0: i64, i1: i64) -> (Vec<f32>, bool) {
        let n = (i1 - i0).max(0) as usize;
        let mut out = vec![0f32; n * CH];
        let mut missing = false;
        let f = FRAME as i64;
        for k in i0.div_euclid(f)..=((i1 - 1).div_euclid(f)) {
            let Some(p) = packets.get(&k) else {
                missing = true;
                continue;
            };
            let a = i0.max(k * f);
            let b = i1.min((k + 1) * f);
            for s in a..b {
                let o = (s - i0) as usize * CH;
                let q = (s - k * f) as usize * CH;
                out[o..o + CH].copy_from_slice(&p[q..q + CH]);
            }
        }
        (out, missing)
    }

    /// Fill `out` (interleaved stereo) for a buffer that will leave the speaker at
    /// local time `t_play`. Returns false (and writes silence) when not started yet.
    pub fn render(&self, out: &mut [f32], t_play: f64) -> bool {
        let frames = out.len() / CH;
        let mut g = self.inner.lock();
        let (Some(t0), Some(offset)) = (g.t0, g.offset) else {
            out.fill(0.0);
            return false;
        };
        let target = (t_play + offset - g.delay - t0) * RATE as f64;
        if g.pos.is_none() {
            if !g.packets.contains_key(&((target.floor() as i64).div_euclid(FRAME as i64))) {
                out.fill(0.0);
                return false;
            }
            g.pos = Some(target);
        }
        let mut pos = g.pos.unwrap();
        let mut err = target - pos; // >0: we are behind
        if err.abs() > 0.15 * RATE as f64 {
            pos = target;
            err = 0.0;
            g.resyncs += 1;
        }
        g.err = err;
        let e = if err.abs() < 0.001 * RATE as f64 { 0.0 } else { err };
        let missing = if e == 0.0 {
            pos = pos.round();
            let i0 = pos as i64;
            let (buf, m) = Self::gather(&g.packets, i0, i0 + frames as i64);
            out.copy_from_slice(&buf);
            pos += frames as f64;
            m
        } else {
            let rate = 1.0 + (e / RATE as f64 * 0.5).clamp(-0.008, 0.008);
            let p0 = pos;
            let plast = pos + rate * (frames as f64 - 1.0);
            let i0 = p0.floor() as i64;
            let (chunk, m) = Self::gather(&g.packets, i0, plast.floor() as i64 + 2);
            for j in 0..frames {
                let rel = pos + rate * j as f64 - i0 as f64;
                let a = rel as usize;
                let f = (rel - a as f64) as f32;
                for c in 0..CH {
                    let x0 = chunk[a * CH + c];
                    let x1 = chunk[(a + 1) * CH + c];
                    out[j * CH + c] = x0 * (1.0 - f) + x1 * f;
                }
            }
            pos += rate * frames as f64;
            m
        };
        g.pos = Some(pos);
        if missing {
            g.gaps += 1;
        }
        let lo = (pos as i64).div_euclid(FRAME as i64) - 10;
        g.packets.retain(|k, _| *k >= lo);
        let vol = g.volume;
        drop(g);
        for s in out.iter_mut() {
            *s = (*s * vol).clamp(-1.0, 1.0);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_sync_min_rtt() {
        let mut c = ClockSync::default();
        // host clock is local + 5.0, symmetric 10 ms path
        c.add(1.0, 6.005, 1.010);
        assert!((c.offset.unwrap() - 5.0).abs() < 1e-9);
        assert!((c.rtt.unwrap() - 0.010).abs() < 1e-9);
        // a worse sample must not pull the estimate far away
        c.add(2.0, 7.2, 2.4);
        assert!(c.rtt.unwrap() <= 0.0101);
    }

    #[test]
    fn clock_sync_ignores_non_finite_timestamps() {
        let mut c = ClockSync::default();
        c.add(1.0, 6.0, 1.0);
        let before = (c.offset.unwrap(), c.rtt.unwrap());
        for (t1, t2, t3) in [
            (f64::NAN, 6.0, 1.0),
            (1.0, f64::NAN, 1.0),
            (1.0, 6.0, f64::NAN),
            (f64::NEG_INFINITY, 6.0, 1.0),
            (1.0, f64::INFINITY, 1.0),
            (1.0, 6.0, f64::INFINITY),
            (f64::MAX, 1.0, f64::MIN),
        ] {
            c.add(t1, t2, t3);
        }
        assert_eq!((c.offset.unwrap(), c.rtt.unwrap()), before);
        c.add(2.0, 7.0, 2.0);
        assert!(c.offset.unwrap().is_finite());
        assert!(c.rtt.unwrap().is_finite());
    }

    #[test]
    fn plays_scheduled_packet() {
        let p = SyncPlayer::new();
        p.set_t0(100.0);
        p.set_offset(Some(0.0));
        p.set_delay(0.4);
        // packet 50 carries a constant 0.5
        for idx in 40..60u32 {
            p.add(idx, &vec![0.5; FRAME * CH]);
        }
        // sample 50*960 audible at t = 100 + 1.0 + 0.4
        let mut out = vec![0f32; 480 * CH];
        assert!(p.render(&mut out, 101.4));
        assert!(out.iter().all(|s| (*s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn silent_before_start_and_volume() {
        let p = SyncPlayer::new();
        let mut out = vec![1f32; 64];
        assert!(!p.render(&mut out, 1.0));
        assert!(out.iter().all(|s| *s == 0.0));
        p.set_t0(0.0);
        p.set_offset(Some(0.0));
        p.set_volume(0.5);
        p.add(0, &vec![1.0; FRAME * CH]);
        p.add(1, &vec![1.0; FRAME * CH]);
        let mut out = vec![0f32; 100 * CH];
        assert!(p.render(&mut out, 0.4));
        assert!(out.iter().all(|s| (*s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn big_error_resyncs() {
        let p = SyncPlayer::new();
        p.set_t0(0.0);
        p.set_offset(Some(0.0));
        for idx in 0..400u32 {
            p.add(idx, &vec![0.1; FRAME * CH]);
        }
        let mut out = vec![0f32; 480 * CH];
        assert!(p.render(&mut out, 0.5));
        assert!(p.render(&mut out, 3.0));
        assert_eq!(p.stats().resyncs, 1);
    }
}
