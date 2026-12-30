//! 화면에서 읽는 자리의 표.
//!
//! 한 줄이 자리 하나다: 어느 화면의, 무엇이, 1920x1080 화면의 어디에 있고, 512x512 아틀라스의
//! 어디에 복사되는가. 전체 화면을 읽을 때도, 아틀라스를 만들고 읽을 때도 이 표만 쓴다.

use overmax_core::{PanelSide, SceneType};
use overmax_frame::{AtlasCopy, AtlasLayout, CapturedFrame, RawRoiRect};

/// GPU 아틀라스의 크기.
pub const ATLAS_WIDTH: u32 = 512;
pub const ATLAS_HEIGHT: u32 = 512;

/// 화면을 알아내는 데 쓰므로 어느 화면에도 속하지 않는 자리.
const ANYWHERE: &[SceneType] = &[SceneType::Unknown];
const FREESTYLE: &[SceneType] = &[SceneType::Freestyle];
const OPEN_MATCH: &[SceneType] = &[SceneType::OpenMatch];
const RESULT_FREESTYLE: &[SceneType] = &[SceneType::ResultFreestyle];
const RESULT_OPEN3: &[SceneType] = &[SceneType::ResultOpen3];
const RESULT_OPEN2: &[SceneType] = &[SceneType::ResultOpen2];
const RESULTS: &[SceneType] = &[
    SceneType::ResultFreestyle,
    SceneType::ResultOpen3,
    SceneType::ResultOpen2,
];

/// 기어가 오른쪽일 때 오픈매치 결과창의 내 패널이 옮겨 가는 거리 (실측).
/// 패널 안의 배치는 뒤집히지 않는다.
const RESULT_OPEN3_DX: i32 = 1180;
const RESULT_OPEN2_DX: i32 = 980;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    scenes: &'static [SceneType],
    name: &'static str,
    /// 1920x1080 화면에서의 자리
    screen: RawRoiRect,
    /// 아틀라스에서의 왼쪽 위. 크기는 화면에서와 같다
    atlas: (i32, i32),
    /// 내 패널이 오른쪽일 때 옮겨 가는 거리. 패널 밖의 자리는 0
    right_dx: i32,
}

const fn at(
    scenes: &'static [SceneType],
    name: &'static str,
    (x, y, width, height): (i32, i32, i32, i32),
    atlas: (i32, i32),
) -> Region {
    Region {
        scenes,
        name,
        screen: RawRoiRect {
            x,
            y,
            width,
            height,
        },
        atlas,
        right_dx: 0,
    }
}

