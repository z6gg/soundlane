use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuiConfig {
    pub display_name: Option<String>,
    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default)]
    pub trim_ms: i32,
}

fn default_volume() -> u8 {
    100
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            display_name: None,
            volume: default_volume(),
            trim_ms: 0,
        }
    }
}

impl GuiConfig {
    pub fn sanitized(mut self) -> Self {
        self.volume = self.volume.min(100);
        self.trim_ms = self.trim_ms.clamp(-2000, 2000);
        self.display_name = self
            .display_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self
    }

    pub fn load() -> Self {
        default_config_path()
            .map(|path| Self::load_from(&path))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(path) = default_config_path() {
            let _ = self.save_to(&path);
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&raw)
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let clean = self.clone().sanitized();
        let json = serde_json::to_string_pretty(&clean)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, json)
    }
}

pub fn default_config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("soundlane").join("gui.json"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg).join("soundlane").join("gui.json"));
        }
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| {
                PathBuf::from(home)
                    .join(".config")
                    .join("soundlane")
                    .join("gui.json")
            })
    }
}

pub fn default_system_name() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "listener".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir()
            .join(format!("soundlane-gui-test-{tag}-{nanos}"))
            .join("gui.json")
    }

    #[test]
    fn roundtrip_save_and_load() {
        let path = temp_config_path("roundtrip");
        let cfg = GuiConfig {
            display_name: Some("  alice  ".into()),
            volume: 85,
            trim_ms: -40,
        };
        cfg.save_to(&path).expect("save config");
        let loaded = GuiConfig::load_from(&path);
        assert_eq!(loaded.display_name.as_deref(), Some("alice"));
        assert_eq!(loaded.volume, 85);
        assert_eq!(loaded.trim_ms, -40);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let missing = temp_config_path("missing");
        assert_eq!(GuiConfig::load_from(&missing), GuiConfig::default());

        let corrupt = temp_config_path("corrupt");
        fs::create_dir_all(corrupt.parent().unwrap()).unwrap();
        fs::write(&corrupt, "{not valid json").unwrap();
        assert_eq!(GuiConfig::load_from(&corrupt), GuiConfig::default());
        let _ = fs::remove_dir_all(corrupt.parent().unwrap());
    }

    #[test]
    fn clamps_volume_and_trim_bounds() {
        let clamped = GuiConfig {
            display_name: Some("   ".into()),
            volume: 200,
            trim_ms: 9999,
        }
        .sanitized();
        assert_eq!(clamped.display_name, None);
        assert_eq!(clamped.volume, 100);
        assert_eq!(clamped.trim_ms, 2000);
    }
}
