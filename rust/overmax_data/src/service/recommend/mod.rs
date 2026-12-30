pub mod composite;
pub mod local;
pub mod scoring;
pub mod strategy;
pub mod types;

#[cfg(test)]
mod tests;

pub use composite::{ProviderCacheReader, Recommender};
pub use local::LocalFloorRecommender;
pub use scoring::{calculate_performance_rating, SessionPlayInfo, SessionTrend, SessionTrendState};
pub use types::{
    RecommendContext, RecommendEntry, RecommendReason, RecommendReasonKind, RecommendResult,
    RecommendStrategy, VaryDim,
};
