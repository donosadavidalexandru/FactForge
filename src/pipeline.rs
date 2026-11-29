//! One video, start to finish, on a background thread: plan → voice → render → encode.
use crate::config::{command, Settings, VoiceMode};
use crate::plan::Plan;
use crate::render::{Renderer, FPS, H, W};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub enum Event {
    Log(String),
    Stage(usize, f32), // stage index (0 plan, 1 voice, 2 render, 3 done), progress 0..1
    Preview { rgba: Vec<u8>, w: usize, h: usize },
    Done(PathBuf),
    Failed(String),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Meta {
    pub title: String,
    pub post_text: String,
    pub cover_ms: u32,
    pub duration: f64,
    pub created: String,
    pub voice: String,
    #[serde(default)]
    pub posted: bool,
    #[serde(default)]
    pub publish_id: String,
    #[serde(default)]
    pub post_status: String,
}

pub const PREVIEW_DIV: usize = 4;

pub struct Job {
    pub settings: Settings,
    pub topic: Option<String>,
    pub voice: VoiceMode,
    /// Use this plan instead of asking Claude (testing / re-renders).
    pub plan: Option<Plan>,
    pub out_root: PathBuf,
}

pub fn history_path() -> PathBuf {
    crate::config::app_dir().join("history.txt")
}

pub fn history() -> Vec<String> {
    std::fs::read_to_string(history_path())
        .unwrap_or_default()
        .lines()
        .rev()
        .take(80)
        .map(String::from)
        .collect()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(40).collect()
}

pub fn run(job: Job, tx: Sender<Event>, cancel: Arc<AtomicBool>, repaint: impl Fn() + Send + 'static) {
    let send = |e: Event| {
        let _ = tx.send(e);
        repaint();
    };
    match run_inner(&job, &send, &cancel) {
        Ok(dir) => send(Event::Done(dir)),
        Err(e) => send(Event::Failed(format!("{e:#}"))),
    }
}

fn run_inner(job: &Job, send: &dyn Fn(Event), cancel: &AtomicBool) -> Result<PathBuf> {
    let s = &job.settings;
    let log = |m: String| send(Event::Log(m));

    // 1. plan
    send(Event::Stage(0, 0.0));
    let plan = match &job.plan {
        Some(p) => p.clone(),
        None => {
            log("Claude Code is finding and checking a fact (this can take a few minutes)…".into());
            crate::claude::make_plan(s, job.topic.as_deref(), &history())?
        }
    };
    log(format!("Fact: {}", plan.fact));
    for src in &plan.sources {
        log(format!("  source: {} {}", src.name, src.url));
    }
    let dir = job.out_root.join(format!("{}-{}", chrono::Local::now().format("%Y%m%d-%H%M"), slug(&plan.title)));
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("plan.json"), serde_json::to_string_pretty(&plan)?)?;
    send(Event::Stage(0, 1.0));
    if cancel.load(Ordering::Relaxed) {
        bail!("stopped");
    }

    // 2. voice
    send(Event::Stage(1, 0.0));
    let lines: Vec<String> = plan.segments.iter().map(|x| x.say.clone()).collect();
    let track = crate::voice::make(s, job.voice, &lines, &dir, &log)?;
    log(format!("Voiceover: {:.1} s", track.speech_end));
    send(Event::Stage(1, 1.0));
    if cancel.load(Ordering::Relaxed) {
        bail!("stopped");
    }

    // 3. render + encode
    send(Event::Stage(2, 0.0));
    let tag = format!("{} #{}", s.series_name.to_uppercase(), s.fact_counter);
    let r = Renderer::new(&plan, &track.segments, tag);
    let video = dir.join("video.mp4");
    render_video(s, &r, &track.master_wav, &video, &dir.join("cover.png"), send, cancel)?;
    send(Event::Stage(2, 1.0));

    let meta = Meta {
        title: plan.title.clone(),
        post_text: plan.post_text(),
        cover_ms: 1200,
        duration: r.duration,
        created: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        voice: format!("{:?}", job.voice),
        ..Default::default()
    };
    std::fs::write(dir.join("meta.json"), serde_json::to_string_pretty(&meta)?)?;
    let mut h = std::fs::OpenOptions::new().create(true).append(true).open(history_path())?;
    writeln!(h, "{} — {}", plan.title, plan.fact)?;
    send(Event::Stage(3, 1.0));
    log(format!("Saved to {}", dir.display()));
    Ok(dir)
}

pub fn render_video(s: &Settings, r: &Renderer, wav: &Path, out: &Path, cover: &Path, send: &dyn Fn(Event), cancel: &AtomicBool) -> Result<()> {
    let n = (r.duration * FPS as f64).ceil() as usize;
    let mut ff = command(&s.ffmpeg())
        .args(["-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{W}x{H}"), "-r", &FPS.to_string(), "-i", "-", "-i"])
        .arg(wav)
        .args([
            "-filter_complex", "[1:a]loudnorm=I=-14:TP=-1.5:LRA=11,aresample=48000,apad[a]",
            "-map", "0:v", "-map", "[a]", "-shortest",
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "19", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
        ])
        .arg(out)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start ffmpeg (Settings → Download tools)")?;
    let mut stdin = ff.stdin.take().unwrap();
    let mut pix = tiny_skia::Pixmap::new(W, H).unwrap();
    let cover_frame = (1.2 * FPS as f64) as usize;
    for i in 0..n {
        if cancel.load(Ordering::Relaxed) {
            let _ = ff.kill();
            bail!("stopped");
        }
        let t = i as f64 / FPS as f64;
        pix.fill(tiny_skia::Color::BLACK);
        r.frame(&mut pix, t);
        if stdin.write_all(pix.data()).is_err() {
            break;
        }
        if i == cover_frame {
            let _ = pix.save_png(cover);
        }
        if i % 3 == 0 {
            send(Event::Preview { rgba: downscale(pix.data(), W as usize, H as usize, PREVIEW_DIV), w: W as usize / PREVIEW_DIV, h: H as usize / PREVIEW_DIV });
            send(Event::Stage(2, i as f32 / n as f32));
        }
    }
    drop(stdin);
    let o = ff.wait_with_output()?;
    if !o.status.success() {
        bail!("ffmpeg failed: {}", String::from_utf8_lossy(&o.stderr).chars().take(400).collect::<String>());
    }
    Ok(())
}

fn downscale(rgba: &[u8], w: usize, h: usize, div: usize) -> Vec<u8> {
    let (ow, oh) = (w / div, h / div);
    let mut out = vec![0u8; ow * oh * 4];
    for y in 0..oh {
        for x in 0..ow {
            let mut acc = [0u32; 4];
            for dy in 0..div {
                for dx in 0..div {
                    let i = ((y * div + dy) * w + (x * div + dx)) * 4;
                    for c in 0..4 {
                        acc[c] += rgba[i + c] as u32;
                    }
                }
            }
            let o = (y * ow + x) * 4;
            for c in 0..4 {
                out[o + c] = (acc[c] / (div * div) as u32) as u8;
            }
        }
    }
    out
}

/// Every finished video folder, newest first.
pub fn library(root: &Path) -> Vec<(PathBuf, Meta)> {
    let mut v: Vec<(PathBuf, Meta)> = std::fs::read_dir(root)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    let m: Meta = serde_json::from_str(&std::fs::read_to_string(p.join("meta.json")).ok()?).ok()?;
                    Some((p, m))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

pub fn save_meta(dir: &Path, m: &Meta) {
    if let Ok(s) = serde_json::to_string_pretty(m) {
        let _ = std::fs::write(dir.join("meta.json"), s);
    }
}
