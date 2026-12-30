use crate::window_tracker::WindowRect;
use overmax_frame::CapturedFrame;

/// What to do after a failed capture on Linux.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureErrorAction {
    Retry,
    Reconnect,
    Stop,
}

/// What the capture engines of both systems share.
pub trait CaptureEngine {
    fn capture_bgra_inplace(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String>;

    fn capture_bgra(&mut self, rect: WindowRect) -> Result<CapturedFrame, String> {
        let mut frame = CapturedFrame::default();
        self.capture_bgra_inplace(rect, &mut frame)?;
        Ok(frame)
    }
}
