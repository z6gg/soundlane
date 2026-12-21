#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDescriptor {
    pub kind: &'static str,
    pub display_name: String,
    pub raw: String,
}

pub fn supports_track_metadata(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let file = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    !matches!(
        stem,
        "discord"
            | "discordptb"
            | "discordcanary"
            | "vesktop"
            | "teams"
            | "ms-teams"
            | "zoom"
            | "slack"
            | "skype"
            | "obs"
            | "obs64"
            | "obs32"
            | "streamlabs"
    ) && !stem.contains("discord")
}

pub fn describe_app(raw: &str) -> AppDescriptor {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let file = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    let stem = file.strip_suffix(".exe").unwrap_or(file);

    let known: Option<(&'static str, &'static str)> = if stem.contains("spotify") {
        Some(("spotify", "Spotify"))
    } else if stem.contains("applemusic")
        || stem.contains("apple music")
        || stem.contains("itunes")
        || stem == "music.ui"
    {
        Some(("applemusic", "Apple Music"))
    } else if stem.contains("ytmusic")
        || stem.contains("youtube music")
        || stem.contains("youtube-music")
        || stem.contains("youtube")
    {
        Some(("ytmusic", "YouTube Music"))
    } else if stem.contains("soundcloud") {
        Some(("soundcloud", "SoundCloud"))
    } else if stem.contains("anghami") {
        Some(("anghami", "Anghami"))
    } else if stem.contains("deezer") {
        Some(("deezer", "Deezer"))
    } else if stem.contains("tidal") {
        Some(("tidal", "TIDAL"))
    } else if stem.contains("vlc") {
        Some(("vlc", "VLC"))
    } else if stem.contains("discord") || stem.contains("vesktop") {
        Some(("discord", "Discord"))
    } else if stem.contains("firefox") || stem.contains("librewolf") || stem == "zen" {
        Some(("firefox", "Firefox"))
    } else if stem.contains("brave") {
        Some(("brave", "Brave"))
    } else if stem.contains("chrome") || stem.contains("chromium") {
        Some(("chrome", "Chrome"))
    } else if stem.contains("msedge") || stem == "edge" {
        Some(("chrome", "Edge"))
    } else {
        None
    };

    if let Some((kind, name)) = known {
        return AppDescriptor {
            kind,
            display_name: name.to_string(),
            raw: trimmed.to_string(),
        };
    }

    let cleaned = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let cleaned = cleaned
        .strip_suffix(".exe")
        .or_else(|| cleaned.strip_suffix(".EXE"))
        .unwrap_or(cleaned);

    let mut chars = cleaned.chars();
    let pretty = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Audio".to_string(),
    };

    AppDescriptor {
        kind: "generic",
        display_name: pretty,
        raw: trimmed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_major_music_apps() {
        let sp = describe_app("spotify.exe");
        assert_eq!(sp.kind, "spotify");
        assert_eq!(sp.display_name, "Spotify");

        let ang = describe_app("Anghami.exe");
        assert_eq!(ang.kind, "anghami");
        assert_eq!(ang.display_name, "Anghami");

        let dz = describe_app("deezer");
        assert_eq!(dz.kind, "deezer");
        assert_eq!(dz.display_name, "Deezer");

        let am = describe_app("AppleMusic.exe");
        assert_eq!(am.kind, "applemusic");
        assert_eq!(am.display_name, "Apple Music");

        let yt = describe_app("youtube-music");
        assert_eq!(yt.kind, "ytmusic");
        assert_eq!(yt.display_name, "YouTube Music");

        let sc = describe_app("soundcloud");
        assert_eq!(sc.kind, "soundcloud");
        assert_eq!(sc.display_name, "SoundCloud");
    }

    #[test]
    fn handles_full_paths_in_exclusions_and_descriptions() {
        assert!(!supports_track_metadata("/usr/bin/zoom"));
        assert!(!supports_track_metadata("/usr/bin/discord"));
        assert!(supports_track_metadata("/usr/bin/spotify"));
        let am = describe_app("/usr/bin/music.ui");
        assert_eq!(am.kind, "applemusic");
        assert_eq!(am.display_name, "Apple Music");
        assert!(supports_track_metadata("/usr/bin/music.ui"));
        let zoom = describe_app("/usr/bin/zoom");
        assert_eq!(zoom.kind, "generic");
        assert_eq!(zoom.display_name, "Zoom");
        let spotify = describe_app("/opt/spotify/spotify.exe");
        assert_eq!(spotify.kind, "spotify");
    }

    #[test]
    fn falls_back_cleanly_for_unknown_apps() {
        let fb = describe_app("foobar2000.exe");
        assert_eq!(fb.kind, "generic");
        assert_eq!(fb.display_name, "Foobar2000");
        assert_eq!(fb.raw, "foobar2000.exe");
    }
}
