pub mod composite;
mod local;
pub mod scoring;
mod strategy;
pub mod types;

#[cfg(test)]
mod tests;

pub use composite::{ProviderCacheReader, Recommender};
pub use scoring::{calculate_performance_rating, SessionPlayInfo, SessionTrend, SessionTrendState};
pub use types::{
    RecommendContext, RecommendEntry, RecommendReason, RecommendReasonKind, RecommendResult,
    RecommendStrategy, VaryDim,
};
