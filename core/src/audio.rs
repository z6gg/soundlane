//! Opus codec wrappers + sound card output / input (cpal).
//!
//! cpal streams are not `Send` on every platform, so each stream lives on its
//! own small thread that owns it until it is stopped.

use crate::sync::{now, SyncPlayer, CH, FRAME, RATE};
use anyhow::{anyhow, bail, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SampleRate, StreamConfig};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

// ---- Opus ---------------------------------------------------------------------

pub struct OpusEnc {
    enc: opus::Encoder,
}

impl OpusEnc {
    pub fn new(bitrate_bps: i32) -> Result<Self> {
        let mut enc = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::Audio)?;
        enc.set_bitrate(opus::Bitrate::Bits(bitrate_bps))?;
        Ok(Self { enc })
    }

    /// `pcm` = `FRAME * 2` interleaved i16 samples (one 20 ms frame).
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>> {
        let mut out = vec![0u8; 4000];
        let n = self.enc.encode(pcm, &mut out)?;
        out.truncate(n);
        Ok(out)
    }
}

pub struct OpusDec {
    dec: opus::Decoder,
}

impl OpusDec {
    pub fn new() -> Result<Self> {
        Ok(Self { dec: opus::Decoder::new(RATE, opus::Channels::Stereo)? })
    }

    /// Returns interleaved f32 stereo.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<f32>> {
        let mut out = vec![0f32; 5760 * CH];
        let n = self.dec.decode_float(data, &mut out, false)?;
        out.truncate(n * CH);
        Ok(out)
    }
}

// ---- Devices --------------------------------------------------------------------

fn dev_name(d: &cpal::Device) -> String {
    d.name().unwrap_or_else(|_| "?".into())
}

pub fn list_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut v = Vec::new();
    if let Ok(devs) = host.output_devices() {
        for (i, d) in devs.enumerate() {
            v.push(format!("output {i}) {}", dev_name(&d)));
        }
    }
    if let Ok(devs) = host.input_devices() {
        for (i, d) in devs.enumerate() {
            v.push(format!("input  {i}) {}", dev_name(&d)));
        }
    }
    v
}

pub fn list_input_devices() -> Vec<(u32, String)> {
    let host = cpal::default_host();
    host.input_devices()
        .map(|it| it.enumerate().map(|(i, d)| (i as u32, dev_name(&d))).collect())
        .unwrap_or_default()
}

/// Pick a 48 kHz stereo config, preferring f32.
fn pick_config(
    ranges: Vec<cpal::SupportedStreamConfigRange>,
) -> Result<(StreamConfig, SampleFormat)> {
    let mut best: Option<(StreamConfig, SampleFormat)> = None;
    for r in ranges {
        if r.channels() as usize != CH || r.min_sample_rate().0 > RATE || r.max_sample_rate().0 < RATE {
            continue;
        }
        let fmt = r.sample_format();
        if fmt != SampleFormat::F32 && fmt != SampleFormat::I16 {
            continue;
        }
        let cfg = r.with_sample_rate(SampleRate(RATE)).config();
        if fmt == SampleFormat::F32 || best.is_none() {
            best = Some((cfg, fmt));
        }
    }
    best.ok_or_else(|| anyhow!("the audio device does not support 48 kHz stereo"))
}

