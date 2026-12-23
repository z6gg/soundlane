//! Self-update engine backed by GitHub Releases (`z6gg/soundlane`).
//!
//! All networking lives strictly inside `soundlane-core`. Supports both:
//! - Rolling `latest` builds (`VERSION = "0.1.0-<sha>"`, release title `"Latest build (<sha>)"`)
//! - Numbered `v*` semver releases (`VERSION = "0.2.0"`, tag `"v0.2.0"`)
//!
//! Safety guarantees:
//! - Downloads to a temporary file next to the running executable (same filesystem).
//! - Verifies SHA-256 against `SHA256SUMS.txt` whenever published with the release.
//! - Verifies executable magic bytes (`MZ` on Windows, `\x7fELF` on Linux) before swapping.
//! - On Windows, renames the running `.exe` to `.old` before moving the new binary into place
//!   (rolling back on failure) and cleans up `.old` on the next launch.

use crate::api::{UpdateInfo, UpdateStatus};
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Default GitHub repository hosting SoundLane releases.
pub const DEFAULT_UPDATE_REPO: &str = "z6gg/soundlane";
const DEFAULT_GITHUB_API: &str = "https://api.github.com";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const CHECKSUM_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_UPDATE_BYTES: u64 = 128 * 1024 * 1024;

static RELAUNCH_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

fn relaunch_slot() -> &'static Mutex<Option<PathBuf>> {
    RELAUNCH_PATH.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub target_commitish: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Binary asset name published on GitHub Releases for the current OS & architecture.
pub fn current_platform_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("soundlane-windows-x64.exe"),
        ("linux", "x86_64") => Some("soundlane-linux-x64"),
        _ => None,
    }
}

/// Remove any leftover `<exe>.old` backup from a previous Windows self-update.
/// Safe to call unconditionally at process startup; errors are silently ignored.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let backup = backup_path(&exe);
        if backup.exists() {
            let _ = std::fs::remove_file(backup);
        }
    }
}

/// Launch the newly installed executable (preserving CLI args) so the caller can exit.
pub fn relaunch_after_update() -> Result<()> {
    let exe = relaunch_slot()
        .lock()
        .clone()
        .or_else(|| std::env::current_exe().ok())
        .ok_or_else(|| anyhow!("could not determine executable path for relaunch"))?;
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    std::process::Command::new(&exe)
        .args(args)
        .spawn()
        .with_context(|| format!("failed to relaunch {}", exe.display()))?;
    Ok(())
}

fn backup_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

fn staging_path(exe: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(exe.file_name().unwrap_or_default());
    name.push(".update.tmp");
    exe.with_file_name(name)
}

struct TempCleanup<'a> {
    path: &'a Path,
}

impl Drop for TempCleanup<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.path);
    }
}

fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().strip_prefix('v').unwrap_or(s.trim());
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn is_hex_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn current_commit_sha(version: &str) -> Option<&str> {
    let suffix = version.trim().split_once('-')?.1;
    is_hex_sha(suffix).then_some(suffix)
}

fn release_commit_sha(rel: &GithubRelease) -> Option<String> {
    // 1. Prefer 7..=40 hex SHA in parentheses in title, e.g. "Latest build (9537b63)"
    if let Some(name) = &rel.name {
        if let (Some(start), Some(end)) = (name.rfind('('), name.rfind(')')) {
            if start < end {
                let candidate = name[start + 1..end].trim();
                if is_hex_sha(candidate) {
                    return Some(candidate.to_ascii_lowercase());
                }
            }
        }
    }
    // 2. Fallback to target_commitish if it is a commit SHA (not a branch like "main")
    if let Some(tc) = &rel.target_commitish {
        let trimmed = tc.trim();
        if is_hex_sha(trimmed) {
            return Some(trimmed.to_ascii_lowercase());
        }
    }
    None
}

fn same_commit(a: &str, b: &str) -> bool {
    let a = a.to_ascii_lowercase();
    let b = b.to_ascii_lowercase();
    a.starts_with(&b) || b.starts_with(&a)
}

