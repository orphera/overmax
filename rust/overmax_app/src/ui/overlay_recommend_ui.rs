use crate::ui::overlay_theme::Theme;
use crate::ui::overlay_ui::diff_color;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame, Label, Layout, Margin, Rect, RichText, Vec2,
};
use overmax_core::GameSessionState;
use overmax_data::community::sheet_meta::{AssistMeta, GoldMeta};
use overmax_data::{RecommendEntry, RecommendResult};

const TAB_WIDTH: f32 = 52.0;
const TAB_HEIGHT: f32 = 46.0;
const TAB_GAP: f32 = 4.0;
const TAB_PAD_Y: f32 = 6.0;
const RECOMMEND_WIDTH: f32 = 286.0;
const RECOMMEND_PAD_Y: f32 = 6.0;
const RECOMMEND_ROW_HEIGHT: f32 = 30.0;
const RECOMMEND_ROW_MARGIN_X: f32 = 8.0;
const BADGE_HEIGHT: f32 = 18.0;
const SONG_LABEL_WIDTH: f32 = 140.0;
const RECOMMEND_ROW_GAP: f32 = 3.2;
pub(crate) const RECOMMEND_BODY_HEIGHT: f32 =
    RECOMMEND_PAD_Y * 2.0 + RECOMMEND_ROW_HEIGHT * 6.0 + RECOMMEND_ROW_GAP * 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PatternTabInfo {
    pub diff: overmax_core::Difficulty,
    pub level: Option<u32>,
    pub floor_name: Option<String>,
    pub gold: GoldMeta,
    pub note: String,
    pub assist_key: AssistMeta,
    pub keypart: bool,
}

pub fn draw_diff_tabs(
    ui: &mut egui::Ui,
    active: Option<overmax_core::Difficulty>,
    patterns: &[PatternTabInfo],
    scale: f32,
) {
    ui.set_width(TAB_WIDTH * scale);
    ui.vertical(|ui| {
        ui.add_space(TAB_PAD_Y * scale);
        ui.spacing_mut().item_spacing.y = TAB_GAP * scale;
        for diff in overmax_core::Difficulty::ALL {
            draw_diff_tab(ui, diff, active, patterns, scale);
        }
        ui.add_space(TAB_PAD_Y * scale);
    });
}

pub fn draw_recommendations(
    ui: &mut egui::Ui,
    state: &GameSessionState,
    recommendations: &RecommendResult,
    scale: f32,
) {
    ui.vertical(|ui| {
        ui.set_width(RECOMMEND_WIDTH * scale);
        ui.add_space(RECOMMEND_PAD_Y * scale);
        draw_recommend_content(ui, state, recommendations, scale);
        ui.add_space(RECOMMEND_PAD_Y * scale);
    });
}

pub fn avg_rate_text(result: &RecommendResult) -> String {
    // 기록이 하나도 없으면 평균은 음수로 온다.
    if result.avg_rate < 0.0 {
        return "——".to_string();
    }
    format!("{:.2}%", result.avg_rate)
}

pub fn pattern_count_text(result: &RecommendResult) -> String {
    crate::t!(
        "rec-patterns-count",
        has = result.has_record_count,
        total = result.total_count
    )
}

fn draw_diff_tab(
    ui: &mut egui::Ui,
    diff: overmax_core::Difficulty,
    active: Option<overmax_core::Difficulty>,
    patterns: &[PatternTabInfo],
    scale: f32,
) {
    let pattern = patterns.iter().find(|item| item.diff == diff);
    let exists = pattern.is_some();
    Frame::new()
        .fill(tab_fill(active == Some(diff), exists))
        .corner_radius(CornerRadius::same((6.0 * scale) as u8))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(TAB_WIDTH * scale, TAB_HEIGHT * scale));
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                // 전체 46.0px 높이 중 라벨 두 개(약 28.0px 상당)의 수직 중앙 정렬을 위한 여백 계산
                let space = (TAB_HEIGHT * scale - 28.0 * scale) / 2.0;
                ui.add_space(space.max(0.0));
                ui.add(diff_label(diff, scale));
                ui.add(pattern_floor_label(
                    pattern,
                    active == Some(diff),
                    exists,
                    scale,
                ));
            });
        });
}

