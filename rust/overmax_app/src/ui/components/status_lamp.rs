use crate::ui::overlay_theme::Theme;
use eframe::egui::{self, Vec2};

pub struct StatusLamp {
    stable: bool,
    scale: f32,
}

impl StatusLamp {
    pub fn new(stable: bool) -> Self {
        Self { stable, scale: 1.0 }
    }

    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }
}

impl egui::Widget for StatusLamp {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let color = if self.stable { Theme::OK } else { Theme::WARN };
        let size = Vec2::new(7.0, 18.0) * self.scale;
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());

        if ui.is_rect_visible(rect) {
            ui.painter()
                .circle_filled(rect.center(), 3.5 * self.scale, color);
        }

        response
    }
}
