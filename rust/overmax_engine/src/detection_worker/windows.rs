//! Windows worker tick: Win32 window tracking with DXGI/GDI capture.

use super::*;

pub(super) fn initialize_winrt(log_tx: &Sender<String>) {
    use ::windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    if let Err(e) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        let _ = log_tx.send(format!("[Detection] WinRT init failed: {e}"));
    }
}

/// Windows-only worker state. Mirrors `linux::PlatformState`.
pub(super) struct PlatformState {
    /// 캡처에 마지막으로 넘긴 오픈매치 결과창 패널 쪽 (아틀라스 원본 좌표 갱신용).
    atlas_panel_side: overmax_core::PanelSide,
    /// 엔진에 마지막으로 넣은 설정.
    capture_settings: Option<overmax_data::ScreenCaptureSettings>,
    /// 로그에 마지막으로 남긴 DXGI 실패 이유.
    logged_dxgi_failure: Option<String>,
}

impl PlatformState {
    pub(super) fn new() -> Self {
        Self {
            atlas_panel_side: overmax_core::PanelSide::Left,
            capture_settings: None,
            logged_dxgi_failure: None,
        }
    }
}

impl DetectionWorker {
    pub(super) fn tick(
        &mut self,
        tracker: &WindowTracker,
        capturer: &mut AdaptiveCaptureEngine,
        pipeline: &mut DetectionPipeline,
    ) -> TickFlow {
        self.apply_capture_settings(capturer);
        let window = tracker.game_target().map(|(window, rect)| WindowSnapshot {
            window,
            rect,
            foreground: tracker.is_foreground(),
            fullscreen: tracker.is_fullscreen(),
        });
        let Some(window) = self.on_window(pipeline, window) else {
            return TickFlow::Sleep;
        };
        let captured = self.capture(capturer, pipeline, window, false);
        self.log_dxgi_failure_change(capturer.dxgi_failure());
        if let Err(error) = captured {
            self.on_capture_failed(pipeline, &error);
        }
        let side = pipeline.atlas_panel_side();
        if self.platform.atlas_panel_side != side {
            self.platform.atlas_panel_side = side;
            capturer.set_atlas_layout(Some(overmax_detect::atlas_layout_for_side(side)));
        }
        TickFlow::Sleep
    }

    /// 캡처 설정이 바뀌었으면 엔진에 넣는다.
    fn apply_capture_settings(&mut self, capturer: &mut AdaptiveCaptureEngine) {
        let wanted = &self.settings.screen_capture;
        if self.platform.capture_settings.as_ref() == Some(wanted) {
            return;
        }
        self.log(format!(
            "[Detection] capture engine={} gpu_atlas={} hdr_sdr_white_level={:?}",
            wanted.engine, wanted.enable_gpu_atlas, wanted.hdr_sdr_white_level
        ));
        capturer.set_preferred_engine(wanted.engine.parse().unwrap_or_default());
        capturer.set_enable_gpu_atlas(wanted.enable_gpu_atlas);
        capturer.set_atlas_layout(Some(overmax_detect::atlas_layout_for_side(
            self.platform.atlas_panel_side,
        )));
        capturer.set_hdr_sdr_white_level(wanted.hdr_sdr_white_level);
        self.platform.capture_settings = Some(wanted.clone());
    }

    /// DXGI와 GDI 사이를 오갈 때 한 줄씩 남긴다.
    fn log_dxgi_failure_change(&mut self, failure: Option<&str>) {
        if self.platform.logged_dxgi_failure.as_deref() == failure {
            return;
        }
        self.log(match failure {
            Some(reason) => format!("[Detection] DXGI capture failed, using GDI: {reason}"),
            None => "[Detection] DXGI capture works again".to_string(),
        });
        self.platform.logged_dxgi_failure = failure.map(str::to_string);
    }
}

#[cfg(test)]
mod tests {
    use crate::detection_worker::tests::test_worker;
    use overmax_capture::AdaptiveCaptureEngine;

    #[test]
    fn dxgi_failures_are_logged_once_per_change() {
        let (mut worker, log_rx, _detection_rx) = test_worker();
        for failure in [None, Some("lost"), Some("lost"), Some("edge"), None, None] {
            worker.log_dxgi_failure_change(failure);
        }
        let lines: Vec<_> = log_rx.try_iter().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].ends_with("lost") && lines[1].ends_with("edge"));
        assert!(lines[2].contains("works again"));
    }

    #[test]
    fn capture_settings_reach_the_engine_once_per_change() {
        let (mut worker, log_rx, _detection_rx) = test_worker();
        let mut capturer = AdaptiveCaptureEngine::new();
        for engine in ["auto", "auto", "gdi", "gdi"] {
            *worker.merged_settings.lock().unwrap() =
                serde_json::json!({"screen_capture": {"engine": engine}});
            worker.read_changed_settings();
            worker.apply_capture_settings(&mut capturer);
        }
        let lines: Vec<_> = log_rx.try_iter().collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("engine=gdi"));
    }
}
