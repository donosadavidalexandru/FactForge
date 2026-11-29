#![cfg_attr(windows, windows_subsystem = "windows")]
//! FactForge — builds world-fact TikToks with Claude Code, a voiceover and a
//! vector animation engine, and posts them through TikTok's official API.
mod claude;
mod config;
mod geo;
mod icons;
mod pipeline;
mod plan;
mod render;
mod text;
mod theme;
mod tiktok;
mod tools;
mod voice;

use config::{Settings, VoiceMode};
use eframe::egui::{self, Color32, RichText};
use pipeline::{Event, Meta};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Create,
    Library,
    Post,
    Settings,
    Help,
}

enum TtMsg {
    Connected(Result<(), String>),
    Creator(Result<tiktok::CreatorInfo, String>),
    Upload(f32),
    Posted(Result<String, String>),
    Status(Result<(String, String), String>),
}

const STAGES: [&str; 4] = ["Fact & script (Claude)", "Voiceover", "Animation & encoding", "Saved"];

struct App {
    s: Settings,
    tab: Tab,
    topic: String,
    // job
    job_rx: Option<Receiver<Event>>,
    cancel: Arc<AtomicBool>,
    stages: [f32; 4],
    log: Vec<String>,
    preview: Option<egui::TextureHandle>,
    // tools
    tools_rx: Option<Receiver<(String, f32, Option<Result<(), String>>)>>,
    tools_status: String,
    tools_prog: f32,
    claude_test_rx: Option<Receiver<String>>,
    claude_test: String,
    // library / post
    lib: Vec<(PathBuf, Meta)>,
    sel: Option<PathBuf>,
    cover: Option<egui::TextureHandle>,
    post_text: String,
    privacy: Option<String>,
    allow_comment: bool,
    allow_duet: bool,
    allow_stitch: bool,
    aigc: bool,
    disclose: bool,
    brand_own: bool,
    brand_paid: bool,
    creator: Option<tiktok::CreatorInfo>,
    tt_rx: Option<Receiver<TtMsg>>,
    tt_busy: bool,
    tt_status: String,
    upload: f32,
}

impl App {
    fn new() -> App {
        let s = Settings::load();
        let lib = pipeline::library(&s.output_dir());
        App {
            s,
            tab: Tab::Create,
            topic: String::new(),
            job_rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
            stages: [0.0; 4],
            log: vec!["Ready.".into()],
            preview: None,
            tools_rx: None,
            tools_status: String::new(),
            tools_prog: 0.0,
            claude_test_rx: None,
            claude_test: String::new(),
            lib,
            sel: None,
            cover: None,
            post_text: String::new(),
            privacy: None,
            allow_comment: true,
            allow_duet: true,
            allow_stitch: true,
            aigc: true,
            disclose: false,
            brand_own: false,
            brand_paid: false,
            creator: None,
            tt_rx: None,
            tt_busy: false,
            tt_status: String::new(),
            upload: 0.0,
        }
    }

    fn running(&self) -> bool {
        self.job_rx.is_some()
    }

