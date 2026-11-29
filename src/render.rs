//! The animation engine: turns a plan + voice timings into 1080x1920 frames.
//! Everything is vector-drawn with tiny-skia; motion is keyed to the voice.
use crate::geo::{self, Proj};
use crate::plan::{CompareItem, Plan, Scene};
use crate::text::{self, fonts};
use ab_glyph::FontRef;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point, RadialGradient, Rect,
    Shader, SpreadMode, Stroke, Transform,
};

pub const W: u32 = 1080;
pub const H: u32 = 1920;
pub const FPS: u32 = 30;
const STAGE_Y: f32 = 1010.0;
const TAIL: f64 = 1.6; // seconds after the last word

type Rgb = (u8, u8, u8);
const BG_TOP: Rgb = (8, 14, 34);
const BG_BOT: Rgb = (18, 30, 62);
const ACCENT: Rgb = (255, 214, 64);
const CYAN: Rgb = (110, 200, 255);
const WHITE: Rgb = (245, 247, 252);
const RED: Rgb = (255, 92, 92);
const LAND: Rgb = (30, 46, 86);
const LAND_EDGE: Rgb = (72, 104, 168);
const HL_TOP: Rgb = (246, 186, 96);
const HL_BOT: Rgb = (214, 124, 52);
const HL_EDGE: Rgb = (255, 236, 200);
const BAR_COLORS: [Rgb; 4] = [ACCENT, CYAN, (246, 160, 90), (255, 120, 170)];

// ------------------------------------------------------------------ easing
fn clamp01(x: f64) -> f64 {
    x.clamp(0.0, 1.0)
}
fn ease(t: f64) -> f64 {
    let t = clamp01(t);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}
fn ease_out(t: f64) -> f64 {
    1.0 - (1.0 - clamp01(t)).powi(3)
}
fn back_out(t: f64) -> f64 {
    let s = 1.6;
    let t = clamp01(t) - 1.0;
    t * t * ((s + 1.0) * t + s) + 1.0
}
fn prog(t: f64, start: f64, dur: f64) -> f64 {
    if dur <= 0.0 { if t >= start { 1.0 } else { 0.0 } } else { clamp01((t - start) / dur) }
}
fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

// ------------------------------------------------------------------ paint helpers
fn color(c: Rgb, a: f64) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, (a.clamp(0.0, 1.0) * 255.0) as u8)
}
fn solid(c: Rgb, a: f64) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(c, a));
    p.anti_alias = true;
    p
}
fn fill(pix: &mut Pixmap, path: &Path, paint: &Paint, tr: Transform) {
    pix.fill_path(path, paint, FillRule::Winding, tr, None);
}
fn stroke(pix: &mut Pixmap, path: &Path, paint: &Paint, width: f32, tr: Transform) {
    let mut s = Stroke::default();
    s.width = width;
    s.line_cap = tiny_skia::LineCap::Round;
    s.line_join = tiny_skia::LineJoin::Round;
    pix.stroke_path(path, paint, &s, tr, None);
}
fn circle(x: f32, y: f32, r: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, r.max(0.01))
}
fn line(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    pb.finish()
}
fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = 0.5523 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Draw centred text with an optional dark outline, scaled `k` around its centre.
#[allow(clippy::too_many_arguments)]
fn text_c(pix: &mut Pixmap, font: &FontRef<'static>, s: &str, size: f32, cx: f32, baseline: f32, c: Rgb, a: f64, outline: f32, k: f32) {
    if a <= 0.0 || s.is_empty() {
        return;
    }
    let w = text::width(font, s, size);
    if let Some(p) = text::path(font, s, size, -w / 2.0, size * 0.36) {
        let tr = Transform::from_translate(cx, baseline - size * 0.36).pre_scale(k, k);
        if outline > 0.0 {
            stroke(pix, &p, &solid((0, 0, 0), a * 0.9), outline, tr);
        }
        fill(pix, &p, &solid(c, a), tr);
    }
}

/// Text with its baseline at y; `anchor` 0 = left edge at x, 1 = right edge at x.
#[allow(clippy::too_many_arguments)]
fn text_at(pix: &mut Pixmap, font: &FontRef<'static>, s: &str, size: f32, x: f32, y: f32, anchor: f32, c: Rgb, a: f64) {
    if a <= 0.0 || s.is_empty() {
        return;
    }
    let w = text::width(font, s, size);
    if let Some(p) = text::path(font, s, size, x - w * anchor, y) {
        stroke(pix, &p, &solid((0, 0, 0), a * 0.9), 8.0, Transform::identity());
        fill(pix, &p, &solid(c, a), Transform::identity());
    }
}

