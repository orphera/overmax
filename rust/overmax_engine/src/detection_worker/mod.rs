//! Runtime detection worker: window tracking -> capture -> pipeline -> UI state.

use crate::DetectionPipeline;
use overmax_capture::{AdaptiveCaptureEngine, CaptureEngine};
#[cfg(target_os = "linux")]
use overmax_capture::{CaptureErrorAction, FocusState, PresentationObservation};
use overmax_capture::{SharedPresentationObservation, WindowTracker};
use overmax_core::GameSessionState;
use overmax_data::{AppPaths, ImageIndexDb, Settings};
use overmax_detect::RuntimeTelemetry;
use overmax_detect::{DetectionOutput, JacketMatchStatus, SleepHint};
use overmax_frame::CapturedFrame;
use overmax_frame::{WindowRect, WindowSnapshot};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOG_INTERVAL: Duration = Duration::from_secs(3);

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux::{initialize_winrt, PlatformState};
#[cfg(all(target_os = "linux", feature = "portal-capture"))]
use overmax_capture::{PortalCapture, PortalConnection, PortalControl, ResetScope};
#[cfg(target_os = "windows")]
use windows::{initialize_winrt, PlatformState};

/// What the run loop does after one tick. Only Linux has to reconnect or stop.
#[cfg_attr(target_os = "windows", allow(dead_code))]
#[derive(Debug, PartialEq)]
enum TickFlow {
    /// Sleep for the scheduled interval, then tick again.
    Sleep,
    /// Wait a second and start over with a new tracker and capture engine.
    Reconnect,
    /// Capture is permanently unavailable; end the worker.
    Stop,
}
pub struct WorkerControl {
    #[cfg(all(target_os = "linux", feature = "portal-capture"))]
    pub portal: PortalControl,
}
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    paths: AppPaths,
    merged_settings: Arc<Mutex<serde_json::Value>>,
    log_tx: Sender<String>,
    game_found_tx: Sender<()>,
    detection_tx: Sender<DetectionOutput>,
    runtime_telemetry: Option<Arc<RuntimeTelemetry>>,
    presentation_observation: SharedPresentationObservation,
    repaint_callback: Box<dyn Fn() + Send + Sync + 'static>,
    image_index_reload_rx: Receiver<()>,
) -> WorkerControl {
    #[cfg(all(target_os = "linux", feature = "portal-capture"))]
    let (portal_control, portal) = PortalConnection::new();
    std::thread::spawn(move || {
        initialize_winrt(&log_tx);
        let mut worker = DetectionWorker::new(
            paths,
            merged_settings,
            log_tx,
            game_found_tx,
            detection_tx,
            runtime_telemetry,
            presentation_observation,
            repaint_callback,
            image_index_reload_rx,
        );
        #[cfg(all(target_os = "linux", feature = "portal-capture"))]
        {
            worker.platform.portal = Some(portal);
        }
        worker.run();
    });
    WorkerControl {
        #[cfg(all(target_os = "linux", feature = "portal-capture"))]
        portal: portal_control,
    }
}

#[derive(Clone, PartialEq)]
struct RepaintFingerprint {
    state: GameSessionState,
    game_rect: Option<WindowRect>,
    window_snapshot: Option<WindowSnapshot>,
    current_song_id: Option<i32>,
    is_song_select: bool,
    scene_detected: bool,
    jacket_status: JacketMatchStatus,
    capture_fatal: Option<String>,
}

impl From<&DetectionOutput> for RepaintFingerprint {
    fn from(output: &DetectionOutput) -> Self {
        Self {
            state: output.state.clone(),
            game_rect: output.game_rect,
            window_snapshot: output.window_snapshot,
            current_song_id: output.current_song_id,
            is_song_select: output.is_song_select,
            scene_detected: output.scene_detected,
            jacket_status: output.jacket_status.clone(),
            capture_fatal: output.capture_fatal.clone(),
        }
    }
}

