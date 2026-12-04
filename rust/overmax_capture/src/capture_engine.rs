use crate::window_tracker::{WindowRect, WindowSnapshot};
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

    /// GPU 아틀라스가 오픈매치 결과창의 어느 쪽 패널을 복사할지 정한다.
    #[cfg(target_os = "windows")]
    fn set_atlas_panel_side(&mut self, _side: overmax_core::PanelSide) {}
}
