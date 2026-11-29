//! TikTok through the official APIs only: Login Kit for Desktop (OAuth + PKCE)
//! and the Content Posting API (Direct Post with FILE_UPLOAD).
//! TikTok requires the user to review and confirm every post; the UI enforces that.
use crate::config::{app_dir, Settings};
use crate::tools::agent;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const AUTH_URL: &str = "https://www.tiktok.com/v2/auth/authorize/";
const TOKEN_URL: &str = "https://open.tiktokapis.com/v2/oauth/token/";
const CREATOR_INFO: &str = "https://open.tiktokapis.com/v2/post/publish/creator_info/query/";
const VIDEO_INIT: &str = "https://open.tiktokapis.com/v2/post/publish/video/init/";
const STATUS: &str = "https://open.tiktokapis.com/v2/post/publish/status/fetch/";
const SCOPES: &str = "user.info.basic,video.publish";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: String,
    pub open_id: String,
    pub expires_at: u64,
    pub refresh_expires_at: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CreatorInfo {
    pub nickname: String,
    pub username: String,
    #[allow(dead_code)]
    pub avatar_url: String,
    pub privacy_options: Vec<String>,
    pub comment_disabled: bool,
    pub duet_disabled: bool,
    pub stitch_disabled: bool,
    pub max_duration_sec: u64,
}