struct DetectionWorker {
    paths: AppPaths,
    telemetry_log_path: PathBuf,
    settings: Settings,
    merged_settings: Arc<Mutex<serde_json::Value>>,
    /// `settings`를 만든 값. 이것과 달라지면 다시 읽는다.
    read_settings: serde_json::Value,
    log_tx: Sender<String>,
    game_found_tx: Sender<()>,
    detection_tx: Sender<DetectionOutput>,
    #[cfg(any(debug_assertions, feature = "telemetry"))]
    runtime_telemetry: Option<Arc<RuntimeTelemetry>>,
    start: Instant,
    last_window_log: Instant,
    last_detection_log: Instant,
    /// 마지막으로 본 게임 창. Portal로 캡처할 때는 창을 모른다.
    window: Option<WindowSnapshot>,
    was_found: bool,
    is_foreground: bool,
    repaint_callback: Box<dyn Fn() + Send + Sync + 'static>,
    last_fingerprint: Option<RepaintFingerprint>,
    last_sleep_hint: SleepHint,
    last_scene_type: overmax_core::SceneType,
    frame_buffer: CapturedFrame,
    platform: PlatformState,
    #[allow(dead_code)]
    presentation_observation: SharedPresentationObservation,
    /// 끊긴 것을 이미 알렸다. 다시 읽거나 창의 상태가 바뀌면 풀린다.
    interrupted: bool,
    /// `image_index.db`가 백그라운드에서 갱신되었을 때 앱이 보내는 재로드 신호
    image_index_reload_rx: Receiver<()>,
}

impl DetectionWorker {
    #[allow(clippy::too_many_arguments)]
    fn new(
        paths: AppPaths,
        merged_settings: Arc<Mutex<serde_json::Value>>,
        log_tx: Sender<String>,
        game_found_tx: Sender<()>,
        detection_tx: Sender<DetectionOutput>,
        runtime_telemetry: Option<Arc<RuntimeTelemetry>>,
        presentation_observation: SharedPresentationObservation,
        repaint_callback: Box<dyn Fn() + Send + Sync + 'static>,
        image_index_reload_rx: Receiver<()>,
    ) -> Self {
        let telemetry_log_path = paths.cache_dir().join("telemetry.log");
        let prev_log_path = paths.cache_dir().join("telemetry.prev.log");
        if (cfg!(debug_assertions) || cfg!(feature = "telemetry")) && telemetry_log_path.exists() {
            let _ = std::fs::rename(&telemetry_log_path, &prev_log_path);
        }
        #[cfg(not(any(debug_assertions, feature = "telemetry")))]
        let _ = runtime_telemetry;
        Self {
            paths,
            telemetry_log_path,
            settings: Settings::default(),
            merged_settings,
            read_settings: serde_json::Value::Null,
            log_tx,
            game_found_tx,
            detection_tx,
            #[cfg(any(debug_assertions, feature = "telemetry"))]
            runtime_telemetry,
            start: Instant::now(),
            last_window_log: Instant::now() - LOG_INTERVAL,
            last_detection_log: Instant::now() - LOG_INTERVAL,
            window: None,
            was_found: false,
            is_foreground: false,
            repaint_callback,
            last_fingerprint: None,
            last_sleep_hint: SleepHint::Relaxed,
            last_scene_type: overmax_core::SceneType::Unknown,
            frame_buffer: CapturedFrame {
                width: 0,
                height: 0,
                bgra: Vec::new(),
            },
            platform: PlatformState::new(),
            presentation_observation,
            interrupted: false,
            image_index_reload_rx,
        }
    }

    fn run(&mut self) {
        self.read_changed_settings();
        let mut tracker = WindowTracker::new(&window_title(&self.settings));
        let mut capturer = AdaptiveCaptureEngine::new();
        let mut pipeline = self.build_pipeline();
        self.log("[Detection] Pure Rust Native Engine initialized".to_string());

        loop {
            #[cfg(any(debug_assertions, feature = "telemetry"))]
            if let Some(telemetry) = &self.runtime_telemetry {
                telemetry.maybe_log();
            }
            self.read_changed_settings();
            self.reload_image_index_if_requested(&mut pipeline);
            match self.tick(&tracker, &mut capturer, &mut pipeline) {
                TickFlow::Sleep => std::thread::sleep(self.sleep_duration()),
                TickFlow::Reconnect => {
                    std::thread::sleep(Duration::from_secs(1));
                    tracker = WindowTracker::new(&window_title(&self.settings));
                    capturer = AdaptiveCaptureEngine::new();
                }
                TickFlow::Stop => return,
            }
        }
    }

