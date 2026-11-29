//! Settings, persisted as JSON in the app's data folder.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum VoiceMode {
    Free,
    Higgsfield,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    /// Command used to start Claude Code (`claude`, or a full path to claude.exe / claude.cmd).
    pub claude_cmd: String,
    /// Optional model alias for Claude Code (`opus`, `sonnet`, ...). Empty = Claude Code default.
    pub claude_model: String,
    /// Name of the Higgsfield MCP server as added in Claude Code (`claude mcp add ...`).
    pub higgsfield_server: String,
    pub higgsfield_voice_id: String,
    pub voice_mode: VoiceMode,
    pub ffmpeg_path: String,
    pub piper_path: String,
    pub piper_model: String,
    /// Extra Piper arguments. The Windows Piper build uses `--length_scale`.
    pub piper_args: String,
    pub output_dir: String,
    pub series_name: String,
    pub fact_counter: u32,
    pub tiktok_client_key: String,
    pub tiktok_client_secret: String,
    pub tiktok_port: u16,
    pub auto_daily: bool,
    pub auto_time: String,
    pub last_auto_date: String,
}

impl Default for Settings {
    fn default() -> Self {
        let out = dirs::video_dir()
            .unwrap_or_else(|| app_dir())
            .join("FactForge");
        Settings {
            claude_cmd: "claude".into(),
            claude_model: String::new(),
            higgsfield_server: "higgsfield".into(),
            higgsfield_voice_id: "30fc8796-ceb6-4a66-b3a7-4a145ef7f346".into(), // "Arthur"
            voice_mode: VoiceMode::Free,
            ffmpeg_path: String::new(),
            piper_path: String::new(),
            piper_model: String::new(),
            piper_args: if cfg!(windows) { "--length_scale 0.92 --sentence_silence 0.2".into() } else { "--length-scale 0.92".into() },
            output_dir: out.to_string_lossy().into_owned(),
            series_name: "WORLD FACT".into(),
            fact_counter: 1,
            tiktok_client_key: String::new(),
            tiktok_client_secret: String::new(),
            tiktok_port: 3455,
            auto_daily: false,
            auto_time: "10:15".into(),
            last_auto_date: String::new(),
        }
    }
}

pub fn app_dir() -> PathBuf {
    let d = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("FactForge");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn tools_dir() -> PathBuf {
    let d = app_dir().join("tools");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

impl Settings {
    pub fn path() -> PathBuf {
        app_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }

    /// ffmpeg: explicit setting, then the downloaded copy, then PATH.
    pub fn ffmpeg(&self) -> String {
        if !self.ffmpeg_path.trim().is_empty() {
            return self.ffmpeg_path.trim().to_string();
        }
        let local = tools_dir().join("ffmpeg").join(exe("ffmpeg"));
        if local.exists() {
            return local.to_string_lossy().into_owned();
        }
        "ffmpeg".into()
    }

    pub fn piper(&self) -> String {
        if !self.piper_path.trim().is_empty() {
            return self.piper_path.trim().to_string();
        }
        let local = tools_dir().join("piper").join(exe("piper"));
        if local.exists() {
            return local.to_string_lossy().into_owned();
        }
        "piper".into()
    }

    pub fn piper_model(&self) -> String {
        if !self.piper_model.trim().is_empty() {
            return self.piper_model.trim().to_string();
        }
        tools_dir().join("voices").join("en_US-ryan-high.onnx").to_string_lossy().into_owned()
    }

    pub fn output_dir(&self) -> PathBuf {
        let p = PathBuf::from(&self.output_dir);
        let _ = std::fs::create_dir_all(&p);
        p
    }
}

/// Start a child process without flashing a console window on Windows.
pub fn command(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}