fn pill(pix: &mut Pixmap, s: &str, size: f32, cx: f32, cy: f32, fg: Rgb, bg: Rgb, a: f64, k: f32) {
    if a <= 0.0 {
        return;
    }
    let f = &fonts().bold;
    let w = text::width(f, s, size) + 56.0;
    let h = size + 34.0;
    if let Some(r) = round_rect(-w / 2.0, -h / 2.0, w, h, h / 2.0) {
        fill(pix, &r, &solid(bg, a), Transform::from_translate(cx, cy).pre_scale(k, k));
    }
    text_c(pix, f, s, size, cx, cy + size * 0.36, fg, a, 0.0, k);
}

fn fmt_num(v: f64, decimals: bool) -> String {
    let neg = v < 0.0;
    let v = v.abs();
    let r = if decimals { (v * 10.0).round() / 10.0 } else { v.round() };
    let int = r.trunc() as u64;
    let s = int.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if decimals {
        out.push('.');
        out.push_str(&(((r.fract() * 10.0).round() as u64) % 10).to_string());
    }
    if neg { format!("-{out}") } else { out }
}

fn has_decimals(v: f64) -> bool {
    (v - v.round()).abs() > 1e-6 && v.abs() < 1000.0
}

// ------------------------------------------------------------------ model
struct Shape {
    iso: String,
    path: Path,
    bbox: (f32, f32, f32, f32), // km: minx, miny, maxx, maxy
}

#[derive(Clone, Copy, Debug)]
struct View {
    cx: f64,
    cy: f64,
    s: f64, // px per km
}

#[derive(Clone)]
enum Base {
    Blank,
    Map { iso: String, label: String },
    Pin { iso: String, x: f64, y: f64, label: String },
    Overlay { iso: String, other: Option<String>, circle_km: f64, circle_label: String },
    Compare(Vec<CompareItem>),
    Text(String),
    Outro,
}

struct NumberShow {
    value: f64,
    prefix: String,
    suffix: String,
    label: String,
    approx: bool,
}

struct Seg {
    start: f64,
    end: f64,
    base: Base,
    base_start: f64,
    number: Option<NumberShow>,
    view: View,
}

struct Caption {
    start: f64,
    end: f64,
    words: Vec<String>,
    word_starts: Vec<f64>,
}

pub struct Renderer {
    title_lines: Vec<String>,
    title_size: f32,
    tag: String,
    shapes: Vec<Shape>,
    proj: Proj,
    segs: Vec<Seg>,
    captions: Vec<Caption>,
    stars: Vec<(f32, f32, f32, f32)>,
    craters: Vec<(f32, f32, f32, f32)>,
    pub duration: f64,
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32) / (u32::MAX >> 1) as f32
    }
}

impl Renderer {
    pub fn new(plan: &Plan, timings: &[(f64, f64)], tag: String) -> Renderer {
        // projection around the first country the plan mentions
        let lat0 = plan.countries().first().and_then(|c| geo::find(c)).map(|c| c.center().1).unwrap_or(20.0);
        let proj = Proj::new(lat0);
        let mut shapes = Vec::new();
        for c in geo::countries() {
            let mut pb = PathBuilder::new();
            let (mut a, mut b, mut cc, mut d) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for ring in c.rings() {
                for (i, q) in ring.iter().enumerate() {
                    let (x, y) = proj.p(q[0], q[1]);
                    let (x, y) = (x as f32, y as f32);
                    if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
                    a = a.min(x);
                    b = b.min(y);
                    cc = cc.max(x);
                    d = d.max(y);
                }
                pb.close();
            }
            if let Some(path) = pb.finish() {
                shapes.push(Shape { iso: c.iso.clone(), path, bbox: (a, b, cc, d) });
            }
        }

        let f = &fonts().black;
        let mut title_size = 84.0;
        let title = plan.title.to_uppercase();
        let mut title_lines = text::wrap(f, &title, title_size, 960.0);
        while title_lines.len() > 2 && title_size > 56.0 {
            title_size -= 6.0;
            title_lines = text::wrap(f, &title, title_size, 960.0);
        }

        let mut r = Renderer {
            title_lines,
            title_size,
            tag,
            shapes,
            proj,
            segs: Vec::new(),
            captions: Vec::new(),
            stars: Vec::new(),
            craters: Vec::new(),
            duration: timings.last().map(|t| t.1).unwrap_or(5.0) + TAIL,
        };
        let mut rng = Lcg(7);
        for _ in 0..170 {
            r.stars.push((rng.next() * W as f32, rng.next() * H as f32, 0.8 + rng.next() * 1.8, rng.next() * 6.28));
        }
        for _ in 0..24 {
            let a = rng.next() * 6.283;
            let d = (rng.next() * 0.86).sqrt();
            r.craters.push((d * a.cos(), d * a.sin(), 0.03 + rng.next() * 0.12, 0.25 + rng.next() * 0.35));
        }
        r.build_segments(plan, timings);
        r.build_captions(plan, timings);
        r
    }

