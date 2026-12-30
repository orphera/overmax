pub mod dxgi;
pub mod gdi;
pub mod hdr_pipeline;
pub mod normalizer;
pub mod shader_bytes;

use crate::capture_engine::CaptureEngine;
use crate::window_tracker::WindowRect;
use dxgi::DxgiCaptureEngine;
use gdi::GdiCaptureEngine;
use overmax_frame::{AtlasLayout, CapturedFrame};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreferredCaptureEngine {
    #[default]
    Gdi,
    Dxgi,
    Auto,
}

impl std::str::FromStr for PreferredCaptureEngine {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "dxgi" => Self::Dxgi,
            "auto" => Self::Auto,
            _ => Self::Gdi,
        })
    }
}

/// How long to stay on GDI after DXGI failed, so it is not rebuilt on every frame.
const DXGI_RETRY_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct AdaptiveCaptureEngine {
    gdi: GdiCaptureEngine,
    dxgi: Option<DxgiCaptureEngine>,
    /// DXGI를 쓰지 못하고 있는 이유와 마지막으로 실패한 때.
    dxgi_failure: Option<(Instant, String)>,
    preferred_engine: PreferredCaptureEngine,
    enable_gpu_atlas: bool,
    atlas_layout: Option<AtlasLayout>,
    hdr_sdr_white_level: Option<f32>,
}

impl AdaptiveCaptureEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_preferred_engine(&mut self, preferred: PreferredCaptureEngine) {
        self.preferred_engine = preferred;
    }

    pub fn set_enable_gpu_atlas(&mut self, enable: bool) {
        self.enable_gpu_atlas = enable;
        self.update_atlas();
    }

    /// GPU 아틀라스 모드에서 화면의 어떤 사각형을 아틀라스 어디에 복사할지 정한다.
    /// `None`(기본)이면 아틀라스 모드를 켜도 전체 프레임으로 캡처한다.
    pub fn set_atlas_layout(&mut self, layout: Option<AtlasLayout>) {
        self.atlas_layout = layout;
        self.update_atlas();
    }

    pub fn set_hdr_sdr_white_level(&mut self, level: Option<f32>) {
        self.hdr_sdr_white_level = level;
        if let Some(dxgi) = &mut self.dxgi {
            dxgi.set_hdr_sdr_white_level(level);
        }
    }

    /// DXGI를 써야 하는데 못 써서 GDI로 읽고 있으면 그 이유.
    pub fn dxgi_failure(&self) -> Option<&str> {
        self.dxgi_failure
            .as_ref()
            .map(|(_, reason)| reason.as_str())
    }

    fn wants_dxgi(&self) -> bool {
        match self.preferred_engine {
            PreferredCaptureEngine::Gdi => false,
            PreferredCaptureEngine::Dxgi => true,
            // 멀티모니터 환경이면 호환성과 안정성을 위해 GDI,
            // 단일모니터 환경이면 성능을 위해 DXGI
            PreferredCaptureEngine::Auto => !is_multi_monitor(),
        }
    }

    fn atlas(&self) -> Option<AtlasLayout> {
        self.atlas_layout.clone().filter(|_| self.enable_gpu_atlas)
    }

    fn update_atlas(&mut self) {
        let atlas = self.atlas();
        if let Some(dxgi) = &mut self.dxgi {
            dxgi.set_atlas(atlas);
        }
    }

    /// `Ok(false)`면 DXGI가 아직 화면을 받지 못했다.
    fn capture_dxgi(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<bool, String> {
        // 창이 다른 모니터로 옮겨 갔으면 그 모니터로 다시 만든다.
        let dxgi = match self.dxgi.take().filter(|dxgi| dxgi.covers(rect)) {
            Some(dxgi) => dxgi,
            None => DxgiCaptureEngine::new(rect, self.atlas(), self.hdr_sdr_white_level)?,
        };
        self.dxgi.insert(dxgi).capture(rect, out_frame)
    }
}

fn is_multi_monitor() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
    unsafe { GetSystemMetrics(SM_CMONITORS) > 1 }
}

impl CaptureEngine for AdaptiveCaptureEngine {
    fn capture_bgra_inplace(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String> {
        if !self.wants_dxgi() {
            self.dxgi = None;
            self.dxgi_failure = None;
            return self.gdi.capture(rect, out_frame);
        }
        let resting = self
            .dxgi_failure
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < DXGI_RETRY_INTERVAL);
        if !resting {
            match self.capture_dxgi(rect, out_frame) {
                Ok(true) => {
                    self.dxgi_failure = None;
                    return Ok(());
                }
                Ok(false) => {}
                Err(reason) => {
                    self.dxgi = None;
                    self.dxgi_failure = Some((Instant::now(), reason));
                }
            }
        }
        self.gdi.capture(rect, out_frame)
    }
}