/// `jacket_band`는 자켓 바로 오른쪽의 카테고리 띠다. 씬 판별이 자켓 자리에서 이어 읽으므로
/// 아틀라스에서도 자켓 옆에 붙어 있어야 한다.
const REGIONS: [Region; 50] = [
    at(ANYWHERE, "gp_center_left", (702, 80, 7, 257), (0, 0)),
    at(ANYWHERE, "gp_center_right", (1211, 80, 7, 257), (7, 0)),
    at(ANYWHERE, "gp_left_left", (102, 80, 7, 257), (14, 0)),
    at(ANYWHERE, "gp_left_right", (611, 80, 7, 257), (21, 0)),
    at(ANYWHERE, "gp_right_left", (1342, 80, 7, 257), (28, 0)),
    at(ANYWHERE, "gp_right_right", (1851, 80, 7, 257), (35, 0)),
    at(ANYWHERE, "pause_title", (731, 177, 148, 28), (311, 320)),
    at(FREESTYLE, "jacket", (710, 533, 60, 60), (409, 94)),
    at(FREESTYLE, "jacket_band", (770, 533, 4, 60), (469, 94)),
    at(FREESTYLE, "max_combo_badge", (409, 585, 36, 36), (473, 60)),
    at(FREESTYLE, "diff_panel_NM", (98, 488, 110, 28), (191, 395)),
    at(FREESTYLE, "diff_panel_HD", (218, 488, 110, 28), (298, 350)),
    at(FREESTYLE, "diff_panel_MX", (338, 488, 110, 28), (191, 423)),
    at(FREESTYLE, "diff_panel_SC", (458, 488, 110, 28), (97, 271)),
    at(FREESTYLE, "score", (173, 558, 104, 24), (408, 348)),
    at(FREESTYLE, "rate", (172, 583, 104, 22), (408, 372)),
    at(FREESTYLE, "btn_mode", (80, 130, 5, 5), (359, 162)),
    at(OPEN_MATCH, "jacket", (664, 533, 60, 60), (409, 154)),
    at(OPEN_MATCH, "jacket_band", (724, 533, 4, 60), (469, 154)),
    at(OPEN_MATCH, "max_combo_badge", (398, 601, 36, 36), (473, 96)),
    at(OPEN_MATCH, "diff_panel_NM", (82, 467, 116, 31), (75, 364)),
    at(OPEN_MATCH, "diff_panel_HD", (202, 467, 116, 31), (75, 395)),
    at(OPEN_MATCH, "diff_panel_MX", (322, 467, 116, 31), (97, 240)),
    at(OPEN_MATCH, "diff_panel_SC", (442, 467, 116, 31), (213, 240)),
    at(OPEN_MATCH, "score", (77, 558, 106, 20), (301, 378)),
    at(OPEN_MATCH, "rate", (197, 558, 103, 20), (407, 394)),
    at(OPEN_MATCH, "btn_mode", (60, 130, 5, 5), (0, 506)),
    at(RESULT_FREESTYLE, "mode_colorbar", (60, 0, 6, 96), (0, 257)),
    at(RESULT_FREESTYLE, "score", (759, 710, 407, 94), (42, 0)),
    at(
        RESULT_FREESTYLE,
        "max_combo_badge",
        (1024, 521, 75, 75),
        (0, 353),
    ),
    at(RESULT_FREESTYLE, "mode_digit", (78, 28, 50, 68), (359, 94)),
    at(RESULTS, "jacket", (705, 14, 60, 60), (449, 0)),
    at(RESULT_FREESTYLE, "rate", (891, 608, 129, 32), (75, 332)),
    at(
        RESULT_FREESTYLE,
        "diff_panel",
        (709, 86, 90, 18),
        (313, 271),
    ),
    at(
        RESULT_OPEN3,
        "max_combo_badge",
        (437, 591, 75, 75),
        (0, 428),
    )
    .right(RESULT_OPEN3_DX),
    at(RESULT_OPEN3, "score", (211, 753, 317, 74), (42, 94)).right(RESULT_OPEN3_DX),
    at(RESULT_OPEN3, "rate", (293, 673, 107, 30), (204, 320)).right(RESULT_OPEN3_DX),
    at(
        RESULT_OPEN3,
        "openmatch_diff",
        (410, 841, 106, 18),
        (301, 398),
    )
    .right(RESULT_OPEN3_DX),
    at(RESULT_OPEN3, "openmatch_mode", (212, 830, 5, 5), (5, 506)).right(RESULT_OPEN3_DX),
    at(RESULT_OPEN3, "dj_power", (216, 952, 76, 16), (329, 240)).right(RESULT_OPEN3_DX),
    at(
        RESULT_OPEN3,
        "dj_power_probe_left",
        (216, 952, 76, 16),
        (403, 284),
    ),
    at(
        RESULT_OPEN3,
        "dj_power_probe_right",
        (1396, 952, 76, 16),
        (207, 289),
    ),
    at(
        RESULT_OPEN2,
        "max_combo_badge",
        (537, 591, 75, 75),
        (22, 257),
    )
    .right(RESULT_OPEN2_DX),
    at(RESULT_OPEN2, "score", (311, 753, 320, 72), (42, 168)).right(RESULT_OPEN2_DX),
    at(RESULT_OPEN2, "rate", (403, 673, 107, 31), (191, 364)).right(RESULT_OPEN2_DX),
    at(
        RESULT_OPEN2,
        "openmatch_diff",
        (510, 841, 106, 18),
        (207, 271),
    )
    .right(RESULT_OPEN2_DX),
    at(RESULT_OPEN2, "openmatch_mode", (312, 830, 5, 5), (10, 506)).right(RESULT_OPEN2_DX),
    at(RESULT_OPEN2, "dj_power", (316, 952, 76, 16), (403, 268)).right(RESULT_OPEN2_DX),
    at(
        RESULT_OPEN2,
        "dj_power_probe_left",
        (316, 952, 76, 16),
        (283, 289),
    ),
    at(
        RESULT_OPEN2,
        "dj_power_probe_right",
        (1296, 952, 76, 16),
        (97, 299),
    ),
];

impl Region {
    const fn right(self, right_dx: i32) -> Self {
        Self { right_dx, ..self }
    }

    /// 1920x1080 화면에서의 자리. 내 패널에 속한 자리는 패널 쪽을 따라간다.
    pub(crate) fn screen_rect(&self, side: PanelSide) -> RawRoiRect {
        let dx = match side {
            PanelSide::Left => 0,
            PanelSide::Right => self.right_dx,
        };
        RawRoiRect {
            x: self.screen.x + dx,
            ..self.screen
        }
    }