    fn start_job(&mut self, ctx: &egui::Context) {
        if self.running() {
            return;
        }
        let (tx, rx) = channel();
        self.cancel = Arc::new(AtomicBool::new(false));
        let job = pipeline::Job {
            settings: self.s.clone(),
            topic: if self.topic.trim().is_empty() { None } else { Some(self.topic.trim().to_string()) },
            voice: self.s.voice_mode,
            plan: None,
            out_root: self.s.output_dir(),
        };
        let cancel = self.cancel.clone();
        let c2 = ctx.clone();
        std::thread::spawn(move || pipeline::run(job, tx, cancel, move || c2.request_repaint()));
        self.job_rx = Some(rx);
        self.stages = [0.0; 4];
        self.log = vec![format!("Started {}", chrono::Local::now().format("%H:%M:%S"))];
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.job_rx.take() {
            let mut finished = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Event::Log(m) => self.log.push(m),
                    Event::Stage(i, p) => {
                        for k in 0..i {
                            self.stages[k] = 1.0;
                        }
                        self.stages[i] = p;
                    }
                    Event::Preview { rgba, w, h } => {
                        let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                        match &mut self.preview {
                            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                            None => self.preview = Some(ctx.load_texture("preview", img, egui::TextureOptions::LINEAR)),
                        }
                    }
                    Event::Done(dir) => {
                        self.log.push(format!("{} Video ready — open Review & Post to publish it.", icons::OK));
                        self.s.fact_counter += 1;
                        self.s.save();
                        self.lib = pipeline::library(&self.s.output_dir());
                        self.select(ctx, dir);
                        finished = true;
                    }
                    Event::Failed(e) => {
                        self.log.push(format!("{} {e}", icons::ERROR));
                        finished = true;
                    }
                }
            }
            if !finished {
                self.job_rx = Some(rx);
            }
        }
        if let Some(rx) = &self.tools_rx {
            while let Ok((m, p, done)) = rx.try_recv() {
                self.tools_status = m;
                self.tools_prog = p;
                if let Some(r) = done {
                    if let Err(e) = r {
                        self.tools_status = format!("{} {e}", icons::ERROR);
                    }
                    self.tools_rx = None;
                    break;
                }
            }
        }
        if let Some(rx) = &self.claude_test_rx {
            if let Ok(m) = rx.try_recv() {
                self.claude_test = m;
                self.claude_test_rx = None;
            }
        }
        if let Some(rx) = &self.tt_rx {
            let mut done = false;
            while let Ok(m) = rx.try_recv() {
                match m {
                    TtMsg::Connected(r) => {
                        self.tt_status = match r { Ok(()) => "Connected.".into(), Err(e) => format!("{} {e}", icons::ERROR) };
                        done = true;
                    }
                    TtMsg::Creator(r) => {
                        match r {
                            Ok(c) => {
                                self.tt_status = format!("Posting as {} (@{})", c.nickname, c.username);
                                if c.comment_disabled { self.allow_comment = false; }
                                if c.duet_disabled { self.allow_duet = false; }
                                if c.stitch_disabled { self.allow_stitch = false; }
                                self.creator = Some(c);
                            }
                            Err(e) => self.tt_status = format!("{} {e}", icons::ERROR),
                        }
                        done = true;
                    }
                    TtMsg::Upload(p) => self.upload = p,
                    TtMsg::Posted(r) => {
                        match r {
                            Ok(id) => {
                                self.tt_status = "Uploaded. TikTok is processing the post (this can take a few minutes) — use Check status.".into();
                                if let Some(dir) = &self.sel {
                                    if let Some((_, m)) = self.lib.iter_mut().find(|(p, _)| p == dir) {
                                        m.posted = true;
                                        m.publish_id = id;
                                        m.post_status = "PROCESSING".into();
                                        pipeline::save_meta(dir, m);
                                    }
                                }
                            }
                            Err(e) => self.tt_status = format!("{} {e}", icons::ERROR),
                        }
                        done = true;
                    }
                    TtMsg::Status(r) => {
                        match r {
                            Ok((st, why)) => {
                                self.tt_status = format!("TikTok status: {st} {why}");
                                if let Some(dir) = &self.sel {
                                    if let Some((_, m)) = self.lib.iter_mut().find(|(p, _)| p == dir) {
                                        m.post_status = st;
                                        pipeline::save_meta(dir, m);
                                    }
                                }
                            }
                            Err(e) => self.tt_status = format!("{} {e}", icons::ERROR),
                        }
                        done = true;
                    }
                }
            }
            if done {
                self.tt_rx = None;
                self.tt_busy = false;
            }
        }
    }

    fn select(&mut self, ctx: &egui::Context, dir: PathBuf) {
        self.cover = None;
        if let Ok(p) = tiny_skia::Pixmap::load_png(dir.join("cover.png")) {
            let img = egui::ColorImage::from_rgba_unmultiplied([p.width() as usize, p.height() as usize], p.data());
            self.cover = Some(ctx.load_texture("cover", img, egui::TextureOptions::LINEAR));
        }
        if let Some((_, m)) = self.lib.iter().find(|(p, _)| *p == dir) {
            self.post_text = m.post_text.clone();
        }
        self.privacy = None; // TikTok requires the user to choose every time
        self.sel = Some(dir);
        self.tt_status.clear();
    }

    fn tt_spawn(&mut self, ctx: &egui::Context, f: impl FnOnce(&Settings, &std::sync::mpsc::Sender<TtMsg>) + Send + 'static) {
        let (tx, rx) = channel();
        let s = self.s.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            f(&s, &tx);
            c.request_repaint();
        });
        self.tt_rx = Some(rx);
        self.tt_busy = true;
    }

    fn auto_daily(&mut self, ctx: &egui::Context) {
        if !self.s.auto_daily || self.running() {
            return;
        }
        let now = chrono::Local::now();
        let today = now.format("%Y-%m-%d").to_string();
        if self.s.last_auto_date == today {
            return;
        }
        if now.format("%H:%M").to_string() >= self.s.auto_time {
            self.s.last_auto_date = today;
            self.s.save();
            self.topic.clear();
            self.start_job(ctx);
            self.log.push("Started by the daily schedule.".into());
        }
    }

    // ------------------------------------------------------------------ tabs
    fn ui_create(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.heading("New video");
            ui.add_space(6.0);
            ui.label("Topic (optional — leave empty and Claude picks a fresh world fact):");
            ui.add(egui::TextEdit::singleline(&mut self.topic).hint_text("e.g. Japan, volcanoes, the Sahara").desired_width(f32::INFINITY));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Voice:");
                ui.radio_value(&mut self.s.voice_mode, VoiceMode::Free, "Free (Piper, offline)");
                ui.radio_value(&mut self.s.voice_mode, VoiceMode::Higgsfield, "Higgsfield (≈1.4 credits)");
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let go = ui.add_enabled(!self.running(), egui::Button::new(RichText::new(format!("{}  Generate video", icons::PLAY)).size(18.0)));
                if go.clicked() {
                    self.s.save();
                    self.start_job(&ctx);
                }
                if self.running() && ui.button("Stop").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.checkbox(&mut self.s.auto_daily, "Make one video every day at").changed() {
                    self.s.save();
                }
                if ui.add(egui::TextEdit::singleline(&mut self.s.auto_time).desired_width(50.0)).lost_focus() {
                    self.s.save();
                }
                ui.label("(while FactForge is open)");
            });
            ui.separator();
            for (i, name) in STAGES.iter().enumerate() {
                let p = self.stages[i];
                let icon = if p >= 1.0 { icons::OK } else if self.running() && (i == 0 || self.stages[i - 1] >= 1.0) { icons::BUSY } else { icons::PENDING };
                ui.horizontal(|ui| {
                    ui.label(format!("{icon} {name}"));
                    if i == 2 && p > 0.0 && p < 1.0 {
                        ui.add(egui::ProgressBar::new(p).show_percentage());
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical().stick_to_bottom(true).max_height(ui.available_height()).show(ui, |ui| {
                for l in &self.log {
                    ui.label(RichText::new(l).monospace().size(12.0));
                }
            });

            let ui = &mut cols[1];
            ui.vertical_centered(|ui| {
                ui.heading("Live preview");
                let h = (ui.available_height() - 10.0).clamp(300.0, 900.0);
                let size = egui::vec2(h * 9.0 / 16.0, h);
                match &self.preview {
                    Some(t) => {
                        ui.add(egui::Image::new(t).fit_to_exact_size(size));
                    }
                    None => {
                        let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                        ui.painter().rect_filled(r, 12.0, Color32::from_rgb(12, 20, 44));
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "frames appear here\nwhile the video is built", egui::FontId::proportional(16.0), Color32::GRAY);
                    }
                }
            });
        });
    }

    fn ui_library(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.heading("Library");
            if ui.button(format!("{} Refresh", icons::REFRESH)).clicked() {
                self.lib = pipeline::library(&self.s.output_dir());
            }
            if ui.button(format!("{} Open folder", icons::FOLDER)).clicked() {
                let _ = open::that(self.s.output_dir());
            }
        });
        ui.separator();
        let mut pick: Option<PathBuf> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.lib.is_empty() {
                ui.label("No videos yet.");
            }
            for (dir, m) in &self.lib {
                ui.horizontal(|ui| {
                    let status = if m.posted { format!("posted ({})", m.post_status) } else { "not posted".into() };
                    ui.label(RichText::new(&m.title).strong());
                    ui.label(format!("· {} · {:.0}s · {} voice · {status}", m.created, m.duration, m.voice));
                    if ui.button(format!("{} Play", icons::PLAY)).clicked() {
                        let _ = open::that(dir.join("video.mp4"));
                    }
                    if ui.button("Review & Post").clicked() {
                        pick = Some(dir.clone());
                    }
                });
            }
        });
        if let Some(d) = pick {
            self.select(&ctx, d);
            self.tab = Tab::Post;
        }
    }

    fn ui_post(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.heading("Review & Post to TikTok");
        let connected = tiktok::load_token().is_some();
        ui.horizontal(|ui| {
            if connected {
                ui.label(format!("{} TikTok account connected", icons::OK));
                if ui.add_enabled(!self.tt_busy, egui::Button::new("Load account")).clicked() {
                    self.tt_spawn(&ctx, |s, tx| {
                        let _ = tx.send(TtMsg::Creator(tiktok::creator_info(s).map_err(|e| format!("{e:#}"))));
                    });
                }
                if ui.button("Disconnect").clicked() {
                    tiktok::disconnect();
                    self.creator = None;
                }
            } else if ui.add_enabled(!self.tt_busy, egui::Button::new("Connect TikTok account")).clicked() {
                self.tt_spawn(&ctx, |s, tx| {
                    let r = tiktok::connect(s).map(|_| ()).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(TtMsg::Connected(r));
                });
            }
        });
        if !self.tt_status.is_empty() {
            ui.label(&self.tt_status);
        }
        ui.separator();
        let Some(dir) = self.sel.clone() else {
            ui.label("Pick a video in the Library first.");
            return;
        };
        let meta = self.lib.iter().find(|(p, _)| *p == dir).map(|(_, m)| m.clone()).unwrap_or_default();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            if let Some(t) = &self.cover {
                ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(270.0, 480.0)));
            }
            if ui.button(format!("{} Watch the full video", icons::PLAY)).clicked() {
                let _ = open::that(dir.join("video.mp4"));
            }

            let ui = &mut cols[1];
            ui.label(RichText::new(&meta.title).strong().size(18.0));
            if let Some(c) = &self.creator {
                ui.label(format!("Account: {} (@{})", c.nickname, c.username));
                if c.max_duration_sec > 0 && meta.duration > c.max_duration_sec as f64 {
                    ui.colored_label(Color32::RED, format!("This video is longer than your account allows ({} s).", c.max_duration_sec));
                }
            } else if connected {
                ui.label("Press “Load account” to see who you are posting as.");
            }
            ui.add_space(6.0);
            ui.label("Description:");
            ui.add(egui::TextEdit::multiline(&mut self.post_text).desired_rows(5).desired_width(f32::INFINITY));
            ui.label(RichText::new(format!("{}/2200", self.post_text.encode_utf16().count())).small());
            ui.add_space(6.0);
            let opts: Vec<String> = self.creator.as_ref().map(|c| c.privacy_options.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label("Who can view this video:");
                egui::ComboBox::from_id_salt("privacy")
                    .selected_text(self.privacy.as_deref().map(tiktok::privacy_label).unwrap_or("Select…"))
                    .show_ui(ui, |ui| {
                        for o in &opts {
                            let disabled = self.brand_paid && o == "SELF_ONLY";
                            ui.add_enabled_ui(!disabled, |ui| {
                                ui.selectable_value(&mut self.privacy, Some(o.clone()), tiktok::privacy_label(o));
                            });
                        }
                    });
            });
            let c = self.creator.clone().unwrap_or_default();
            ui.add_enabled(!c.comment_disabled, egui::Checkbox::new(&mut self.allow_comment, "Allow comments"));
            ui.add_enabled(!c.duet_disabled, egui::Checkbox::new(&mut self.allow_duet, "Allow Duet"));
            ui.add_enabled(!c.stitch_disabled, egui::Checkbox::new(&mut self.allow_stitch, "Allow Stitch"));
            ui.checkbox(&mut self.aigc, "Label as AI-generated content");
            ui.checkbox(&mut self.disclose, "Disclose commercial content");
            if self.disclose {
                ui.indent("brand", |ui| {
                    ui.checkbox(&mut self.brand_own, "Your brand (labelled “Promotional content”)");
                    ui.checkbox(&mut self.brand_paid, "Branded content (labelled “Paid partnership”)");
                });
                if self.brand_paid && self.privacy.as_deref() == Some("SELF_ONLY") {
                    self.privacy = None;
                }
            }
            ui.add_space(6.0);
            let consent = if self.brand_paid {
                "By posting, you agree to TikTok's Branded Content Policy and Music Usage Confirmation."
            } else {
                "By posting, you agree to TikTok's Music Usage Confirmation."
            };
            ui.label(RichText::new(consent).small());
            ui.hyperlink_to("Music Usage Confirmation", "https://www.tiktok.com/legal/page/global/music-usage-confirmation/en");
            ui.add_space(6.0);
            let disclose_ok = !self.disclose || self.brand_own || self.brand_paid;
            let can_post = connected && self.creator.is_some() && self.privacy.is_some() && disclose_ok && !self.tt_busy && !meta.posted;
            ui.horizontal(|ui| {
                if ui.add_enabled(can_post, egui::Button::new(RichText::new("Post to TikTok").size(18.0))).clicked() {
                    let o = tiktok::PostOptions {
                        title: self.post_text.clone(),
                        privacy_level: self.privacy.clone().unwrap(),
                        disable_comment: !self.allow_comment,
                        disable_duet: !self.allow_duet,
                        disable_stitch: !self.allow_stitch,
                        cover_ms: meta.cover_ms,
                        is_aigc: self.aigc,
                        brand_organic: self.disclose && self.brand_own,
                        brand_content: self.disclose && self.brand_paid,
                    };
                    let video = dir.join("video.mp4");
                    self.upload = 0.0;
                    self.tt_status = "Uploading…".into();
                    self.tt_spawn(&ctx, move |s, tx| {
                        let tx2 = tx.clone();
                        let r = tiktok::post_video(s, &video, &o, &move |p| {
                            let _ = tx2.send(TtMsg::Upload(p));
                        });
                        let _ = tx.send(TtMsg::Posted(r.map_err(|e| format!("{e:#}"))));
                    });
                }
                if meta.posted && !meta.publish_id.is_empty() && ui.add_enabled(!self.tt_busy, egui::Button::new("Check status")).clicked() {
                    let id = meta.publish_id.clone();
                    self.tt_spawn(&ctx, move |s, tx| {
                        let _ = tx.send(TtMsg::Status(tiktok::status(s, &id).map_err(|e| format!("{e:#}"))));
                    });
                }
            });
            if self.tt_busy && self.upload > 0.0 && self.upload < 1.0 {
                ui.add(egui::ProgressBar::new(self.upload).show_percentage());
            }
            if meta.posted {
                ui.label("This video has already been sent to TikTok.");
            }
            if !connected || self.creator.is_none() {
                ui.label(RichText::new("Connect your account and load it to post.").small());
            } else if self.privacy.is_none() {
                ui.label(RichText::new("Choose who can view the video to enable posting.").small());
            }
        });
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.heading("Settings");
        let mut changed = false;
        egui::Grid::new("settings").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            let mut row = |ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str| {
                ui.label(label);
                changed |= ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(420.0)).changed();
                ui.end_row();
            };
            row(ui, "Claude Code command", &mut self.s.claude_cmd, "claude");
            row(ui, "Claude model (optional)", &mut self.s.claude_model, "opus / sonnet — empty = default");
            row(ui, "Higgsfield server name", &mut self.s.higgsfield_server, "higgsfield");
            row(ui, "Higgsfield voice id", &mut self.s.higgsfield_voice_id, "");
            row(ui, "Series name", &mut self.s.series_name, "WORLD FACT");
            row(ui, "Output folder", &mut self.s.output_dir, "");
            row(ui, "ffmpeg path (optional)", &mut self.s.ffmpeg_path, "auto");
            row(ui, "Piper path (optional)", &mut self.s.piper_path, "auto");
            row(ui, "Piper voice model (optional)", &mut self.s.piper_model, "auto (en_US ryan)");
            row(ui, "Piper extra arguments", &mut self.s.piper_args, "");
            row(ui, "TikTok client key", &mut self.s.tiktok_client_key, "from developers.tiktok.com");
            ui.label("TikTok client secret");
            changed |= ui.add(egui::TextEdit::singleline(&mut self.s.tiktok_client_secret).password(true).desired_width(420.0)).changed();
            ui.end_row();
            ui.label("TikTok redirect port");
            changed |= ui.add(egui::DragValue::new(&mut self.s.tiktok_port).range(1024..=65535)).changed();
            ui.end_row();
            ui.label("Next video number");
            changed |= ui.add(egui::DragValue::new(&mut self.s.fact_counter).range(1..=100000)).changed();
            ui.end_row();
        });
        ui.label(RichText::new(format!("Redirect URI to register on TikTok: http://localhost:{}/callback/", self.s.tiktok_port)).small());
        if changed {
            self.s.save();
        }
        ui.separator();
        ui.horizontal(|ui| {
            let busy = self.tools_rx.is_some();
            if ui.add_enabled(!busy, egui::Button::new(format!("{} Download tools (ffmpeg + free voice)", icons::DOWNLOAD))).clicked() {
                let (tx, rx) = channel();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    let tx2 = tx.clone();
                    let c2 = c.clone();
                    let r = tools::install_all(&move |m, p| {
                        let _ = tx2.send((m, p, None));
                        c2.request_repaint();
                    });
                    let _ = tx.send((String::from("Tools ready"), 1.0, Some(r.map_err(|e| format!("{e:#}")))));
                    c.request_repaint();
                });
                self.tools_rx = Some(rx);
            }
            ui.label(format!(
                "ffmpeg: {} · free voice: {}",
                if tools::ffmpeg_ready() { icons::OK } else { "missing" },
                if tools::piper_ready() { icons::OK } else { "missing" }
            ));
        });
        if !self.tools_status.is_empty() {
            ui.horizontal(|ui| {
                ui.label(&self.tools_status);
                if self.tools_rx.is_some() {
                    ui.add(egui::ProgressBar::new(self.tools_prog).show_percentage().desired_width(200.0));
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(self.claude_test_rx.is_none(), egui::Button::new("Test Claude Code")).clicked() {
                let (tx, rx) = channel();
                let s = self.s.clone();
                let c = ctx.clone();
                self.claude_test = "Asking Claude Code…".into();
                std::thread::spawn(move || {
                    let r = claude::run(&s, "Reply with exactly: FactForge OK", "", std::time::Duration::from_secs(120));
                    let _ = tx.send(match r { Ok(t) => format!("{} {}", icons::OK, t.trim()), Err(e) => format!("{} {e:#}", icons::ERROR) });
                    c.request_repaint();
                });
                self.claude_test_rx = Some(rx);
            }
            ui.label(&self.claude_test);
        });
    }

    fn ui_help(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Setup (once)");
            ui.label(HELP);
        });
    }
}

