use eframe::egui::{self, Color32};

pub struct Theme;

impl Theme {
    // Backgrounds
    pub const PANEL_BG: Color32 = Color32::from_rgb(18, 24, 38);
    pub const PANEL_STROKE: Color32 = Color32::TRANSPARENT;
    pub const HEADER_BG: Color32 = Color32::from_rgb(30, 40, 62);
    pub const SECTION_BG: Color32 = Color32::from_rgb(22, 30, 48);
    pub const ROW_BG: Color32 = Color32::from_rgb(36, 46, 70);

    // Tab Backgrounds
    pub const TAB_ACTIVE_BG: Color32 = Color32::from_rgb(63, 80, 117);
    pub const TAB_INACTIVE_BG: Color32 = Color32::from_rgb(28, 36, 54);
    pub const TAB_DIM_BG: Color32 = Color32::from_rgb(20, 26, 40);

    // Text Colors
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(240, 244, 255); // #F0F4FF
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(136, 145, 167); // #8891A7
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(80, 88, 112); // #505870
    pub const TEXT_ACCENT: Color32 = Color32::from_rgb(255, 209, 102); // #FFD166
    pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(232, 238, 255); // #E8EEFF
    pub const TEXT_HINT: Color32 = Color32::from_rgb(180, 203, 255); // #B4CBFF

    // Status Colors
    pub const OK: Color32 = Color32::from_rgb(0, 212, 255);
    pub const WARN: Color32 = Color32::from_rgb(255, 75, 75);
    pub const RED: Color32 = Color32::from_rgb(255, 75, 75);

    pub const CARD: Color32 = Color32::from_rgb(22, 30, 48); // SECTION_BG
    pub const STROKE: Color32 = Color32::from_rgb(28, 36, 54); // TAB_INACTIVE_BG

    // Unified Rounding (8-bit CornerRadius)
    pub const R_SM: u8 = 6;
    pub const R_MD: u8 = 10;
    pub const R_LG: u8 = 14;

    // Action Colors
    pub const PRIMARY: Color32 = Color32::from_rgb(255, 209, 102); // TEXT_ACCENT
    pub const SECONDARY: Color32 = Color32::from_rgb(63, 80, 117); // TAB_ACTIVE_BG

    // Layout & Sizing
    pub const CONTROL_HEIGHT: f32 = 32.0;

    // Font Sizes (unscaled)
    pub const FONT_HEADING: f32 = 24.0;
    pub const FONT_BODY: f32 = 15.0;
    pub const FONT_SMALL: f32 = 13.0;
    pub const FONT_TINY: f32 = 11.0;
}

pub fn apply_secondary_window_style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        // Typography
        let mut families = std::collections::BTreeMap::new();
        families.insert(
            egui::TextStyle::Body,
            egui::FontId::new(Theme::FONT_BODY, egui::FontFamily::Proportional),
        );
        families.insert(
            egui::TextStyle::Button,
            egui::FontId::new(Theme::FONT_BODY, egui::FontFamily::Proportional),
        );
        families.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(Theme::FONT_HEADING, egui::FontFamily::Proportional),
        );
        families.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(Theme::FONT_BODY, egui::FontFamily::Monospace),
        );
        families.insert(
            egui::TextStyle::Small,
            egui::FontId::new(Theme::FONT_SMALL, egui::FontFamily::Proportional),
        );
        s.text_styles = families;

        s.visuals.widgets.inactive.bg_fill = Theme::TAB_INACTIVE_BG;
        s.visuals.widgets.hovered.bg_fill = Theme::TAB_ACTIVE_BG;
        s.visuals.widgets.active.bg_fill = Theme::PRIMARY;
        s.visuals.selection.bg_fill = Theme::SECONDARY;

        s.visuals.window_corner_radius = Theme::R_LG.into();
        s.visuals.window_stroke = egui::Stroke::NONE;
        s.visuals.window_shadow = egui::Shadow::NONE;

        s.spacing.item_spacing = egui::vec2(12.0, 12.0);
        s.spacing.button_padding = egui::vec2(12.0, 8.0);
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.bar_inner_margin = 2.0;
    });
}

/// egui가 디버그 빌드에서 그리는 레이아웃 표시(노란 선과 글자)를 끈다. 컨텍스트마다 한 번이면 된다.
pub fn hide_layout_guides(_ctx: &egui::Context) {
    #[cfg(debug_assertions)]
    _ctx.all_styles_mut(|s| {
        s.debug.show_expand_width = false;
        s.debug.show_expand_height = false;
        s.debug.show_resize = false;
        s.debug.show_unaligned = false;
        s.debug.debug_on_hover = false;
    });
}
