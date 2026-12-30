//! 캡처 프레임과 ROI(관심 영역) 기하 타입.
//!
//! 캡처 쪽(`overmax-capture`)과 판독 쪽이 공유하는 BGRA 프레임 버퍼, 사각형, 창 기하,
//! 그리고 영역 단위 연산(크롭 뷰, 평균색, 썸네일 변화 감지, 픽셀 체크섬)을 제공한다.
//!
//! # 범용 항목
//! - [`CapturedFrame`]: BGRA8 프레임 (`width`, `height`, `bgra`)
//! - [`RoiRect`] / [`RawRoiRect`]: 끝점형 / 원점+크기형 사각형
//! - [`ImageView`], [`crop_roi`]: 복사 없는 영역 뷰
//! - [`make_thumbnail`], [`thumbnail_changed`], [`mean_abs_diff`], [`compute_pixel_checksum`]:
//!   매 프레임 무거운 판독을 건너뛰기 위한 변화 감지
//! - [`WindowRect`], [`WindowSnapshot`]: 화면 좌표의 창 위치·상태
//! - [`fit_centered`]: 비율이 다른 창 안에서 게임 화면이 놓인 자리
//!
//! # 아틀라스
//! [`AtlasLayout`], [`AtlasCopy`], [`build_atlas`]: 화면의 여러 사각형을 작은 프레임 한 장에 모으는
//! 범용 레이아웃과 CPU 구현. 게임별 슬롯 표는 이 크레이트 밖에서 만든다.
//!
//! ```
//! use overmax_frame::{crop_roi, CapturedFrame, RawRoiRect, RoiRect};
//!
//! let frame = CapturedFrame { width: 4, height: 4, bgra: vec![200; 4 * 4 * 4] };
//! let roi = RoiRect::from(RawRoiRect { x: 1, y: 1, width: 2, height: 2 });
//! let view = crop_roi(&frame, roi).unwrap();
//! assert_eq!(view.region_mean_bgr().b, 200);
//! ```
//!
//! 재사용 범위와 의존 방법: `docs/guides/module-contracts.md` §6.

mod atlas;
mod captured_frame;
mod fit;
mod roi_rect;
mod utils;
mod window;

pub use atlas::{build_atlas, AtlasCopy, AtlasLayout};
pub use captured_frame::CapturedFrame;
pub use fit::{fit_centered, Fit};
pub use roi_rect::{RawRoiRect, RoiRect};
pub use utils::{
    compute_pixel_checksum, crop_roi, make_thumbnail, mean_abs_diff, region_mean_bgr,
    thumbnail_changed, ImageRegion, ImageView,
};
pub use window::{WindowRect, WindowSnapshot};
