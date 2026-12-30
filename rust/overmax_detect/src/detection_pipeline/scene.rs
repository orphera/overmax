//! 씬 판별 (정적 씬 파싱, 결과·자켓 게이트, 엣지/색 검사).

use super::SceneMiss;
use crate::jacket_index::{JacketHit, JacketIndex};
use crate::roi::RoiManager;
use crate::templates::result_panel::detect_own_result_panel;
use crate::templates::FREESTYLE_RESULT_MODE_COLORS;
use overmax_core::{PanelSide, SceneType};
use overmax_cv::Bgr;
use overmax_frame::CapturedFrame;

const STRICT_EDGE_THRESHOLD: f32 = 25.0;

/// 알아본 화면과 그 화면의 곡.
pub(super) struct FoundScene {
    pub scene: SceneType,
    pub side: PanelSide,
    pub song_id: i32,
}

fn get_min_color_distance(mean: Bgr, colors: &[Bgr]) -> f32 {
    let mut min_dist = f32::MAX;
    for color in colors {
        let dist = mean.distance_f32(*color);
        if dist < min_dist {
            min_dist = dist;
        }
    }
    min_dist
}

pub fn detect_freestyle_result_colorbar_match(mean: Bgr) -> bool {
    get_min_color_distance(mean, &FREESTYLE_RESULT_MODE_COLORS) <= 40.0f32
}

pub fn check_open_match_badge(frame: &CapturedFrame, rois: &RoiManager) -> Option<SceneType> {
    // PlayerPanel ROI 엣지 확인
    let edge_strength_result_open3 = rois
        .get_roi_for_scene("player_panel", SceneType::ResultOpen3)
        .and_then(|roi| detect_rect_edges(frame, roi));

    let edge_strength_result_open2 = rois
        .get_roi_for_scene("player_panel", SceneType::ResultOpen2)
        .and_then(|roi| detect_rect_edges(frame, roi));

    match (edge_strength_result_open2, edge_strength_result_open3) {
        (Some(strength2), Some(strength3)) => {
            if strength2 >= STRICT_EDGE_THRESHOLD && strength3 >= STRICT_EDGE_THRESHOLD {
                return Some(if strength2 > strength3 {
                    SceneType::ResultOpen2
                } else {
                    SceneType::ResultOpen3
                });
            } else if strength2 >= STRICT_EDGE_THRESHOLD {
                return Some(SceneType::ResultOpen2);
            } else if strength3 >= STRICT_EDGE_THRESHOLD {
                return Some(SceneType::ResultOpen3);
            }
        }
        (Some(strength2), None) => {
            if strength2 >= STRICT_EDGE_THRESHOLD {
                return Some(SceneType::ResultOpen2);
            }
        }
        (None, Some(strength3)) => {
            if strength3 >= STRICT_EDGE_THRESHOLD {
                return Some(SceneType::ResultOpen3);
            }
        }
        (None, None) => {}
    }

    None
}

/// 오픈매치 결과창의 인원 배치와 내 패널 쪽을 판별한다.
///
/// 2인 화면은 상대 패널도 같은 모양이라 테두리만으로는 내 쪽을 고를 수 없다. 내 패널 아래에만
/// 뜨는 "DJ POWER" 라벨로 자리를 정하고, 그 자리의 패널 테두리로 한 번 더 확인한다.
/// 아틀라스 모드의 오른쪽 패널은 테두리 슬롯이 없어 라벨 확인만으로 정한다.
fn detect_open_match_result(
    frame: &CapturedFrame,
    rois: &RoiManager,
) -> Option<(SceneType, PanelSide)> {
    let (scene, side) = detect_own_result_panel(frame, rois)?;
    let Some(panel_roi) = rois.get_roi_for_scene_side("player_panel", scene, side) else {
        return Some((scene, side));
    };
    let edge = detect_rect_edges(frame, panel_roi)?;
    (edge >= STRICT_EDGE_THRESHOLD).then_some((scene, side))
}

fn detect_result_scene_via_edge(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
) -> Option<FoundScene> {
    // ResultFreestyle, ResultOpen3, ResultOpen2 재킷 ROI는 같은 위치를 공유함
    let jacket_roi = rois.get_roi_for_scene("jacket", SceneType::ResultFreestyle)?;
    let colorbar_roi = rois.get_roi_for_scene("mode_colorbar", SceneType::ResultFreestyle)?;
    let mean = overmax_frame::region_mean_bgr(frame, colorbar_roi);

    let is_freestyle_result = detect_freestyle_result_colorbar_match(mean);
    let open_match_scene = detect_open_match_result(frame, rois);
    let (scene, side) = if is_freestyle_result {
        (SceneType::ResultFreestyle, PanelSide::Left)
    } else {
        open_match_scene?
    };

    // 자켓까지 맞아야 결과창이다
    let hit = matcher.match_jacket(&jacket_roi.crop(frame)?.to_image_region())?;
    Some(FoundScene {
        scene,
        side,
        song_id: hit.song_id,
    })
}

