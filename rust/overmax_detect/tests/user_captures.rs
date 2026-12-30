//! 사람이 보내 준 실제 화면의 판독 확인. 그림은 커밋하지 않으므로 `scratch/`에 없으면 건너뛴다.

use overmax_core::SceneType;
use overmax_detect::{build_virtual_atlas, detect_max_combo, templates, RoiManager};
use overmax_frame::CapturedFrame;

fn load(name: &str) -> Option<image::DynamicImage> {
    let path = format!("{}/../../scratch/{name}", env!("CARGO_MANIFEST_DIR"));
    let image = image::open(path).ok();
    if image.is_none() {
        println!("skipped: scratch/{name} not found");
    }
    image
}

fn frame(image: &image::RgbaImage) -> CapturedFrame {
    let mut bgra = image.as_raw().clone();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    CapturedFrame {
        width: image.width() as i32,
        height: image.height() as i32,
        bgra,
    }
}

/// DXGI 캡처처럼 1080p로 줄인 화면.
fn frame_1080p(image: &image::DynamicImage) -> CapturedFrame {
    let filter = image::imageops::FilterType::Triangle;
    frame(&image::imageops::resize(image, 1920, 1080, filter))
}

fn rois(frame: &CapturedFrame, scene: SceneType) -> RoiManager {
    let mut rois = RoiManager::new(frame.width, frame.height);
    rois.set_scene(scene);
    rois
}

/// 디버그 빌드에서는 그림을 줄이는 데 몇 초씩 걸려서 그림마다 따로 돌린다.
fn for_each<T: Send>(cases: impl IntoIterator<Item = T>, check: impl Fn(T) + Sync) {
    std::thread::scope(|scope| {
        for case in cases {
            scope.spawn(|| check(case));
        }
    });
}

#[test]
fn reads_a_song_select_score_at_every_capture_size() {
    let names = [
        "capture_174804.png",
        "capture_175546.png",
        "capture_9858.png",
    ];
    for_each(names, |name| {
        let Some(image) = load(name) else { return };
        let native = frame(&image.to_rgba8());
        let full = frame_1080p(&image);
        let atlas = build_virtual_atlas(&full);

        let rate = rois(&native, SceneType::Freestyle)
            .and_then_roi(&native, "rate", |img| templates::detect_rate(img));
        assert_eq!(rate, Some(98.58), "{name}");
        for frame in [&native, &full, &atlas] {
            let score = rois(frame, SceneType::Freestyle).and_then_roi(
                frame,
                "score",
                templates::detect_score,
            );
            assert_eq!(score, Some(985869), "{name} {}", frame.width);
        }
    });
}

#[test]
fn reads_open_match_results_from_the_atlas() {
    let cases = [
        ("om_1.png", 1000000, 100.0),
        ("om_2.png", 999421, 99.94),
        ("om_3.png", 1000000, 100.0),
        ("om_4.png", 999558, 99.95),
        ("om_5.png", 993462, 99.34),
    ];
    for_each(cases, |(name, expected_score, expected_rate)| {
        let Some(image) = load(&format!("user_openmatch/{name}")) else {
            return;
        };
        let atlas = build_virtual_atlas(&frame_1080p(&image));
        let rois = rois(&atlas, SceneType::OpenMatch);

        let score = rois.and_then_roi(&atlas, "score", templates::detect_score);
        let rate = rois.and_then_roi(&atlas, "rate", |img| templates::detect_rate(img));
        assert_eq!(score, Some(expected_score), "{name}");
        assert_eq!(rate, Some(expected_rate), "{name}");
        assert!(detect_max_combo(&atlas, &rois), "{name}");
    });
}
