//! Short room-code signalling over a public message broker (`ntfy.sh` by default).
//!
//! Instead of pasting ~100-char `O-...` / `A-...` codes both ways, a host gets one
//! reusable 6-character code (`XXX-XXX`, e.g. `K7M-4QP`). The topic name and an
//! AEAD encryption key are derived from the code via SHA-256, and every published
//! message sets `X-Cache: no` so the broker never persists or sees raw SDPs/IPs.

use anyhow::{anyhow, bail, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use futures_util::StreamExt;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// 32 unambiguous uppercase ASCII characters (omits `0`, `O`, `1`, `I`).
pub const ROOM_CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const ENVELOPE_PREFIX: &str = "SL1:";
const TOPIC_DOMAIN: &str = "soundlane-v1-topic:";
const KEY_DOMAIN: &str = "soundlane-v1-key:";

/// Messages exchanged inside encrypted `SL1:` envelopes on the room's broker topic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum SignalMsg {
    Knock { g: String },
    Offer { g: String, code: String },
    Answer { g: String, code: String },
    Reject { g: String, reason: String },
}

/// Generate a random 6-character room code formatted as `XXX-XXX` (30 bits of entropy).
pub fn generate_room_code() -> String {
    let mut rng = rand::rng();
    let mut raw = [0u8; 6];
    for b in &mut raw {
        *b = ROOM_CODE_ALPHABET[rng.random_range(0..ROOM_CODE_ALPHABET.len())];
    }
    format!(
        "{}-{}",
        std::str::from_utf8(&raw[..3]).unwrap(),
        std::str::from_utf8(&raw[3..]).unwrap()
    )
}

/// Random 16-hex-char nonce identifying a single guest join attempt.
pub fn random_guest_nonce() -> String {
    let mut rng = rand::rng();
    let bytes: [u8; 8] = rng.random();
    hex::encode(bytes)
}

/// Returns `true` if `input` looks like a manual serverless offer code (`O-...`).
pub fn is_manual_invite(input: &str) -> bool {
    input.trim_start().starts_with("O-")
}

/// Strip dashes/whitespace, uppercase, validate against [`ROOM_CODE_ALPHABET`],
/// and return the 6 raw characters (e.g. `"K7M4QP"`).
fn raw_room_code(input: &str) -> Result<String> {
    let clean: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if clean.len() != 6 {
        bail!("room code must be 6 characters (e.g. K7M-4QP)");
    }
    if let Some(bad) = clean.bytes().find(|b| !ROOM_CODE_ALPHABET.contains(b)) {
        bail!(
            "invalid character '{}' in room code (codes only use A-Z and 2-9, without O, I, 0, 1)",
            bad as char
        );
    }
    Ok(clean)
}

/// Normalize and validate a user-entered room code into canonical `XXX-XXX` form.
pub fn parse_room_code(input: &str) -> Result<String> {
    let raw = raw_room_code(input)?;
    Ok(format!("{}-{}", &raw[..3], &raw[3..]))
}

/// Derive a collision-resistant broker topic name from a room code without exposing the code.
pub fn topic_for_code(code: &str) -> Result<String> {
    let raw = raw_room_code(code)?;
    let mut h = Sha256::new();
    h.update(TOPIC_DOMAIN.as_bytes());
    h.update(raw.as_bytes());
    let digest = h.finalize();
    Ok(format!("soundlane-v1-{}", hex::encode(&digest[..12])))
}

fn key_for_code(code: &str) -> Result<[u8; 32]> {
    let raw = raw_room_code(code)?;
    let mut h = Sha256::new();
    h.update(KEY_DOMAIN.as_bytes());
    h.update(raw.as_bytes());
    Ok(h.finalize().into())
}

/// Encrypt and encode a [`SignalMsg`] into an `SL1:...` wire envelope bound to the room's topic.
pub fn seal(code: &str, msg: &SignalMsg) -> Result<String> {
    let topic = topic_for_code(code)?;
    let key = key_for_code(code)?;
    let plaintext = serde_json::to_vec(msg)?;

    let mut rng = rand::rng();
    let nonce_bytes: [u8; 12] = rng.random();
    let cipher = ChaCha20Poly1305::new((&key).into());
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload { msg: &plaintext, aad: topic.as_bytes() },
        )
        .map_err(|_| anyhow!("failed to encrypt signalling payload"))?;

    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    Ok(format!("{ENVELOPE_PREFIX}{}", URL_SAFE_NO_PAD.encode(combined)))
}

