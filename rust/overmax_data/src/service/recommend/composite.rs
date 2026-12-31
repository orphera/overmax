use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use overmax_core::{Difficulty, Mode};

use crate::community::client::VArchiveDB;
use crate::gateway::recommend_provider::{parse_recommendations, ProviderEntry};
use crate::service::record_manager::RecordManager;

use super::local::LocalFloorRecommender;
use super::strategy::{sort_classic, Player};
use super::types::{
    RecommendContext, RecommendEntry, RecommendReason, RecommendReasonKind, RecommendResult,
    RecommendStrategy, VaryDim,
};

/// 외부 서버에서 받아 둔 추천 파일.
pub struct ProviderCacheReader {
    cache_dir: PathBuf,
    vary: Vec<VaryDim>,
    ttl: Duration,
}

impl ProviderCacheReader {
    pub fn new(cache_dir: impl Into<PathBuf>, vary: Vec<VaryDim>, ttl: Duration) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            vary,
            ttl,
        }
    }

    fn cache_key(&self, ctx: &RecommendContext) -> String {
        if self.vary.is_empty() {
            return "global".to_string();
        }

        let mut parts = Vec::new();
        for dim in &self.vary {
            match dim {
                VaryDim::SongId => parts.push(ctx.song_id.to_string()),
                VaryDim::Mode => parts.push(format!("{:?}", ctx.button_mode)),
                VaryDim::Diff => parts.push(format!("{:?}", ctx.difficulty)),
                // 자유롭게 적는 값이라 그대로는 파일 이름이 되지 못한다.
                VaryDim::VId => parts.push(hex(ctx.v_id.as_deref().unwrap_or_default())),
            }
        }
        parts.join("_")
    }

    pub fn cache_path(&self, ctx: &RecommendContext) -> PathBuf {
        self.cache_dir.join(format!("{}.json", self.cache_key(ctx)))
    }

    /// 서버에 다시 묻지 않아도 되는 파일이 있는가.
    pub fn is_fresh(&self, ctx: &RecommendContext) -> bool {
        file_age(&self.cache_path(ctx)).is_some_and(|age| age <= self.ttl)
    }

    /// 받아 둔 추천. 시간이 지났어도 새 답이 올 때까지 보여 준다. 파일이 없으면 비어 있다.
    fn read(&self, ctx: &RecommendContext) -> Vec<ProviderEntry> {
        std::fs::read_to_string(self.cache_path(ctx))
            .ok()
            .and_then(|body| parse_recommendations(&body).ok())
            .unwrap_or_default()
    }
}

fn hex(value: &str) -> String {
    value.bytes().map(|b| format!("{b:02x}")).collect()
}

/// 파일이 없으면 `None`. 시각을 알 수 없으면 아주 오래된 것으로 친다.
fn file_age(path: &Path) -> Option<Duration> {
    let modified = std::fs::metadata(path).ok()?.modified();
    Some(
        modified
            .ok()
            .and_then(|at| at.elapsed().ok())
            .unwrap_or(Duration::MAX),
    )
}

#[derive(Clone)]
pub struct Recommender {
    local: Arc<LocalFloorRecommender>,
    provider: Option<Arc<ProviderCacheReader>>,
}

impl Recommender {
    pub fn new(vdb: Arc<VArchiveDB>, rdb: Arc<RecordManager>) -> Self {
        Self {
            local: Arc::new(LocalFloorRecommender::new(vdb, rdb)),
            provider: None,
        }
    }

    pub fn with_provider(mut self, provider: ProviderCacheReader) -> Self {
        self.provider = Some(Arc::new(provider));
        self
    }

    /// 곡 목록만 바꾼다.
    pub fn with_varchive_db(&self, vdb: Arc<VArchiveDB>) -> Self {
        Self {
            local: Arc::new(LocalFloorRecommender::new(vdb, self.local.rdb.clone())),
            provider: self.provider.clone(),
        }
    }

    /// 외부 추천이 있으면 그것을, 없으면 같은 층의 추천을 준다. 평균과 권장 레벨은 언제나 로컬에서 구한다.
    pub fn recommend(&self, ctx: &RecommendContext) -> RecommendResult {
        let local = &self.local;
        let mut candidates = local.same_floor(ctx);
        let player =
            (ctx.strategy == RecommendStrategy::Smart && !candidates.is_empty()).then(|| {
                let find_floor = |id, mode, diff| local.skill_floor(id, mode, diff);
                Player::load(&local.rdb, find_floor, ctx.button_mode, ctx.target_rate)
            });

        let rates = candidates.iter().filter_map(|c| c.rate);
        let rates: Vec<f64> = rates.filter(|rate| *rate > 0.0).collect();
        let mut result = RecommendResult {
            has_record_count: rates.len(),
            total_count: candidates.len(),
            recommended_level: player
                .as_ref()
                .and_then(|player| player.recommended_level(ctx.difficulty)),
            ..RecommendResult::empty()
        };
        if !rates.is_empty() {
            result.avg_rate = rates.iter().sum::<f64>() / rates.len() as f64;
        }

        result.entries = self.external_entries(ctx);
        if result.entries.is_empty() {
            local.retain_recommendable(ctx, &mut candidates);
            match &player {
                Some(player) => player.sort(ctx, &mut candidates),
                None => sort_classic(&mut candidates),
            }
            candidates.truncate(ctx.max_results);
            result.entries = candidates.into_iter().map(|c| c.into_entry()).collect();
        }
        result
    }

    /// 받아 둔 추천에 곡과 기록을 붙인다. 곡 목록에 없는 곡은 뺀다.
    fn external_entries(&self, ctx: &RecommendContext) -> Vec<RecommendEntry> {
        let Some(provider) = &self.provider else {
            return Vec::new();
        };
        let received = provider.read(ctx);
        let song_ids: Vec<i32> = received.iter().map(|e| e.song_id).collect();
        let records = self.local.rdb.get_rate_map(&song_ids);

        let mut entries: Vec<RecommendEntry> = received
            .into_iter()
            .filter_map(|e| {
                let mode = Mode::from_str(&e.mode)?;
                let diff = Difficulty::from_str(&e.diff)?;
                let song = self.local.vdb.search_by_id(e.song_id)?;
                let pattern = song.get_pattern(mode, diff);
                let record = records.get(&(e.song_id, mode, diff));
                Some(RecommendEntry {
                    song_id: e.song_id,
                    song_name: song.name.to_string(),
                    composer: song.composer.to_string(),
                    button_mode: mode,
                    difficulty: diff,
                    level: pattern.and_then(|p| p.level),
                    floor: pattern.and_then(|p| {
                        LocalFloorRecommender::parse_floor_value(p.floor_name.as_ref())
                    }),
                    floor_name: pattern.and_then(|p| p.floor_name.as_ref().map(|s| s.to_string())),
                    rate: record.map(|(rate, _)| f64::from(*rate)),
                    is_max_combo: record.is_some_and(|(_, is_max_combo)| *is_max_combo),
                    score: e.score,
                    reason: e.reason.map(|detail| RecommendReason {
                        kind: RecommendReasonKind::Provider,
                        detail,
                        rank: None,
                    }),
                })
            })
            .collect();
        entries.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        entries.truncate(ctx.max_results);
        entries
    }
}