    /// 아틀라스에서의 자리. 캡처가 내 패널 쪽을 복사하므로 패널 쪽과 무관하다.
    pub(crate) fn atlas_rect(&self) -> RawRoiRect {
        RawRoiRect {
            x: self.atlas.0,
            y: self.atlas.1,
            ..self.screen
        }
    }
}

pub(crate) fn find(name: &str, scene: SceneType) -> Option<&'static Region> {
    REGIONS
        .iter()
        .find(|r| r.name == name && r.scenes.contains(&scene))
}

/// 전체 화면에서 아틀라스를 만든다 (오프라인 검증용). 내 패널은 왼쪽이라고 본다.
pub fn build_virtual_atlas(frame: &CapturedFrame) -> CapturedFrame {
    build_virtual_atlas_for_side(frame, PanelSide::Left)
}

/// 캡처가 `side` 쪽 결과창 패널을 복사할 때와 같은 아틀라스를 만든다.
pub fn build_virtual_atlas_for_side(frame: &CapturedFrame, side: PanelSide) -> CapturedFrame {
    overmax_frame::build_atlas(frame, &atlas_layout_for_side(side))
}

/// 오픈매치 결과창의 내 패널이 `side`에 있을 때 화면에서 아틀라스로 복사할 목록.
pub fn atlas_layout_for_side(side: PanelSide) -> AtlasLayout {
    AtlasLayout {
        width: ATLAS_WIDTH,
        height: ATLAS_HEIGHT,
        copies: REGIONS
            .iter()
            .map(|r| AtlasCopy {
                src: r.screen_rect(side),
                dst_x: r.atlas.0,
                dst_y: r.atlas.1,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roi::RoiManager;

    fn inside(r: RawRoiRect, width: i32, height: i32) -> bool {
        r.x >= 0 && r.y >= 0 && r.x + r.width <= width && r.y + r.height <= height
    }

    #[test]
    fn regions_fit_the_screen_and_the_atlas_without_overlap() {
        for (i, a) in REGIONS.iter().enumerate() {
            for side in [PanelSide::Left, PanelSide::Right] {
                assert!(inside(a.screen_rect(side), 1920, 1080), "{a:?}");
            }
            let r = a.atlas_rect();
            assert!(inside(r, ATLAS_WIDTH as i32, ATLAS_HEIGHT as i32), "{a:?}");
            for b in &REGIONS[i + 1..] {
                let s = b.atlas_rect();
                let apart = r.x + r.width <= s.x
                    || s.x + s.width <= r.x
                    || r.y + r.height <= s.y
                    || s.y + s.height <= r.y;
                assert!(apart, "{a:?} overlaps {b:?}");
                assert!(
                    a.name != b.name || !a.scenes.iter().any(|s| b.scenes.contains(s)),
                    "{a:?} is hidden by {b:?}"
                );
            }
        }
    }

    #[test]
    fn category_band_touches_its_jacket_on_the_screen_and_in_the_atlas() {
        for scene in [SceneType::Freestyle, SceneType::OpenMatch] {
            let jacket = find("jacket", scene).unwrap();
            let band = find("jacket_band", scene).unwrap();
            for (j, b) in [
                (jacket.screen, band.screen),
                (jacket.atlas_rect(), band.atlas_rect()),
            ] {
                assert_eq!((b.x, b.y, b.height), (j.x + j.width, j.y, j.height));
            }
        }
    }

    /// 어느 자리든 전체 화면에서 읽은 것과 아틀라스에서 읽은 것이 같다.
    #[test]
    fn atlas_holds_the_same_pixels_as_the_screen() {
        let mut seed = 1u32;
        let screen = CapturedFrame {
            width: 1920,
            height: 1080,
            bgra: (0..1920 * 1080 * 4)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed >> 24) as u8
                })
                .collect(),
        };
        let screen_rois = RoiManager::new(1920, 1080);
        let atlas_rois = RoiManager::new(ATLAS_WIDTH as i32, ATLAS_HEIGHT as i32);
        for side in [PanelSide::Left, PanelSide::Right] {
            let atlas = build_virtual_atlas_for_side(&screen, side);
            for region in &REGIONS {
                for &scene in region.scenes {
                    let read = |rois: &RoiManager, frame: &CapturedFrame| {
                        let roi = rois.get_roi_for_scene_side(region.name, scene, side);
                        roi.unwrap().crop(frame).unwrap().to_image_region()
                    };
                    assert_eq!(
                        read(&screen_rois, &screen),
                        read(&atlas_rois, &atlas),
                        "{region:?} {side:?}"
                    );
                }
            }
        }
    }
}
