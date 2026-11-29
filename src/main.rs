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
mod update;
mod voice;

use config::{Settings, VoiceMode};
use eframe::egui::{self, Color32, Frame, Margin, RichText};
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

enum UpMsg {
    Found(Result<Option<update::Release>, String>),
    Progress(f32),
    Installed(Result<PathBuf, String>),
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
    /// Windows 11 Acrylic backdrop is active (window background is transparent).
    glass: bool,
    /// Width of the tab pill last frame, used to centre it.
    pill_w: f32,
    // self-update
    update: Option<update::Release>,
    update_rx: Option<Receiver<UpMsg>>,
    update_status: String,
    update_prog: f32,
    update_later: bool,
}

impl App {
    fn new(glass: bool) -> App {
        let s = Settings::load();
        let lib = pipeline::library(&s.output_dir());
        // Dev aid for screenshots: FACTFORGE_TAB=library|post|settings|help opens that tab.
        let tab = match std::env::var("FACTFORGE_TAB").as_deref() {
            Ok("library") => Tab::Library,
            Ok("post") => Tab::Post,
            Ok("settings") => Tab::Settings,
            Ok("help") => Tab::Help,
            _ => Tab::Create,
        };
        App {
            s,
            tab,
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
            glass,
            pill_w: 560.0,
            update: None,
            update_rx: None,
            update_status: String::new(),
            update_prog: 0.0,
            update_later: false,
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
        if let Some(rx) = &self.update_rx {
            let mut done = false;
            while let Ok(m) = rx.try_recv() {
                match m {
                    UpMsg::Found(Ok(r)) => {
                        self.update = r;
                        done = true;
                    }
                    UpMsg::Found(Err(e)) => {
                        self.log.push(format!("Update check failed: {e}"));
                        done = true;
                    }
                    UpMsg::Progress(p) => self.update_prog = p,
                    UpMsg::Installed(Ok(exe)) => {
                        // New exe is in place: start it and close this one.
                        match std::process::Command::new(&exe).spawn() {
                            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                            Err(e) => self.update_status = format!("{} Updated, but could not restart: {e}. Please start FactForge again.", icons::WARN),
                        }
                        done = true;
                    }
                    UpMsg::Installed(Err(e)) => {
                        self.update_status = format!("{} {e}", icons::ERROR);
                        done = true;
                    }
                }
            }
            if done {
                self.update_rx = None;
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

    /// Background update work: `None` = check GitHub, `Some(r)` = install release `r`.
    fn update_spawn(&mut self, ctx: &egui::Context, install: Option<update::Release>) {
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let msg = match install {
                None => UpMsg::Found(update::check().map_err(|e| format!("{e:#}"))),
                Some(r) => {
                    let (tx2, c2) = (tx.clone(), c.clone());
                    let res = update::install(&r, &move |p| {
                        let _ = tx2.send(UpMsg::Progress(p));
                        c2.request_repaint();
                    });
                    UpMsg::Installed(res.map_err(|e| format!("{e:#}")))
                }
            };
            let _ = tx.send(msg);
            c.request_repaint();
        });
        self.update_rx = Some(rx);
    }

    /// "New version" banner under the tab bar.
    fn ui_update(&mut self, ui: &mut egui::Ui) {
        let Some(r) = self.update.clone() else { return };
        let ctx = ui.ctx().clone();
        let installing = self.update_rx.is_some();
        theme::card_with(ui, Margin::symmetric(18, 12), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icons::SPARKLES).size(20.0).color(theme::ACCENT));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(format!("FactForge {} is available", r.version)).family(theme::semibold()).size(15.5).color(theme::TEXT));
                    let first = r.notes.lines().find(|l| !l.trim().is_empty()).unwrap_or("A new version is ready to install.");
                    let status = if self.update_status.is_empty() { first.trim_start_matches(['#', '-', '*', ' ']).to_string() } else { self.update_status.clone() };
                    ui.label(RichText::new(status).small().color(theme::DIM));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if installing {
                        ui.add(egui::ProgressBar::new(self.update_prog).desired_width(120.0).desired_height(6.0).fill(theme::ACCENT.gamma_multiply(0.85)).corner_radius(255));
                        ui.label(RichText::new(format!("Downloading… {:.0}%", self.update_prog * 100.0)).color(theme::DIM));
                        return;
                    }
                    if ui.add(egui::Button::new("Later").corner_radius(255).min_size(egui::vec2(0.0, 36.0))).clicked() {
                        self.update_later = true;
                    }
                    let b = ui.add_enabled(!self.running(), theme::primary(format!("{}  Update and restart", icons::DOWNLOAD)));
                    if b.on_disabled_hover_text("Wait until the current video is finished").clicked() {
                        self.update_status.clear();
                        self.update_prog = 0.0;
                        self.update_spawn(&ctx, Some(r.clone()));
                    }
                });
            });
        });
    }

    // ------------------------------------------------------------------ tabs
    fn set_tab(&mut self, t: Tab) {
        self.tab = t;
        if t == Tab::Library {
            self.lib = pipeline::library(&self.s.output_dir());
        }
    }

    /// Top bar: wordmark on the left, centred glass pill with the tabs, status on the right.
    fn ui_bar(&mut self, ui: &mut egui::Ui, on_edge: bool) {
        // Whole bar drags the window (added first, so the buttons on top of it win).
        let maxed = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let drag = ui.interact(ui.max_rect().expand(12.0), egui::Id::unique("drag"), egui::Sense::click_and_drag());
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
        } else if drag.is_pointer_button_down_on() && !on_edge {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let row = ui
            .horizontal(|ui| {
                ui.set_min_height(46.0);
                ui.label(RichText::new("FactForge").family(theme::semibold()).size(19.0).color(theme::ACCENT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if theme::caption_button(ui, 3).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if theme::caption_button(ui, if maxed { 2 } else { 1 }).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
                    }
                    if theme::caption_button(ui, 0).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    ui.add_space(10.0);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).small().color(theme::DIM));
                    if self.running() {
                        ui.label(RichText::new("Building a video…").color(theme::DIM));
                        ui.spinner();
                    }
                });
            })
            .response
            .rect;
        // The pill is centred on the whole window using its width from the previous frame.
        let rect = egui::Rect::from_center_size(row.center(), egui::vec2(self.pill_w, row.height()));
        let pill = ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            theme::pill(ui, |ui| {
                for (t, icon, name) in [
                    (Tab::Create, icons::CREATE, "Create"),
                    (Tab::Library, icons::LIBRARY, "Library"),
                    (Tab::Post, icons::SEND, "Review & Post"),
                    (Tab::Settings, icons::SETTINGS, "Settings"),
                    (Tab::Help, icons::HELP, "Help"),
                ] {
                    if theme::segment(ui, self.tab == t, format!("{icon}  {name}")).clicked() {
                        self.set_tab(t);
                    }
                }
            })
            .response
            .rect
        });
        let w = pill.inner.width();
        if (w - self.pill_w).abs() > 0.5 {
            self.pill_w = w;
            ui.ctx().request_repaint();
        }
    }

    fn ui_create(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Preview card on the right, sized so a 9:16 frame fills the height.
        let img_h = (ui.available_height() - 92.0).max(260.0);
        let img = egui::vec2(img_h * 9.0 / 16.0, img_h);
        egui::Panel::right("preview")
            .resizable(false)
            .exact_size(img.x + 40.0 + 20.0)
            .frame(Frame::NONE.inner_margin(Margin { left: 20, ..Default::default() }))
            .show_separator_line(false)
            .show(ui, |ui| {
                theme::card(ui, |ui| {
                    theme::title(ui, icons::FILM, "Live preview");
                    match &self.preview {
                        Some(t) => {
                            ui.add(egui::Image::new(t).fit_to_exact_size(img).corner_radius(14));
                        }
                        None => {
                            let (r, _) = ui.allocate_exact_size(img, egui::Sense::hover());
                            ui.painter().rect_filled(r, 14.0, Color32::from_black_alpha(70));
                            ui.painter().text(r.center() - egui::vec2(0.0, 22.0), egui::Align2::CENTER_CENTER, icons::FILM, egui::FontId::proportional(30.0), theme::DIM);
                            ui.painter().text(
                                r.center() + egui::vec2(0.0, 18.0),
                                egui::Align2::CENTER_CENTER,
                                "Frames appear here\nwhile the video is built",
                                egui::FontId::proportional(14.0),
                                theme::DIM,
                            );
                        }
                    }
                });
            });

        theme::card(ui, |ui| {
            theme::title(ui, icons::SPARKLES, "New video");
            ui.label(RichText::new("Topic (optional — leave empty and Claude picks a fresh world fact)").color(theme::DIM));
            ui.add(
                egui::TextEdit::singleline(&mut self.topic)
                    .hint_text("e.g. Japan, volcanoes, the Sahara")
                    .desired_width(f32::INFINITY)
                    .margin(egui::vec2(12.0, 9.0)),
            );
            ui.horizontal(|ui| {
                ui.set_min_height(42.0); // row as tall as the pill, so the label centres on it
                ui.label(RichText::new("Voice").color(theme::DIM));
                theme::pill(ui, |ui| {
                    for (m, name) in [(VoiceMode::Free, "Free (Piper, offline)"), (VoiceMode::Higgsfield, "Higgsfield (≈1.4 credits)")] {
                        if theme::segment(ui, self.s.voice_mode == m, name).clicked() {
                            self.s.voice_mode = m;
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.running(), theme::primary(format!("{}  Generate video", icons::PLAY))).clicked() {
                    self.s.save();
                    self.start_job(&ctx);
                }
                if self.running()
                    && ui.add(egui::Button::new(format!("{}  Stop", icons::STOP)).corner_radius(255).min_size(egui::vec2(0.0, 40.0))).clicked()
                {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            });
            ui.horizontal(|ui| {
                if ui.checkbox(&mut self.s.auto_daily, "Make one video every day at").changed() {
                    self.s.save();
                }
                if ui.add(egui::TextEdit::singleline(&mut self.s.auto_time).desired_width(64.0)).lost_focus() {
                    self.s.save();
                }
                ui.label(RichText::new("(while FactForge is open)").color(theme::DIM));
            });
        });
        ui.add_space(16.0);
        theme::card(ui, |ui| {
            ui.set_min_height(ui.available_height() - 40.0);
            theme::title(ui, icons::BUSY, "Progress");
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, name) in STAGES.iter().enumerate() {
                let p = self.stages[i];
                let active = self.running() && p < 1.0 && (i == 0 || self.stages[i - 1] >= 1.0);
                let (icon, color) = if p >= 1.0 { (icons::OK, theme::GOOD) } else if active { (icons::BUSY, theme::ACCENT) } else { (icons::PENDING, theme::DIM) };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon).size(16.0).color(color));
                    ui.label(RichText::new(*name).color(if p >= 1.0 || active { theme::TEXT } else { theme::DIM }));
                    if i == 2 && p > 0.0 && p < 1.0 {
                        ui.add(egui::ProgressBar::new(p).show_percentage().fill(theme::ACCENT.gamma_multiply(0.85)).corner_radius(255).desired_height(16.0));
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                for l in &self.log {
                    ui.label(RichText::new(l).monospace().color(theme::DIM));
                }
            });
        });
    }

    fn ui_library(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.heading("Library");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(format!("{}  Open folder", icons::FOLDER)).clicked() {
                    let _ = open::that(self.s.output_dir());
                }
                if ui.button(format!("{}  Refresh", icons::REFRESH)).clicked() {
                    self.lib = pipeline::library(&self.s.output_dir());
                }
            });
        });
        ui.add_space(6.0);
        let mut pick: Option<PathBuf> = None;
        theme::scroll(ui, |ui| {
            if self.lib.is_empty() {
                theme::card(ui, |ui| {
                    ui.label(RichText::new(format!("{}  No videos yet. Make one on the Create tab.", icons::FILM)).color(theme::DIM));
                });
            }
            for (dir, m) in &self.lib {
                theme::card_with(ui, Margin::symmetric(18, 14), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icons::FILM).size(22.0).color(theme::DIM));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(&m.title).family(theme::semibold()).size(15.5).color(theme::TEXT));
                            ui.label(RichText::new(format!("{} · {:.0}s · {} voice", m.created, m.duration, m.voice)).small().color(theme::DIM));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(format!("{}  Review & Post", icons::SEND)).corner_radius(255)).clicked() {
                                pick = Some(dir.clone());
                            }
                            if ui.add(egui::Button::new(format!("{}  Play", icons::PLAY)).corner_radius(255)).clicked() {
                                let _ = open::that(dir.join("video.mp4"));
                            }
                            let (txt, col) = if m.posted { (format!("{}  Posted ({})", icons::OK, m.post_status), theme::GOOD) } else { ("Not posted".into(), theme::DIM) };
                            ui.label(RichText::new(txt).small().color(col));
                        });
                    });
                });
                ui.add_space(8.0);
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
        ui.add_space(4.0);
        let connected = tiktok::load_token().is_some();
        theme::card_with(ui, Margin::symmetric(18, 12), |ui| {
            ui.horizontal(|ui| {
                if connected {
                    ui.label(RichText::new(format!("{}  TikTok account connected", icons::OK)).color(theme::GOOD));
                    if ui.add_enabled(!self.tt_busy, egui::Button::new(format!("{}  Load account", icons::USER)).corner_radius(255)).clicked() {
                        self.tt_spawn(&ctx, |s, tx| {
                            let _ = tx.send(TtMsg::Creator(tiktok::creator_info(s).map_err(|e| format!("{e:#}"))));
                        });
                    }
                    if ui.add(egui::Button::new("Disconnect").corner_radius(255)).clicked() {
                        tiktok::disconnect();
                        self.creator = None;
                    }
                } else if ui.add_enabled(!self.tt_busy, egui::Button::new(format!("{}  Connect TikTok account", icons::USER)).corner_radius(255)).clicked() {
                    self.tt_spawn(&ctx, |s, tx| {
                        let r = tiktok::connect(s).map(|_| ()).map_err(|e| format!("{e:#}"));
                        let _ = tx.send(TtMsg::Connected(r));
                    });
                }
                if !self.tt_status.is_empty() {
                    ui.label(RichText::new(&self.tt_status).color(theme::DIM));
                }
            });
        });
        ui.add_space(14.0);
        let Some(dir) = self.sel.clone() else {
            theme::card(ui, |ui| {
                ui.label(RichText::new(format!("{}  Pick a video in the Library first.", icons::LIBRARY)).color(theme::DIM));
            });
            return;
        };
        let meta = self.lib.iter().find(|(p, _)| *p == dir).map(|(_, m)| m.clone()).unwrap_or_default();
        egui::Panel::left("cover")
            .resizable(false)
            .exact_size(270.0 + 40.0 + 20.0)
            .frame(Frame::NONE.inner_margin(Margin { right: 20, ..Default::default() }))
            .show_separator_line(false)
            .show(ui, |ui| {
                theme::card(ui, |ui| {
                    if let Some(t) = &self.cover {
                        ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(270.0, 480.0)).corner_radius(14));
                    }
                    ui.vertical_centered(|ui| {
                        if ui.add(egui::Button::new(format!("{}  Watch the full video", icons::PLAY)).corner_radius(255)).clicked() {
                            let _ = open::that(dir.join("video.mp4"));
                        }
                    });
                });
            });

        theme::scroll(ui, |ui| {
            theme::card(ui, |ui| {
                ui.label(RichText::new(&meta.title).family(theme::semibold()).size(19.0).color(theme::TEXT));
                if let Some(c) = &self.creator {
                    ui.label(RichText::new(format!("{}  Account: {} (@{})", icons::USER, c.nickname, c.username)).color(theme::DIM));
                    if c.max_duration_sec > 0 && meta.duration > c.max_duration_sec as f64 {
                        ui.colored_label(theme::BAD, format!("{}  This video is longer than your account allows ({} s).", icons::WARN, c.max_duration_sec));
                    }
                } else if connected {
                    ui.label(RichText::new("Press “Load account” to see who you are posting as.").color(theme::DIM));
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Description").color(theme::DIM));
                ui.add(egui::TextEdit::multiline(&mut self.post_text).desired_rows(5).desired_width(f32::INFINITY).margin(egui::vec2(12.0, 10.0)));
                ui.label(RichText::new(format!("{}/2200", self.post_text.encode_utf16().count())).small().color(theme::DIM));
                ui.add_space(6.0);
                let opts: Vec<String> = self.creator.as_ref().map(|c| c.privacy_options.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label("Who can view this video");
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
                ui.separator();
                let consent = if self.brand_paid {
                    "By posting, you agree to TikTok's Branded Content Policy and Music Usage Confirmation."
                } else {
                    "By posting, you agree to TikTok's Music Usage Confirmation."
                };
                ui.label(RichText::new(consent).color(theme::DIM));
                ui.hyperlink_to("Music Usage Confirmation", "https://www.tiktok.com/legal/page/global/music-usage-confirmation/en");
                ui.add_space(6.0);
                let disclose_ok = !self.disclose || self.brand_own || self.brand_paid;
                let can_post = connected && self.creator.is_some() && self.privacy.is_some() && disclose_ok && !self.tt_busy && !meta.posted;
                ui.horizontal(|ui| {
                    if ui.add_enabled(can_post, theme::primary(format!("{}  Post to TikTok", icons::UPLOAD))).clicked() {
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
                    if meta.posted
                        && !meta.publish_id.is_empty()
                        && ui.add_enabled(!self.tt_busy, egui::Button::new(format!("{}  Check status", icons::REFRESH)).corner_radius(255)).clicked()
                    {
                        let id = meta.publish_id.clone();
                        self.tt_spawn(&ctx, move |s, tx| {
                            let _ = tx.send(TtMsg::Status(tiktok::status(s, &id).map_err(|e| format!("{e:#}"))));
                        });
                    }
                });
                if self.tt_busy && self.upload > 0.0 && self.upload < 1.0 {
                    ui.add(egui::ProgressBar::new(self.upload).show_percentage().fill(theme::ACCENT.gamma_multiply(0.85)).corner_radius(255));
                }
                let note = if meta.posted {
                    "This video has already been sent to TikTok."
                } else if !connected || self.creator.is_none() {
                    "Connect your account and load it to post."
                } else if self.privacy.is_none() {
                    "Choose who can view the video to enable posting."
                } else {
                    ""
                };
                if !note.is_empty() {
                    ui.label(RichText::new(note).small().color(theme::DIM));
                }
            });
        });
    }

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut changed = false;
        theme::scroll(ui, |ui| {
            ui.heading("Settings");
            ui.add_space(4.0);
            theme::card(ui, |ui| {
                theme::title(ui, icons::SPARKLES, "Claude Code");
                grid(ui, "g_claude", |ui| {
                    changed |= field(ui, "Claude Code command", &mut self.s.claude_cmd, "claude");
                    changed |= field(ui, "Claude model (optional)", &mut self.s.claude_model, "opus / sonnet — empty = default");
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.claude_test_rx.is_none(), egui::Button::new("Test Claude Code").corner_radius(255)).clicked() {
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
            });
            ui.add_space(14.0);
            theme::card(ui, |ui| {
                theme::title(ui, icons::USER, "Voice");
                grid(ui, "g_voice", |ui| {
                    changed |= field(ui, "Higgsfield server name", &mut self.s.higgsfield_server, "higgsfield");
                    changed |= field(ui, "Higgsfield voice id", &mut self.s.higgsfield_voice_id, "");
                    changed |= field(ui, "Piper path (optional)", &mut self.s.piper_path, "auto");
                    changed |= field(ui, "Piper voice model (optional)", &mut self.s.piper_model, "auto (en_US ryan)");
                    changed |= field(ui, "Piper extra arguments", &mut self.s.piper_args, "");
                });
            });
            ui.add_space(14.0);
            theme::card(ui, |ui| {
                theme::title(ui, icons::FILM, "Video");
                grid(ui, "g_video", |ui| {
                    changed |= field(ui, "Series name", &mut self.s.series_name, "WORLD FACT");
                    changed |= field(ui, "Output folder", &mut self.s.output_dir, "");
                    changed |= field(ui, "ffmpeg path (optional)", &mut self.s.ffmpeg_path, "auto");
                    ui.label(RichText::new("Next video number").color(theme::DIM));
                    changed |= ui.add(egui::DragValue::new(&mut self.s.fact_counter).range(1..=100000)).changed();
                    ui.end_row();
                });
            });
            ui.add_space(14.0);
            theme::card(ui, |ui| {
                theme::title(ui, icons::SEND, "TikTok");
                grid(ui, "g_tiktok", |ui| {
                    changed |= field(ui, "TikTok client key", &mut self.s.tiktok_client_key, "from developers.tiktok.com");
                    ui.label(RichText::new("TikTok client secret").color(theme::DIM));
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.s.tiktok_client_secret).password(true).desired_width(FIELD_W)).changed();
                    ui.end_row();
                    ui.label(RichText::new("TikTok redirect port").color(theme::DIM));
                    changed |= ui.add(egui::DragValue::new(&mut self.s.tiktok_port).range(1024..=65535)).changed();
                    ui.end_row();
                });
                ui.label(RichText::new(format!("Redirect URI to register on TikTok: http://localhost:{}/callback/", self.s.tiktok_port)).small().color(theme::DIM));
            });
            ui.add_space(14.0);
            theme::card(ui, |ui| {
                theme::title(ui, icons::DOWNLOAD, "Tools");
                ui.horizontal(|ui| {
                    let busy = self.tools_rx.is_some();
                    if ui.add_enabled(!busy, egui::Button::new(format!("{}  Download tools (ffmpeg + free voice)", icons::DOWNLOAD)).corner_radius(255)).clicked() {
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
                    let state = |ok: bool| if ok { RichText::new(format!("{} ready", icons::OK)).color(theme::GOOD) } else { RichText::new("missing").color(theme::BAD) };
                    ui.label(RichText::new("ffmpeg").color(theme::DIM));
                    ui.label(state(tools::ffmpeg_ready()));
                    ui.label(RichText::new("· free voice").color(theme::DIM));
                    ui.label(state(tools::piper_ready()));
                });
                if !self.tools_status.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(&self.tools_status);
                        if self.tools_rx.is_some() {
                            ui.add(egui::ProgressBar::new(self.tools_prog).show_percentage().desired_width(200.0).fill(theme::ACCENT.gamma_multiply(0.85)).corner_radius(255));
                        }
                    });
                }
            });
        });
        if changed {
            self.s.save();
        }
    }

    fn ui_help(&mut self, ui: &mut egui::Ui) {
        theme::scroll(ui, |ui| {
            ui.heading("Help");
            ui.add_space(4.0);
            theme::card(ui, |ui| {
                theme::title(ui, icons::HELP, "Setup (once)");
                ui.label(HELP);
            });
        });
    }
}

