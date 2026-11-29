//! Look and feel: fonts (Inter + Lucide icons).
use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

/// Inter SemiBold, for headings and buttons.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn install(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let font = |b: &'static [u8]| Arc::new(FontData::from_static(b));
    f.font_data.insert("inter".into(), font(include_bytes!("../assets/Inter-Regular.ttf")));
    f.font_data.insert("inter-semibold".into(), font(include_bytes!("../assets/Inter-SemiBold.ttf")));
    f.font_data.insert(
        "lucide".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/Lucide.ttf")).tweak(egui::FontTweak { y_offset_factor: 0.08, ..Default::default() })),
    );
    // Lucide goes first: it only has private-use codepoints, which Inter and egui's
    // own icon font also use for other glyphs.
    let prop = f.families.entry(FontFamily::Proportional).or_default();
    prop.splice(0..0, ["lucide".into(), "inter".into()]);
    f.families.entry(FontFamily::Monospace).or_default().insert(0, "lucide".into());
    f.families.insert(semibold(), vec!["lucide".into(), "inter-semibold".into(), "inter".into()]);
    ctx.set_fonts(f);
}
