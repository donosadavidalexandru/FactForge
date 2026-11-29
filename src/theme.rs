//! Look and feel: fonts (Inter + Lucide icons), a dark "liquid glass" style,
//! glass cards / pill segments, and the Windows 11 Acrylic window backdrop.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Response, RichText, Shadow, Stroke, TextStyle, Ui,
};
use std::sync::Arc;

/// FactForge yellow, same as the badge in the videos.
pub const ACCENT: Color32 = Color32::from_rgb(255, 214, 64);
pub const TEXT: Color32 = Color32::from_rgb(238, 240, 246);
pub const DIM: Color32 = Color32::from_rgb(160, 166, 182);
pub const GOOD: Color32 = Color32::from_rgb(110, 220, 150);
pub const BAD: Color32 = Color32::from_rgb(255, 120, 110);
/// Window background when there is no system backdrop (Windows 10, other OSes).
pub const SOLID_BG: Color32 = Color32::from_rgb(16, 18, 26);
/// Dark tint over the Acrylic backdrop, keeps text readable on bright wallpapers.
pub const GLASS_TINT: Color32 = Color32::from_rgba_premultiplied(5, 7, 13, 70);
const PILL: u8 = 255;

/// Inter SemiBold, for headings and buttons.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

fn white(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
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

    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|s| {
        use FontFamily::*;
        s.text_styles = [
            (TextStyle::Heading, FontId::new(22.0, semibold())),
            (TextStyle::Body, FontId::new(14.5, Proportional)),
            (TextStyle::Button, FontId::new(14.5, Proportional)),
            (TextStyle::Small, FontId::new(12.0, Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, Monospace)),
        ]
        .into();
        let sp = &mut s.spacing;
        sp.item_spacing = egui::vec2(10.0, 10.0);
        sp.button_padding = egui::vec2(14.0, 7.0);
        sp.interact_size.y = 32.0;
        sp.indent = 22.0;
        sp.combo_width = 220.0;

        let v = &mut s.visuals;
        v.dark_mode = true;
        v.override_text_color = None;
        v.panel_fill = Color32::TRANSPARENT;
        v.extreme_bg_color = Color32::from_black_alpha(90); // text fields
        v.faint_bg_color = white(6);
        v.hyperlink_color = Color32::from_rgb(130, 185, 255);
        v.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 214, 64, 70);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.window_fill = Color32::from_rgba_premultiplied(26, 28, 38, 245); // popups float over content, keep them opaque
        v.window_stroke = Stroke::new(1.0, white(28));
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(12);
        v.window_shadow = Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(90) };
        v.popup_shadow = v.window_shadow;
        v.text_cursor.stroke = Stroke::new(2.0, ACCENT);

        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, white(18)); // separators
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = CornerRadius::same(10);
        for (st, a) in [(&mut w.inactive, 14u8), (&mut w.hovered, 26), (&mut w.active, 38), (&mut w.open, 26)] {
            st.weak_bg_fill = white(a);
            st.bg_fill = white(a + 6);
            st.bg_stroke = Stroke::new(1.0, white(a + 14));
            st.corner_radius = CornerRadius::same(10);
            st.fg_stroke = Stroke::new(1.5, TEXT);
            st.expansion = 0.0;
        }
        w.inactive.fg_stroke = Stroke::new(1.5, Color32::from_rgb(220, 224, 234));
    });
}

/// A frosted glass card: translucent fill, hairline edge, soft shadow and a
/// brighter highlight along the top edge, like light catching the glass.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_with(ui, Margin::same(20), add)
}

pub fn card_with<R>(ui: &mut Ui, margin: Margin, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = Frame::new()
        .fill(white(18))
        .stroke(Stroke::new(1.0, white(26)))
        .corner_radius(18)
        .inner_margin(margin)
        .shadow(Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(55) })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    let rect = r.response.rect;
    // Specular highlight: bright in the middle, fading out before the rounded corners.
    let (y, x0, x1) = (rect.top() + 0.5, rect.left() + 24.0, rect.right() - 24.0);
    let mid = (x0 + x1) / 2.0;
    let mut mesh = egui::Mesh::default();
    for (x, a) in [(x0, 0u8), (mid, 70), (x1, 0)] {
        mesh.colored_vertex(egui::pos2(x, y - 0.5), white(a));
        mesh.colored_vertex(egui::pos2(x, y + 0.5), white(a));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    mesh.add_triangle(2, 3, 4);
    mesh.add_triangle(3, 4, 5);
    ui.painter().add(mesh);
    r.inner
}