/// 선곡 화면 하나를 찾는다: 자켓 옆에 카테고리 띠가 있고, 자켓이 아는 곡이어야 한다.
fn find_song_select(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
    scene: SceneType,
) -> Result<JacketHit, SceneMiss> {
    let jacket_roi = rois
        .get_roi_for_scene("jacket", scene)
        .filter(|roi| check_category_band_solid(frame, *roi, rois.scale()))
        .ok_or(SceneMiss::Band)?;
    jacket_roi
        .crop(frame)
        .and_then(|jacket| matcher.match_jacket(&jacket.to_image_region()))
        .ok_or(SceneMiss::Jacket)
}

pub(super) fn parse_static_scene(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
) -> Result<FoundScene, SceneMiss> {
    // 1. 결과창 감지 우선
    if let Some(found) = detect_result_scene_via_edge(frame, rois, matcher) {
        return Ok(found);
    }

    // 2. 선곡 화면 둘은 자켓 자리만 다르다. 둘 다 맞으면 유사도가 높은 쪽을 고른다
    let freestyle = find_song_select(frame, rois, matcher, SceneType::Freestyle);
    let open_match = find_song_select(frame, rois, matcher, SceneType::OpenMatch);
    let (scene, hit) = match (freestyle, open_match) {
        (Ok(f), Ok(o)) if o.similarity > f.similarity => (SceneType::OpenMatch, o),
        (Ok(f), _) => (SceneType::Freestyle, f),
        (Err(_), Ok(o)) => (SceneType::OpenMatch, o),
        (Err(SceneMiss::Band), Err(SceneMiss::Band)) => return Err(SceneMiss::Band),
        _ => return Err(SceneMiss::Jacket),
    };
    Ok(FoundScene {
        scene,
        side: PanelSide::Left,
        song_id: hit.song_id,
    })
}

pub fn detect_static_scene(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
) -> SceneType {
    parse_static_scene(frame, rois, matcher).map_or(SceneType::Unknown, |found| found.scene)
}

fn detect_rect_edges(frame: &CapturedFrame, roi: overmax_frame::RoiRect) -> Option<f32> {
    let margin = 8;
    roi.with_margin(margin)
        .and_then(frame, |ext_img| ext_img.detect_edges(margin as usize).ok())
}

fn check_category_band_solid(
    frame: &CapturedFrame,
    jacket_roi: overmax_frame::RoiRect,
    scale: f32,
) -> bool {
    let width = ((4.0 * scale).round() as i32).max(4);
    let band_roi = overmax_frame::RoiRect {
        x1: jacket_roi.x2,
        y1: jacket_roi.y1,
        x2: jacket_roi.x2 + width,
        y2: jacket_roi.y2,
    };

    // 띠 경계선 엣지 검사 우회 (자켓과 띠의 색상이 유사해 엣지가 뭉개지는 케이스 방지)
    // 3단계 통계 기준(최소 밝기 >= 60, 수직 편차 <= 20, 채도/무채색 정합성)으로 띠를 판별

    band_roi
        .and_then(frame, |band_img| {
            let total_pixels = band_img.width * band_img.height ;
            if total_pixels == 0 {
                return Some(false);
            }

            let mut sum_bgr = overmax_cv::Bgr::new(0.0, 0.0, 0.0);

            for y in 0..band_img.height {
                let row = band_img.row(y);
                for pixel in row.chunks_exact(4) {
                    sum_bgr += overmax_cv::Bgr::from_bgra_slice_f64(pixel);
                }
            }

            let mean = sum_bgr / total_pixels as f64;

            // 1. Brightness 가드 (>= 60.0)
            let brightness = mean.luma(overmax_cv::LumaMethod::Weighted);
            if brightness < 60.0 {
                return Some(false);
            }

            // 2. AvgDiff 수직 단색성 가드 (<= 20.0)
            let mut diff_sum = 0.0;
            for y in 0..band_img.height {
                let row = band_img.row(y);
                for pixel in row.chunks_exact(4) {
                    let px = overmax_cv::Bgr::from_bgra_slice_f64(pixel);
                    diff_sum += px.abs_diff(mean).sum_channels();
                }
            }

            let avg_diff = diff_sum / (total_pixels * 3) as f64;
            if avg_diff > 20.0 {
                return Some(false);
            }

            // 3. Saturation 및 무채색(Gray) 채널 균등성 검증
            let max_c = mean.max_channel();
            let min_c = mean.min_channel();
            let saturation = if max_c > 0.0 {
                (max_c - min_c) / max_c
            } else {
                0.0
            };

            if saturation < 0.15
                && mean.max_channel_diff() > 15.0 {
                    debug_println!(
                        "    [check_category_band_solid] Category band rejected: channel diff {:.1} > 15.0",
                        mean.max_channel_diff()
                    );
                    return Some(false);
                }

            debug_println!(
                "    [check_category_band_solid] Category band solid detected! brightness={:.1}, avg_diff={:.2}",
                brightness, avg_diff
            );
            Some(true)
        })
        .unwrap_or(false)
}
