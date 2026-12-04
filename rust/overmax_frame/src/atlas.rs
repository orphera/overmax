//! 범용 ROI 아틀라스: 화면의 여러 사각형을 작은 프레임 한 장에 모은다.
//!
//! 어떤 사각형을 어디에 놓을지는 [`AtlasLayout`]으로 실행 중에 정한다. 게임별 슬롯 표는
//! 이 모듈 밖에서 레이아웃을 만들어 넘긴다.

use crate::{CapturedFrame, RawRoiRect};

/// 원본 프레임의 `src` 사각형을 아틀라스의 (`dst_x`, `dst_y`) 위치로 복사하는 항목.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasCopy {
    pub src: RawRoiRect,
    pub dst_x: i32,
    pub dst_y: i32,
}

/// 아틀라스 크기와 복사 목록.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasLayout {
    pub width: u32,
    pub height: u32,
    pub copies: Vec<AtlasCopy>,
}

/// `layout`대로 `frame`의 사각형들을 모은 BGRA 아틀라스를 CPU에서 만든다.
///
/// 원본 프레임이나 아틀라스 범위를 벗어나는 항목은 건너뛰고, 채워지지 않은 픽셀은 0이다.
/// GPU 캡처의 아틀라스 모드와 같은 결과를 만들어 테스트·검증 도구에서 쓴다.
pub fn build_atlas(frame: &CapturedFrame, layout: &AtlasLayout) -> CapturedFrame {
    let atlas_w = layout.width as i32;
    let atlas_h = layout.height as i32;
    let atlas_stride = layout.width as usize * 4;
    let src_stride = frame.width.max(0) as usize * 4;
    let mut bgra = vec![0u8; atlas_stride * layout.height as usize];

    for copy in &layout.copies {
        let RawRoiRect {
            x: sx,
            y: sy,
            width: sw,
            height: sh,
        } = copy.src;
        let (dx, dy) = (copy.dst_x, copy.dst_y);
        if sx < 0 || sy < 0 || sw <= 0 || sh <= 0 || sx + sw > frame.width || sy + sh > frame.height
        {
            continue;
        }
        if dx < 0 || dy < 0 || dx + sw > atlas_w || dy + sh > atlas_h {
            continue;
        }

        let copy_bytes = sw as usize * 4;
        for row in 0..sh {
            let src_idx = (sy + row) as usize * src_stride + sx as usize * 4;
            let dst_idx = (dy + row) as usize * atlas_stride + dx as usize * 4;
            bgra[dst_idx..dst_idx + copy_bytes]
                .copy_from_slice(&frame.bgra[src_idx..src_idx + copy_bytes]);
        }
    }

    CapturedFrame {
        width: atlas_w,
        height: atlas_h,
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern_frame(w: i32, h: i32) -> CapturedFrame {
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                bgra.extend_from_slice(&[x as u8, y as u8, (x ^ y) as u8, 255]);
            }
        }
        CapturedFrame {
            width: w,
            height: h,
            bgra,
        }
    }

    fn pixel(frame: &CapturedFrame, x: i32, y: i32) -> &[u8] {
        let i = ((y * frame.width + x) * 4) as usize;
        &frame.bgra[i..i + 4]
    }

    #[test]
    fn copies_rects_and_skips_out_of_bounds() {
        let frame = pattern_frame(32, 16);
        let layout = AtlasLayout {
            width: 8,
            height: 8,
            copies: vec![
                AtlasCopy {
                    src: RawRoiRect {
                        x: 10,
                        y: 5,
                        width: 3,
                        height: 2,
                    },
                    dst_x: 1,
                    dst_y: 2,
                },
                // 원본 범위 밖
                AtlasCopy {
                    src: RawRoiRect {
                        x: 30,
                        y: 0,
                        width: 4,
                        height: 1,
                    },
                    dst_x: 0,
                    dst_y: 0,
                },
                // 아틀라스 범위 밖
                AtlasCopy {
                    src: RawRoiRect {
                        x: 0,
                        y: 0,
                        width: 4,
                        height: 1,
                    },
                    dst_x: 6,
                    dst_y: 0,
                },
            ],
        };
        let atlas = build_atlas(&frame, &layout);
        assert_eq!((atlas.width, atlas.height), (8, 8));
        assert_eq!(pixel(&atlas, 1, 2), pixel(&frame, 10, 5));
        assert_eq!(pixel(&atlas, 3, 3), pixel(&frame, 12, 6));
        assert_eq!(pixel(&atlas, 0, 0), &[0, 0, 0, 0]);
        assert_eq!(pixel(&atlas, 7, 0), &[0, 0, 0, 0]);
    }
}
