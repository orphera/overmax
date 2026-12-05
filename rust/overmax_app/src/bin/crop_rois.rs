//! 전체 화면 스크린샷에서 rate/score ROI를 잘라 PNG로 저장한다.
//!
//! 사용법: `crop_rois <Freestyle|OpenMatch> <출력 폴더> <이미지 폴더 또는 파일>...`
//!
//! 판독기가 보는 것과 같은 영역을 얻기 위해 `verify_pipeline`과 같은 로더
//! (`bin_utils::load_frame`, 1920x1080 정규화)와 런타임 `RoiManager`의 좌표를 쓴다.
//! 출력 이름은 `verify_groundtruth --draft`가 읽는 `<숫자>_<씬>_<roi>.png` 형식이다.
//! 숫자는 원본 파일 이름의 숫자만 이어 붙인 것이다.
//!
//! 주의: 실제 캡처의 해상도 정규화(GPU bilinear)와 이 로더(Lanczos3)는 보간이 달라,
//! 1080p가 아닌 스크린샷의 크롭은 런타임과 픽셀 단위로 같지 않다.

use overmax_app::bin_utils::load_frame;
use overmax_core::SceneType;
use overmax_detect::RoiManager;
use std::path::{Path, PathBuf};

const ROIS: [&str; 2] = ["rate", "score"];

fn collect_inputs(args: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for arg in args {
        let path = PathBuf::from(arg);
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                let mut inner: Vec<PathBuf> =
                    entries.filter_map(|e| Some(e.ok()?.path())).collect();
                inner.sort();
                files.extend(inner);
            }
        } else {
            files.push(path);
        }
    }
    files.retain(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
    });
    files
}

fn crop_and_save(path: &Path, scene: SceneType, scene_tag: &str, out_dir: &Path) -> usize {
    let digits: String = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        eprintln!("skip {}: no digits in file name", path.display());
        return 0;
    }
    let Some(frame) = load_frame(path) else {
        return 0;
    };
    let rois = RoiManager::new(frame.width as i32, frame.height as i32);
    let mut saved = 0;
    for name in ROIS {
        let Some(view) = rois
            .get_roi_for_scene(name, scene)
            .and_then(|r| r.crop(&frame))
        else {
            continue;
        };
        let region = view.to_image_region();
        let mut rgba = region.bgra;
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let out = out_dir.join(format!("{digits}_{scene_tag}_{name}.png"));
        match image::save_buffer(
            &out,
            &rgba,
            region.width as u32,
            region.height as u32,
            image::ColorType::Rgba8,
        ) {
            Ok(()) => saved += 1,
            Err(e) => eprintln!("{}: {e}", out.display()),
        }
    }
    saved
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: crop_rois <Freestyle|OpenMatch> <out_dir> <image_dir_or_file>...");
        std::process::exit(2);
    }
    let (scene, scene_tag) = match args[1].as_str() {
        "Freestyle" => (SceneType::Freestyle, "freestyle"),
        "OpenMatch" => (SceneType::OpenMatch, "open_match"),
        other => {
            eprintln!("unsupported scene {other:?}; use Freestyle or OpenMatch");
            std::process::exit(2);
        }
    };
    let out_dir = PathBuf::from(&args[2]);
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("cannot create {}: {e}", out_dir.display());
        std::process::exit(2);
    }
    let inputs = collect_inputs(&args[3..]);
    let saved: usize = inputs
        .iter()
        .map(|p| crop_and_save(p, scene, scene_tag, &out_dir))
        .sum();
    eprintln!(
        "{} images, {saved} crops -> {}",
        inputs.len(),
        out_dir.display()
    );
}