fn draw_recommend_content(
    ui: &mut egui::Ui,
    state: &GameSessionState,
    recommendations: &RecommendResult,
    scale: f32,
) {
    if state.context.is_none() {
        draw_empty_recommend(ui, crate::t!("rec-detecting-pattern"), scale);
    } else if recommendations.entries.is_empty() {
        draw_empty_recommend(ui, crate::t!("rec-no-recommendations"), scale);
    } else {
        ui.spacing_mut().item_spacing.y = RECOMMEND_ROW_GAP * scale;
        for entry in recommendations.entries.iter().take(6) {
            draw_recommend_row(ui, entry, scale);
        }
    }
}

fn draw_empty_recommend(ui: &mut egui::Ui, text: &str, scale: f32) {
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.set_width(RECOMMEND_WIDTH * scale);
        ui.add_space(RECOMMEND_BODY_HEIGHT / 2.0 * scale - 10.0 * scale);
        ui.add(
            Label::new(
                RichText::new(text)
                    .color(Theme::TEXT_MUTED)
                    .font(FontId::proportional(11.0 * scale)),
            )
            .selectable(false)
            .wrap_mode(egui::TextWrapMode::Extend),
        );
    });
}

fn draw_recommend_row(ui: &mut egui::Ui, entry: &RecommendEntry, scale: f32) {
    Frame::new()
        .fill(Theme::ROW_BG)
        .corner_radius(CornerRadius::same((6.0 * scale) as u8))
        .inner_margin(Margin::symmetric((RECOMMEND_ROW_MARGIN_X * scale) as i8, 0))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(
                recommend_row_inner_width() * scale,
                RECOMMEND_ROW_HEIGHT * scale,
            ));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * scale;
                draw_entry_badge(ui, entry, scale);
                let reason_width = if entry.reason.is_some() {
                    24.0 * scale
                } else {
                    0.0
                };
                let song_width = (SONG_LABEL_WIDTH * scale - reason_width).max(80.0 * scale);
                draw_song_name(ui, entry, song_width, scale);
                if let Some(reason) = &entry.reason {
                    draw_reason_badge(ui, reason, scale);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    draw_rate(ui, entry, scale)
                });
            });
        });
}

fn draw_reason_badge(ui: &mut egui::Ui, reason: &overmax_data::RecommendReason, scale: f32) {
    let label = reason.kind.badge_label();
    let width = 22.0 * scale;
    let height = 14.0 * scale;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, RECOMMEND_ROW_HEIGHT * scale),
        egui::Sense::hover(),
    );
    let badge_rect = Rect::from_center_size(rect.center(), Vec2::new(width, height));
    let color = match reason.kind {
        overmax_data::RecommendReasonKind::Top50Attack => Color32::from_rgb(160, 110, 255), // 보라
        overmax_data::RecommendReasonKind::Top50Defend => Color32::from_rgb(240, 150, 40), // 골드/오렌지
        overmax_data::RecommendReasonKind::Climbing => Color32::from_rgb(50, 180, 255),    // 블루
        overmax_data::RecommendReasonKind::Recovery => Color32::from_rgb(40, 190, 130), // 에메랄드
        overmax_data::RecommendReasonKind::Retry => Color32::from_rgb(255, 95, 95),     // 코랄레드
        overmax_data::RecommendReasonKind::Unplayed => Color32::from_rgb(30, 200, 160), // 민트/청록 (신규)
        overmax_data::RecommendReasonKind::Provider => Color32::from_rgb(120, 130, 150), // 회색
    };
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same((3.0 * scale) as u8), color);
    ui.painter().text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(7.5 * scale),
        Color32::WHITE,
    );
    response.on_hover_text(reason_tooltip(reason));
}