/// Decide whether `rel` is newer than `current_version`, returning its display label if so.
pub fn newer_release_label(current_version: &str, rel: &GithubRelease) -> Option<String> {
    let tag = rel.tag_name.trim();
    if let Some(rel_ver) = parse_semver(tag) {
        let cur_ver = parse_semver(current_version)?;
        let cur_is_rolling = current_commit_sha(current_version).is_some();
        if rel_ver > cur_ver || (rel_ver == cur_ver && cur_is_rolling) {
            return Some(tag.to_string());
        }
        return None;
    }

    if tag.eq_ignore_ascii_case("latest") {
        let rel_sha = release_commit_sha(rel)?;
        let short = &rel_sha[..rel_sha.len().min(7)];
        if let Some(cur_sha) = current_commit_sha(current_version) {
            if same_commit(cur_sha, &rel_sha) {
                return None;
            }
        }
        return Some(format!("latest ({short})"));
    }

    None
}

/// Parse a standard `sha256sum` manifest (`<64-hex>  <filename>`) and return the expected hash.
pub fn parse_sha256sums(manifest: &str, asset_name: &str) -> Option<String> {
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && name == asset_name {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn validate_binary_magic(asset_name: &str, bytes_prefix: &[u8]) -> Result<()> {
    if asset_name.ends_with(".exe") {
        if bytes_prefix.len() < 2 || &bytes_prefix[..2] != b"MZ" {
            bail!("downloaded file is not a valid Windows executable");
        }
    } else if bytes_prefix.len() < 4 || &bytes_prefix[..4] != b"\x7fELF" {
        bail!("downloaded file is not a valid Linux executable");
    }
    Ok(())
}

fn build_http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(format!("soundlane/{}", crate::VERSION))
        .connect_timeout(Duration::from_secs(10))
        .build()?)
}

/// Check GitHub Releases for a newer build matching the current platform.
pub async fn check_for_updates() -> Result<UpdateStatus> {
    let Some(asset_name) = current_platform_asset() else {
        return Ok(UpdateStatus::UpToDate { current_version: crate::VERSION.to_string() });
    };
    // binaries under /usr belong to a package manager (AUR, etc.), so let it do the updating
    if cfg!(target_os = "linux") && std::env::current_exe().is_ok_and(|p| p.starts_with("/usr")) {
        return Ok(UpdateStatus::UpToDate { current_version: crate::VERSION.to_string() });
    }
    let repo = std::env::var("SOUNDLANE_UPDATE_REPO")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_UPDATE_REPO.to_string());
    let api_base = std::env::var("SOUNDLANE_UPDATE_API")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_GITHUB_API.to_string());
    check_for_updates_from(&api_base, &repo, crate::VERSION, asset_name).await
}

pub async fn check_for_updates_from(
    api_base: &str,
    repo: &str,
    current_version: &str,
    asset_name: &str,
) -> Result<UpdateStatus> {
    let client = build_http_client()?;
    let url = format!("{}/repos/{repo}/releases/latest", api_base.trim_end_matches('/'));
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| anyhow!("could not reach update server: {e}"))?;

    if resp.status().as_u16() == 404 {
        return Ok(UpdateStatus::UpToDate { current_version: current_version.to_string() });
    }
    if resp.status().as_u16() == 403 || resp.status().as_u16() == 429 {
        bail!("GitHub update API rate limit reached — try again later");
    }
    if !resp.status().is_success() {
        bail!("update check failed (HTTP {})", resp.status());
    }

    let bytes = resp.bytes().await.context("failed reading release metadata from GitHub")?;
    let rel: GithubRelease =
        serde_json::from_slice(&bytes).context("invalid release metadata from GitHub")?;
    let Some(latest_version) = newer_release_label(current_version, &rel) else {
        return Ok(UpdateStatus::UpToDate { current_version: current_version.to_string() });
    };

    let Some(asset) = rel.assets.iter().find(|a| a.name == asset_name) else {
        return Ok(UpdateStatus::UpToDate { current_version: current_version.to_string() });
    };

    let checksum_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone());

    let notes = rel
        .body
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");

    Ok(UpdateStatus::Available(UpdateInfo {
        current_version: current_version.to_string(),
        latest_version,
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        checksum_url,
        release_url: rel.html_url,
        size_bytes: asset.size,
        notes,
    }))
}