/// Vertical scroll area whose content keeps clear of the scrollbar.
pub fn scroll(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        Frame::NONE.inner_margin(Margin { right: 16, bottom: 8, ..Default::default() }).show(ui, add);
    });
}

/// Rounded pill container for segmented controls (tab bar, voice picker).
pub fn pill<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    Frame::new()
        .fill(white(16))
        .stroke(Stroke::new(1.0, white(26)))
        .corner_radius(PILL)
        .inner_margin(Margin::same(4))
        .shadow(Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(50) })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(add).inner
        })
}

/// One segment inside a `pill`: the selected one gets a brighter glass bubble.
pub fn segment(ui: &mut Ui, selected: bool, text: impl Into<String>) -> Response {
    let text = RichText::new(text.into()).color(if selected { TEXT } else { DIM });
    let b = egui::Button::new(text).corner_radius(PILL).min_size(egui::vec2(0.0, 32.0));
    ui.add(if selected { b.fill(white(40)).stroke(Stroke::new(1.0, white(50))) } else { b.frame_when_inactive(false) })
}

/// The main call to action: solid accent pill with dark text.
pub fn primary(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).family(semibold()).size(15.5).color(Color32::from_rgb(24, 20, 8)))
        .fill(ACCENT)
        .corner_radius(PILL)
        .min_size(egui::vec2(0.0, 40.0))
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(semibold()).size(17.0).color(TEXT));
}

/// Card title with a dim icon in front.
pub fn title(ui: &mut Ui, icon: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(17.0).color(DIM));
        heading(ui, text);
    });
}

/// Turn on the Windows 11 Acrylic backdrop behind the (transparent) window and a
/// dark title bar. Returns false where it isn't available (Windows 10, early 11).
#[cfg(windows)]
pub fn backdrop(cc: &eframe::CreationContext) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::*;
    use windows_sys::Win32::UI::Controls::MARGINS;
    let Ok(handle) = cc.window_handle() else { return false };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return false };
    let hwnd = h.hwnd.get() as *mut core::ffi::c_void;
    let set = |attr: DWMWINDOWATTRIBUTE, v: u32| unsafe { DwmSetWindowAttribute(hwnd, attr as u32, &v as *const u32 as _, 4) };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    if set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW as u32) != 0 {
        return false;
    }
    // The window has no system title bar (we draw our own), so ask for Win11 rounded corners.
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
    set(DWMWA_BORDER_COLOR, 0x0030_2A26);
    let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 };
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &m) == 0 }
}

#[cfg(not(windows))]
pub fn backdrop(_cc: &eframe::CreationContext) -> bool {
    false
}

/// Window caption button, painted (the icon font has no window glyphs).
/// kind: 0 minimize, 1 maximize, 2 restore, 3 close.
pub fn caption_button(ui: &mut Ui, kind: u8) -> Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(46.0, 32.0), egui::Sense::click());
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), if kind == 3 { Color32::from_rgb(196, 43, 28) } else { white(22) });
    }
    let st = Stroke::new(1.0, TEXT);
    let c = rect.center();
    let b = egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0));
    match kind {
        0 => { p.line_segment([egui::pos2(b.left(), c.y), egui::pos2(b.right(), c.y)], st); }
        1 => { p.rect_stroke(b, CornerRadius::same(2), st, egui::StrokeKind::Inside); }
        2 => {
            p.rect_stroke(b.translate(egui::vec2(-1.5, 1.5)).shrink(1.0), CornerRadius::same(2), st, egui::StrokeKind::Inside);
            p.line_segment([egui::pos2(b.left() + 1.5, b.top()), egui::pos2(b.right(), b.top())], st);
            p.line_segment([egui::pos2(b.right(), b.top()), egui::pos2(b.right(), b.bottom() - 1.5)], st);
        }
        _ => {
            p.line_segment([b.left_top(), b.right_bottom()], st);
            p.line_segment([b.right_top(), b.left_bottom()], st);
        }
    }
    r
}