fn reason_tooltip(reason: &overmax_data::RecommendReason) -> String {
    match reason.kind {
        overmax_data::RecommendReasonKind::Top50Attack => {
            crate::t!("reco-reason-top50-attack").to_string()
        }
        overmax_data::RecommendReasonKind::Top50Defend => {
            if let Some(rank) = reason.rank {
                crate::t!("reco-reason-top50-defend", rank = rank)
            } else {
                reason.detail.clone()
            }
        }
        overmax_data::RecommendReasonKind::Climbing => {
            crate::t!("reco-reason-climbing").to_string()
        }
        overmax_data::RecommendReasonKind::Recovery => {
            crate::t!("reco-reason-recovery").to_string()
        }
        overmax_data::RecommendReasonKind::Retry => crate::t!("reco-reason-retry").to_string(),
        overmax_data::RecommendReasonKind::Unplayed => {
            crate::t!("reco-reason-unplayed").to_string()
        }
        overmax_data::RecommendReasonKind::Provider => reason.detail.clone(),
    }
}

fn draw_entry_badge(ui: &mut egui::Ui, entry: &RecommendEntry, scale: f32) {
    let text = badge_text(entry);
    let width = if entry.floor_name.is_none() {
        28.0 * scale
    } else {
        36.0 * scale
    };
    let (cell, _) = ui.allocate_exact_size(
        Vec2::new(width, RECOMMEND_ROW_HEIGHT * scale),
        egui::Sense::hover(),
    );
    let rect = centered_badge_rect(cell, width, scale);
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((4.0 * scale) as u8),
        diff_color(entry.difficulty),
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(10.0 * scale),
        Color32::WHITE,
    );
}

fn draw_song_name(ui: &mut egui::Ui, entry: &RecommendEntry, width: f32, scale: f32) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, RECOMMEND_ROW_HEIGHT * scale),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(
                Label::new(song_name_text(entry, scale))
                    .truncate()
                    .selectable(false),
            );
        },
    );
}

fn draw_rate(ui: &mut egui::Ui, entry: &RecommendEntry, scale: f32) {
    let Some(rate) = entry.rate else {
        ui.label(
            RichText::new("——")
                .color(Theme::TEXT_MUTED)
                .font(FontId::proportional(11.0 * scale)),
        );
        return;
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0 * scale;
        ui.add(
            Label::new(
                RichText::new(format!("{rate:.2}%"))
                    .color(rate_color(rate))
                    .font(FontId::proportional(11.0 * scale))
                    .strong(),
            )
            .selectable(false),
        );
        if entry.is_max_combo {
            let mark = if rate >= 100.0 { "P" } else { "M" };
            draw_status_badge(ui, mark, Color32::from_rgb(48, 200, 255), scale);
        }
    });
}

fn draw_status_badge(ui: &mut egui::Ui, text: &str, color: Color32, scale: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0 * scale), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 8.0 * scale, color);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(9.0 * scale),
        Color32::WHITE,
    );
}

fn diff_label(diff: overmax_core::Difficulty, scale: f32) -> Label {
    Label::new(
        RichText::new(diff.as_str())
            .color(diff_color(diff))
            .font(FontId::proportional(11.0 * scale))
            .strong(),
    )
}

fn pattern_floor_label(
    pattern: Option<&PatternTabInfo>,
    active: bool,
    exists: bool,
    scale: f32,
) -> Label {
    Label::new(
        RichText::new(pattern_label(pattern))
            .color(pattern_text_color(active, exists))
            .font(FontId::proportional(10.0 * scale))
            .strong(),
    )
}

fn song_name_text(entry: &RecommendEntry, scale: f32) -> RichText {
    RichText::new(&entry.song_name)
        .color(Theme::TEXT_BRIGHT)
        .font(FontId::proportional(11.0 * scale))
        .strong()
}