const FIELD_W: f32 = 440.0;

/// Two-column settings grid: dim labels on the left, inputs on the right.
fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).spacing([18.0, 10.0]).min_col_width(200.0).show(ui, add);
}

fn field(ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str) -> bool {
    ui.label(RichText::new(label).color(theme::DIM));
    let changed = ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(FIELD_W)).changed();
    ui.end_row();
    changed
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
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Fully transparent so the Acrylic backdrop shows through.
        if self.glass { [0.0; 4] } else { theme::SOLID_BG.to_normalized_gamma_f32() }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let on_edge = resize_edges(ui);
        self.poll(&ctx);
        self.auto_daily(&ctx);
        if self.running() || self.tt_busy || self.tools_rx.is_some() || self.claude_test_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else if self.s.auto_daily {
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
        }
        ui.painter().rect_filled(ui.max_rect(), 0.0, if self.glass { theme::GLASS_TINT } else { theme::SOLID_BG });
        egui::Panel::top("bar")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin { left: 24, right: 8, top: 8, bottom: 4 }))
            .show(ui, |ui| self.ui_bar(ui, on_edge));
        if self.update.is_some() && !self.update_later {
            egui::Panel::top("update")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE.inner_margin(Margin { left: 24, right: 24, top: 12, bottom: 0 }))
                .show(ui, |ui| self.ui_update(ui));
        }
        egui::CentralPanel::default_margins().frame(Frame::NONE.inner_margin(Margin::same(24))).show(ui, |ui| match self.tab {
            Tab::Create => self.ui_create(ui),
            Tab::Library => self.ui_library(ui),
            Tab::Post => self.ui_post(ui),
            Tab::Settings => self.ui_settings(ui),
            Tab::Help => self.ui_help(ui),
        });
    }
}