/// Download, verify, and atomically swap the current running executable.
pub async fn install_update(
    info: &UpdateInfo,
    on_status: impl FnMut(UpdateStatus),
) -> Result<PathBuf> {
    let exe_path = std::env::current_exe().context("could not locate current executable")?;
    install_update_to(info, &exe_path, on_status).await?;
    *relaunch_slot().lock() = Some(exe_path.clone());
    Ok(exe_path)
}

pub async fn install_update_to(
    info: &UpdateInfo,
    target_exe: &Path,
    mut on_status: impl FnMut(UpdateStatus),
) -> Result<()> {
    let client = build_http_client()?;

    on_status(UpdateStatus::Downloading {
        downloaded: 0,
        total: info.size_bytes,
        percent: 0,
    });

    let resp = tokio::time::timeout(READ_TIMEOUT, client.get(&info.download_url).send())
        .await
        .map_err(|_| anyhow!("download timed out"))?
        .map_err(|e| anyhow!("download failed: {e}"))?;
    if !resp.status().is_success() {
        bail!("download failed (HTTP {})", resp.status());
    }

    let total = resp.content_length().or(info.size_bytes);
    if total.is_some_and(|t| t > MAX_UPDATE_BYTES) {
        bail!("update download is too large (limit {} MiB)", MAX_UPDATE_BYTES / 1024 / 1024);
    }
    let tmp = staging_path(target_exe);
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .with_context(|| format!("could not create temporary file {}", tmp.display()))?;
    let _cleanup = TempCleanup { path: &tmp };

    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_reported_pct: u8 = 0;
    let mut last_reported_bytes: u64 = 0;
    let mut magic = Vec::with_capacity(4);

    let download_res: Result<()> = match tokio::time::timeout(DOWNLOAD_TIMEOUT, async {
        loop {
            let next = tokio::time::timeout(READ_TIMEOUT, stream.next())
                .await
                .map_err(|_| anyhow!("download timed out"))?;
            let Some(chunk) = next else { break };
            let chunk = chunk.map_err(|e| anyhow!("download interrupted: {e}"))?;
            let next_downloaded = downloaded
                .checked_add(chunk.len() as u64)
                .filter(|&n| n <= MAX_UPDATE_BYTES)
                .ok_or_else(|| anyhow!("update download is too large"))?;
            if magic.len() < 4 {
                let take = (4 - magic.len()).min(chunk.len());
                magic.extend_from_slice(&chunk[..take]);
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await.context("failed writing update file")?;
            downloaded = next_downloaded;

            let pct = total
                .filter(|&t| t > 0)
                .map(|t| ((downloaded.saturating_mul(100)) / t).min(100) as u8)
                .unwrap_or(0);
            if pct >= last_reported_pct.saturating_add(2)
                || downloaded.saturating_sub(last_reported_bytes) >= 131_072
            {
                last_reported_pct = pct;
                last_reported_bytes = downloaded;
                on_status(UpdateStatus::Downloading { downloaded, total, percent: pct });
            }
        }
        file.flush().await?;
        file.sync_all().await?;
        Ok(())
    })
    .await
    {
        Ok(r) => r,
        Err(_) => Err(anyhow!("update download timed out")),
    };

    drop(file);
    download_res?;

    on_status(UpdateStatus::Installing);

    if downloaded < 1024 {
        bail!("downloaded update is unexpectedly small ({downloaded} bytes)");
    }
    validate_binary_magic(&info.asset_name, &magic)?;

    let actual_sha = hex::encode(hasher.finalize());
    if let Some(checksum_url) = &info.checksum_url {
        let resp = tokio::time::timeout(
            CHECKSUM_TIMEOUT,
            client.get(checksum_url).timeout(CHECKSUM_TIMEOUT).send(),
        )
        .await
        .map_err(|_| anyhow!("timed out fetching checksums"))?
        .map_err(|e| anyhow!("failed to fetch checksums: {e}"))?;
        if !resp.status().is_success() {
            bail!("failed to fetch checksums (HTTP {})", resp.status());
        }
        let manifest = tokio::time::timeout(CHECKSUM_TIMEOUT, resp.text())
            .await
            .map_err(|_| anyhow!("timed out reading SHA256SUMS.txt"))?
            .context("failed reading SHA256SUMS.txt")?;
        let Some(expected_sha) = parse_sha256sums(&manifest, &info.asset_name) else {
            bail!("SHA256SUMS.txt does not contain a checksum for {}", info.asset_name);
        };
        if expected_sha != actual_sha {
            bail!("SHA-256 checksum mismatch — update aborted");
        }
    }

    replace_executable(target_exe, &tmp)?;
    on_status(UpdateStatus::ReadyToRestart { version: info.latest_version.clone() });
    Ok(())
}

fn replace_executable(target_exe: &Path, staged_tmp: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(staged_tmp, perms)?;
        std::fs::rename(staged_tmp, target_exe).with_context(|| {
            format!("failed replacing {} (check file permissions)", target_exe.display())
        })?;
    }

    #[cfg(windows)]
    {
        let backup = backup_path(target_exe);
        if backup.exists() {
            let _ = std::fs::remove_file(&backup);
        }
        if target_exe.exists() {
            std::fs::rename(target_exe, &backup).with_context(|| {
                format!(
                    "could not move current binary aside ({} — check folder permissions)",
                    target_exe.display()
                )
            })?;
        }
        if let Err(e) = std::fs::rename(staged_tmp, target_exe) {
            // Roll back so the user is never left without a working binary.
            let _ = std::fs::rename(&backup, target_exe);
            let _ = std::fs::remove_file(staged_tmp);
            return Err(e).with_context(|| {
                format!("could not move new binary into {}", target_exe.display())
            });
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(tag: &str, name: Option<&str>, target: Option<&str>) -> GithubRelease {
        GithubRelease {
            tag_name: tag.into(),
            name: name.map(Into::into),
            target_commitish: target.map(Into::into),
            html_url: "https://github.com/z6gg/soundlane/releases/latest".into(),
            body: Some("Bug fixes and improvements.".into()),
            assets: vec![],
        }
    }

    #[test]
    fn compares_semver_and_rolling_releases_without_loops() {
        let stable_v02 = rel("v0.2.0", Some("v0.2.0"), Some("main"));
        assert_eq!(newer_release_label("0.1.0", &stable_v02).as_deref(), Some("v0.2.0"));
        assert_eq!(newer_release_label("0.1.0-abc1234", &stable_v02).as_deref(), Some("v0.2.0"));
        assert_eq!(newer_release_label("0.2.0-abc1234", &stable_v02).as_deref(), Some("v0.2.0"));
        assert_eq!(newer_release_label("0.2.0", &stable_v02), None);
        assert_eq!(newer_release_label("0.3.0", &stable_v02), None);

        let rolling = rel(
            "latest",
            Some("Latest build (9537b63)"),
            Some("9537b63aabbccddeeff001122334455667788990"),
        );
        assert_eq!(newer_release_label("0.1.0-9537b63", &rolling), None);
        assert_eq!(
            newer_release_label("0.1.0-c3addec", &rolling).as_deref(),
            Some("latest (9537b63)")
        );
        assert_eq!(
            newer_release_label("0.1.0", &rolling).as_deref(),
            Some("latest (9537b63)")
        );
    }

    #[test]
    fn parses_sha256sums_manifest() {
        let manifest = "\
# comment
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  soundlane-windows-x64.exe
fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210 *soundlane-linux-x64
";
        assert_eq!(
            parse_sha256sums(manifest, "soundlane-windows-x64.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            parse_sha256sums(manifest, "soundlane-linux-x64").as_deref(),
            Some("fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210")
        );
        assert_eq!(parse_sha256sums(manifest, "other.exe"), None);
    }

    #[test]
    fn validates_executable_magic_bytes() {
        assert!(validate_binary_magic("soundlane-windows-x64.exe", b"MZ\x90\x00").is_ok());
        assert!(validate_binary_magic("soundlane-windows-x64.exe", b"<html>").is_err());
        assert!(validate_binary_magic("soundlane-linux-x64", b"\x7fELF").is_ok());
        assert!(validate_binary_magic("soundlane-linux-x64", b"<html>").is_err());
    }

    #[tokio::test]
    async fn end_to_end_check_download_verify_and_replace_against_local_http() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::TcpListener;

        let asset_name = "soundlane-windows-x64.exe";
        let mut fake_binary = b"MZ\x90\x00".to_vec();
        fake_binary.extend(vec![0x42u8; 4096]);
        let expected_sha = hex::encode(Sha256::digest(&fake_binary));
        let sums = format!("{expected_sha}  {asset_name}\n");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        let bin_clone = fake_binary.clone();
        let base_clone = base.clone();
        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((stream, _)) = listener.accept().await else { break };
                let bin = bin_clone.clone();
                let sums = sums.clone();
                let base_url = base_clone.clone();
                tokio::spawn(async move {
                    let (r, mut w) = stream.into_split();
                    let mut reader = BufReader::new(r);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).await.unwrap_or(0) == 0 || h.trim().is_empty() {
                            break;
                        }
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                    let (ctype, body): (&str, Vec<u8>) = match path {
                        "/repos/z6gg/soundlane/releases/latest" => (
                            "application/json",
                            serde_json::json!({
                                "tag_name": "latest",
                                "name": "Latest build (9537b63)",
                                "target_commitish": "9537b63000000000000000000000000000000000",
                                "html_url": "https://github.com/z6gg/soundlane/releases/tag/latest",
                                "body": "Fresh build",
                                "assets": [
                                    {
                                        "name": asset_name,
                                        "browser_download_url": format!("{base_url}/download/{asset_name}"),
                                        "size": bin.len()
                                    },
                                    {
                                        "name": "SHA256SUMS.txt",
                                        "browser_download_url": format!("{base_url}/download/SHA256SUMS.txt"),
                                        "size": sums.len()
                                    }
                                ]
                            })
                            .to_string()
                            .into_bytes(),
                        ),
                        "/download/soundlane-windows-x64.exe" => ("application/octet-stream", bin),
                        "/download/SHA256SUMS.txt" => ("text/plain", sums.into_bytes()),
                        _ => ("text/plain", b"not found".to_vec()),
                    };
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = w.write_all(header.as_bytes()).await;
                    let _ = w.write_all(&body).await;
                    let _ = w.flush().await;
                });
            }
        });

        // 1. Check finds update
        let status = check_for_updates_from(&base, "z6gg/soundlane", "0.1.0-c3addec", asset_name)
            .await
            .unwrap();
        let info = match status {
            UpdateStatus::Available(i) => i,
            other => panic!("expected Available, got {other:?}"),
        };
        assert_eq!(info.latest_version, "latest (9537b63)");
        assert!(info.checksum_url.is_some());

        // 2. Download, verify SHA-256, and replace target binary
        let temp_dir = std::env::temp_dir().join(format!("soundlane-upd-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let target_exe = temp_dir.join(asset_name);
        std::fs::write(&target_exe, b"MZold-binary").unwrap();

        let mut seen = Vec::new();
        install_update_to(&info, &target_exe, |st| seen.push(st)).await.unwrap();

        assert_eq!(std::fs::read(&target_exe).unwrap(), fake_binary);
        assert!(seen.iter().any(|s| matches!(s, UpdateStatus::Downloading { .. })));
        assert!(seen.iter().any(|s| matches!(s, UpdateStatus::Installing)));
        assert!(seen
            .iter()
            .any(|s| matches!(s, UpdateStatus::ReadyToRestart { version } if version == "latest (9537b63)")));

        let _ = std::fs::remove_dir_all(&temp_dir);
        server.abort();
    }
}