    fn country_bbox(&self, iso: &str) -> Option<(f64, f64, f64, f64)> {
        let c = geo::find(iso)?;
        let (a, b, cc, d) = c.bbox();
        let (x0, y0) = self.proj.p(if cc - a > 180.0 { a + 360.0 } else { a }, d);
        let (x1, y1) = self.proj.p(cc, b);
        Some((x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)))
    }

    fn shape(&self, iso: &str) -> Option<&Shape> {
        let c = geo::find(iso)?;
        self.shapes.iter().find(|s| s.iso == c.iso)
    }

    fn fit(b: (f64, f64, f64, f64), box_w: f64, box_h: f64) -> View {
        let w = (b.2 - b.0).max(50.0);
        let h = (b.3 - b.1).max(50.0);
        View { cx: (b.0 + b.2) / 2.0, cy: (b.1 + b.3) / 2.0, s: (box_w / w).min(box_h / h) }
    }

    fn build_segments(&mut self, plan: &Plan, timings: &[(f64, f64)]) {
        let default_view = plan
            .countries()
            .first()
            .and_then(|c| self.country_bbox(c))
            .map(|b| Self::fit(b, 880.0, 820.0))
            .unwrap_or(View { cx: 0.0, cy: -2000.0, s: 0.02 });
        let mut base = Base::Blank;
        let mut base_start = 0.0;
        let mut view = default_view;
        for (i, seg) in plan.segments.iter().enumerate() {
            let (start, end) = timings.get(i).copied().unwrap_or((0.0, 0.0));
            let mut number = None;
            let mut new_base: Option<Base> = None;
            match &seg.scene {
                Scene::Map { country, label } if geo::find(country).is_some() => {
                    new_base = Some(Base::Map { iso: country.clone(), label: label.clone() });
                    if let Some(b) = self.country_bbox(country) {
                        view = Self::fit(b, 880.0, 820.0);
                    }
                }
                Scene::Pin { country, lat, lon, label } => {
                    let (x, y) = self.proj.p(*lon, *lat);
                    new_base = Some(Base::Pin { iso: country.clone(), x, y, label: label.clone() });
                    view = match self.country_bbox(country) {
                        Some(b) => Self::fit(b, 880.0, 820.0),
                        None => View { cx: x, cy: y, s: 0.25 },
                    };
                }
                Scene::Overlay { country, other_country, circle_km, circle_label } if geo::find(country).is_some() => {
                    let other = if geo::find(other_country).is_some() { Some(other_country.clone()) } else { None };
                    let a = self.country_bbox(country).unwrap();
                    let (aw, ah) = (a.2 - a.0, a.3 - a.1);
                    let (bw, bh) = match &other {
                        Some(o) => self.local_size(o),
                        None => (*circle_km, *circle_km),
                    };
                    let (w, h) = (aw.max(bw), ah.max(bh));
                    let cx = (a.0 + a.2) / 2.0;
                    let cy = (a.1 + a.3) / 2.0;
                    view = Self::fit((cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0), 880.0, 620.0);
                    view.cy += 130.0 / view.s; // lift the shapes to leave room for the width bars
                    new_base = Some(Base::Overlay {
                        iso: country.clone(),
                        other,
                        circle_km: circle_km.max(1.0),
                        circle_label: circle_label.clone(),
                    });
                }
                Scene::Number { value, prefix, suffix, label, approx } => {
                    number = Some(NumberShow { value: *value, prefix: prefix.clone(), suffix: suffix.clone(), label: label.clone(), approx: *approx });
                }
                Scene::Compare { items } if !items.is_empty() => new_base = Some(Base::Compare(items.clone())),
                Scene::Text { text } => new_base = Some(Base::Text(text.to_uppercase())),
                Scene::Outro => new_base = Some(Base::Outro),
                _ => {}
            }
            if let Some(b) = new_base {
                base = b;
                base_start = start;
            }
            self.segs.push(Seg { start, end, base: base.clone(), base_start, number, view });
        }
    }

    /// Size (w, h) in km of a country measured in its own local projection.
    fn local_size(&self, iso: &str) -> (f64, f64) {
        let c = match geo::find(iso) { Some(c) => c, None => return (1000.0, 1000.0) };
        let p = Proj::new(c.center().1);
        let (a, b, cc, d) = c.bbox();
        let (x0, y0) = p.p(a, d);
        let (x1, y1) = p.p(cc, b);
        ((x1 - x0).abs(), (y1 - y0).abs())
    }

    /// Path of a country in its own local projection, centred on (0,0) in km.
    fn local_path(&self, iso: &str) -> Option<Path> {
        let c = geo::find(iso)?;
        let (lon_c, lat_c) = c.center();
        let p = Proj::new(lat_c);
        let (ox, oy) = p.p(lon_c, lat_c);
        let mut pb = PathBuilder::new();
        for ring in c.rings() {
            for (i, q) in ring.iter().enumerate() {
                let (x, y) = p.p(q[0], q[1]);
                let (x, y) = ((x - ox) as f32, (y - oy) as f32);
                if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
            }
            pb.close();
        }
        pb.finish()
    }

    fn build_captions(&mut self, plan: &Plan, timings: &[(f64, f64)]) {
        for (i, seg) in plan.segments.iter().enumerate() {
            let (s, e) = match timings.get(i) { Some(t) => *t, None => continue };
            let words: Vec<String> = seg
                .show
                .split_whitespace()
                .map(|w| w.trim_end_matches(['.', ',', ';', ':']).to_string())
                .filter(|w| !w.is_empty())
                .collect();
            if words.is_empty() {
                continue;
            }
            // balanced chunks of at most 4 words / ~24 characters
            let total_len: usize = words.iter().map(|w| w.len() + 1).sum();
            let n_chunks = words.len().div_ceil(4).max(total_len.div_ceil(26)).max(1);
            let per = words.len().div_ceil(n_chunks);
            let chunks: Vec<Vec<String>> = words.chunks(per).map(|c| c.to_vec()).collect();
            let total_chars: usize = chunks.iter().flatten().map(|w| w.len() + 1).sum();
            let mut acc = 0usize;
            for ch in chunks {
                let c_chars: usize = ch.iter().map(|w| w.len() + 1).sum();
                let cs = s + (e - s) * acc as f64 / total_chars as f64;
                let ce = s + (e - s) * (acc + c_chars) as f64 / total_chars as f64;
                let mut ws = Vec::new();
                let mut a2 = 0usize;
                for w in &ch {
                    ws.push(cs + (ce - cs) * a2 as f64 / c_chars as f64);
                    a2 += w.len() + 1;
                }
                acc += c_chars;
                self.captions.push(Caption { start: cs, end: ce, words: ch, word_starts: ws });
            }
        }
        // each caption stays until the next one starts
        for i in 0..self.captions.len() {
            let next = self.captions.get(i + 1).map(|c| c.start).unwrap_or(self.duration);
            self.captions[i].end = next - 0.02;
        }
    }

    fn seg_index(&self, t: f64) -> usize {
        let mut idx = 0;
        for (i, s) in self.segs.iter().enumerate() {
            if t >= s.start - 0.08 {
                idx = i;
            }
        }
        idx
    }

    fn camera(&self, t: f64) -> View {
        if self.segs.is_empty() {
            return View { cx: 0.0, cy: 0.0, s: 0.1 };
        }
        let i = self.seg_index(t);
        let cur = self.segs[i].view;
        let prev = if i > 0 { self.segs[i - 1].view } else { cur };
        let k = ease(prog(t, self.segs[i].start - 0.15, 0.8));
        // zoom in log space so big scale jumps feel even
        let s = (lerp(prev.s.ln(), cur.s.ln(), k)).exp();
        View { cx: lerp(prev.cx, cur.cx, k), cy: lerp(prev.cy, cur.cy, k), s }
    }

    // ------------------------------------------------------------------ frame
    pub fn frame(&self, pix: &mut Pixmap, t: f64) {
        self.background(pix, t);
        let v = self.camera(t);
        let i = self.seg_index(t);
        let seg = &self.segs[i.min(self.segs.len().saturating_sub(1))];
        let world_tr = Transform::from_translate(W as f32 / 2.0, STAGE_Y)
            .pre_scale(v.s as f32, v.s as f32)
            .pre_translate(-v.cx as f32, -v.cy as f32);

        // how much the map recedes behind cards and numbers
        let card = matches!(seg.base, Base::Compare(_) | Base::Text(_) | Base::Outro) || seg.number.is_some();
        let dim_k = if card { ease(prog(t, seg.start - 0.1, 0.4)) } else { 1.0 - ease(prog(t, seg.start - 0.1, 0.4)) };
        let was_card = i > 0 && {
            let p = &self.segs[i - 1];
            matches!(p.base, Base::Compare(_) | Base::Text(_) | Base::Outro) || p.number.is_some()
        };
        let dim_k = if card { dim_k } else { 1.0 - dim_k }; // 0 -> 1 over the transition
        let dim = match (card, was_card) {
            (true, true) => 1.0,
            (true, false) => dim_k,
            (false, true) => 1.0 - dim_k,
            (false, false) => 0.0,
        };
        let world_a = 1.0 - 0.62 * dim.clamp(0.0, 1.0);

        self.world(pix, world_tr, v, seg, t, world_a);
        if let Some(n) = &seg.number {
            self.number(pix, n, seg, t);
        }
        match &seg.base {
            Base::Compare(items) => self.compare(pix, items, seg.base_start, t),
            Base::Text(s) => self.text_card(pix, s, seg.base_start, t),
            Base::Outro => self.outro(pix, seg.base_start, t),
            _ => {}
        }
        self.title(pix, t);
        self.captions(pix, t);
        // fade in / out
        let fade = prog(t, 0.0, 0.25).min(1.0 - prog(t, self.duration - 0.45, 0.4));
        if fade < 1.0 {
            pix.fill_rect(Rect::from_xywh(0.0, 0.0, W as f32, H as f32).unwrap(), &solid((0, 0, 0), 1.0 - fade), Transform::identity(), None);
        }
    }

    fn background(&self, pix: &mut Pixmap, t: f64) {
        let mut p = Paint::default();
        p.shader = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(0.0, H as f32),
            vec![GradientStop::new(0.0, color(BG_TOP, 1.0)), GradientStop::new(1.0, color(BG_BOT, 1.0))],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        pix.fill_rect(Rect::from_xywh(0.0, 0.0, W as f32, H as f32).unwrap(), &p, Transform::identity(), None);
        for &(x, y, r, ph) in &self.stars {
            let a = (90.0 + 110.0 * (0.5 + 0.5 * (t * 1.7 + ph as f64).sin())) / 255.0;
            if let Some(c) = circle(x, y, r) {
                fill(pix, &c, &solid(WHITE, a), Transform::identity());
            }
        }
        let mut g = Paint::default();
        if let Some(sh) = RadialGradient::new(
            Point::from_xy(W as f32 / 2.0, STAGE_Y),
            0.0,
            Point::from_xy(W as f32 / 2.0, STAGE_Y),
            900.0,
            vec![GradientStop::new(0.0, Color::from_rgba8(40, 70, 140, 70)), GradientStop::new(1.0, Color::from_rgba8(40, 70, 140, 0))],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            g.shader = sh;
            pix.fill_rect(Rect::from_xywh(0.0, 0.0, W as f32, H as f32).unwrap(), &g, Transform::identity(), None);
        }
    }

    fn highlight_paint(&self, b: (f32, f32, f32, f32), a: f64) -> Paint<'static> {
        let mut p = Paint::default();
        p.anti_alias = true;
        p.shader = LinearGradient::new(
            Point::from_xy(0.0, b.1),
            Point::from_xy(0.0, b.3.max(b.1 + 1.0)),
            vec![GradientStop::new(0.0, color(HL_TOP, a)), GradientStop::new(1.0, color(HL_BOT, a))],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap_or(Shader::SolidColor(color(HL_TOP, a)));
        p
    }

    fn world(&self, pix: &mut Pixmap, tr: Transform, v: View, seg: &Seg, t: f64, world_a: f64) {
        let half_w = (W as f64 / 2.0) / v.s;
        let half_h = (H as f64 / 2.0) / v.s;
        let (vx0, vy0, vx1, vy1) = ((v.cx - half_w) as f32, (v.cy - half_h * 1.1) as f32, (v.cx + half_w) as f32, (v.cy + half_h * 1.1) as f32);
        let focus = match &seg.base {
            Base::Map { iso, .. } | Base::Pin { iso, .. } | Base::Overlay { iso, .. } => geo::find(iso).map(|c| c.iso.clone()),
            _ => None,
        };
        let px = 1.0 / v.s as f32;
        let land = solid(LAND, world_a);
        let edge = solid(LAND_EDGE, 0.8 * world_a);
        for sh in &self.shapes {
            let b = sh.bbox;
            if b.2 < vx0 || b.0 > vx1 || b.3 < vy0 || b.1 > vy1 {
                continue;
            }
            if Some(&sh.iso) == focus.as_ref() {
                continue;
            }
            fill(pix, &sh.path, &land, tr);
            stroke(pix, &sh.path, &edge, 1.6 * px, tr);
        }
        // focus country
        if let Some(iso) = &focus {
            if let Some(sh) = self.shapes.iter().find(|s| &s.iso == iso) {
                let k = ease(prog(t, seg.base_start - 0.1, 0.7));
                // fade from plain land into the highlight
                fill(pix, &sh.path, &land, tr);
                fill(pix, &sh.path, &self.highlight_paint(sh.bbox, k * world_a), tr);
                stroke(pix, &sh.path, &solid(HL_EDGE, (0.4 + 0.6 * k) * world_a), 4.0 * px, tr);
            }
        }
        match &seg.base {
            Base::Map { iso, label } => {
                let k = ease_out(prog(t, seg.base_start + 0.3, 0.5));
                let name = if label.is_empty() { geo::find(iso).map(|c| c.name.to_uppercase()).unwrap_or_default() } else { label.to_uppercase() };
                if let Some(b) = self.country_bbox(iso) {
                    let sx = W as f64 / 2.0 + ((b.0 + b.2) / 2.0 - v.cx) * v.s;
                    let sy = STAGE_Y as f64 + (b.1 - v.cy) * v.s - 50.0;
                    pill(pix, &name, 38.0, sx as f32, sy.max(520.0) as f32, BG_TOP, WHITE, k * world_a, (0.8 + 0.2 * k) as f32);
                }
            }
            Base::Pin { x, y, label, .. } => {
                let k = back_out(prog(t, seg.base_start + 0.35, 0.45));
                let sx = (W as f64 / 2.0 + (x - v.cx) * v.s) as f32;
                let sy = (STAGE_Y as f64 + (y - v.cy) * v.s) as f32;
                let pulse = ((t - seg.base_start) * 3.0).fract() as f32;
                if k > 0.0 {
                    if let Some(c) = circle(sx, sy, 20.0 + 60.0 * pulse) {
                        stroke(pix, &c, &solid(RED, (1.0 - pulse as f64) * 0.8 * world_a), 5.0, Transform::identity());
                    }
                    if let Some(c) = circle(sx, sy, 18.0 * k as f32) {
                        fill(pix, &c, &solid(RED, world_a), Transform::identity());
                        stroke(pix, &c, &solid(WHITE, world_a), 5.0, Transform::identity());
                    }
                    if !label.is_empty() {
                        pill(pix, &label.to_uppercase(), 38.0, sx, sy - 70.0, BG_TOP, WHITE, prog(t, seg.base_start + 0.5, 0.3) * world_a, k as f32);
                    }
                }
            }
            Base::Overlay { iso, other, circle_km, circle_label } => self.overlay(pix, tr, v, seg, t, iso, other, *circle_km, circle_label, world_a),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn overlay(&self, pix: &mut Pixmap, tr: Transform, v: View, seg: &Seg, t: f64, iso: &str, other: &Option<String>, circle_km: f64, circle_label: &str, world_a: f64) {
        let Some(a) = self.country_bbox(iso) else { return };
        let (acx, acy) = ((a.0 + a.2) / 2.0, (a.1 + a.3) / 2.0);
        let (bw, bh) = match other { Some(o) => self.local_size(o), None => (circle_km, circle_km) };
        let land_t = seg.base_start + 0.35;
        let k = ease(prog(t, land_t, 1.1));
        let from = (acx + (a.2 - a.0) * 0.95, acy - (a.3 - a.1) * 1.05);
        let (bx, by) = (lerp(from.0, acx, k), lerp(from.1, acy, k));
        let appear = ease_out(prog(t, seg.base_start, 0.4));
        let btr = tr.pre_translate(bx as f32, by as f32);
        let px = 1.0 / v.s as f32;
        let alpha = 0.88 * appear * world_a;
        match other {
            Some(o) => {
                if let Some(p) = self.local_path(o) {
                    fill(pix, &p, &solid(CYAN, alpha * 0.75), btr);
                    stroke(pix, &p, &solid(WHITE, alpha), 4.0 * px, btr);
                }
            }
            None => self.disc(pix, btr, (circle_km / 2.0) as f32, circle_label, alpha, px),
        }
        // redraw the country outline on top so its shape reads through
        if let Some(sh) = self.shape(iso) {
            stroke(pix, &sh.path, &solid(HL_EDGE, 0.9 * k * world_a), 4.0 * px, tr);
        }
        // width bars under the shapes once B has landed
        let bars = ease_out(prog(t, land_t + 1.0, 0.6));
        if bars > 0.0 {
            let a_name = geo::find(iso).map(|c| c.name.to_uppercase()).unwrap_or_default();
            let b_name = match other {
                Some(o) => geo::find(o).map(|c| c.name.to_uppercase()).unwrap_or_default(),
                None => circle_label.to_uppercase(),
            };
            let bottom = a.3.max(acy + bh / 2.0);
            let to_screen = |x: f64, y: f64| ((W as f64 / 2.0 + (x - v.cx) * v.s) as f32, (STAGE_Y as f64 + (y - v.cy) * v.s) as f32);
            let rows = [(a.0, a.2, ACCENT, a_name), (acx - bw / 2.0, acx + bw / 2.0, CYAN, b_name)];
            for (r, (x0, x1, c, name)) in rows.iter().enumerate() {
                let (sx0, sy) = to_screen(*x0, bottom);
                let (sx1, _) = to_screen(*x1, bottom);
                let y = sy + 60.0 + r as f32 * 96.0;
                let xm = sx0 + (sx1 - sx0) * bars as f32;
                if let Some(l) = line(sx0, y, xm, y) {
                    stroke(pix, &l, &solid(*c, world_a), 9.0, Transform::identity());
                }
                for x in [sx0, sx1] {
                    if x == sx1 && bars < 1.0 { continue; }
                    if let Some(l) = line(x, y - 20.0, x, y + 20.0) {
                        stroke(pix, &l, &solid(*c, world_a), 8.0, Transform::identity());
                    }
                }
                text_c(pix, &fonts().bold, name, 36.0, (sx0 + sx1) / 2.0, y - 22.0, *c, bars * world_a, 6.0, 1.0);
            }
            // highlight the overhang on both ends when the country is wider
            let aw = a.2 - a.0;
            if aw > bw {
                let pulse = 0.5 + 0.5 * ((t - land_t) * 7.0).sin();
                for x in [a.0, a.2] {
                    let (sx, sy) = to_screen(x, acy);
                    if let Some(c) = circle(sx, sy, 22.0 + 10.0 * pulse as f32) {
                        fill(pix, &c, &solid(RED, 0.8 * bars * world_a), Transform::identity());
                    }
                }
            }
        }
    }

    /// A disc for circle comparisons; styled as the Moon when labelled so.
    fn disc(&self, pix: &mut Pixmap, tr: Transform, r: f32, label: &str, alpha: f64, px: f32) {
        let moon = label.to_lowercase().contains("moon");
        for (i, g) in [1.12f32, 1.07, 1.03].iter().enumerate() {
            if let Some(c) = circle(0.0, 0.0, r * g) {
                fill(pix, &c, &solid((200, 220, 255), alpha * 0.06 * (i + 1) as f64), tr);
            }
        }
        let (c0, c1, c2) = if moon { ((236, 236, 240), (170, 172, 182), (92, 96, 110)) } else { ((170, 225, 255), (90, 170, 235), (40, 90, 170)) };
        let mut p = Paint::default();
        p.anti_alias = true;
        p.shader = RadialGradient::new(
            Point::from_xy(-r * 0.35, -r * 0.4),
            0.0,
            Point::from_xy(-r * 0.35, -r * 0.4),
            r * 1.5,
            vec![GradientStop::new(0.0, color(c0, alpha)), GradientStop::new(0.55, color(c1, alpha)), GradientStop::new(1.0, color(c2, alpha))],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap_or(Shader::SolidColor(color(c1, alpha)));
        if let Some(c) = circle(0.0, 0.0, r) {
            fill(pix, &c, &p, tr);
        }
        if moon {
            for &(x, y, cr, d) in &self.craters {
                if let Some(c) = circle(x * r, y * r, cr * r) {
                    fill(pix, &c, &solid((95, 98, 112), alpha * d as f64), tr);
                }
                if let Some(c) = circle(x * r + cr * r * 0.12, y * r + cr * r * 0.12, cr * r * 0.8) {
                    fill(pix, &c, &solid((205, 206, 214), alpha * 0.6 * d as f64), tr);
                }
            }
        }
        if let Some(c) = circle(0.0, 0.0, r) {
            stroke(pix, &c, &solid(WHITE, alpha * 0.5), 2.0 * px, tr);
        }
    }

    fn number(&self, pix: &mut Pixmap, n: &NumberShow, seg: &Seg, t: f64) {
        let dur = ((seg.end - seg.start) * 0.7).max(0.8);
        let k = ease_out(prog(t, seg.start, dur));
        let pop = back_out(prog(t, seg.start - 0.05, 0.35));
        let a = prog(t, seg.start - 0.05, 0.2);
        let val = n.value * k;
        let txt = format!("{}{}{}{}", if n.approx { "≈" } else { "" }, n.prefix, fmt_num(if k >= 1.0 { n.value } else { val }, has_decimals(n.value)), n.suffix);
        let cy = STAGE_Y - 40.0;
        let f = &fonts().black;
        let mut size = 150.0;
        while text::width(f, &txt, size) > 980.0 && size > 60.0 {
            size -= 8.0;
        }
        if let Some(r) = round_rect(60.0, cy - 210.0, W as f32 - 120.0, 330.0, 46.0) {
            fill(pix, &r, &solid((6, 10, 26), 0.72 * a), Transform::identity());
        }
        text_c(pix, &fonts().bold, &n.label.to_uppercase(), 46.0, W as f32 / 2.0, cy - 120.0, WHITE, a * 0.9, 0.0, pop as f32);
        text_c(pix, f, &txt, size, W as f32 / 2.0, cy + 40.0, ACCENT, a, 10.0, pop as f32);
    }

    fn compare(&self, pix: &mut Pixmap, items: &[CompareItem], start: f64, t: f64) {
        let max = items.iter().map(|i| i.value.abs()).fold(0.0, f64::max).max(1e-9);
        let n = items.len().min(4);
        let row_h = 200.0;
        let top = STAGE_Y - (n as f32 * row_h) / 2.0;
        for (i, it) in items.iter().take(4).enumerate() {
            let st = start + 0.15 + i as f64 * 0.25;
            let k = ease_out(prog(t, st, 1.0));
            let a = prog(t, st - 0.1, 0.25);
            let y = top + i as f32 * row_h;
            let c = BAR_COLORS[i % 4];
            text_at(pix, &fonts().bold, &it.label.to_uppercase(), 46.0, 110.0, y + 50.0, 0.0, WHITE, a);
            let full = 860.0 * (it.value.abs() / max) as f32;
            let w = (full * k as f32).max(4.0);
            if let Some(r) = round_rect(110.0, y + 76.0, 860.0, 58.0, 29.0) {
                fill(pix, &r, &solid((255, 255, 255), 0.08 * a), Transform::identity());
            }
            if let Some(r) = round_rect(110.0, y + 76.0, w, 58.0, 29.0) {
                fill(pix, &r, &solid(c, a), Transform::identity());
            }
            let val = format!("{}{}", fmt_num(it.value * k, has_decimals(it.value)), it.suffix);
            text_at(pix, &fonts().black, &val, 50.0, 970.0, y + 50.0, 1.0, c, a);
        }
    }

    fn text_card(&self, pix: &mut Pixmap, s: &str, start: f64, t: f64) {
        let f = &fonts().black;
        let mut size = 96.0;
        let mut lines = text::wrap(f, s, size, 920.0);
        while lines.len() > 4 && size > 56.0 {
            size -= 8.0;
            lines = text::wrap(f, s, size, 920.0);
        }
        let k = back_out(prog(t, start, 0.45));
        let a = prog(t, start - 0.05, 0.25);
        let lh = size * 1.12;
        let y0 = STAGE_Y - (lines.len() as f32 - 1.0) * lh / 2.0;
        for (i, l) in lines.iter().enumerate() {
            text_c(pix, f, l, size, W as f32 / 2.0, y0 + i as f32 * lh + size * 0.36, WHITE, a, 12.0, k as f32);
        }
    }

    fn outro(&self, pix: &mut Pixmap, start: f64, t: f64) {
        let k = back_out(prog(t, start + 0.1, 0.5));
        pill(pix, "+ FOLLOW", 64.0, W as f32 / 2.0, STAGE_Y - 40.0, BG_TOP, ACCENT, prog(t, start, 0.3), k as f32);
        text_c(pix, &fonts().bold, "A NEW FACT EVERY DAY", 48.0, W as f32 / 2.0, STAGE_Y + 90.0, WHITE, prog(t, start + 0.2, 0.3), 6.0, 1.0);
    }

    fn title(&self, pix: &mut Pixmap, t: f64) {
        let a = ease_out(prog(t, 0.0, 0.5));
        pill(pix, &self.tag, 34.0, W as f32 / 2.0, 168.0, BG_TOP, ACCENT, a, 1.0);
        for (i, l) in self.title_lines.iter().enumerate() {
            let k = back_out(prog(t, 0.08 + 0.12 * i as f64, 0.55));
            let y = 296.0 + i as f32 * (self.title_size * 1.17);
            text_c(pix, &fonts().black, l, self.title_size, W as f32 / 2.0, y, WHITE, clamp01(k), 10.0, (0.7 + 0.3 * k) as f32);
        }
    }

    fn captions(&self, pix: &mut Pixmap, t: f64) {
        let f = &fonts().black;
        let size = 74.0;
        // only the latest caption that has started, so two never overlap
        let current = self.captions.iter().rposition(|c| t >= c.start - 0.05);
        if let Some(c) = current.map(|i| &self.captions[i]) {
            if t >= c.end {
                return;
            }
            let k = back_out(prog(t, c.start - 0.05, 0.22)) as f32;
            let full = c.words.join(" ");
            let lines: Vec<Vec<usize>> = if text::width(f, &full, size) < W as f32 - 200.0 {
                vec![(0..c.words.len()).collect()]
            } else {
                let best = (1..c.words.len())
                    .min_by(|&x, &y| {
                        let d = |k: usize| (text::width(f, &c.words[..k].join(" "), size) - text::width(f, &c.words[k..].join(" "), size)).abs();
                        d(x).partial_cmp(&d(y)).unwrap()
                    })
                    .unwrap_or(1);
                vec![(0..best).collect(), (best..c.words.len()).collect()]
            };
            let y0 = 1640.0 - (lines.len() as f32 - 1.0) * 46.0;
            let space = text::width(f, " ", size);
            for (li, idxs) in lines.iter().enumerate() {
                let lw: f32 = idxs.iter().map(|&i| text::width(f, &c.words[i], size)).sum::<f32>() + space * (idxs.len() as f32 - 1.0);
                let mut x = W as f32 / 2.0 - lw / 2.0;
                let y = y0 + li as f32 * 92.0;
                for &wi in idxs {
                    let w = &c.words[wi];
                    let ww = text::width(f, w, size);
                    let active = t >= c.word_starts[wi];
                    let pop = if active { 1.0 + 0.08 * (1.0 - ease_out(prog(t, c.word_starts[wi], 0.18))) as f32 } else { 1.0 };
                    text_c(pix, f, w, size, x + ww / 2.0, y, if active { ACCENT } else { WHITE }, 1.0, 14.0, k * pop);
                    x += ww + space;
                }
            }
        }
    }
}