/// Borderless window: 6 px bands on the edges and corners start a native resize.
fn resize_edges(ui: &mut egui::Ui) -> bool {
    use egui::{CursorIcon as C, ResizeDirection as D};
    if ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return false;
    }
    let r = ui.ctx().viewport_rect();
    let (b, k) = (6.0, 10.0); // edge band, corner size
    let e = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    // Corners first, so they win over the edge bands they overlap.
    for (rect, dir, cur) in [
        (e(r.left(), r.top(), r.left() + k, r.top() + k), D::NorthWest, C::ResizeNorthWest),
        (e(r.right() - k, r.top(), r.right(), r.top() + k), D::NorthEast, C::ResizeNorthEast),
        (e(r.left(), r.bottom() - k, r.left() + k, r.bottom()), D::SouthWest, C::ResizeSouthWest),
        (e(r.right() - k, r.bottom() - k, r.right(), r.bottom()), D::SouthEast, C::ResizeSouthEast),
        (e(r.left(), r.top(), r.right(), r.top() + b), D::North, C::ResizeNorth),
        (e(r.left(), r.bottom() - b, r.right(), r.bottom()), D::South, C::ResizeSouth),
        (e(r.left(), r.top(), r.left() + b, r.bottom()), D::West, C::ResizeWest),
        (e(r.right() - b, r.top(), r.right(), r.bottom()), D::East, C::ResizeEast),
    ] {
        if ui.rect_contains_pointer(rect) {
            ui.ctx().set_cursor_icon(cur);
            if ui.input(|i| i.pointer.primary_pressed()) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
            return true;
        }
    }
    false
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
        viewport: egui::ViewportBuilder::default().with_inner_size([1200.0, 860.0])
            .with_min_inner_size([960.0, 680.0])
            .with_title("FactForge")
            .with_decorations(false) // own glass title bar, see ui_bar
            .with_transparent(true),
        ..Default::default()
    };
    eframe::run_native("FactForge", options, Box::new(|cc| {
        theme::install(&cc.egui_ctx);
        let mut app = App::new(theme::backdrop(cc));
        update::cleanup();
        app.update_spawn(&cc.egui_ctx, None);
        if app.tab == Tab::Post {
            // FACTFORGE_TAB=post: open the newest video, for screenshots.
            if let Some(d) = app.lib.first().map(|(d, _)| d.clone()) {
                app.select(&cc.egui_ctx, d);
            }
        }
        Ok(Box::new(app))
    }))
}
