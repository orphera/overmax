//! Linux worker tick: X11/Wayland focus policy, XComposite capture and the
//! optional native Wayland (portal) path.

use super::*;

/// How often the X server is asked where the window is.
const WINDOW_QUERY_INTERVAL: Duration = Duration::from_millis(300);
const BACKGROUND_DEBOUNCE: Duration = Duration::from_millis(300);
const UNKNOWN_GRACE: Duration = Duration::from_secs(1);

/// Focus reports can come late or stop for a moment, so losing focus has to last.
struct LinuxFocusPolicy {
    observed: Option<FocusState>,
    observed_since: Option<Instant>,
    foreground: bool,
}

impl LinuxFocusPolicy {
    fn new() -> Self {
        Self {
            observed: None,
            observed_since: None,
            foreground: false,
        }
    }

    /// Whether the window counts as being in the foreground.
    fn update(&mut self, state: FocusState, committed_at: Instant, now: Instant) -> bool {
        if self.observed != Some(state) {
            self.observed = Some(state);
            self.observed_since = Some(committed_at.min(now));
        }
        let elapsed = now.saturating_duration_since(self.observed_since.unwrap_or(now));
        self.foreground = match state {
            FocusState::Focused => true,
            FocusState::Background => self.foreground && elapsed < BACKGROUND_DEBOUNCE,
            FocusState::Unknown => self.foreground && elapsed < UNKNOWN_GRACE,
        };
        self.foreground
    }

    fn reset(&mut self) {
        *self = Self::new();
    }
}

fn effective_focus(x11: FocusState, presentation: Option<PresentationObservation>) -> FocusState {
    presentation.map_or(x11, |presentation| presentation.focus)
}

pub(super) fn initialize_winrt(_log_tx: &Sender<String>) {}

/// Linux-only worker state. Mirrors `windows::PlatformState`.
pub(super) struct PlatformState {
    #[cfg(feature = "portal-capture")]
    pub(super) portal: Option<PortalConnection>,
    last_query: Option<Instant>,
    focus_observation: Option<FocusState>,
    focus_policy: LinuxFocusPolicy,
}

