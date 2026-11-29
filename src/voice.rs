//! Voiceover: one clip per segment (free Piper voice or Higgsfield), trimmed,
//! joined into one master track with exact segment timings.
use crate::config::{command, Settings, VoiceMode};
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const SAMPLE_RATE: u32 = 48_000;
pub const LEAD: f64 = 0.35; // silence before the first word
pub const GAP: f64 = 0.16; // pause between segments

pub struct VoiceTrack {
    pub master_wav: PathBuf,
    /// (start, end) of each segment's speech in seconds on the master track.
    pub segments: Vec<(f64, f64)>,
    pub speech_end: f64,
}

pub fn make(settings: &Settings, mode: VoiceMode, lines: &[String], dir: &Path, log: &dyn Fn(String)) -> Result<VoiceTrack> {
    let vdir = dir.join("voice");
    std::fs::create_dir_all(&vdir)?;
    let mut raw: Vec<PathBuf> = Vec::new();
    match mode {
        VoiceMode::Free => {
            for (i, line) in lines.iter().enumerate() {
                let out = vdir.join(format!("seg{i:02}_raw.wav"));
                piper(settings, line, &out).with_context(|| format!("free voice failed on line {}", i + 1))?;
                log(format!("voice line {}/{} done", i + 1, lines.len()));
                raw.push(out);
            }
        }
        VoiceMode::Higgsfield => {
            log("asking Claude Code to voice the lines with Higgsfield…".into());
            let urls = crate::claude::higgsfield_voice_urls(settings, lines)?;
            for (i, url) in urls.iter().enumerate() {
                let out = vdir.join(format!("seg{i:02}_raw.mp3"));
                crate::tools::download(url, &out, &|_| {})
                    .with_context(|| format!("downloading Higgsfield clip {}", i + 1))?;
                raw.push(out);
            }
            log(format!("downloaded {} Higgsfield clips", urls.len()));
        }
    }

    // normalise each clip: 48 kHz mono, trim leading/trailing silence
    let mut clips: Vec<Vec<i16>> = Vec::new();
    for (i, r) in raw.iter().enumerate() {
        let clean = vdir.join(format!("seg{i:02}.wav"));
        let st = command(&settings.ffmpeg())
            .args(["-y", "-v", "error", "-i"])
            .arg(r)
            .args([
                "-af",
                "silenceremove=start_periods=1:start_threshold=-45dB:start_silence=0.03,areverse,silenceremove=start_periods=1:start_threshold=-45dB:start_silence=0.05,areverse",
                "-ar", &SAMPLE_RATE.to_string(), "-ac", "1", "-c:a", "pcm_s16le",
            ])
            .arg(&clean)
            .status()
            .context("could not run ffmpeg (Settings → Download tools)")?;
        if !st.success() {
            bail!("ffmpeg could not process voice clip {}", i + 1);
        }
        let mut rd = hound::WavReader::open(&clean)?;
        let samples: Vec<i16> = rd.samples::<i16>().filter_map(|s| s.ok()).collect();
        clips.push(samples);
    }

    let sr = SAMPLE_RATE as f64;
    let mut master: Vec<i16> = vec![0; (LEAD * sr) as usize];
    let mut segments = Vec::new();
    for c in &clips {
        let start = master.len() as f64 / sr;
        master.extend_from_slice(c);
        let end = master.len() as f64 / sr;
        segments.push((start, end));
        master.extend(std::iter::repeat(0).take((GAP * sr) as usize));
    }
    let speech_end = segments.last().map(|s| s.1).unwrap_or(1.0);
    let master_wav = dir.join("voice.wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: SAMPLE_RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(&master_wav, spec)?;
    for s in master {
        w.write_sample(s)?;
    }
    w.finalize()?;
    Ok(VoiceTrack { master_wav, segments, speech_end })
}

fn piper(settings: &Settings, text: &str, out: &Path) -> Result<()> {
    let mut c = command(&settings.piper());
    c.arg("-m").arg(settings.piper_model()).arg("-f").arg(out);
    for a in settings.piper_args.split_whitespace() {
        c.arg(a);
    }
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start Piper (Settings → Download tools)")?;
    child.stdin.take().unwrap().write_all(text.as_bytes())?;
    let o = child.wait_with_output()?;
    if !o.status.success() || !out.exists() {
        bail!("Piper failed: {}", String::from_utf8_lossy(&o.stderr).chars().take(300).collect::<String>());
    }
    Ok(())
}
