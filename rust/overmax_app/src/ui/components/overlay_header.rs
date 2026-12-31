use crate::ui::components::{
    FadeClippedLabel, ModeBadge, OverlayHeaderDetail, StatusLamp, ToastMessage, UploadFillSlots,
};
use crate::ui::overlay_recommend_ui::PatternTabInfo;
use crate::ui::overlay_theme::Theme;
use crate::ui::overlay_ui::{OverlayActions, Px};
use crate::ui::ui_command::UiCommand;
use eframe::egui::{
    self, Align, Button, CornerRadius, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Vec2,
};
use overmax_core::{GameSessionState, RecordValue};

pub struct OverlayHeader<'a> {
    state: &'a GameSessionState,
    song_label: &'a str,
    pattern_tabs: &'a [PatternTabInfo],
    px: &'a Px,
    varchive_upload_needed: bool,
    varchive_upload_progress: Option<f32>,
    varchive_account_configured: bool,
    is_snap_manual: bool,
    session_initial_record: Option<RecordValue>,
    toast: Option<&'a ToastMessage>,
}

impl<'a> OverlayHeader<'a> {
    pub(crate) fn new(
        state: &'a GameSessionState,
        song_label: &'a str,
        pattern_tabs: &'a [PatternTabInfo],
        px: &'a Px,
    ) -> Self {
        Self {
            state,
            song_label,
            pattern_tabs,
            px,
            varchive_upload_needed: false,
            varchive_upload_progress: None,
            varchive_account_configured: false,
            is_snap_manual: false,
            session_initial_record: None,
            toast: None,
        }
    }

    pub(crate) fn varchive_upload_needed(mut self, needed: bool) -> Self {
        self.varchive_upload_needed = needed;
        self
    }

    pub(crate) fn varchive_upload_progress(mut self, progress: Option<f32>) -> Self {
        self.varchive_upload_progress = progress;
        self
    }

    pub(crate) fn varchive_account_configured(mut self, configured: bool) -> Self {
        self.varchive_account_configured = configured;
        self
    }

    #[allow(clippy::wrong_self_convention)]
    pub(crate) fn is_snap_manual(mut self, is_snap_manual: bool) -> Self {
        self.is_snap_manual = is_snap_manual;
        self
    }

    pub(crate) fn session_initial_record(mut self, record: Option<RecordValue>) -> Self {
        self.session_initial_record = record;
        self
    }

    pub(crate) fn toast(mut self, toast: Option<&'a ToastMessage>) -> Self {
        self.toast = toast;
        self
    }

    pub(crate) fn show(self, ui: &mut egui::Ui, actions: &mut OverlayActions) {
        let mut buttons_left_x = f32::INFINITY;
        let header = Frame::new()
            .fill(Theme::HEADER_BG)
            .corner_radius(CornerRadius::same(self.px.header_radius() as u8))
            .inner_margin(Margin::symmetric(
                self.px.header_margin_x() as i8,
                self.px.header_margin_y() as i8,
            ))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = self.px.header_row_gap();
                    ui.add(StatusLamp::new(self.state.is_stable).scale(self.px.scale));
                    ui.add(
                        ModeBadge::new(self.state.context.as_ref().map(|ctx| ctx.mode))
                            .scale(self.px.scale),
                    );

                    let buttons = HeaderButtons {
                        upload_needed: self.varchive_upload_needed,
                        upload_progress: self.varchive_upload_progress,
                        account_configured: self.varchive_account_configured,
                        scale: self.px.scale,
                    };
                    let spacing = ui.spacing().item_spacing.x;
                    let max_w = ui.available_width()
                        - buttons.width()
                        - spacing * 2.0
                        - 4.0 * self.px.scale;

                    ui.add(
                        FadeClippedLabel::new(self.song_label)
                            .font(FontId::proportional(14.0 * self.px.scale))
                            .color(Theme::TEXT_PRIMARY)
                            .max_width(max_w.max(0.0))
                            .bg_color(Theme::HEADER_BG)
                            .scale(self.px.scale),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        buttons_left_x = buttons.show(ui, actions);
                    });
                });
                ui.add_space(self.px.header_meta_gap());
                let scale = self.px.scale;
                let second_row_height = 15.0 * scale;
                ui.add(
                    OverlayHeaderDetail::new(self.state, self.pattern_tabs)
                        .is_result(self.state.scene.is_result())
                        .session_initial_record(self.session_initial_record)
                        .scale(scale)
                        .height(second_row_height)
                        .toast(self.toast),
                );
            });

        if self.is_snap_manual {
            let drag_rect = drag_rect_excluding_buttons(header.response.rect, buttons_left_x);
            let drag_response = ui.interact(
                drag_rect,
                ui.id().with("overlay_header_drag"),
                Sense::drag(),
            );
            if drag_response.drag_started() {
                actions.start_drag = true;
            }
            if drag_response.dragged() {
                actions.drag_delta = Some(drag_response.drag_delta());
            }
            if drag_response.drag_stopped() {
                actions.restore_game_focus = true;
            }
        }
    }
}

