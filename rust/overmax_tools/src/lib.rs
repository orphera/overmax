//! Overmax 개발 도구 공용 코드 (앱 전용, 재사용 대상 아님).

use image::{imageops::FilterType, DynamicImage};
use overmax_frame::CapturedFrame;
use std::path::{Path, PathBuf};

/// 그림 파일의 내용을 그 크기 그대로 BGRA 프레임으로 읽는다.
pub fn decode_frame(bytes: &[u8]) -> Result<CapturedFrame, String> {
    image::load_from_memory(bytes)
        .map(to_frame)
        .map_err(|e| e.to_string())
}

/// 스크린샷을 판독기가 기대하는 1920x1080 BGRA 프레임으로 읽는다.
pub fn load_frame(path: &Path) -> Option<CapturedFrame> {
    let img = match image::open(path) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("cannot open {}: {e}", path.display());
            return None;
        }
    };
    let (w, h) = (img.width(), img.height());
    if (w, h) == (1920, 1080) {
        return Some(to_frame(img));
    }
    eprintln!("{}: resized from {w}x{h}", path.display());
    Some(to_frame(img.resize_exact(1920, 1080, FilterType::Lanczos3)))
}

fn to_frame(img: DynamicImage) -> CapturedFrame {
    let (width, height) = (img.width() as i32, img.height() as i32);
    let mut bgra = img.into_rgba8().into_raw();
    swap_red_blue(&mut bgra);
    CapturedFrame {
        width,
        height,
        bgra,
    }
}

/// RGBA와 BGRA를 서로 바꾼다.
pub fn swap_red_blue(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
}

/// 파일이면 그 파일을, 폴더면 그 안의 그림 파일을 이름 순서로 돌려준다.
pub fn image_files(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path.to_path_buf()];
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
        })
        .collect();
    files.sort();
    files
}
