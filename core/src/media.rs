//! Media playback controls for the host's media player.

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
        use std::process::Command;
        if !crate::capture::have_tool("playerctl") {
            return (false, "playerctl is not installed on the host".into());
        }
        let (arg, verb) = match action {
            MediaAction::PlayPause => ("play-pause", "toggled play/pause"),
            MediaAction::Next => ("next", "skipped to next track"),
            MediaAction::Prev => ("previous", "skipped to previous track"),
        };
        if let Some(h) = hint {
            if Command::new("playerctl")
                .args(["-p", h, arg])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
            {
                return (true, format!("{verb} on {h}"));
            }
        }
        if Command::new("playerctl")
            .arg(arg)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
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

/// Returns `(ok, message)`. `hint` = player name to try first (Linux / playerctl).
pub fn media_playpause(hint: Option<&str>) -> (bool, String) {
    media_control(MediaAction::PlayPause, hint)
}