    fn read_changed_settings(&mut self) {
        let merged = overmax_core::lock_or_recover(&self.merged_settings);
        if *merged != self.read_settings {
            self.read_settings = merged.clone();
            self.settings = serde_json::from_value(merged.clone()).unwrap_or_default();
        }
    }
    fn request_repaint(&self) {
        (self.repaint_callback)();
    }

    fn reload_image_index_if_requested(&self, pipeline: &mut DetectionPipeline) {
        if self.image_index_reload_rx.try_iter().count() > 0 {
            self.log("[Detection] image_index.db 갱신 감지: 인덱스 재로드".to_string());
            pipeline.replace_jacket_index(self.load_image_db().into());
        }
    }

    fn build_pipeline(&self) -> DetectionPipeline {
        DetectionPipeline::new(self.load_image_db())
    }

    fn load_image_db(&self) -> ImageIndexDb {
        let db_path = self.paths.image_index_db();
        self.log(format!(
            "[Detection] image_index path={}",
            db_path.display()
        ));
        let mut db = ImageIndexDb::new(db_path, threshold(&self.settings));
        match db.load() {
            Ok(n) => self.log(format!("[Detection] image_index loaded: {n} images")),
            Err(e) => self.log(format!("[Detection] image_index load failed: {e}")),
        }
        db
    }

    /// `detecting()` output that closes stale verified state after a capture failure.
    fn detecting_output(&self, capture_fatal: Option<String>) -> DetectionOutput {
        DetectionOutput {
            scene_detected: false,
            is_song_select: false,
            is_result: false,
            is_leaving: false,
            confidence: 0.0,
            state: GameSessionState::detecting(),
            event: None,
            current_song_id: None,
            image_db_ready: false,
            jacket_status: JacketMatchStatus::NotSongSelect,
            game_rect: self.window.map(|window| window.rect),
            window_snapshot: self.window,
            capture_fatal,
            top_jacket_similarity: None,
            roi_scale: 1.0,
            roi_offset_y: 0,
            stable_hits: 0,
            sleep_hint: SleepHint::Relaxed,
            telemetry_snapshot: None,
            #[cfg(any(debug_assertions, feature = "telemetry"))]
            delivery_telemetry: None,
        }
    }

    fn roll_telemetry_log(&self) {
        if !cfg!(debug_assertions) && !cfg!(feature = "telemetry") {
            return;
        }
        let prev_log_path = self.paths.cache_dir().join("telemetry.prev.log");
        if self.telemetry_log_path.exists() {
            let _ = std::fs::rename(&self.telemetry_log_path, &prev_log_path);
        }
    }

    /// 이번에 본 창을 앞의 것과 견준다. 캡처할 수 있으면 그 창을 돌려준다.
    fn on_window(
        &mut self,
        pipeline: &mut DetectionPipeline,
        window: Option<WindowSnapshot>,
    ) -> Option<WindowSnapshot> {
        let previous = std::mem::replace(&mut self.window, window);
        let state = |window: WindowSnapshot| (window.window, window.foreground, window.fullscreen);
        if previous.map(state) != window.map(state) {
            self.interrupted = false;
        }
        if let Some(reason) = interruption(previous, window) {
            self.on_interrupted(pipeline, reason);
        }
        let Some(window) = window else {
            self.was_found = false;
            self.is_foreground = false;
            return None;
        };
        self.on_window_found(window).then_some(window)
    }

    fn on_window_found(&mut self, window: WindowSnapshot) -> bool {
        let WindowSnapshot {
            rect, foreground, ..
        } = window;
        if !self.was_found {
            self.roll_telemetry_log();
            #[cfg(any(debug_assertions, feature = "telemetry"))]
            if let Some(telemetry) = &self.runtime_telemetry {
                telemetry.start_session();
            }
            let _ = self.game_found_tx.send(());
            if !foreground {
                self.send_detection_output(self.detecting_output(None));
            }
            self.request_repaint();
            self.log("[Detection] game window found".into());
        }
        if foreground != self.is_foreground {
            self.request_repaint();
        }
        self.was_found = true;
        self.is_foreground = foreground;
        if !foreground {
            self.log_window_throttled("[Detection] foreground=false; capture skipped".into());
            return false;
        }
        self.log_window_throttled(format!(
            "[WindowTracker] rect {}x{} @ ({},{}) foreground={foreground}",
            rect.width, rect.height, rect.left, rect.top
        ));
        true
    }