/// Attempt to decrypt and decode an `SL1:...` envelope.
/// Returns `None` for non-soundlane noise, wrong room codes, or tampered payloads.
pub fn open(code: &str, envelope: &str) -> Option<SignalMsg> {
    let body = envelope.trim().strip_prefix(ENVELOPE_PREFIX)?;
    let combined = URL_SAFE_NO_PAD.decode(body).ok()?;
    if combined.len() < 12 + 16 {
        return None;
    }
    let topic = topic_for_code(code).ok()?;
    let key = key_for_code(code).ok()?;
    let (nonce_bytes, ciphertext) = combined.split_at(12);
    let cipher = ChaCha20Poly1305::new((&key).into());
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(nonce_bytes),
            Payload { msg: ciphertext, aad: topic.as_bytes() },
        )
        .ok()?;
    serde_json::from_slice(&plaintext).ok()
}

/// Active broker topic subscription. Dropping it cancels the underlying stream task.
pub struct Subscription {
    pub rx: mpsc::UnboundedReceiver<String>,
    cancel: CancellationToken,
}

impl Subscription {
    pub fn new(rx: mpsc::UnboundedReceiver<String>, cancel: CancellationToken) -> Self {
        Self { rx, cancel }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Pluggable pub/sub signalling transport so `ntfy.sh` can be swapped or mocked cleanly.
pub trait SignalBroker: Send + Sync {
    fn subscribe(&self, topic: &str) -> BoxFuture<'_, Result<Subscription>>;
    fn publish(&self, topic: &str, body: &str) -> BoxFuture<'_, Result<()>>;
}

/// Signalling broker backed by an `ntfy` HTTP server (`https://ntfy.sh` or self-hosted).
pub struct NtfyBroker {
    base_url: String,
    client: reqwest::Client,
}

#[derive(Deserialize)]
struct NtfyEvent {
    event: String,
    #[serde(default)]
    message: Option<String>,
}

impl NtfyBroker {
    pub fn new(base_url: impl Into<String>) -> Result<Arc<Self>> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            bail!("signalling URL cannot be empty");
        }
        let client = reqwest::Client::builder()
            .user_agent(format!("soundlane/{}", crate::VERSION))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        Ok(Arc::new(Self { base_url, client }))
    }

    fn topic_url(&self, topic: &str) -> String {
        format!("{}/{topic}", self.base_url)
    }

    fn stream_url(&self, topic: &str) -> String {
        format!("{}/{topic}/json", self.base_url)
    }
}

