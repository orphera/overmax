//! 화면에서 결과창과 선곡 화면을 알아본다.

use super::SceneMiss;
use crate::jacket_index::{JacketHit, JacketIndex};
use crate::roi::RoiManager;
use crate::templates::result_panel::detect_own_result_panel;
use crate::templates::FREESTYLE_RESULT_MODE_COLORS;
use overmax_core::{PanelSide, SceneType};
use overmax_cv::Bgr;
use overmax_frame::{CapturedFrame, RoiRect};

/// 알아본 화면과 그 화면의 곡.
pub(super) struct FoundScene {
    pub scene: SceneType,
    pub side: PanelSide,
    pub jacket: JacketHit,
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

fn detect_result_scene(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
) -> Option<FoundScene> {
    // ResultFreestyle, ResultOpen3, ResultOpen2 재킷 ROI는 같은 위치를 공유함
    let jacket_roi = rois.get_roi_for_scene("jacket", SceneType::ResultFreestyle)?;
    let colorbar_roi = rois.get_roi_for_scene("mode_colorbar", SceneType::ResultFreestyle)?;
    let mean = overmax_frame::region_mean_bgr(frame, colorbar_roi);

    let is_freestyle_result = detect_freestyle_result_colorbar_match(mean);
    let (scene, side) = if is_freestyle_result {
        (SceneType::ResultFreestyle, PanelSide::Left)
    } else {
        detect_own_result_panel(frame, rois)?
    };

    // 자켓까지 맞아야 결과창이다
    let jacket = matcher.match_jacket(&jacket_roi.crop(frame)?.to_image_region())?;
    Some(FoundScene {
        scene,
        side,
        jacket,
    })
}

/// 선곡 화면 하나를 찾는다: 자켓 옆에 카테고리 띠가 있고, 자켓이 아는 곡이어야 한다.
fn find_song_select(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
    scene: SceneType,
) -> Result<JacketHit, SceneMiss> {
    if !check_category_band_solid(frame, rois, scene) {
        return Err(SceneMiss::Band);
    }
    rois.get_roi_for_scene("jacket", scene)
        .and_then(|roi| roi.crop(frame))
        .and_then(|jacket| matcher.match_jacket(&jacket.to_image_region()))
        .ok_or(SceneMiss::Jacket)
}

pub(super) fn parse_static_scene(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
) -> Result<FoundScene, SceneMiss> {
    // 1. 결과창 감지 우선
    if let Some(found) = detect_result_scene(frame, rois, matcher) {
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
        jacket: hit,
    })
}

pub fn detect_static_scene(
    frame: &CapturedFrame,
    rois: &RoiManager,
    matcher: &impl JacketIndex,
) -> SceneType {
    parse_static_scene(frame, rois, matcher).map_or(SceneType::Unknown, |found| found.scene)
}

/// 카테고리 띠에서 온전히 띠의 색인 열만 고른다. 띠는 1080p에서도 4px뿐이고 바로 바깥은 다른
/// 색이라, 작은 창에서 한 열만 넘어가도 단색으로 보이지 않는다. 화소의 한가운데가 띠의 첫 열과
/// 마지막 열의 한가운데 사이에 들어야 한다. 1080p와 아틀라스에서는 네 열 그대로다.
fn category_band_roi(rois: &RoiManager, scene: SceneType) -> Option<RoiRect> {
    let band = crate::regions::find("jacket_band", scene)?.screen_rect(PanelSide::Left);
    let (left, _) = rois.exact_origin("jacket_band", scene, PanelSide::Left)?;
    let center = |column: i32| left + (column as f32 + 0.5) * rois.scale() - 0.5;
    Some(RoiRect {
        x1: center(0).ceil() as i32,
        x2: center(band.width - 1).floor() as i32 + 1,
        ..rois.get_roi_for_scene("jacket_band", scene)?
    })
}

fn check_category_band_solid(frame: &CapturedFrame, rois: &RoiManager, scene: SceneType) -> bool {
    let Some(band_roi) = category_band_roi(rois, scene) else {
        return false;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 띠는 창 크기와 관계없이 찾고, 1080p에서는 표의 네 열을 그대로 읽는다.
    #[test]
    fn finds_the_category_band_in_windows_of_any_size() {
        let scenes = [SceneType::Freestyle, SceneType::OpenMatch];
        for scene in scenes {
            for (width, height) in [(1920, 1080), (512, 512)] {
                let rois = RoiManager::new(width, height);
                let table = rois.get_roi_for_scene("jacket_band", scene);
                assert_eq!(category_band_roi(&rois, scene), table);
            }
        }

        // 마지막은 16:10 창이라 위아래에 검은 띠가 있다.
        for (width, height, bar) in [
            (1024, 576, 0),
            (1280, 720, 0),
            (1366, 768, 0),
            (1600, 900, 0),
            (1760, 990, 0),
            (1920, 1080, 0),
            (2560, 1440, 0),
            (1440, 810, 45),
        ] {
            let scale = width as f32 / 1920.0;
            let blank = CapturedFrame {
                width,
                height: height + bar * 2,
                bgra: vec![0; (width * (height + bar * 2) * 4) as usize],
            };
            let rois = RoiManager::new(blank.width, blank.height);
            for scene in scenes {
                let band = crate::regions::find("jacket_band", scene).unwrap();
                let band = band.screen_rect(PanelSide::Left);
                let (left, right) = (band.x as f32, (band.x + band.width) as f32);
                let mut frame = blank.clone();
                for y in 0..height {
                    // 왼쪽은 검은 자켓, 오른쪽은 줄무늬 배경. 화소는 걸친 넓이만큼 띠의 색을 띤다
                    let beside = if y / 4 % 2 == 0 { 255.0 } else { 0.0 };
                    for x in (left * scale) as i32 - 2..(right * scale) as i32 + 8 {
                        let (from, to) = (x as f32 / scale, (x + 1) as f32 / scale);
                        let share = |a: f32, b: f32| (to.min(b) - from.max(a)).max(0.0) * scale;
                        let value = 150.0 * share(left, right) + beside * share(right, f32::MAX);
                        let i = (((y + bar) * width + x) * 4) as usize;
                        frame.bgra[i..i + 3].fill(value.round() as u8);
                    }
                }
                assert!(!check_category_band_solid(&blank, &rois, scene));
                assert!(
                    check_category_band_solid(&frame, &rois, scene),
                    "{width}x{height} {scene:?}"
                );
            }
        }
    }
}