    /// 화면을 더 볼 수 없게 되었다. 읽던 것을 버리고 한 번만 알린다.
    fn on_interrupted(&mut self, pipeline: &mut DetectionPipeline, reason: &str) {
        pipeline.reset();
        self.publish_interruption(reason);
    }

    fn publish_interruption(&mut self, reason: &str) {
        if self.interrupted {
            return;
        }
        self.interrupted = true;
        self.send_detection_output(self.detecting_output(None));
        self.request_repaint();
        self.log(format!("[Detection] {reason}; state reset"));
    }

    fn on_capture_failed(&mut self, pipeline: &mut DetectionPipeline, error: &str) {
        self.on_interrupted(pipeline, "capture failed");
        self.log_detection_throttled(format!("[Detection] capture failed: {error}"));
    }

    fn capture(
        &mut self,
        capturer: &mut AdaptiveCaptureEngine,
        pipeline: &mut DetectionPipeline,
        window: WindowSnapshot,
        overlay_changed: bool,
    ) -> Result<(), String> {
        #[cfg(any(debug_assertions, feature = "telemetry"))]
        if let Some(telemetry) = &self.runtime_telemetry {
            telemetry.record_capture_attempt();
        }
        let started = Instant::now();
        let result = capturer.capture_bgra_inplace(window.rect, &mut self.frame_buffer);
        let elapsed = started.elapsed().as_micros() as u64;
        pipeline.stats.capture.update(elapsed);
        #[cfg(any(debug_assertions, feature = "telemetry"))]
        if let Some(telemetry) = &self.runtime_telemetry {
            match &result {
                Ok(()) => telemetry.record_capture_success(elapsed),
                Err(_) => telemetry.record_capture_failure(),
            }
        }
        result?;
        self.on_frame(pipeline, Some(window), window.fullscreen, overlay_changed);
        Ok(())
    }

    /// `frame_buffer`를 읽고 결과를 보낸다.
    fn on_frame(
        &mut self,
        pipeline: &mut DetectionPipeline,
        window: Option<WindowSnapshot>,
        fullscreen: bool,
        overlay_changed: bool,
    ) {
        self.interrupted = false;
        let started = Instant::now();
        let mut out = pipeline.detect(&self.frame_buffer, self.start.elapsed().as_secs_f64());
        let elapsed = started.elapsed().as_micros() as u64;
        pipeline.stats.detect.update(elapsed);
        out.telemetry_snapshot = pipeline.stats.maybe_take_snapshot(5.0);
        if let Some(ref snap) = out.telemetry_snapshot {
            self.log_telemetry_snapshot(snap);
        }
        out.game_rect = window.map(|window| window.rect);
        out.window_snapshot = window;
        out.state.is_fullscreen = fullscreen;
        self.log_detection_summary(&out);
        self.check_and_log_scene_transition(&out);
        self.log_verified_event(&out);

        let fingerprint = Some(RepaintFingerprint::from(&out));
        let changed = self.last_fingerprint != fingerprint;
        self.last_fingerprint = fingerprint;
        self.last_sleep_hint = out.sleep_hint;
        self.send_detection_output(out);
        if changed || overlay_changed {
            self.request_repaint();
        }
    }
    fn log_detection_summary(&mut self, out: &DetectionOutput) {
        if !out.is_song_select {
            self.log_detection_throttled(format!(
                "[Detection] song-select=false scene={} confidence={:.2}",
                out.scene_detected, out.confidence
            ));
            return;
        }
        let song = out
            .current_song_id
            .map(|v| v.to_string())
            .unwrap_or_else(|| {
                if out.image_db_ready {
                    "no-match".into()
                } else {
                    "db-not-ready".into()
                }
            });
        self.log_detection_throttled(format!(
            "[Detection] song-select=true confidence={:.2} song_id={song} jacket={} stable={}",
            out.confidence,
            jacket_status_label(&out.jacket_status),
            out.state.is_stable
        ));
    }

    fn sleep_duration(&self) -> Duration {
        let capture_settings = &self.settings.screen_capture;
        if self.was_found {
            if self.is_foreground {
                match self.last_sleep_hint {
                    SleepHint::Active => Duration::from_millis(capture_settings.active_sleep_ms),
                    SleepHint::Relaxed => Duration::from_secs(1),
                }
            } else {
                Duration::from_millis(capture_settings.background_sleep_ms)
            }
        } else {
            Duration::from_secs_f64(idle_sleep(&self.settings))
        }
    }

