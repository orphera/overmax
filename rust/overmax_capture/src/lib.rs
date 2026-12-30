//! 게임 창 추적과 저부하 화면 캡처.
//!
//! 창 제목으로 대상 창을 찾아 위치·포커스·전체화면 여부를 추적하고, 그 영역을
//! BGRA 프레임([`overmax_frame::CapturedFrame`])으로 캡처한다. 메모리 접근이나 프로세스
//! 인젝션 없이 OS 캡처 API만 쓰며, 게임 플레이 중 성능 영향을 최소화하는 것을 우선한다.
//!
//! # 플랫폼별 구현
//! - Windows: `AdaptiveCaptureEngine` — DXGI Desktop Duplication과 GDI 중 사용 가능한 것을
//!   고르고 실패 시 전환. HDR(scRGB) 화면은 SDR BGRA로 복원(`hdr_pipeline`)하며, 이때는 프로세스가
//!   모니터별 DPI 인식 v2여야 한다. 창 추적은 `WindowTracker`, `find_hwnd_by_title`.
//! - Linux: `AdaptiveCaptureEngine` — XWayland 창을 XComposite + MIT-SHM으로 캡처.
//!   `portal-capture` feature로 XDG Desktop Portal(PipeWire) 캡처, `GameGeometrySource`로
//!   Wayland 컴포지터(Hyprland/niri/sway) 기준 창 위치를 얻는다.
//!
//! 공통 인터페이스는 [`CaptureEngine`] 트레이트다.
//!
//! # GPU 아틀라스 모드
//! Windows의 `set_enable_gpu_atlas(true)`와 `set_atlas_layout(Some(..))`를 함께 주면 화면 전체
//! 대신 레이아웃(`overmax_frame::AtlasLayout`)에 적힌 사각형만 작은 아틀라스로 모아 받는다.
//! 기본값은 꺼짐이며, 레이아웃이 없으면 일반 전체 창 캡처로 동작한다.
//!
//! ```no_run
//! # #[cfg(target_os = "windows")]
//! # fn main() -> Result<(), String> {
//! use overmax_capture::{AdaptiveCaptureEngine, CaptureEngine, WindowTracker};
//!
//! let tracker = WindowTracker::new("My Game Window");
//! let mut engine = AdaptiveCaptureEngine::new()?;
//! if let Some(rect) = tracker.game_rect() {
//!     let frame = engine.capture_bgra(rect)?;
//!     println!("{}x{} BGRA, {} bytes", frame.width, frame.height, frame.bgra.len());
//! }
//! # Ok(())
//! # }
//! # #[cfg(not(target_os = "windows"))]
//! # fn main() {}
//! ```
//!
//! 재사용 범위와 의존 방법: `docs/guides/module-contracts.md` §6.

mod capture_engine;
#[cfg(target_os = "linux")]
mod linux;
mod window_tracker;
#[cfg(target_os = "windows")]
mod windows;

pub use capture_engine::{CaptureEngine, CaptureErrorAction};
pub use window_tracker::{FocusState, PresentationObservation, SharedPresentationObservation};

#[cfg(all(target_os = "linux", feature = "portal-capture"))]
pub use linux::portal::{
    connection::{Confirmation, ConnectionStatus, PortalConnection, PortalControl, ResetScope},
    PortalCapture, PortalStatus,
};
#[cfg(target_os = "linux")]
pub use linux::{
    restore_foreground_by_title, select_geometry_source, spawn_game_geometry_source,
    AdaptiveCaptureEngine, FocusObservation, FocusSource, GameGeometry, GameGeometrySource,
    GeometryChangedCallback, NoGeometrySource, SharedGameGeometry, WindowTracker,
};
#[cfg(target_os = "windows")]
pub use windows::{
    capture::hdr_pipeline, encode_wide, find_hwnd_by_title, restore_foreground_by_title,
    AdaptiveCaptureEngine, PreferredCaptureEngine, WindowTracker,
};
