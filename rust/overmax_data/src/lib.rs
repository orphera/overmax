pub mod community;
pub mod config;
pub mod gateway;
mod replace_file;
pub mod service;
pub mod store;

pub use community::cache_downloader::{PolledUpdates, StartupCacheManager};
pub use community::client::VArchiveDB;
pub use community::sheet_meta::{PatternSheetMeta, PatternSheetMetaItem};
pub use community::sync::{build_candidates, matches_filter, SyncCandidate, LEVEL_LABELS};

pub use config::paths::{
    is_dir_writable, is_running_in_msix_package, system_local_data_dir, AppPaths, RuntimeMode,
};

pub use config::settings::{
    diff_settings, load_base_settings_from_paths, load_merged_settings_from_paths,
    merge_settings_layers, normalize_settings, save_user_settings_to_path, AppUpdateSettings,
    AutoUploadScope, DebugWindowSettings, JacketMatcherSettings, OverlayPosition, OverlaySettings,
    RecommendProviderSettings, RecommendSettings, ScreenCaptureSettings, Settings, SettingsPaths,
    SyncFilterSettings, VArchiveAutoUploadSettings, VArchiveSettings, VArchiveUserMap,
    WindowTrackerSettings,
};
pub use overmax_core::{RecordKey, RecordValue};
pub use service::jacket_matcher::JacketMatcher;
pub use service::recommend::{
    CompositeRecommender, LocalFloorRecommender, LocalRecommendFooter, ProviderCacheReader,
    RecommendBundle, RecommendContext, RecommendEntry, RecommendPanel, RecommendReason,
    RecommendReasonKind, RecommendResult, RecommendStrategy, RecommendationSource, Recommender,
    SourceStatus, VaryDim,
};

pub use service::record_manager::{RecordManager, RecordSource};
pub use store::image_index::{ImageEntry, ImageIndexDb, ImageMatch};
pub use store::record_db::{needs_upload, RecordDB, UploadHistoryRecord, UPLOAD_HISTORY_LIMIT};