    fn log_telemetry_snapshot(&self, snap: &overmax_detect::PipelineTelemetrySnapshot) {
        use overmax_detect::format_duration_us;
        let msg = format!(
            "[Telemetry] 5s snap ({:.1}s): capture={}(max {}) detect={}(max {}) [scene={}(max {}), jacket={}(max {}), play={}(max {})] | active={} unknown={} match_hits={} miss={} maxdiff={:.1} band={}",
            snap.period_sec,
            format_duration_us(snap.capture_avg_us),
            format_duration_us(snap.capture_max_us),
            format_duration_us(snap.detect_avg_us),
            format_duration_us(snap.detect_max_us),
            format_duration_us(snap.scene_avg_us),
            format_duration_us(snap.scene_max_us),
            format_duration_us(snap.jacket_avg_us),
            format_duration_us(snap.jacket_max_us),
            format_duration_us(snap.play_state_avg_us),
            format_duration_us(snap.play_state_max_us),
            snap.active_frames,
            snap.unknown_frames,
            snap.match_jacket_count,
            snap.scene_poll_misses,
            snap.scene_miss_max_thumb_diff,
            snap.scene_miss_band_rejects
        );
        println!("{msg}");
        self.log(msg.clone());
        self.append_to_telemetry_log(&msg);
    }

    fn check_and_log_scene_transition(&mut self, out: &DetectionOutput) {
        let current_scene = out.state.scene;
        if self.last_scene_type != current_scene {
            let prev_scene = self.last_scene_type;
            self.last_scene_type = current_scene;
            let details = match &out.state.context {
                Some(ctx) => format!(
                    "SongID: {}, Mode: {:?}, Diff: {:?}, Rate: {:.2}%",
                    ctx.song_id, ctx.mode, ctx.diff, ctx.rate
                ),
                None => match out.current_song_id {
                    Some(id) => format!("SongID: {id}"),
                    None => "No Context".to_string(),
                },
            };
            let msg = format!(
                "[SceneTransition] {:?} -> {:?} ({details})",
                prev_scene, current_scene
            );
            println!("{msg}");
            self.log(msg.clone());
            self.append_to_telemetry_log(&msg);
        }
    }

    /// 확정 이벤트(`VerifiedPlayEvent`)를 telemetry 로그에 남긴다.
    /// 선곡 화면의 미플레이(0.00%) 이벤트는 로컬 기록 삭제로 이어지므로 오탐 추적용으로 구분해 기록한다.
    fn log_verified_event(&mut self, out: &DetectionOutput) {
        let Some(event) = &out.event else {
            return;
        };
        let msg = format!(
            "[VerifiedEvent] {} SongID: {}, Mode: {:?}, Diff: {:?}, Rate: {:.2}%, MaxCombo: {}",
            if event.is_result_screen {
                "result"
            } else {
                "select"
            },
            event.song_id,
            event.mode,
            event.diff,
            event.rate,
            event.is_max_combo
        );
        println!("{msg}");
        self.log(msg.clone());
        self.append_to_telemetry_log(&msg);
    }

    fn append_to_telemetry_log(&self, line: &str) {
        if !cfg!(debug_assertions) && !cfg!(feature = "telemetry") {
            return;
        }
        use std::fs::OpenOptions;
        use std::io::Write;
        if let Some(parent) = self.telemetry_log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.telemetry_log_path)
        {
            let ts = overmax_detect::current_timestamp_str();
            let _ = writeln!(f, "[{ts}] {line}");
        }
    }

    #[allow(unused_mut)]
    fn send_detection_output(&self, mut output: DetectionOutput) {
        #[cfg(any(debug_assertions, feature = "telemetry"))]
        if let Some(telemetry) = &self.runtime_telemetry {
            output.delivery_telemetry = Some(telemetry.record_output_generated());
        }
        let _ = self.detection_tx.send(output);
    }

    fn log(&self, message: String) {
        let _ = self.log_tx.send(message);
    }

    fn log_window_throttled(&mut self, message: String) {
        if self.last_window_log.elapsed() >= LOG_INTERVAL {
            self.last_window_log = Instant::now();
            self.log(message);
        }
    }

    fn log_detection_throttled(&mut self, message: String) {
        if self.last_detection_log.elapsed() >= LOG_INTERVAL {
            self.last_detection_log = Instant::now();
            self.log(message);
        }
    }
}

