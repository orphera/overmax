use crate::regions::{self, ATLAS_HEIGHT, ATLAS_WIDTH};
use overmax_core::{Difficulty, PanelSide, SceneType};
use overmax_frame::CapturedFrame;
use overmax_frame::ImageView;
pub use overmax_frame::RoiRect;

const REF_WIDTH: i32 = 1920;
const REF_HEIGHT: i32 = 1080;
const REF_ASPECT: f32 = REF_WIDTH as f32 / REF_HEIGHT as f32;

#[derive(Clone, Debug)]
pub struct RoiManager {
    width: i32,
    height: i32,
    scale: f32,
    offset_x: i32,
    offset_y: i32,
    current_scene: SceneType,
    panel_side: PanelSide,
}

impl RoiManager {
    pub fn new(width: i32, height: i32) -> Self {
        let mut manager = Self {
            width: 0,
            height: 0,
            scale: 1.0,
            offset_x: 0,
            offset_y: 0,
            current_scene: SceneType::Unknown,
            panel_side: PanelSide::Left,
        };
        manager.update_window_size(width, height);
        manager
    }

    /// 씬을 지정한다. 같은 씬이 다시 들어오면 판별해 둔 패널 쪽을 유지하고,
    /// 씬이 바뀌면 왼쪽으로 되돌린다.
    pub fn set_scene(&mut self, scene: SceneType) {
        if scene != self.current_scene {
            self.set_scene_with_side(scene, PanelSide::Left);
        }
    }

    /// 씬과 함께 오픈매치 결과창의 내 패널 쪽을 지정한다. `get_roi`가 이 쪽을 따른다.
    pub fn set_scene_with_side(&mut self, scene: SceneType, side: PanelSide) {
        self.current_scene = scene;
        self.panel_side = side;
    }

