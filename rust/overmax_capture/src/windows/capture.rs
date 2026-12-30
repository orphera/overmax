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

pub struct AdaptiveCaptureEngine {
    gdi: GdiCaptureEngine,
    dxgi: Option<DxgiCaptureEngine>,
    dxgi_failed_at: Option<Instant>,
    preferred_engine: PreferredCaptureEngine,
    enable_gpu_atlas: bool,
    atlas_layout: Option<AtlasLayout>,
    hdr_sdr_white_level: Option<f32>,
}

impl AdaptiveCaptureEngine {
    /// Never fails on Windows. The Linux engine of the same name can.
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            gdi: GdiCaptureEngine::default(),
            dxgi: None,
            dxgi_failed_at: None,
            preferred_engine: PreferredCaptureEngine::Gdi,
            enable_gpu_atlas: false,
            atlas_layout: None,
            hdr_sdr_white_level: None,
        })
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

    /// `Ok(false)`면 DXGI가 아직 화면을 받지 못했다.
    fn capture_dxgi(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<bool, String> {
        let dxgi = match self.dxgi.take() {
            Some(dxgi) => dxgi,
            None => {
                let mut dxgi = DxgiCaptureEngine::new()?;
                dxgi.set_enable_gpu_atlas(self.enable_gpu_atlas);
                dxgi.set_atlas_layout(self.atlas_layout.clone());
                dxgi.set_hdr_sdr_white_level(self.hdr_sdr_white_level);
                dxgi
            }
        };
        self.dxgi.insert(dxgi).capture(rect, out_frame)
    }
}

fn is_multi_monitor() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
    unsafe { GetSystemMetrics(SM_CMONITORS) > 1 }
}

impl CaptureEngine for AdaptiveCaptureEngine {
    fn set_preferred_engine(&mut self, preferred: PreferredCaptureEngine) {
        self.preferred_engine = preferred;
    }

    fn set_enable_gpu_atlas(&mut self, enable: bool) {
        self.enable_gpu_atlas = enable;
        if let Some(dxgi) = &mut self.dxgi {
            dxgi.set_enable_gpu_atlas(enable);
        }
    }

    fn set_atlas_layout(&mut self, layout: Option<AtlasLayout>) {
        if let Some(dxgi) = &mut self.dxgi {
            dxgi.set_atlas_layout(layout.clone());
        }
        self.atlas_layout = layout;
    }

    fn set_hdr_sdr_white_level(&mut self, level: Option<f32>) {
        self.hdr_sdr_white_level = level;
        if let Some(dxgi) = &mut self.dxgi {
            dxgi.set_hdr_sdr_white_level(level);
        }
    }

    fn capture_bgra_inplace(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String> {
        if !self.wants_dxgi() {
            self.dxgi = None;
            return self.gdi.capture(rect, out_frame);
        }
        let resting = self
            .dxgi_failed_at
            .is_some_and(|at| at.elapsed() < DXGI_RETRY_INTERVAL);
        if !resting {
            match self.capture_dxgi(rect, out_frame) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(_) => {
                    self.dxgi = None;
                    self.dxgi_failed_at = Some(Instant::now());
                }
            }
        }
        self.gdi.capture(rect, out_frame)
    }
}