/// 헤더 오른쪽 버튼 묶음 (⚙ 설정, 🔄 동기화, 📋 업로드 기록, ⬆ 업로드).
/// 일반 헤더와 라이트 헤더가 같은 크기·간격·모양으로 그리도록 공유한다.
pub(crate) struct HeaderButtons {
    pub upload_needed: bool,
    pub upload_progress: Option<f32>,
    pub account_configured: bool,
    pub scale: f32,
}

impl HeaderButtons {
    fn btn_size(&self) -> f32 {
        Px::new(self.scale).header_btn_size()
    }

    fn btn_gap(&self) -> f32 {
        2.5 * self.scale
    }

    fn count(&self) -> usize {
        3 + usize::from(self.upload_needed)
    }

    /// 버튼 묶음 전체 폭
    pub(crate) fn width(&self) -> f32 {
        let n = self.count() as f32;
        n * self.btn_size() + (n - 1.0) * self.btn_gap()
    }

    /// 오른쪽부터 버튼을 그리고, 그려진 버튼 묶음의 왼쪽 끝 x를 돌려준다.
    /// `right_to_left` 레이아웃 안에서 호출해야 한다.
    pub(crate) fn show(&self, ui: &mut egui::Ui, actions: &mut OverlayActions) -> f32 {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = self.btn_gap();
            ui.spacing_mut().button_padding = Vec2::ZERO;

            let mut left_x = f32::INFINITY;
            for (icon, font_size, hover, command) in [
                (
                    "⚙",
                    11.0,
                    crate::t!("settings-title"),
                    UiCommand::OpenSettings,
                ),
                ("🔄", 10.0, crate::t!("sync-title"), UiCommand::OpenSync),
                (
                    "📋",
                    10.0,
                    crate::t!("upload-history-title"),
                    UiCommand::OpenUploadHistory,
                ),
            ] {
                let button = self
                    .button(ui, icon, font_size, Theme::TEXT_PRIMARY, Theme::SECTION_BG)
                    .on_hover_text(hover);
                left_x = button.rect.min.x;
                if button.clicked() {
                    actions.command = Some(command);
                }
            }

            if self.upload_needed {
                let (text_color, fill, hover) = if self.account_configured {
                    (
                        Theme::TEXT_PRIMARY,
                        Theme::PRIMARY,
                        crate::t!("overlay-varchive-upload-needed"),
                    )
                } else {
                    (
                        Theme::TEXT_MUTED,
                        Theme::SECTION_BG,
                        crate::t!("overlay-varchive-link-needed"),
                    )
                };
                let filling = self
                    .upload_progress
                    .map(|progress| (UploadFillSlots::reserve(ui), progress));
                let fill = if filling.is_some() {
                    egui::Color32::TRANSPARENT
                } else {
                    fill
                };
                let button = self.button(ui, "⬆", 10.5, text_color, fill);
                if let Some((slots, progress)) = filling {
                    slots.paint(ui, button.rect, self.btn_radius(), progress);
                }
                let button = button.on_hover_text(hover);
                left_x = button.rect.min.x;
                if button.clicked() && self.account_configured {
                    actions.command = Some(UiCommand::UploadCurrentPattern);
                }
            }
            left_x
        })
        .inner
    }

    fn btn_radius(&self) -> CornerRadius {
        CornerRadius::same((3.5 * self.scale) as u8)
    }

    fn button(
        &self,
        ui: &mut egui::Ui,
        icon: &str,
        font_size: f32,
        text_color: egui::Color32,
        fill: egui::Color32,
    ) -> egui::Response {
        let text = RichText::new(icon)
            .color(text_color)
            .font(FontId::proportional(font_size * self.scale));
        let button = Button::new(text)
            .fill(fill)
            .corner_radius(self.btn_radius())
            .wrap()
            .sense(Sense::click());
        ui.add_sized(Vec2::splat(self.btn_size()), button)
    }
}

pub(crate) fn drag_rect_excluding_buttons(header: Rect, buttons_left_x: f32) -> Rect {
    let mut rect = header;
    rect.max.x = (buttons_left_x - 4.0).max(rect.min.x);
    rect
}