const HELP: &str = "1. Settings → “Download tools”. This fetches ffmpeg (video encoding) and the free Piper voice.

2. Install Claude Code on this PC and log in with your Claude Max account:
   • Install from https://claude.com/claude-code (or: npm install -g @anthropic-ai/claude-code).
   • Open a terminal, run `claude`, and log in with your Claude account. Make sure no ANTHROPIC_API_KEY environment variable is set, otherwise it bills the API instead of your plan.
   • Settings → “Test Claude Code” should answer “FactForge OK”.
   Background (`claude -p`) use on Pro/Max draws on the plan's monthly Agent SDK allowance.

3. Higgsfield voice (optional): add the Higgsfield connector to Claude Code once, e.g.
   claude mcp add --transport http --scope user higgsfield https://mcp.higgsfield.ai/mcp
   then run `claude`, type /mcp and log in to Higgsfield. The server name must match Settings (default “higgsfield”).
   Each video uses about 1.4 Higgsfield credits from your plan.

4. TikTok posting (official API):
   • Create a developer account and an app at https://developers.tiktok.com.
   • Add the products “Login Kit” (Desktop) and “Content Posting API” with Direct Post enabled; request scopes user.info.basic and video.publish.
   • Register the redirect URI shown in Settings (http://localhost:3455/callback/).
   • Paste the Client key and Client secret into Settings.
   • Until TikTok audits your app, posts can only be private (“Only me”) and your account must be set to private while posting. Apply for the audit in the developer portal to post publicly.
   • TikTok requires you to review every post: choose who can view it, check the description and press Post. About 15 posts per day per account at most.

Daily automation: on the Create tab tick “Make one video every day at …”. FactForge must be open (it can sit in the background). New videos wait in the Library for your Review & Post.

Files: every video folder has video.mp4, cover.png, plan.json (fact, sources, script) and meta.json.";

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.auto_daily(&ctx);
        if self.running() || self.tt_busy || self.tools_rx.is_some() || self.claude_test_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else if self.s.auto_daily {
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
        }
        egui::Panel::left("nav").exact_size(170.0).show(ui, |ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("FactForge").size(22.0).strong().color(Color32::from_rgb(255, 214, 64)));
            ui.label(RichText::new("world facts → TikTok").small());
            ui.add_space(14.0);
            for (t, name) in [(Tab::Create, format!("{}  Create", icons::CREATE)), (Tab::Library, format!("{}  Library", icons::LIBRARY)), (Tab::Post, format!("{}  Review & Post", icons::SEND)), (Tab::Settings, format!("{}  Settings", icons::SETTINGS)), (Tab::Help, format!("{}  Help", icons::HELP))] {
                if ui.selectable_label(self.tab == t, RichText::new(name).size(16.0)).clicked() {
                    self.tab = t;
                    if t == Tab::Library {
                        self.lib = pipeline::library(&self.s.output_dir());
                    }
                }
                ui.add_space(4.0);
            }
            if self.running() {
                ui.add_space(20.0);
                ui.spinner();
                ui.label("building a video…");
            }
        });
        egui::CentralPanel::default_margins().show(ui, |ui| match self.tab {
            Tab::Create => self.ui_create(ui),
            Tab::Library => self.ui_library(ui),
            Tab::Post => self.ui_post(ui),
            Tab::Settings => self.ui_settings(ui),
            Tab::Help => self.ui_help(ui),
        });
    }
}

