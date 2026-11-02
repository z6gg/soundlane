//! Play/pause control of the host's media player.

/// Returns `(ok, message)`. `hint` = player name to try first (Linux / playerctl).
pub fn media_playpause(hint: Option<&str>) -> (bool, String) {
    #[cfg(windows)]
    {
        let _ = hint;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MEDIA_PLAY_PAUSE};
        unsafe {
            keybd_event(VK_MEDIA_PLAY_PAUSE as u8, 0, 0, 0);
            keybd_event(VK_MEDIA_PLAY_PAUSE as u8, 0, KEYEVENTF_KEYUP, 0);
        }
        (true, "sent the media play/pause key (Windows applies it to whichever player is current)".into())
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        if !crate::capture::have_tool("playerctl") {
            return (false, "playerctl is not installed on the host".into());
        }
        if let Some(h) = hint {
            if Command::new("playerctl").args(["-p", h, "play-pause"]).output().map(|o| o.status.success()).unwrap_or(false) {
                return (true, format!("toggled play/pause on {h}"));
            }
        }
        if Command::new("playerctl").arg("play-pause").output().map(|o| o.status.success()).unwrap_or(false) {
            return (true, "toggled play/pause on the current player".into());
        }
        (false, "no controllable media player found".into())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = hint;
        (false, "play/pause control is not supported on this system".into())
    }
}