#[derive(Clone, Debug)]
pub struct PostOptions {
    pub title: String,
    pub privacy_level: String,
    pub disable_comment: bool,
    pub disable_duet: bool,
    pub disable_stitch: bool,
    pub cover_ms: u32,
    pub is_aigc: bool,
    pub brand_organic: bool,
    pub brand_content: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn token_path() -> std::path::PathBuf {
    app_dir().join("tiktok_token.json")
}

pub fn load_token() -> Option<Token> {
    serde_json::from_str(&std::fs::read_to_string(token_path()).ok()?).ok()
}

fn save_token(t: &Token) -> Result<()> {
    std::fs::write(token_path(), serde_json::to_string_pretty(t)?)?;
    Ok(())
}

pub fn disconnect() {
    let _ = std::fs::remove_file(token_path());
}

/// Random string for PKCE/state, from the OS clock and process data hashed.
fn random_token(len: usize) -> String {
    const CH: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut out = String::new();
    let mut seed = Sha256::new();
    seed.update(format!("{:?}{}{:p}", SystemTime::now(), std::process::id(), &out).as_bytes());
    let mut block = seed.finalize().to_vec();
    while out.len() < len {
        for b in &block {
            if out.len() >= len {
                break;
            }
            out.push(CH[*b as usize % CH.len()] as char);
        }
        let mut h = Sha256::new();
        h.update(&block);
        h.update(out.as_bytes());
        block = h.finalize().to_vec();
    }
    out
}

fn redirect_uri(s: &Settings) -> String {
    format!("http://localhost:{}/callback/", s.tiktok_port)
}

/// Opens the browser for TikTok login and waits for the callback on localhost.
pub fn connect(s: &Settings) -> Result<Token> {
    if s.tiktok_client_key.trim().is_empty() || s.tiktok_client_secret.trim().is_empty() {
        bail!("add your TikTok client key and secret in Settings first (see Help)");
    }
    let verifier = random_token(64);
    // TikTok desktop PKCE: code_challenge = hex(SHA256(code_verifier))
    let challenge = hex::encode(Sha256::digest(verifier.as_bytes()));
    let state = random_token(24);
    let redirect = redirect_uri(s);
    let url = format!(
        "{AUTH_URL}?client_key={}&scope={}&response_type=code&redirect_uri={}&state={}&code_challenge={}&code_challenge_method=S256",
        urlencoding::encode(s.tiktok_client_key.trim()),
        urlencoding::encode(SCOPES),
        urlencoding::encode(&redirect),
        state,
        challenge
    );
    let server = tiny_http::Server::http(("127.0.0.1", s.tiktok_port))
        .map_err(|e| anyhow!("could not listen on port {}: {e}", s.tiktok_port))?;
    open::that(&url).context("could not open the browser")?;

    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    let code = loop {
        if std::time::Instant::now() > deadline {
            bail!("TikTok login timed out");
        }
        let Some(req) = server.recv_timeout(Duration::from_millis(500))? else { continue };
        let full = format!("http://localhost{}", req.url());
        let q: Vec<(String, String)> = full
            .split_once('?')
            .map(|(_, q)| {
                q.split('&')
                    .filter_map(|kv| kv.split_once('='))
                    .map(|(k, v)| (k.to_string(), urlencoding::decode(v).map(|c| c.into_owned()).unwrap_or_default()))
                    .collect()
            })
            .unwrap_or_default();
        let get = |k: &str| q.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
        if !req.url().starts_with("/callback") {
            let _ = req.respond(tiny_http::Response::from_string("").with_status_code(404));
            continue;
        }
        let html = |msg: &str| {
            tiny_http::Response::from_string(format!("<html><body style='font-family:sans-serif;padding:40px'><h2>{msg}</h2>You can close this tab and return to FactForge.</body></html>"))
                .with_header("Content-Type: text/html; charset=utf-8".parse::<tiny_http::Header>().unwrap())
        };
        if let Some(err) = get("error") {
            let _ = req.respond(html("TikTok login was not completed."));
            bail!("TikTok returned an error: {err} {}", get("error_description").unwrap_or_default());
        }
        if get("state").as_deref() != Some(state.as_str()) {
            let _ = req.respond(html("Login check failed (state mismatch)."));
            bail!("state mismatch in TikTok callback");
        }
        let _ = req.respond(html("FactForge is connected to TikTok."));
        break get("code").ok_or_else(|| anyhow!("no code in TikTok callback"))?;
    };

    let mut resp = agent().post(TOKEN_URL).send_form([
        ("client_key", s.tiktok_client_key.trim()),
        ("client_secret", s.tiktok_client_secret.trim()),
        ("code", code.as_str()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirect.as_str()),
        ("code_verifier", verifier.as_str()),
    ])?;
    let v: Value = resp.body_mut().read_json()?;
    let t = token_from(&v)?;
    save_token(&t)?;
    Ok(t)
}

fn token_from(v: &Value) -> Result<Token> {
    let at = v.get("access_token").and_then(|x| x.as_str()).ok_or_else(|| anyhow!("TikTok token error: {v}"))?;
    Ok(Token {
        access_token: at.to_string(),
        refresh_token: v.get("refresh_token").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
        open_id: v.get("open_id").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
        expires_at: now() + v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(0),
        refresh_expires_at: now() + v.get("refresh_expires_in").and_then(|x| x.as_u64()).unwrap_or(0),
    })
}

/// A valid access token, refreshed when it is about to expire.
pub fn access_token(s: &Settings) -> Result<String> {
    let t = load_token().ok_or_else(|| anyhow!("not connected to TikTok"))?;
    if t.expires_at > now() + 120 {
        return Ok(t.access_token);
    }
    if t.refresh_expires_at <= now() {
        bail!("TikTok login expired; connect again");
    }
    let mut resp = agent().post(TOKEN_URL).send_form([
        ("client_key", s.tiktok_client_key.trim()),
        ("client_secret", s.tiktok_client_secret.trim()),
        ("grant_type", "refresh_token"),
        ("refresh_token", t.refresh_token.as_str()),
    ])?;
    let v: Value = resp.body_mut().read_json()?;
    let nt = token_from(&v)?;
    save_token(&nt)?; // TikTok rotates refresh tokens: always keep the newest
    Ok(nt.access_token)
}

fn api(token: &str, url: &str, body: Value) -> Result<Value> {
    let mut resp = agent()
        .post(url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Content-Type", "application/json; charset=UTF-8")
        .send_json(body)?;
    let v: Value = resp.body_mut().read_json()?;
    let code = v.pointer("/error/code").and_then(|c| c.as_str()).unwrap_or("ok");
    if code != "ok" {
        bail!("TikTok: {} ({})", v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or(""), code);
    }
    Ok(v)
}

pub fn creator_info(s: &Settings) -> Result<CreatorInfo> {
    let tok = access_token(s)?;
    let v = api(&tok, CREATOR_INFO, json!({}))?;
    let d = v.get("data").cloned().unwrap_or_default();
    let st = |k: &str| d.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let b = |k: &str| d.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    Ok(CreatorInfo {
        nickname: st("creator_nickname"),
        username: st("creator_username"),
        avatar_url: st("creator_avatar_url"),
        privacy_options: d
            .get("privacy_level_options")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        comment_disabled: b("comment_disabled"),
        duet_disabled: b("duet_disabled"),
        stitch_disabled: b("stitch_disabled"),
        max_duration_sec: d.get("max_video_post_duration_sec").and_then(|x| x.as_u64()).unwrap_or(0),
    })
}

/// Upload and publish; returns the publish_id. `progress(0..1)` during upload.
pub fn post_video(s: &Settings, video: &Path, o: &PostOptions, progress: &dyn Fn(f32)) -> Result<String> {
    let tok = access_token(s)?;
    let size = std::fs::metadata(video)?.len();
    const MB: u64 = 1024 * 1024;
    // TikTok rules: chunks 5-64 MB, count = floor(size/chunk), the last chunk absorbs the rest;
    // files under 5 MB go up as one chunk.
    let chunk = if size < 5 * MB { size } else { size.min(10 * MB) };
    let count = (size / chunk).max(1);
    let body = json!({
        "post_info": {
            "title": o.title,
            "privacy_level": o.privacy_level,
            "disable_comment": o.disable_comment,
            "disable_duet": o.disable_duet,
            "disable_stitch": o.disable_stitch,
            "video_cover_timestamp_ms": o.cover_ms,
            "brand_content_toggle": o.brand_content,
            "brand_organic_toggle": o.brand_organic,
            "is_aigc": o.is_aigc
        },
        "source_info": { "source": "FILE_UPLOAD", "video_size": size, "chunk_size": chunk, "total_chunk_count": count }
    });
    let v = api(&tok, VIDEO_INIT, body)?;
    let publish_id = v.pointer("/data/publish_id").and_then(|x| x.as_str()).ok_or_else(|| anyhow!("no publish_id"))?.to_string();
    let upload_url = v.pointer("/data/upload_url").and_then(|x| x.as_str()).ok_or_else(|| anyhow!("no upload_url"))?.to_string();

    let mut f = std::fs::File::open(video)?;
    for i in 0..count {
        let first = i * chunk;
        let last = if i == count - 1 { size - 1 } else { first + chunk - 1 };
        let mut buf = vec![0u8; (last - first + 1) as usize];
        f.read_exact(&mut buf)?;
        let resp = agent()
            .put(&upload_url)
            .header("Content-Type", "video/mp4")
            .header("Content-Range", &format!("bytes {first}-{last}/{size}"))
            .send(&buf[..])?;
        if !resp.status().is_success() {
            bail!("upload of part {} failed ({})", i + 1, resp.status());
        }
        progress((i + 1) as f32 / count as f32);
    }
    Ok(publish_id)
}

/// One status check: returns (status, fail_reason).
pub fn status(s: &Settings, publish_id: &str) -> Result<(String, String)> {
    let tok = access_token(s)?;
    let v = api(&tok, STATUS, json!({ "publish_id": publish_id }))?;
    let st = v.pointer("/data/status").and_then(|x| x.as_str()).unwrap_or("UNKNOWN").to_string();
    let why = v.pointer("/data/fail_reason").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    Ok((st, why))
}

pub fn privacy_label(p: &str) -> &'static str {
    match p {
        "PUBLIC_TO_EVERYONE" => "Everyone",
        "MUTUAL_FOLLOW_FRIENDS" => "Friends",
        "FOLLOWER_OF_CREATOR" => "Followers",
        "SELF_ONLY" => "Only me",
        _ => "Other",
    }
}