fn jacket_status_label(status: &JacketMatchStatus) -> String {
    match status {
        JacketMatchStatus::NotSongSelect => "not-song-select".into(),
        JacketMatchStatus::Leaving => "leaving".into(),
        JacketMatchStatus::DbNotReady => "db-not-ready".into(),
        JacketMatchStatus::Cooldown => "cooldown".into(),
        JacketMatchStatus::CropMissing => "crop-missing".into(),
        JacketMatchStatus::ThumbnailMissing => "thumbnail-missing".into(),
        JacketMatchStatus::Unchanged => "unchanged".into(),
        JacketMatchStatus::NoMatch => "no-match".into(),
        JacketMatchStatus::Matched {
            song_id,
            similarity,
        } => format!("matched:{song_id}@{similarity:.4}"),
    }
}

fn window_title(settings: &Settings) -> String {
    settings.window_tracker.window_title.clone()
}

fn threshold(settings: &Settings) -> f32 {
    settings.jacket_matcher.similarity_threshold as f32
}

fn idle_sleep(settings: &Settings) -> f64 {
    settings.screen_capture.idle_sleep_sec.max(0.5)
}

/// 앞의 창에서 읽던 것을 버려야 하는 이유.
fn interruption(
    previous: Option<WindowSnapshot>,
    current: Option<WindowSnapshot>,
) -> Option<&'static str> {
    let previous = previous?;
    let Some(current) = current else {
        return Some("game window lost");
    };
    let size = |window: WindowSnapshot| (window.rect.width, window.rect.height);
    if previous.window != current.window {
        Some("game window changed")
    } else if previous.foreground && !current.foreground {
        Some("game window lost focus")
    } else if size(previous) != size(current) {
        Some("game window resized")
    } else {
        None
    }
}
#[cfg(test)]
mod tests {
    use super::{
        interruption, DetectionOutput, DetectionPipeline, DetectionWorker, JacketMatchStatus,
        RepaintFingerprint,
    };
    use overmax_core::{Difficulty, GameSessionState, Mode, PlayContext, SceneType};
    use overmax_frame::{WindowRect, WindowSnapshot};
    use std::sync::mpsc;

    pub(super) fn test_worker() -> (
        DetectionWorker,
        mpsc::Receiver<String>,
        mpsc::Receiver<DetectionOutput>,
    ) {
        let (log_tx, log_rx) = mpsc::channel();
        let (detection_tx, detection_rx) = mpsc::channel();
        let worker = DetectionWorker::new(
            overmax_data::AppPaths::new_portable(""),
            std::sync::Arc::new(std::sync::Mutex::new(serde_json::Value::Null)),
            log_tx,
            mpsc::channel().0,
            detection_tx,
            None,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            Box::new(|| {}),
            mpsc::channel().1,
        );
        (worker, log_rx, detection_rx)
    }

    pub(super) fn test_pipeline() -> DetectionPipeline {
        DetectionPipeline::new(overmax_data::ImageIndexDb::new("missing.db", 0.6))
    }

    const RECT: WindowRect = WindowRect {
        left: 100,
        top: 200,
        width: 1920,
        height: 1080,
    };

    fn snapshot(rect: WindowRect) -> WindowSnapshot {
        WindowSnapshot {
            window: 7,
            rect,
            foreground: true,
            fullscreen: false,
        }
    }

