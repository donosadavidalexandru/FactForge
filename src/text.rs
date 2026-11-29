//! Vector text: glyph outlines from the embedded Inter fonts as tiny-skia paths,
//! so text can be filled, stroked and scaled like any other shape.
use ab_glyph::{Font, FontRef, OutlineCurve};
use std::sync::OnceLock;
use tiny_skia::{Path, PathBuilder};

pub struct Fonts {
    pub black: FontRef<'static>,
    pub bold: FontRef<'static>,
}

static FONTS: OnceLock<Fonts> = OnceLock::new();

pub fn fonts() -> &'static Fonts {
    FONTS.get_or_init(|| Fonts {
        black: FontRef::try_from_slice(include_bytes!("../assets/Inter-Black.otf")).expect("font"),
        bold: FontRef::try_from_slice(include_bytes!("../assets/Inter-ExtraBold.otf")).expect("font"),
    })
}

/// Width of `text` at `size` px.
pub fn width(font: &FontRef<'static>, text: &str, size: f32) -> f32 {
    let upem = font.units_per_em().unwrap_or(1000.0);
    let s = size / upem;
    let mut w = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(p) = prev {
            w += font.kern_unscaled(p, id) * s;
        }
        w += font.h_advance_unscaled(id) * s;
        prev = Some(id);
    }
    w
}

/// Path of `text` with its baseline-left at (x, y).
pub fn path(font: &FontRef<'static>, text: &str, size: f32, x: f32, y: f32) -> Option<Path> {
    let upem = font.units_per_em().unwrap_or(1000.0);
    let s = size / upem;
    let mut pb = PathBuilder::new();
    let mut pen = x;
    let mut prev = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(p) = prev {
            pen += font.kern_unscaled(p, id) * s;
        }
        if let Some(outline) = font.outline(id) {
            let tr = |p: ab_glyph::Point| (pen + p.x * s, y - p.y * s);
            let mut last: Option<(f32, f32)> = None;
            for curve in &outline.curves {
                let (start, end) = match curve {
                    OutlineCurve::Line(a, b) => (*a, *b),
                    OutlineCurve::Quad(a, _, c) => (*a, *c),
                    OutlineCurve::Cubic(a, _, _, d) => (*a, *d),
                };
                let st = tr(start);
                let moved = match last {
                    Some(l) => (l.0 - st.0).abs() > 0.01 || (l.1 - st.1).abs() > 0.01,
                    None => true,
                };
                if moved {
                    if last.is_some() {
                        pb.close();
                    }
                    pb.move_to(st.0, st.1);
                }
                match curve {
                    OutlineCurve::Line(_, b) => {
                        let e = tr(*b);
                        pb.line_to(e.0, e.1);
                    }
                    OutlineCurve::Quad(_, b, c) => {
                        let (q, e) = (tr(*b), tr(*c));
                        pb.quad_to(q.0, q.1, e.0, e.1);
                    }
                    OutlineCurve::Cubic(_, b, c, d) => {
                        let (q1, q2, e) = (tr(*b), tr(*c), tr(*d));
                        pb.cubic_to(q1.0, q1.1, q2.0, q2.1, e.0, e.1);
                    }
                }
                last = Some(tr(end));
            }
            if last.is_some() {
                pb.close();
            }
        }
        pen += font.h_advance_unscaled(id) * s;
        prev = Some(id);
    }
    pb.finish()
}

/// Greedy word wrap to `max_w`; returns lines.
pub fn wrap(font: &FontRef<'static>, text: &str, size: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for w in text.split_whitespace() {
        let cand = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if width(font, &cand, size) > max_w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = w.to_string();
        } else {
            cur = cand;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}
