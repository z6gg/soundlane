//! Media playback controls and Now Playing metadata for the host's media player.

use crate::api::TrackInfo;
use crate::protocol::MAX_TRACK_ART_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaAction {
    PlayPause,
    Next,
    Prev,
}

/// Returns `(ok, message)`. `hint` = player name to try first (Linux / playerctl).
pub fn media_control(action: MediaAction, hint: Option<&str>) -> (bool, String) {
    #[cfg(windows)]
    {
        let _ = hint;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            keybd_event, KEYEVENTF_KEYUP, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
            VK_MEDIA_PREV_TRACK,
        };
        let (vk, label) = match action {
            MediaAction::PlayPause => (VK_MEDIA_PLAY_PAUSE, "play/pause"),
            MediaAction::Next => (VK_MEDIA_NEXT_TRACK, "next track"),
            MediaAction::Prev => (VK_MEDIA_PREV_TRACK, "previous track"),
        };
        unsafe {
            keybd_event(vk as u8, 0, 0, 0);
            keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
        }
        (
            true,
            format!("sent the media {label} key (Windows applies it to whichever player is current)"),
        )
    }
    #[cfg(target_os = "linux")]
    {
        if !crate::capture::have_tool("playerctl") {
            return (false, "playerctl is not installed on the host".into());
        }
        let (arg, verb) = match action {
            MediaAction::PlayPause => ("play-pause", "toggled play/pause"),
            MediaAction::Next => ("next", "skipped to next track"),
            MediaAction::Prev => ("previous", "skipped to previous track"),
        };
        if let Some(h) = hint {
            if run_playerctl(&["-p", h, arg]).is_some() {
                return (true, format!("{verb} on {h}"));
            }
        }
        if run_playerctl(&[arg]).is_some() {
            return (true, format!("{verb} on the current player"));
        }
        (false, "no controllable media player found".into())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (action, hint);
        (false, "media control is not supported on this system".into())
    }
}

pub const MAX_ART_DIMENSION: u32 = 512;
const MAX_SOURCE_ART_DIMENSION: u32 = 2048;

fn image_limits(max_dim: u32) -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits
}

pub fn art_within_limits(raw: &[u8]) -> bool {
    image::ImageReader::new(std::io::Cursor::new(raw))
        .with_guessed_format()
        .ok()
        .and_then(|mut reader| {
            reader.limits(image_limits(MAX_ART_DIMENSION));
            reader.into_dimensions().ok()
        })
        .is_some_and(|(w, h)| w > 0 && h > 0)
}

/// Resize & center-crop arbitrary cover art bytes into a small crisp 96x96 JPEG thumbnail
/// suitable for both local UI display and single-packet WebRTC control relay.
pub fn normalize_art(raw: &[u8]) -> Option<Vec<u8>> {
    use image::codecs::jpeg::JpegEncoder;
    use image::imageops::FilterType;

    let mut reader = image::ImageReader::new(std::io::Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    reader.limits(image_limits(MAX_SOURCE_ART_DIMENSION));
    let img = reader.decode().ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    let cropped = img.crop_imm(x, y, side, side);
    let thumb = cropped.resize_exact(96, 96, FilterType::Triangle).to_rgb8();

    let mut out = Vec::with_capacity(8 * 1024);
    let mut enc = JpegEncoder::new_with_quality(&mut out, 82);
    enc.encode_image(&thumb).ok()?;
    if out.is_empty() || out.len() > MAX_TRACK_ART_BYTES {
        return None;
    }
    Some(out)
}

/// Read the currently playing track's title, artist, and (optionally) album cover thumbnail.
/// Pass `fetch_art = false` on steady-state polls when you only want to check if `(title, artist)` changed.
pub fn current_track(hint: Option<&str>, fetch_art: bool) -> Option<TrackInfo> {
    #[cfg(windows)]
    {
        current_track_windows(hint, fetch_art)
    }
    #[cfg(target_os = "linux")]
    {
        current_track_linux(hint, fetch_art)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (hint, fetch_art);
        None
    }
}

#[cfg(windows)]
fn session_matches_hint(aumid_lower: &str, hint_stem: &str) -> bool {
    if hint_stem.is_empty() {
        return false;
    }
    if aumid_lower.contains(hint_stem) {
        return true;
    }
    match hint_stem {
        "applemusic" | "itunes" | "music.ui" => {
            aumid_lower.contains("applemusic")
                || aumid_lower.contains("appleinc.applemusic")
                || aumid_lower.contains("itunes")
        }
        "msedge" | "edge" => aumid_lower.contains("msedge") || aumid_lower.contains("edge"),
        "ytmusic" | "youtube-music" | "youtube music" => aumid_lower.contains("youtube"),
        _ => false,
    }
}

#[cfg(windows)]
fn current_track_windows(hint: Option<&str>, fetch_art: bool) -> Option<TrackInfo> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Storage::Streams::DataReader;

    let _ = wasapi::initialize_mta();

    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .join()
        .ok()?;

    let hint_lower = hint.unwrap_or("").trim().to_ascii_lowercase();
    let hint_file = hint_lower.rsplit(['/', '\\']).next().unwrap_or(&hint_lower);
    let hint_stem = hint_file.strip_suffix(".exe").unwrap_or(hint_file).to_string();

    // Prefer a session matching the hosted app (playing preferred over paused),
    // otherwise fall back to Windows' current active media session.
    let mut best: Option<(u8, GlobalSystemMediaTransportControlsSession)> = None;
    if let Ok(sessions) = manager.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(sess) = sessions.GetAt(i) else { continue };
            let aumid = sess
                .SourceAppUserModelId()
                .map(|s| s.to_string().to_ascii_lowercase())
                .unwrap_or_default();
            let playing = sess
                .GetPlaybackInfo()
                .and_then(|p| p.PlaybackStatus())
                .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                .unwrap_or(false);
            let matches = session_matches_hint(&aumid, &hint_stem);
            let score = match (matches, playing) {
                (true, true) => 4,
                (true, false) => 3,
                (false, true) => 2,
                (false, false) => 1,
            };
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, sess));
            }
        }
    }

    let session = best
        .map(|(_, s)| s)
        .or_else(|| manager.GetCurrentSession().ok())?;

    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props
        .Title()
        .map(|s| s.to_string())
        .unwrap_or_default()
        .trim()
        .chars()
        .take(140)
        .collect::<String>();
    let artist = props
        .Artist()
        .map(|s| s.to_string())
        .unwrap_or_default()
        .trim()
        .chars()
        .take(120)
        .collect::<String>();

    if title.is_empty() && artist.is_empty() {
        return None;
    }

    let art = if fetch_art {
        props.Thumbnail().ok().and_then(|thumb_ref| {
            let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
            let size = stream.Size().ok()? as usize;
            if size == 0 || size > 4 * 1024 * 1024 {
                return None;
            }
            let input = stream.GetInputStreamAt(0).ok()?;
            let reader = DataReader::CreateDataReader(&input).ok()?;
            let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()? as usize;
            if loaded == 0 {
                return None;
            }
            let mut raw = vec![0u8; loaded];
            reader.ReadBytes(&mut raw).ok()?;
            normalize_art(&raw)
        })
    } else {
        None
    };

    Some(TrackInfo { title, artist, art })
}

