use crate::regions::{self, ATLAS_HEIGHT, ATLAS_WIDTH};
use overmax_core::{Difficulty, PanelSide, SceneType};
pub use overmax_frame::RoiRect;
use overmax_frame::{fit_centered, CapturedFrame, Fit, ImageRegion, ImageView};

/// ROI 표가 쓰는 화면 크기.
const REF_SIZE: (f32, f32) = (1920.0, 1080.0);

#[derive(Clone, Debug)]
pub struct RoiManager {
    width: i32,
    height: i32,
    fit: Fit,
    current_scene: SceneType,
    panel_side: PanelSide,
}

impl RoiManager {
    pub fn new(width: i32, height: i32) -> Self {
        let mut manager = Self {
            width: 0,
            height: 0,
            fit: fit_centered(REF_SIZE, REF_SIZE),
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
        self.fit.scale
    }

    pub fn offset_y(&self) -> i32 {
        self.fit.offset_y as i32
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
        let window = if self.is_atlas_mode() {
            REF_SIZE // 아틀라스는 표의 크기 그대로 담는다
        } else {
            (width as f32, height as f32)
        };
        self.fit = fit_centered(REF_SIZE, window);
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

    /// ROI의 왼쪽 위를 소수점까지 구한다. 다른 ROI 함수는 소수점을 버려 최대 1px 어긋난다.
    pub(crate) fn exact_origin(
        &self,
        name: &str,
        scene: SceneType,
        side: PanelSide,
    ) -> Option<(f32, f32)> {
        let region = regions::find(name, scene)?;
        let rect = if self.is_atlas_mode() {
            region.atlas_rect()
        } else {
            region.screen_rect(side)
        };
        Some((
            self.fit.offset_x + rect.x as f32 * self.fit.scale,
            self.fit.offset_y + rect.y as f32 * self.fit.scale,
        ))
    }

    /// ROI를 표의 크기(1080p 기준)로 읽는다. 자리를 소수점까지 맞추므로 창 크기가 달라도
    /// 같은 그림이 나온다. 1080p와 아틀라스에서는 화소를 그대로 옮긴 것과 같다.
    pub(crate) fn read_at_table_size(
        &self,
        frame: &CapturedFrame,
        name: &str,
        scene: SceneType,
    ) -> Option<ImageRegion> {
        let size = regions::find(name, scene)?.screen_rect(PanelSide::Left);
        let (left, top) = self.exact_origin(name, scene, PanelSide::Left)?;
        let area = RoiRect {
            x1: left.floor() as i32,
            y1: top.floor() as i32,
            x2: (left + size.width as f32 * self.fit.scale).ceil() as i32 + 1,
            y2: (top + size.height as f32 * self.fit.scale).ceil() as i32 + 1,
        };
        let view = area.crop(frame)?;
        if view.width < 2 || view.height < 2 {
            return None;
        }
        let columns: Vec<(usize, f32)> = (0..size.width as usize)
            .map(|x| self.place(left - area.x1 as f32, x, view.width))
            .collect();
        let mut bgra = Vec::with_capacity((size.width * size.height * 4) as usize);
        for y in 0..size.height as usize {
            let (y, dy) = self.place(top - area.y1 as f32, y, view.height);
            let (upper, lower) = (view.row(y), view.row(y + 1));
            for &(x, dx) in &columns {
                for i in x * 4..x * 4 + 4 {
                    let mix =
                        |row: &[u8]| f32::from(row[i]) * (1.0 - dx) + f32::from(row[i + 4]) * dx;
                    bgra.push((mix(upper) * (1.0 - dy) + mix(lower) * dy + 0.5) as u8);
                }
            }
        }
        Some(ImageRegion {
            width: size.width,
            height: size.height,
            bgra,
        })
    }

    /// 표의 `index`번째 화소 한가운데가 놓이는 화면의 화소와, 그다음 화소 쪽으로 치우친 정도.
    /// `start`는 ROI가 시작하는 자리, `len`은 읽을 수 있는 화소 수(2 이상)다.
    pub(crate) fn place(&self, start: f32, index: usize, len: usize) -> (usize, f32) {
        let at = (start + (index as f32 + 0.5) * self.fit.scale - 0.5).max(0.0);
        let pixel = (at as usize).min(len - 2);
        (pixel, (at - pixel as f32).min(1.0))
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

    fn transform_roi(&self, roi: RoiRect) -> RoiRect {
        let (x1, y1) = self.transform_point(roi.x1, roi.y1);
        let (x2, y2) = self.transform_point(roi.x2, roi.y2);
        RoiRect { x1, y1, x2, y2 }
    }

    fn transform_point(&self, x: i32, y: i32) -> (i32, i32) {
        (
            (self.fit.offset_x + x as f32 * self.fit.scale) as i32,
            (self.fit.offset_y + y as f32 * self.fit.scale) as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CapturedFrame, RoiManager, RoiRect, SceneType};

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
        assert_eq!(manager.offset_y(), 0);
        assert_eq!(manager.get_global_roi("gp_left_left").unwrap().x1, 203);
    }

    /// 표의 크기로 읽으면 창 크기가 달라도 같은 그림이고, 1080p에서는 화소 그대로다.
    #[test]
    fn reads_the_same_picture_in_windows_of_any_size() {
        let scene = SceneType::Freestyle;
        // 자켓 자리에서만 완만하게 변하는 그림. 한 칸(1080p 화소)에 가로 3, 세로 1씩 밝아진다
        let shade = |x: f32, y: f32| (x - 710.0) * 3.0 + (y - 533.0) + 10.0;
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
            let mut frame = CapturedFrame {
                width,
                height: height + bar * 2,
                bgra: vec![0; (width * (height + bar * 2) * 4) as usize],
            };
            for y in 0..height {
                for x in 0..width {
                    let at = |v: i32| (v as f32 + 0.5) / scale - 0.5;
                    let i = (((y + bar) * width + x) * 4) as usize;
                    frame.bgra[i..i + 4].fill(shade(at(x), at(y)).round() as u8);
                }
            }
            let manager = RoiManager::new(frame.width, frame.height);
            let read = manager.read_at_table_size(&frame, "jacket", scene).unwrap();
            assert_eq!((read.width, read.height), (60, 60));
            for (i, pixel) in read.bgra.chunks_exact(4).enumerate() {
                let expected = shade(710.0 + (i % 60) as f32, 533.0 + (i / 60) as f32);
                let off = (f32::from(pixel[0]) - expected).abs();
                assert!(off <= 1.5, "{width}x{height} #{i}: off by {off}");
            }
            if scale == 1.0 {
                let roi = manager.get_roi_for_scene("jacket", scene).unwrap();
                assert_eq!(read, roi.crop(&frame).unwrap().to_image_region());
            }
        }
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
