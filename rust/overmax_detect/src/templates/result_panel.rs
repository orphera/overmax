//! 오픈매치 결과창에서 내 패널의 위치를 찾는다.
//!
//! "DJ POWER" 라벨은 내가 플레이한 패널 아래에만 뜬다. 2인 화면에서는 상대 패널도 같은
//! 모양이라 패널 테두리만으로는 내 쪽을 고를 수 없으므로, 이 라벨이 있는 자리를 찾아
//! 인원 배치(2인 / 1인·3인 이상)와 패널 쪽을 함께 정한다.
use crate::roi::RoiManager;
use overmax_core::{PanelSide, SceneType};
use overmax_frame::{CapturedFrame, ImageView};

const DJ_POWER_WIDTH: usize = 76;
const DJ_POWER_HEIGHT: usize = 16;
const DJ_POWER: &[u8] = include_bytes!("result_panel/dj_power-076x016.gray");
/// 샘플 실측: 일치 0.88(1440p)~0.999, 라벨이 없는 자리·화면은 최대 0.30.
const DJ_POWER_MIN: f64 = 0.7;

const CANDIDATES: [(SceneType, PanelSide); 4] = [
    (SceneType::ResultOpen3, PanelSide::Left),
    (SceneType::ResultOpen2, PanelSide::Left),
    (SceneType::ResultOpen2, PanelSide::Right),
    (SceneType::ResultOpen3, PanelSide::Right),
];

/// 고정 탐지 위치(`dj_power_probe_*`) 중 "DJ POWER" 라벨이 있는 패널 자리를 찾는다.
/// 어느 자리에도 없으면 `None`. 아틀라스 모드에서 캡처가 어느 쪽 패널을 복사할지 정하는 데 쓴다.
pub fn probe_own_result_panel(
    frame: &CapturedFrame,
    rois: &RoiManager,
) -> Option<(SceneType, PanelSide)> {
    let mut best: Option<((SceneType, PanelSide), f64)> = None;
    for (scene, side) in CANDIDATES {
        let name = match side {
            PanelSide::Left => "dj_power_probe_left",
            PanelSide::Right => "dj_power_probe_right",
        };
        let Some(score) = dj_power_score_at(frame, rois.get_roi_for_scene(name, scene)) else {
            continue;
        };
        if score >= DJ_POWER_MIN && best.is_none_or(|(_, b)| score > b) {
            best = Some(((scene, side), score));
        }
    }
    best.map(|(candidate, _)| candidate)
}

/// 내 패널 자리를 찾고, 그 패널을 읽는 ROI(`dj_power`)에도 라벨이 보이는지 확인한다.
/// 아틀라스 모드에서 캡처가 아직 반대쪽 패널을 복사하고 있으면 확인에 실패해 `None`이 된다.
pub fn detect_own_result_panel(
    frame: &CapturedFrame,
    rois: &RoiManager,
) -> Option<(SceneType, PanelSide)> {
    let (scene, side) = probe_own_result_panel(frame, rois)?;
    let panel = dj_power_score_at(frame, rois.get_roi_for_scene_side("dj_power", scene, side))?;
    (panel >= DJ_POWER_MIN).then_some((scene, side))
}

fn dj_power_score_at(frame: &CapturedFrame, roi: Option<overmax_frame::RoiRect>) -> Option<f64> {
    roi.and_then(|roi| roi.crop(frame))
        .map(|crop| dj_power_score(&crop))
}

/// 크롭을 템플릿 격자 칸마다 평균 내어 줄인 뒤 정규화 상호상관을 구한다.
/// 템플릿보다 작은 크롭(1080p보다 작은 창)은 글자가 뭉개져 다른 자리와 구별되지 않는다.
fn dj_power_score(crop: &ImageView<'_>) -> f64 {
    if crop.width < DJ_POWER_WIDTH || crop.height < DJ_POWER_HEIGHT {
        return 0.0;
    }
    let mut cells = [0.0_f64; DJ_POWER_WIDTH * DJ_POWER_HEIGHT];
    let mut counts = [0_u32; DJ_POWER_WIDTH * DJ_POWER_HEIGHT];
    for y in 0..crop.height {
        let ty = y * DJ_POWER_HEIGHT / crop.height;
        for (x, pixel) in crop.row(y).chunks_exact(4).take(crop.width).enumerate() {
            let tx = x * DJ_POWER_WIDTH / crop.width;
            let luma =
                overmax_cv::Bgr::from_bgra_slice(pixel).luma(overmax_cv::LumaMethod::Weighted);
            cells[ty * DJ_POWER_WIDTH + tx] += f64::from(luma);
            counts[ty * DJ_POWER_WIDTH + tx] += 1;
        }
    }
    let n = cells.len() as f64;
    let (mut sum, mut square, mut dot) = (0.0, 0.0, 0.0);
    let (mut t_sum, mut t_square) = (0.0, 0.0);
    for (i, (cell, count)) in cells.iter().zip(counts).enumerate() {
        let v = cell / f64::from(count.max(1));
        let t = f64::from(DJ_POWER[i]);
        sum += v;
        square += v * v;
        dot += v * t;
        t_sum += t;
        t_square += t * t;
    }
    let variance = n * square - sum * sum;
    let t_variance = n * t_square - t_sum * t_sum;
    if variance <= n || t_variance <= n {
        return 0.0;
    }
    (n * dot - sum * t_sum) / (variance * t_variance).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn load(path: &Path) -> Option<CapturedFrame> {
        let img = image::open(path).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let mut bgra = img.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Some(CapturedFrame {
            width: w as i32,
            height: h as i32,
            bgra,
        })
    }

    #[test]
    fn template_matches_declared_size() {
        assert_eq!(DJ_POWER.len(), DJ_POWER_WIDTH * DJ_POWER_HEIGHT);
    }

    /// scratch/ 샘플(커밋되지 않음)이 있을 때만 확인한다.
    #[test]
    fn finds_own_panel_in_scratch_samples() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch");
        let cases: &[(&str, Option<(SceneType, PanelSide)>)] = &[
            (
                "openmatch_right/1.jpg",
                Some((SceneType::ResultOpen3, PanelSide::Right)),
            ),
            (
                "openmatch_right/2.jpg",
                Some((SceneType::ResultOpen2, PanelSide::Right)),
            ),
            (
                "openmatch_right/3.jpg",
                Some((SceneType::ResultOpen2, PanelSide::Right)),
            ),
            (
                "other_screenshots/20260701124303_1.jpg",
                Some((SceneType::ResultOpen2, PanelSide::Left)),
            ),
            (
                "other_screenshots/20260701124917_1.jpg",
                Some((SceneType::ResultOpen2, PanelSide::Left)),
            ),
            (
                "openmatch3_results/4b_sc_20260706232653_1.jpg",
                Some((SceneType::ResultOpen3, PanelSide::Left)),
            ),
            (
                "openmatch3_results/20261005145918_1.jpg",
                Some((SceneType::ResultOpen3, PanelSide::Left)),
            ),
            ("other_screenshots/20260701011933_1.jpg", None),
        ];
        let mut checked = 0;
        for (rel, expected) in cases {
            let Some(frame) = load(&root.join(rel)) else {
                continue;
            };
            let rois = RoiManager::new(frame.width, frame.height);
            assert_eq!(detect_own_result_panel(&frame, &rois), *expected, "{rel}");
            checked += 1;
        }
        eprintln!("checked {checked} scratch samples");
    }
}