/// Headless mode for testing: `factforge --render plan.json <free|higgsfield> <out_dir>`
fn cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("--render") {
        return None;
    }
    let plan_text = std::fs::read_to_string(args.get(2)?).ok()?;
    let plan = match plan::Plan::parse_from_text(&plan_text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("bad plan: {e:#}");
            return Some(2);
        }
    };
    let voice = if args.get(3).map(String::as_str) == Some("higgsfield") { VoiceMode::Higgsfield } else { VoiceMode::Free };
    let out = PathBuf::from(args.get(4).cloned().unwrap_or_else(|| ".".into()));
    let mut s = Settings::load();
    if let Ok(v) = std::env::var("FACTFORGE_PIPER") { s.piper_path = v; }
    if let Ok(v) = std::env::var("FACTFORGE_PIPER_MODEL") { s.piper_model = v; }
    if let Ok(v) = std::env::var("FACTFORGE_PIPER_ARGS") { s.piper_args = v; }
    let (tx, rx) = channel();
    let job = pipeline::Job { settings: s, topic: None, voice, plan: Some(plan), out_root: out };
    let h = std::thread::spawn(move || pipeline::run(job, tx, Arc::new(AtomicBool::new(false)), || {}));
    let mut code = 0;
    for ev in rx {
        match ev {
            Event::Log(m) => println!("{m}"),
            Event::Done(d) => println!("DONE {}", d.display()),
            Event::Failed(e) => {
                eprintln!("FAILED {e}");
                code = 1;
            }
            _ => {}
        }
    }
    let _ = h.join();
    Some(code)
}

fn main() -> eframe::Result {
    if let Some(code) = cli() {
        std::process::exit(code);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180.0, 860.0]).with_min_inner_size([900.0, 640.0]).with_title("FactForge"),
        ..Default::default()
    };
    eframe::run_native("FactForge", options, Box::new(|cc| {
        theme::install(&cc.egui_ctx);
        Ok(Box::new(App::new()))
    }))
}
