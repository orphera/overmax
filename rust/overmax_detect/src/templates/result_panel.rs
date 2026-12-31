//! 오픈매치 결과창에서 내 패널의 위치를 찾는다.
//!
//! "DJ POWER" 라벨은 내가 플레이한 패널 아래에만 뜬다. 2인 화면에서는 상대 패널도 같은
//! 모양이라 패널 테두리만으로는 내 쪽을 고를 수 없으므로, 이 라벨이 있는 자리를 찾아
//! 인원 배치(2인 / 1인·3인 이상)와 패널 쪽을 함께 정한다.
use crate::roi::RoiManager;
use overmax_core::{PanelSide, SceneType};
use overmax_frame::{CapturedFrame, RoiRect};

const DJ_POWER_WIDTH: usize = 76;
const DJ_POWER_HEIGHT: usize = 16;
const DJ_POWER: &[u8] = include_bytes!("result_panel/dj_power-076x016.gray");
/// 샘플 실측(높이 720~1440): 일치 0.80~0.999, 라벨이 없는 자리·화면은 최대 0.25.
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
        let Some(score) = dj_power_score(frame, rois, name, scene, side) else {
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
    let panel = dj_power_score(frame, rois, "dj_power", scene, side)?;
    (panel >= DJ_POWER_MIN).then_some((scene, side))
}

/// 템플릿 칸마다 화면의 그 자리를 읽어 정규화 상호상관을 구한다.
/// 글자 획이 1~2px라서 1px만 어긋나도 점수가 무너진다. 창 크기에 맞춰 소수점 자리까지 계산하고
/// 이웃한 네 화소를 섞어 읽는다.
fn dj_power_score(
    frame: &CapturedFrame,
    rois: &RoiManager,
    name: &str,
    scene: SceneType,
    side: PanelSide,
) -> Option<f64> {
    let (left, top) = rois.exact_origin(name, scene, side)?;
    let scale = rois.scale();
    let area = RoiRect {
        x1: left.floor() as i32,
        y1: top.floor() as i32,
        x2: (left + DJ_POWER_WIDTH as f32 * scale).ceil() as i32 + 1,
        y2: (top + DJ_POWER_HEIGHT as f32 * scale).ceil() as i32 + 1,
    };
    let view = area.crop(frame)?;
    if view.width < 2 || view.height < 2 {
        return None;
    }
    let luma: Vec<f32> = (0..view.height)
        .flat_map(|y| view.row(y).chunks_exact(4))
        .map(|p| overmax_cv::Bgr::from_bgra_slice(p).luma(overmax_cv::LumaMethod::Weighted))
        .map(f32::from)
        .collect();

    // 칸의 한가운데가 놓이는 화소와, 그다음 화소 쪽으로 치우친 정도
    let place = |start: f32, index: usize, len: usize| {
        let at = (start + (index as f32 + 0.5) * scale - 0.5).max(0.0);
        let pixel = (at as usize).min(len - 2);
        (pixel, (at - pixel as f32).min(1.0))
    };
    let columns: [(usize, f32); DJ_POWER_WIDTH] =
        std::array::from_fn(|x| place(left - area.x1 as f32, x, view.width));
    let mut cells = [0.0_f64; DJ_POWER_WIDTH * DJ_POWER_HEIGHT];
    for (y, line) in cells.chunks_exact_mut(DJ_POWER_WIDTH).enumerate() {
        let (y, dy) = place(top - area.y1 as f32, y, view.height);
        let (upper, lower) = luma[y * view.width..].split_at(view.width);
        for (cell, (x, dx)) in line.iter_mut().zip(columns) {
            let mix = |row: &[f32]| row[x] * (1.0 - dx) + row[x + 1] * dx;
            *cell = f64::from(mix(upper) * (1.0 - dy) + mix(lower) * dy);
        }
    }
    let n = cells.len() as f64;
    let (mut sum, mut square, mut dot) = (0.0, 0.0, 0.0);
    let (mut t_sum, mut t_square) = (0.0, 0.0);
    for (v, t) in cells.iter().zip(DJ_POWER) {
        let t = f64::from(*t);
        sum += v;
        square += v * v;
        dot += v * t;
        t_sum += t;
        t_square += t * t;
    }
    let variance = n * square - sum * sum;
    let t_variance = n * t_square - t_sum * t_sum;
    if variance <= n || t_variance <= n {
        return Some(0.0);
    }
    Some((n * dot - sum * t_sum) / (variance * t_variance).sqrt())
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

    /// 라벨은 창 크기와 관계없이 찾는다. GDI와 Linux 캡처는 창 크기 그대로 넘긴다.
    #[test]
    fn finds_the_label_in_windows_of_any_size() {
        // 1080p 화면에서 라벨 왼쪽 위로부터 (x, y)만큼 떨어진 화소
        let screen = |x: i32, y: i32| {
            let inside =
                (0..DJ_POWER_WIDTH as i32).contains(&x) && (0..DJ_POWER_HEIGHT as i32).contains(&y);
            let i = y * DJ_POWER_WIDTH as i32 + x;
            f32::from(if inside { DJ_POWER[i as usize] } else { 20 })
        };
        // 마지막은 16:10 창이라 위아래에 검은 띠가 있다.
        for (width, height, bar) in [
            (1280, 720, 0),
            (1366, 768, 0),
            (1600, 900, 0),
            (1920, 1080, 0),
            (2560, 1440, 0),
            (1440, 810, 45),
        ] {
            let scale = width as f32 / 1920.0;
            let blank = CapturedFrame {
                width,
                height: height + bar * 2,
                bgra: vec![20; (width * (height + bar * 2) * 4) as usize],
            };
            let rois = RoiManager::new(blank.width, blank.height);
            assert_eq!(detect_own_result_panel(&blank, &rois), None);
            for (scene, side) in CANDIDATES {
                let mut frame = blank.clone();
                let label = crate::regions::find("dj_power", scene).unwrap();
                let label = label.screen_rect(side);
                let start = |v: i32| (v as f32 * scale) as i32 - 1;
                for y in start(label.y)..start(label.y + label.height) + 3 {
                    for x in start(label.x)..start(label.x + label.width) + 3 {
                        let u = (x as f32 + 0.5) / scale - 0.5 - label.x as f32;
                        let v = (y as f32 + 0.5) / scale - 0.5 - label.y as f32;
                        let (u0, v0) = (u.floor() as i32, v.floor() as i32);
                        let (du, dv) = (u - u0 as f32, v - v0 as f32);
                        let row = |v| screen(u0, v) * (1.0 - du) + screen(u0 + 1, v) * du;
                        let value = row(v0) * (1.0 - dv) + row(v0 + 1) * dv;
                        let i = (((y + bar) * width + x) * 4) as usize;
                        frame.bgra[i..i + 4].fill(value.round() as u8);
                    }
                }
                assert_eq!(
                    detect_own_result_panel(&frame, &rois),
                    Some((scene, side)),
                    "{width}x{height}"
                );
            }
        }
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