    pub fn current_scene(&self) -> SceneType {
        self.current_scene
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn offset_y(&self) -> i32 {
        self.offset_y
    }

    /// 받은 화면이 전체 화면이 아니라 아틀라스인지. 크기로 구별한다.
    pub fn is_atlas_mode(&self) -> bool {
        (self.width, self.height) == (ATLAS_WIDTH as i32, ATLAS_HEIGHT as i32)
    }

    pub fn update_window_size(&mut self, width: i32, height: i32) {
        if (self.width, self.height) == (width, height) {
            return;
        }
        self.width = width;
        self.height = height;
        if self.is_atlas_mode() {
            (self.scale, self.offset_x, self.offset_y) = (1.0, 0, 0);
        } else {
            self.calculate_transform();
        }
    }

    /// 지정된 씬의 ROI 영역을 반환합니다.
    pub fn get_roi_for_scene(&self, name: &str, scene: SceneType) -> Option<RoiRect> {
        self.get_roi_for_scene_side(name, scene, PanelSide::Left)
    }

    /// 오픈매치 결과창에서 내 패널이 `side`에 있을 때의 ROI.
    pub fn get_roi_for_scene_side(
        &self,
        name: &str,
        scene: SceneType,
        side: PanelSide,
    ) -> Option<RoiRect> {
        let region = regions::find(name, scene)?;
        Some(if self.is_atlas_mode() {
            region.atlas_rect().into()
        } else {
            self.transform_roi(region.screen_rect(side).into())
        })
    }

    /// 어느 화면인지 알아내는 데 쓰는, 씬에 속하지 않는 ROI.
    pub fn get_global_roi(&self, name: &str) -> Option<RoiRect> {
        self.get_roi_for_scene(name, SceneType::Unknown)
    }

    pub fn get_roi(&self, name: &str) -> Option<RoiRect> {
        self.get_roi_for_scene_side(name, self.current_scene, self.panel_side)
    }

    pub fn and_then_roi<'a, T>(
        &self,
        frame: &'a CapturedFrame,
        name: &str,
        f: impl FnOnce(&ImageView<'a>) -> Option<T>,
    ) -> Option<T> {
        self.get_roi(name).and_then(|roi| roi.and_then(frame, f))
    }

    /// 선곡 화면의 난이도 칸.
    pub fn get_diff_panel_roi(&self, diff: Difficulty) -> Option<RoiRect> {
        self.get_roi(match diff {
            Difficulty::NM => "diff_panel_NM",
            Difficulty::HD => "diff_panel_HD",
            Difficulty::MX => "diff_panel_MX",
            Difficulty::SC => "diff_panel_SC",
        })
    }

    fn calculate_transform(&mut self) {
        if self.width <= 0 || self.height <= 0 {
            return;
        }

        const ASPECT_EPSILON: f32 = 0.005;

        let current_aspect = self.width as f32 / self.height as f32;
        if (current_aspect - REF_ASPECT).abs() < ASPECT_EPSILON {
            self.scale = self.width as f32 / REF_WIDTH as f32;
            self.offset_x = 0;
            self.offset_y = 0;
        } else if current_aspect > REF_ASPECT {
            self.scale = self.height as f32 / REF_HEIGHT as f32;
            self.offset_x = ((self.width as f32 - REF_WIDTH as f32 * self.scale) / 2.0) as i32;
            self.offset_y = 0;
        } else {
            self.scale = self.width as f32 / REF_WIDTH as f32;
            self.offset_x = 0;
            self.offset_y = ((self.height as f32 - REF_HEIGHT as f32 * self.scale) / 2.0) as i32;
        }
    }

    fn transform_roi(&self, roi: RoiRect) -> RoiRect {
        let (x1, y1) = self.transform_point(roi.x1, roi.y1);
        let (x2, y2) = self.transform_point(roi.x2, roi.y2);
        RoiRect { x1, y1, x2, y2 }
    }

    fn transform_point(&self, x: i32, y: i32) -> (i32, i32) {
        (
            self.offset_x + (x as f32 * self.scale) as i32,
            self.offset_y + (y as f32 * self.scale) as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{RoiManager, RoiRect, SceneType};

    #[test]
    fn keeps_1080p_reference_coordinates() {
        let mut manager = RoiManager::new(1920, 1080);
        manager.set_scene(SceneType::Freestyle);
        assert_eq!(
            manager.get_roi("jacket"),
            Some(RoiRect {
                x1: 710,
                y1: 533,
                x2: 770,
                y2: 593
            })
        );
    }

    #[test]
    fn applies_letterbox_offset_for_16_10() {
        let mut manager = RoiManager::new(1920, 1200);
        manager.set_scene(SceneType::Freestyle);
        assert_eq!(manager.get_roi("jacket").unwrap().y1, 593);
    }

    #[test]
    fn handles_near_16_9_windowed_resolutions_with_epsilon() {
        // 3838x2159 is slightly off from 16:9 due to window frame/border (aspect = 1.77767...)
        let manager = RoiManager::new(3838, 2159);
        assert_eq!(manager.offset_x, 0);
        assert_eq!(manager.offset_y, 0);
    }

    #[test]
    fn switches_between_the_screen_and_the_atlas_by_frame_size() {
        let mut manager = RoiManager::new(1920, 1080);
        assert!(!manager.is_atlas_mode());

        // 512x512 아틀라스 프레임 수신 시 아틀라스 모드로 자동 전환
        manager.update_window_size(512, 512);
        assert!(manager.is_atlas_mode());

        let atlas_roi = manager.get_roi_for_scene("score", SceneType::ResultFreestyle);
        assert_eq!(
            atlas_roi,
            Some(RoiRect {
                x1: 42,
                y1: 0,
                x2: 449,
                y2: 94
            })
        );

        // 다시 1080p 프레임 수신 시 표준 모드로 자동 복귀
        manager.update_window_size(1920, 1080);
        assert!(!manager.is_atlas_mode());
        let ref_roi = manager.get_roi_for_scene("score", SceneType::ResultFreestyle);
        assert_eq!(
            ref_roi,
            Some(RoiRect {
                x1: 759,
                y1: 710,
                x2: 1166,
                y2: 804
            })
        );
    }
}