/// A running stream living on its own thread. Dropping it stops the stream.
pub struct StreamHandle {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl StreamHandle {
    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start playing `player` on the given output device (index, `None` = default).
pub fn start_output(player: Arc<SyncPlayer>, device: Option<u32>) -> Result<StreamHandle> {
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let thread = std::thread::Builder::new().name("audio-out".into()).spawn(move || {
        let built = (|| -> Result<cpal::Stream> {
            let host = cpal::default_host();
            let dev = match device {
                Some(i) => host
                    .output_devices()?
                    .nth(i as usize)
                    .ok_or_else(|| anyhow!("no output device with index {i}"))?,
                None => host.default_output_device().ok_or_else(|| anyhow!("no default output device"))?,
            };
            let (cfg, fmt) = pick_config(dev.supported_output_configs()?.collect())?;
            let err_fn = |e| eprintln!("[audio out] {e}");
            let lat_fallback = 0.05f64;
            let stream = match fmt {
                SampleFormat::F32 => {
                    let p = player.clone();
                    dev.build_output_stream(
                        &cfg,
                        move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                            let ts = info.timestamp();
                            let lat = ts
                                .playback
                                .duration_since(&ts.callback)
                                .map(|d| d.as_secs_f64())
                                .filter(|l| (0.0..2.0).contains(l))
                                .unwrap_or(lat_fallback);
                            p.render(data, now() + lat);
                        },
                        err_fn,
                        None,
                    )?
                }
                _ => {
                    let p = player.clone();
                    let mut tmp: Vec<f32> = Vec::new();
                    dev.build_output_stream(
                        &cfg,
                        move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                            let ts = info.timestamp();
                            let lat = ts
                                .playback
                                .duration_since(&ts.callback)
                                .map(|d| d.as_secs_f64())
                                .filter(|l| (0.0..2.0).contains(l))
                                .unwrap_or(lat_fallback);
                            tmp.resize(data.len(), 0.0);
                            p.render(&mut tmp, now() + lat);
                            for (o, s) in data.iter_mut().zip(tmp.iter()) {
                                *o = (*s * 32767.0) as i16;
                            }
                        },
                        err_fn,
                        None,
                    )?
                }
            };
            stream.play()?;
            Ok(stream)
        })();
        match built {
            Ok(stream) => {
                let _ = ready_tx.send(Ok(()));
                let _ = stop_rx.recv(); // keep the stream alive until told to stop
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e.to_string()));
            }
        }
    })?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(StreamHandle { stop: Some(stop_tx), thread: Some(thread) }),
        Ok(Err(e)) => bail!("audio output: {e}"),
        Err(_) => bail!("audio output thread died"),
    }
}

/// Start an input device; every complete 20 ms stereo i16 frame is sent to `tx`.
pub fn start_input(device: u32, tx: mpsc::SyncSender<Vec<i16>>) -> Result<StreamHandle> {
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let thread = std::thread::Builder::new().name("audio-in".into()).spawn(move || {
        let built = (|| -> Result<cpal::Stream> {
            let host = cpal::default_host();
            let dev = host
                .input_devices()?
                .nth(device as usize)
                .ok_or_else(|| anyhow!("no input device with index {device}"))?;
            let (cfg, fmt) = pick_config(dev.supported_input_configs()?.collect())?;
            let err_fn = |e| eprintln!("[audio in] {e}");
            let mut acc: Vec<i16> = Vec::new();
            let mut push = move |samples: &mut dyn Iterator<Item = i16>| {
                acc.extend(samples);
                while acc.len() >= FRAME * CH {
                    let chunk: Vec<i16> = acc.drain(..FRAME * CH).collect();
                    let _ = tx.try_send(chunk);
                }
            };
            let stream = match fmt {
                SampleFormat::F32 => dev.build_input_stream(
                    &cfg,
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        push(&mut data.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16));
                    },
                    err_fn,
                    None,
                )?,
                _ => dev.build_input_stream(
                    &cfg,
                    move |data: &[i16], _: &cpal::InputCallbackInfo| {
                        push(&mut data.iter().copied());
                    },
                    err_fn,
                    None,
                )?,
            };
            stream.play()?;
            Ok(stream)
        })();
        match built {
            Ok(stream) => {
                let _ = ready_tx.send(Ok(()));
                let _ = stop_rx.recv();
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e.to_string()));
            }
        }
    })?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(StreamHandle { stop: Some(stop_tx), thread: Some(thread) }),
        Ok(Err(e)) => bail!("audio input: {e}"),
        Err(_) => bail!("audio input thread died"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_roundtrip() {
        let mut enc = OpusEnc::new(128_000).unwrap();
        let mut dec = OpusDec::new().unwrap();
        let pcm: Vec<i16> = (0..FRAME)
            .flat_map(|i| {
                let v = ((i as f32 * 0.05).sin() * 8000.0) as i16;
                [v, v]
            })
            .collect();
        let mut got = Vec::new();
        for _ in 0..5 {
            let pkt = enc.encode(&pcm).unwrap();
            assert!(!pkt.is_empty());
            got = dec.decode(&pkt).unwrap();
        }
        assert_eq!(got.len(), FRAME * CH);
        assert!(got.iter().any(|s| s.abs() > 0.05));
    }
}
