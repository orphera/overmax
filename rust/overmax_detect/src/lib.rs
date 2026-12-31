#[macro_export]
macro_rules! debug_println {
    ($($arg:tt)*) => {
        #[cfg(debug_assertions)]
        println!($($arg)*);
    };
}

mod detection_pipeline;
mod hysteresis;
mod jacket_index;
mod play_state;
mod regions;
mod roi;
mod telemetry;
pub mod templates;

pub use detection_pipeline::{
    detect_freestyle_result_colorbar_match, detect_static_scene, DetectionOutput,
    DetectionPipeline, JacketMatchStatus, SleepHint, STABLE_READS,
};
pub use jacket_index::{JacketHit, JacketIndex};
pub use play_state::{detect_button_mode, detect_difficulty, detect_max_combo, MIN_VALID_RATE};
pub use regions::{
    atlas_layout_for_side, build_virtual_atlas, build_virtual_atlas_for_side, ATLAS_HEIGHT,
    ATLAS_WIDTH,
};
pub use roi::RoiManager;
pub use telemetry::{
    current_timestamp_str, format_duration_us, DetectionDeliveryTelemetry, PipelineStatsCollector,
    PipelineTelemetrySnapshot, RuntimeTelemetry, TimingAggregator,
};
