use crate::window_tracker::{WindowRect, WindowSnapshot};
#[cfg(target_os = "windows")]
use overmax_frame::AtlasLayout;
use overmax_frame::CapturedFrame;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureErrorAction {
    Retry,
    Reconnect,
    Stop,
}

pub trait CaptureEngine {
    fn set_target(&mut self, _target: Option<WindowSnapshot>) -> Result<(), String> {
        Ok(())
    }

    fn capture_bgra(&mut self, rect: WindowRect) -> Result<CapturedFrame, String> {
        let mut frame = CapturedFrame::default();
        self.capture_bgra_inplace(rect, &mut frame)?;
        Ok(frame)
    }

    fn capture_bgra_inplace(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String>;

    fn error_action(&self) -> CaptureErrorAction {
        CaptureErrorAction::Retry
    }

    /// DXGI를 써야 하는데 못 써서 GDI로 읽고 있으면 그 이유.
    #[cfg(target_os = "windows")]
    fn dxgi_failure(&self) -> Option<&str> {
        None
    }

    #[cfg(target_os = "windows")]
    fn set_preferred_engine(&mut self, _preferred: crate::windows::PreferredCaptureEngine) {}

    #[cfg(target_os = "windows")]
    fn set_enable_gpu_atlas(&mut self, _enable: bool) {}

    #[cfg(target_os = "windows")]
    fn set_hdr_sdr_white_level(&mut self, _level: Option<f32>) {}

    /// GPU 아틀라스 모드에서 화면의 어떤 사각형을 아틀라스 어디에 복사할지 정한다.
    /// `None`(기본)이면 아틀라스 모드를 켜도 전체 프레임으로 캡처한다.
    #[cfg(target_os = "windows")]
    fn set_atlas_layout(&mut self, _layout: Option<AtlasLayout>) {}
}
