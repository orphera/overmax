use crate::window_tracker::{WindowRect, WindowSnapshot};
#[cfg(target_os = "windows")]
use overmax_frame::AtlasSrcRects;
use overmax_frame::CapturedFrame;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureErrorAction {
    Retry,
    Reconnect,
    Stop,
}

pub trait CaptureEngine: Send + Sync {
    fn set_target(&mut self, _target: Option<WindowSnapshot>) -> Result<(), String> {
        Ok(())
    }

    fn capture_bgra(&mut self, rect: WindowRect) -> Result<CapturedFrame, String>;
    fn capture_bgra_inplace(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String>;

    fn error_action(&self) -> CaptureErrorAction {
        CaptureErrorAction::Retry
    }

    #[cfg(target_os = "windows")]
    fn set_preferred_engine(&mut self, _preferred: crate::windows::PreferredCaptureEngine) {}

    #[cfg(target_os = "windows")]
    fn set_enable_gpu_atlas(&mut self, _enable: bool) {}

    #[cfg(target_os = "windows")]
    fn set_hdr_sdr_white_level(&mut self, _level: Option<f32>) {}

    /// GPU 아틀라스 각 슬롯을 화면 어디에서 복사할지 정한다 (`ATLAS_SLOTS` 순서).
    /// 기본값은 슬롯 표의 `src_rect`다.
    #[cfg(target_os = "windows")]
    fn set_atlas_src_rects(&mut self, _rects: AtlasSrcRects) {}
}