    #[test]
    fn repaint_fingerprint_tracks_session_context_without_heartbeats() {
        let base = RepaintFingerprint {
            state: GameSessionState {
                scene: SceneType::Freestyle,
                context: Some(PlayContext {
                    song_id: 1,
                    mode: Mode::B4,
                    diff: Difficulty::NM,
                    rate: 99.0,
                    is_max_combo: false,
                }),
                is_stable: false,
                is_fullscreen: false,
            },
            game_rect: None,
            window_snapshot: None,
            current_song_id: Some(1),
            is_song_select: true,
            scene_detected: true,
            jacket_status: JacketMatchStatus::NotSongSelect,
            capture_fatal: None,
        };
        assert!(base == base.clone());

        let mut variants = std::array::from_fn::<_, 6, _>(|_| base.state.clone());
        variants[0].scene = SceneType::Online;
        variants[1].is_stable = true;
        variants[2].context.as_mut().unwrap().mode = Mode::B5;
        variants[3].context.as_mut().unwrap().diff = Difficulty::HD;
        variants[4].context.as_mut().unwrap().rate = 99.5;
        variants[5].context.as_mut().unwrap().is_max_combo = true;

        assert!(variants.into_iter().all(|state| RepaintFingerprint {
            state,
            ..base.clone()
        } != base));

        let mut foreground = base;
        foreground.window_snapshot = Some(snapshot(WindowRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        }));
        let mut background = foreground.clone();
        background.window_snapshot.as_mut().unwrap().foreground = false;
        assert!(foreground != background);
    }

    #[test]
    fn fatal_errors_reach_the_screen_with_a_closed_session() {
        let (mut worker, _log_rx, _detection_rx) = test_worker();
        let window = snapshot(RECT);
        worker.window = Some(window);
        let out = worker.detecting_output(Some("device removed".to_string()));

        assert!(!out.scene_detected);
        assert!(!out.is_song_select);
        assert!(out.state.context.is_none());
        assert_eq!(out.game_rect, Some(RECT));
        assert_eq!(out.window_snapshot, Some(window));
        assert_eq!(out.capture_fatal.as_deref(), Some("device removed"));
    }

    #[test]
    fn what_was_read_is_dropped_only_when_the_window_cannot_show_it_anymore() {
        let window = snapshot(RECT);
        let with = |change: fn(&mut WindowSnapshot)| {
            let mut window = window;
            change(&mut window);
            Some(window)
        };
        let reason = |current| interruption(Some(window), current);

        assert_eq!(reason(Some(window)), None);
        assert_eq!(reason(with(|w| w.rect.left += 30)), None);
        assert_eq!(reason(with(|w| w.fullscreen = true)), None);
        assert_eq!(reason(with(|w| w.window = 8)), Some("game window changed"));
        assert_eq!(
            reason(with(|w| w.rect.width = 1600)),
            Some("game window resized")
        );
        assert_eq!(
            reason(with(|w| w.foreground = false)),
            Some("game window lost focus")
        );
        assert_eq!(reason(None), Some("game window lost"));
        assert_eq!(interruption(None, Some(window)), None);
    }

    #[test]
    fn a_window_found_in_the_background_is_published_once() {
        let (mut worker, _log_rx, detection_rx) = test_worker();
        let mut pipeline = test_pipeline();
        let mut background = snapshot(RECT);
        background.foreground = false;

        assert!(worker.on_window(&mut pipeline, Some(background)).is_none());
        assert_eq!(
            detection_rx.recv().unwrap().window_snapshot,
            Some(background)
        );
        assert!(worker.on_window(&mut pipeline, Some(background)).is_none());
        assert!(detection_rx.try_recv().is_err());
    }

    #[test]
    fn a_lost_window_is_published_even_after_losing_focus() {
        let (mut worker, _log_rx, detection_rx) = test_worker();
        let mut pipeline = test_pipeline();
        let window = snapshot(RECT);
        let mut background = window;
        background.foreground = false;

        assert_eq!(worker.on_window(&mut pipeline, Some(window)), Some(window));
        for seen in [Some(background), Some(background), None, None] {
            assert!(worker.on_window(&mut pipeline, seen).is_none());
        }

        let sent: Vec<_> = detection_rx.try_iter().map(|out| out.game_rect).collect();
        assert_eq!(sent, [Some(RECT), None]);
        assert!(!worker.was_found);
    }

    #[test]
    fn a_streak_of_failures_is_published_once() {
        let (mut worker, _log_rx, detection_rx) = test_worker();
        let mut pipeline = test_pipeline();

        worker.on_capture_failed(&mut pipeline, "first");
        worker.on_capture_failed(&mut pipeline, "same streak");
        assert_eq!(detection_rx.try_iter().count(), 1);

        worker.interrupted = false;
        worker.on_capture_failed(&mut pipeline, "next streak");
        assert_eq!(detection_rx.try_iter().count(), 1);
    }
}