impl PlatformState {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(feature = "portal-capture")]
            portal: None,
            last_query: None,
            focus_observation: None,
            focus_policy: LinuxFocusPolicy::new(),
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
        #[cfg(feature = "portal-capture")]
        if let Some(mut portal) = self.platform.portal.take() {
            let handled = self.tick_portal(&mut portal, tracker, capturer, pipeline);
            self.platform.portal = Some(portal);
            if handled {
                return TickFlow::Sleep;
            }
        }

        let mut window = self.window;
        let query_due = self
            .platform
            .last_query
            .is_none_or(|last| last.elapsed() >= WINDOW_QUERY_INTERVAL);
        if query_due {
            self.platform.last_query = Some(Instant::now());
            let observation = match self.query_window(tracker) {
                Ok(observation) => observation,
                Err(error) => {
                    self.on_capture_fatal(pipeline, format!("window tracking failed: {error}"));
                    return TickFlow::Reconnect;
                }
            };
            window = observation.map(|(window, _)| window);
            self.platform.focus_observation = observation.map(|(_, focus)| focus);
            if let Err(error) = capturer.set_target(window) {
                return self.on_capture_error(capturer.error_action(), pipeline, error);
            }
        }
        match (&mut window, self.platform.focus_observation) {
            (Some(window), Some(x11)) => {
                let now = Instant::now();
                let presentation = self.presentation();
                if let Some(fullscreen) = presentation.and_then(|value| value.fullscreen) {
                    window.fullscreen = fullscreen;
                }
                window.foreground = self.platform.focus_policy.update(
                    effective_focus(x11, presentation),
                    presentation.map_or(now, |value| value.committed_at),
                    now,
                );
            }
            _ => self.platform.focus_policy.reset(),
        }

        let overlay_changed = self.window != window;
        let Some(window) = self.on_window(pipeline, window) else {
            return TickFlow::Sleep;
        };
        match self.capture(capturer, pipeline, window, overlay_changed) {
            Ok(()) => TickFlow::Sleep,
            Err(error) => self.on_capture_error(capturer.error_action(), pipeline, error),
        }
    }

    /// Returns whether the portal takes care of this tick.
    #[cfg(feature = "portal-capture")]
    fn tick_portal(
        &mut self,
        portal: &mut PortalConnection,
        tracker: &WindowTracker,
        capturer: &mut AdaptiveCaptureEngine,
        pipeline: &mut DetectionPipeline,
    ) -> bool {
        let fps = (1000 / self.settings.screen_capture.active_sleep_ms.max(1)).clamp(1, 30) as u32;
        let poll = portal.poll(
            || tracker.game_snapshot().map(|value| value.is_some()),
            || {
                capturer.set_target(None)?;
                PortalCapture::start(fps)
            },
            self.presentation(),
            &mut self.frame_buffer,
            Instant::now(),
        );
        if let Some(reset) = poll.reset {
            self.window = None;
            self.platform.last_query = None;
            self.platform.focus_observation = None;
            self.platform.focus_policy.reset();
            match reset {
                ResetScope::Observations => {
                    self.on_interrupted(pipeline, "native Wayland capture paused");
                }
                ResetScope::Session => {
                    self.on_interrupted(pipeline, "native Wayland capture state changed");
                    pipeline.reset();
                }
            }
            if !poll.handling {
                self.was_found = false;
            }
            self.is_foreground = false;
        }
        if poll.changed {
            self.request_repaint();
        }
        if !poll.handling {
            return false;
        }
        let Some(observed) = poll.frame else {
            return true;
        };
        let focus = self
            .presentation()
            .filter(|current| current.target_epoch == observed.target_epoch)
            .map(|current| current.focus);
        match focus {
            Some(FocusState::Focused) => {
                if !self.was_found {
                    let _ = self.game_found_tx.send(());
                }
                self.was_found = true;
                self.is_foreground = true;
                let fullscreen = observed.fullscreen.unwrap_or(false);
                self.on_frame(pipeline, None, fullscreen, poll.changed);
            }
            Some(FocusState::Background) => {
                self.on_interrupted(pipeline, "native Wayland capture paused");
                self.is_foreground = false;
            }
            _ => {
                self.on_interrupted(
                    pipeline,
                    "native Wayland target changed during frame delivery",
                );
                pipeline.reset();
                self.is_foreground = false;
            }
        }
        true
    }

    fn presentation(&self) -> Option<PresentationObservation> {
        self.presentation_observation
            .lock()
            .ok()
            .and_then(|observation| *observation)
    }

    #[cfg(any(debug_assertions, feature = "telemetry"))]
    fn query_window(
        &self,
        tracker: &WindowTracker,
    ) -> Result<Option<(WindowSnapshot, FocusState)>, String> {
        let (observation, focus) = tracker.game_snapshot_with_telemetry()?;
        if let (Some(telemetry), Some((window, _)), Some(focus)) =
            (&self.runtime_telemetry, observation, focus)
        {
            telemetry.record_window_observation(
                focus.target_xid,
                focus.active_xid,
                focus.active_in_client_list,
                (
                    window.rect.left,
                    window.rect.top,
                    window.rect.width,
                    window.rect.height,
                ),
                window.foreground,
                window.fullscreen,
            );
        }
        Ok(observation)
    }

    #[cfg(not(any(debug_assertions, feature = "telemetry")))]
    fn query_window(
        &self,
        tracker: &WindowTracker,
    ) -> Result<Option<(WindowSnapshot, FocusState)>, String> {
        tracker.game_snapshot()
    }

    fn on_capture_error(
        &mut self,
        action: CaptureErrorAction,
        pipeline: &mut DetectionPipeline,
        error: String,
    ) -> TickFlow {
        match action {
            CaptureErrorAction::Retry => {
                self.on_capture_failed(pipeline, &error);
                TickFlow::Sleep
            }
            CaptureErrorAction::Reconnect => {
                self.on_interrupted(pipeline, "capture connection lost");
                self.log(format!("[Detection] capture reconnect required: {error}"));
                TickFlow::Reconnect
            }
            CaptureErrorAction::Stop => {
                self.on_capture_fatal(pipeline, error);
                TickFlow::Stop
            }
        }
    }

    fn on_capture_fatal(&mut self, pipeline: &mut DetectionPipeline, error: String) {
        pipeline.suspend();
        self.send_detection_output(
            self.detecting_output(pipeline.is_suspended(), Some(error.clone())),
        );
        self.request_repaint();
        self.log(format!("[Detection] capture unavailable: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detection_worker::tests::{test_pipeline, test_worker};

    #[test]
    fn losing_focus_has_to_last() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        for (state, grace) in [
            (FocusState::Background, ms(300)),
            (FocusState::Unknown, ms(1000)),
        ] {
            let mut policy = LinuxFocusPolicy::new();
            assert!(policy.update(FocusState::Focused, start, start));
            let lost = start + ms(100);
            assert!(policy.update(state, lost, lost));
            assert!(policy.update(state, lost, lost + grace - ms(1)));
            assert!(!policy.update(state, lost, lost + grace));
            assert!(!policy.update(state, lost, lost + grace + ms(1000)));

            let back = lost + ms(3000);
            assert!(policy.update(FocusState::Focused, back, back));
        }
    }

    #[test]
    fn a_window_that_never_had_focus_is_in_the_background() {
        let now = Instant::now();
        for state in [FocusState::Background, FocusState::Unknown] {
            assert!(!LinuxFocusPolicy::new().update(state, now, now));
        }
    }

    #[test]
    fn wayland_focus_overrides_x11_fallback() {
        let x11 = FocusState::Background;
        let presentation = PresentationObservation {
            target_epoch: 1,
            focus: FocusState::Focused,
            fullscreen: Some(true),
            committed_at: Instant::now(),
        };

        assert_eq!(effective_focus(x11, None), x11);
        assert_eq!(
            effective_focus(x11, Some(presentation)),
            FocusState::Focused
        );
    }

    #[test]
    fn permanent_capture_error_stops_instead_of_reconnecting() {
        let (mut worker, _log_rx, detection_rx) = test_worker();

        let flow = worker.on_capture_error(
            CaptureErrorAction::Stop,
            &mut test_pipeline(),
            "unsupported pixel format".to_string(),
        );

        assert_eq!(flow, TickFlow::Stop);
        assert_eq!(
            detection_rx.recv().unwrap().capture_fatal.as_deref(),
            Some("unsupported pixel format")
        );
    }
}