fn badge_text(entry: &RecommendEntry) -> String {
    if entry.floor_name.is_none() {
        entry.difficulty.to_string()
    } else {
        format!("{} {}", entry.difficulty, entry.level.unwrap_or_default())
    }
}

fn tab_fill(active: bool, exists: bool) -> Color32 {
    if !exists {
        Theme::TAB_DIM_BG
    } else if active {
        Theme::TAB_ACTIVE_BG
    } else {
        Theme::TAB_INACTIVE_BG
    }
}

fn pattern_label(pattern: Option<&PatternTabInfo>) -> String {
    let Some(pattern) = pattern else {
        return "—".into();
    };
    pattern
        .floor_name
        .clone()
        .or_else(|| pattern.level.map(|level| format!("Lv{level}")))
        .unwrap_or_else(|| "—".into())
}

fn pattern_text_color(active: bool, exists: bool) -> Color32 {
    if active {
        Theme::TEXT_HINT
    } else if exists {
        Theme::TEXT_SECONDARY
    } else {
        Theme::TEXT_MUTED
    }
}

fn rate_color(rate: f64) -> Color32 {
    if rate >= 100.0 {
        Theme::TEXT_ACCENT
    } else if rate >= 99.8 {
        Theme::OK
    } else if rate >= 99.0 {
        Theme::TEXT_HINT
    } else {
        Theme::TEXT_BRIGHT
    }
}

fn recommend_row_inner_width() -> f32 {
    RECOMMEND_WIDTH - RECOMMEND_ROW_MARGIN_X * 2.0
}

fn centered_badge_rect(cell: Rect, width: f32, scale: f32) -> Rect {
    Rect::from_center_size(cell.center(), Vec2::new(width, BADGE_HEIGHT * scale))
}

#[cfg(test)]
mod tests {
    use super::{
        centered_badge_rect, pattern_label, recommend_row_inner_width, AssistMeta, GoldMeta,
        PatternTabInfo, BADGE_HEIGHT, RECOMMEND_ROW_HEIGHT,
    };
    use eframe::egui::{Pos2, Rect, Vec2};

    #[test]
    fn formats_pattern_tab_label() {
        let pattern = PatternTabInfo {
            diff: overmax_core::Difficulty::SC,
            level: Some(12),
            floor_name: Some("12.3".into()),
            gold: GoldMeta::default(),
            note: String::new(),
            assist_key: AssistMeta::default(),
            keypart: false,
        };

        assert_eq!(pattern_label(Some(&pattern)), "12.3");
    }

    #[test]
    fn recommendation_row_width_keeps_pyqt_margins_inside_row() {
        assert_eq!(recommend_row_inner_width(), 270.0);
    }

    #[test]
    fn badge_rect_is_vertically_centered_in_row() {
        let cell = Rect::from_min_size(Pos2::ZERO, Vec2::new(36.0, RECOMMEND_ROW_HEIGHT));
        let badge = centered_badge_rect(cell, 36.0, 1.0);

        assert_eq!(badge.height(), BADGE_HEIGHT);
        assert_eq!(badge.center().y, cell.center().y);
    }

    #[test]
    fn test_recommendation_reason_labels() {
        assert_eq!(
            overmax_data::RecommendReasonKind::Top50Attack.badge_label(),
            "TOP"
        );
        assert_eq!(
            overmax_data::RecommendReasonKind::Top50Defend.badge_label(),
            "DEF"
        );
        assert_eq!(
            overmax_data::RecommendReasonKind::Climbing.badge_label(),
            "UP"
        );
        assert_eq!(
            overmax_data::RecommendReasonKind::Recovery.badge_label(),
            "REST"
        );
        assert_eq!(
            overmax_data::RecommendReasonKind::Retry.badge_label(),
            "TRY"
        );
        assert_eq!(
            overmax_data::RecommendReasonKind::Unplayed.badge_label(),
            "CLR"
        );
    }
}
