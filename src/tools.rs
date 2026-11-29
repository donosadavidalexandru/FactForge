//! First-run downloads: ffmpeg, the Piper voice engine and one Piper voice.
use crate::config::tools_dir;
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub const FFMPEG_ZIP: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
pub const PIPER_ZIP: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip";
pub const VOICE_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/ryan/high/";

pub fn agent() -> ureq::Agent {
    let cfg = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(1800)))
        .build();
    ureq::Agent::new_with_config(cfg)
}

/// Download `url` to `dest`, reporting progress 0..1 when the size is known.
pub fn download(url: &str, dest: &Path, progress: &dyn Fn(f32)) -> Result<()> {
    let mut resp = agent().get(url).header("User-Agent", "FactForge/1.0").call()?;
    if !resp.status().is_success() {
        bail!("download failed ({}) for {url}", resp.status());
    }
    let total: Option<u64> = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let tmp = dest.with_extension("part");
    let mut f = File::create(&tmp)?;
    let mut r = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut done: u64 = 0;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        done += n as u64;
        if let Some(t) = total {
            progress(done as f32 / t as f32);
        }
    }
    drop(f);
    std::fs::rename(&tmp, dest)?;
    Ok(())
}

pub fn ffmpeg_ready() -> bool {
    tools_dir().join("ffmpeg").join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" }).exists()
}
pub fn piper_ready() -> bool {
    tools_dir().join("piper").join(if cfg!(windows) { "piper.exe" } else { "piper" }).exists()
        && tools_dir().join("voices").join("en_US-ryan-high.onnx").exists()
}

/// Download whatever is missing. `status(text, progress)`.
pub fn install_all(status: &dyn Fn(String, f32)) -> Result<()> {
    let dir = tools_dir();
    if !ffmpeg_ready() {
        status("Downloading ffmpeg (about 200 MB)…".into(), 0.0);
        let zip = dir.join("ffmpeg.zip");
        download(FFMPEG_ZIP, &zip, &|p| status("Downloading ffmpeg…".into(), p))?;
        status("Unpacking ffmpeg…".into(), 1.0);
        let out = dir.join("ffmpeg");
        std::fs::create_dir_all(&out)?;
        let mut ar = zip::ZipArchive::new(File::open(&zip)?)?;
        let mut found = false;
        for i in 0..ar.len() {
            let mut e = ar.by_index(i)?;
            let name = e.name().map(|n| n.to_string()).unwrap_or_default();
            if name.ends_with("/bin/ffmpeg.exe") {
                let mut o = File::create(out.join("ffmpeg.exe"))?;
                std::io::copy(&mut e, &mut o)?;
                found = true;
            }
        }
        let _ = std::fs::remove_file(&zip);
        if !found {
            bail!("ffmpeg.exe was not in the downloaded archive");
        }
    }
    if !piper_ready() {
        status("Downloading the Piper voice engine…".into(), 0.0);
        let zip = dir.join("piper.zip");
        download(PIPER_ZIP, &zip, &|p| status("Downloading Piper…".into(), p))?;
        let mut ar = zip::ZipArchive::new(File::open(&zip)?)?;
        ar.extract(&dir).context("unpacking Piper")?;
        let _ = std::fs::remove_file(&zip);
        let vd = dir.join("voices");
        std::fs::create_dir_all(&vd)?;
        for f in ["en_US-ryan-high.onnx.json", "en_US-ryan-high.onnx"] {
            status(format!("Downloading voice {f}…"), 0.0);
            download(&format!("{VOICE_BASE}{f}"), &vd.join(f), &|p| status(format!("Downloading voice {f}…"), p))?;
        }
    }
    status("Tools ready".into(), 1.0);
    Ok(())
}