impl SignalBroker for NtfyBroker {
    fn subscribe(&self, topic: &str) -> BoxFuture<'_, Result<Subscription>> {
        let url = self.stream_url(topic);
        let client = self.client.clone();
        Box::pin(async move {
            let (tx, rx) = mpsc::unbounded_channel::<String>();
            let cancel = CancellationToken::new();
            let (open_tx, open_rx) = oneshot::channel::<Result<()>>();

            let task_cancel = cancel.clone();
            tokio::spawn(async move {
                let mut open_tx = Some(open_tx);
                let mut backoff_secs = 1u64;

                loop {
                    if task_cancel.is_cancelled() || tx.is_closed() {
                        break;
                    }

                    let req = tokio::select! {
                        _ = task_cancel.cancelled() => break,
                        res = client.get(&url).send() => res,
                    };

                    let resp = match req {
                        Ok(r) if r.status().is_success() => r,
                        Ok(r) => {
                            let status = r.status();
                            let err = anyhow!("signalling server returned HTTP {status}");
                            if let Some(otx) = open_tx.take() {
                                let _ = otx.send(Err(err));
                                break;
                            }
                            tokio::select! {
                                _ = task_cancel.cancelled() => break,
                                _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                            }
                            backoff_secs = (backoff_secs * 2).min(10);
                            continue;
                        }
                        Err(e) => {
                            if let Some(otx) = open_tx.take() {
                                let _ = otx.send(Err(anyhow!("could not reach signalling server: {e}")));
                                break;
                            }
                            tokio::select! {
                                _ = task_cancel.cancelled() => break,
                                _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                            }
                            backoff_secs = (backoff_secs * 2).min(10);
                            continue;
                        }
                    };

                    let mut stream = resp.bytes_stream();
                    let mut buf: Vec<u8> = Vec::new();
                    let mut saw_open = false;

                    loop {
                        let next_chunk = tokio::select! {
                            _ = task_cancel.cancelled() => return,
                            chunk = tokio::time::timeout(Duration::from_secs(120), stream.next()) => chunk,
                        };
                        match next_chunk {
                            Ok(Some(Ok(bytes))) => {
                                buf.extend_from_slice(&bytes);
                                while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                                    let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                                    let line = String::from_utf8_lossy(&line_bytes);
                                    let line = line.trim();
                                    if line.is_empty() {
                                        continue;
                                    }
                                    if let Ok(ev) = serde_json::from_str::<NtfyEvent>(line) {
                                        match ev.event.as_str() {
                                            "open" => {
                                                saw_open = true;
                                                backoff_secs = 1;
                                                if let Some(otx) = open_tx.take() {
                                                    let _ = otx.send(Ok(()));
                                                }
                                            }
                                            "message" => {
                                                if let Some(msg) = ev.message {
                                                    if tx.send(msg).is_err() {
                                                        return;
                                                    }
                                                }
                                            }
                                            _ => {} // keepalive, poll_request, etc.
                                        }
                                    }
                                }
                            }
                            Ok(Some(Err(_))) | Ok(None) | Err(_) => {
                                if !saw_open {
                                    if let Some(otx) = open_tx.take() {
                                        let _ = otx.send(Err(anyhow!(
                                            "signalling stream closed before opening"
                                        )));
                                        return;
                                    }
                                }
                                break; // reconnect
                            }
                        }
                    }

                    tokio::select! {
                        _ = task_cancel.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(10);
                }
            });

            match tokio::time::timeout(Duration::from_secs(10), open_rx).await {
                Ok(Ok(Ok(()))) => Ok(Subscription::new(rx, cancel)),
                Ok(Ok(Err(e))) => {
                    cancel.cancel();
                    Err(e)
                }
                Ok(Err(_)) => {
                    cancel.cancel();
                    bail!("signalling subscriber stopped unexpectedly")
                }
                Err(_) => {
                    cancel.cancel();
                    bail!("timed out connecting to signalling server")
                }
            }
        })
    }

    fn publish(&self, topic: &str, body: &str) -> BoxFuture<'_, Result<()>> {
        let url = self.topic_url(topic);
        let body = body.to_string();
        let client = self.client.clone();
        Box::pin(async move {
            let resp = client
                .post(&url)
                .header("X-Cache", "no")
                .header("Content-Type", "text/plain; charset=utf-8")
                .timeout(Duration::from_secs(10))
                .body(body)
                .send()
                .await
                .map_err(|e| anyhow!("signalling publish failed: {e}"))?;
            if resp.status().as_u16() == 429 {
                bail!("signalling server rate limit reached — wait a moment or use a manual invite");
            }
            if !resp.status().is_success() {
                bail!("signalling publish returned HTTP {}", resp.status());
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_codes_match_format_and_alphabet() {
        for _ in 0..50 {
            let code = generate_room_code();
            assert_eq!(code.len(), 7);
            assert_eq!(&code[3..4], "-");
            let parsed = parse_room_code(&code).expect("generated code should parse");
            assert_eq!(parsed, code);
        }
    }

    #[test]
    fn parse_normalizes_and_rejects_invalid_codes() {
        assert_eq!(parse_room_code("k7m4qp").unwrap(), "K7M-4QP");
        assert_eq!(parse_room_code("  k7m - 4qp ").unwrap(), "K7M-4QP");
        assert!(parse_room_code("K7M-4Q").is_err());
        assert!(parse_room_code("K7M-4QPX").is_err());
        assert!(parse_room_code("K7O-4QP").is_err()); // O disallowed
        assert!(parse_room_code("K70-4QP").is_err()); // 0 disallowed
        assert!(parse_room_code("K7I-4QP").is_err()); // I disallowed
        assert!(parse_room_code("K71-4QP").is_err()); // 1 disallowed
    }

    #[test]
    fn manual_invite_detection() {
        assert!(is_manual_invite("O-abc123"));
        assert!(is_manual_invite("  O-abc123  "));
        assert!(!is_manual_invite("K7M-4QP"));
        assert!(!is_manual_invite("o-abc123"));
    }

    #[test]
    fn topic_is_deterministic_and_does_not_leak_code() {
        let t1 = topic_for_code("K7M-4QP").unwrap();
        let t2 = topic_for_code("k7m4qp").unwrap();
        assert_eq!(t1, t2);
        assert!(t1.starts_with("soundlane-v1-"));
        assert_eq!(t1.len(), "soundlane-v1-".len() + 24);
        assert!(!t1.to_ascii_uppercase().contains("K7M"));
        assert!(!t1.to_ascii_uppercase().contains("4QP"));
    }

    #[test]
    fn seal_open_roundtrip_and_tamper_rejection() {
        let code = "K7M-4QP";
        let msg = SignalMsg::Offer { g: "0123456789abcdef".into(), code: "O-TESTDATA".into() };
        let env1 = seal(code, &msg).unwrap();
        let env2 = seal(code, &msg).unwrap();
        assert!(env1.starts_with(ENVELOPE_PREFIX));
        // Fresh random nonce every time
        assert_ne!(env1, env2);
        // Plaintext does not leak
        assert!(!env1.contains("O-TESTDATA"));

        assert_eq!(open(code, &env1), Some(msg.clone()));
        assert_eq!(open("k7m4qp", &env2), Some(msg));
        // Wrong code fails
        assert_eq!(open("K7M-4QR", &env1), None);
        // Non-envelope noise ignored
        assert_eq!(open(code, "hello world"), None);
        // Tampered envelope rejected
        let mut tampered = env1.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert_eq!(open(code, &tampered), None);
    }
}