#[cfg(target_os = "linux")]
fn run_playerctl(args: &[&str]) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut child = Command::new("playerctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out.trim().to_string())
}

#[cfg(target_os = "linux")]
fn current_track_linux(hint: Option<&str>, fetch_art: bool) -> Option<TrackInfo> {
    if !crate::capture::have_tool("playerctl") {
        return None;
    }
    let fmt = "{{title}}\t{{artist}}\t{{mpris:artUrl}}";
    let line = hint
        .and_then(|h| run_playerctl(&["-p", h, "metadata", "--format", fmt]))
        .or_else(|| run_playerctl(&["metadata", "--format", fmt]))?;

    let mut parts = line.splitn(3, '\t');
    let title: String = parts.next().unwrap_or("").trim().chars().take(140).collect();
    let artist: String = parts.next().unwrap_or("").trim().chars().take(120).collect();
    let art_url = parts.next().unwrap_or("").trim();

    if title.is_empty() && artist.is_empty() {
        return None;
    }

    let art = if fetch_art && !art_url.is_empty() {
        if let Some(path) = art_url.strip_prefix("file://") {
            std::fs::read(path).ok().and_then(|raw| normalize_art(&raw))
        } else {
            None
        }
    } else {
        None
    };

    Some(TrackInfo { title, artist, art })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_art_crops_and_encodes_jpeg() {
        // Build a tiny synthetic 160x120 RGB PNG in memory
        let img = image::RgbImage::from_fn(160, 120, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();

        let thumb = normalize_art(&png_bytes).expect("thumbnail should encode");
        assert!(thumb.len() <= MAX_TRACK_ART_BYTES);
        let decoded = image::load_from_memory(&thumb).unwrap();
        assert_eq!(decoded.width(), 96);
        assert_eq!(decoded.height(), 96);
    }

    #[test]
    fn rejects_oversized_art_dimensions() {
        let png = |w: u32, h: u32| {
            let img = image::RgbImage::from_pixel(w, h, image::Rgb([1, 2, 3]));
            let mut out = Vec::new();
            image::DynamicImage::ImageRgb8(img)
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .unwrap();
            out
        };
        let peer_too_large = png(MAX_ART_DIMENSION + 1, 1);
        assert!(!art_within_limits(&peer_too_large));
        // Local album art may be larger than a relayed thumbnail; it is still normalized.
        assert!(normalize_art(&peer_too_large).is_some());
        let source_too_large = png(MAX_SOURCE_ART_DIMENSION + 1, 1);
        assert!(normalize_art(&source_too_large).is_none());
    }

    #[test]
    fn current_track_does_not_panic() {
        let _ = current_track(Some("spotify.exe"), true);
    }
}
