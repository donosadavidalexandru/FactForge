//! Lucide icon glyphs (assets/Lucide.ttf, ISC license). The font is a fallback in
//! every egui family, so these can be dropped into any label: `format!("{PLAY} Play")`.
//! Codepoints from lucide-static 1.84.0 `font/codepoints.json`.
//! The bundled font is subset to U+E000-F8FF so it can sit first in the fallback
//! list without shadowing letters: delete its (broken) GSUB table with fontTools,
//! then `pyftsubset lucide.ttf --unicodes=U+E000-F8FF --no-hinting`.

pub const CREATE: &str = "\u{e357}"; // wand-sparkles
pub const LIBRARY: &str = "\u{e54e}"; // library-big
pub const SEND: &str = "\u{e152}";
pub const SETTINGS: &str = "\u{e154}";
pub const HELP: &str = "\u{e082}"; // circle-question-mark
pub const PLAY: &str = "\u{e13c}";
pub const STOP: &str = "\u{e167}"; // square
pub const REFRESH: &str = "\u{e145}";
pub const FOLDER: &str = "\u{e247}"; // folder-open
pub const OK: &str = "\u{e226}"; // circle-check
pub const ERROR: &str = "\u{e084}"; // circle-x
pub const BUSY: &str = "\u{e10a}"; // loader-circle
pub const PENDING: &str = "\u{e4b0}"; // circle-dashed
pub const DOWNLOAD: &str = "\u{e0b2}";
pub const UPLOAD: &str = "\u{e19e}";
pub const USER: &str = "\u{e19f}";
pub const WARN: &str = "\u{e193}"; // triangle-alert
pub const SPARKLES: &str = "\u{e412}";
pub const FILM: &str = "\u{e0d0}";
