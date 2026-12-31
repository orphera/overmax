use std::hash::{DefaultHasher, Hash, Hasher};

use overmax_core::{Difficulty, Mode};

use super::scoring::{
    calculate_performance_rating, derive_recommend_reason, derive_recommended_level,
    derive_skill_profile, retry_priority, session_flow_score, top50_boundary_score, unplayed_score,
    SessionPlayInfo, SessionTrend, SessionTrendState, SkillProfile, REASON_THRESHOLD,
};
use super::types::{RawCandidate, RecommendContext, RecommendReason, RecommendReasonKind};
use crate::service::record_manager::RecordManager;
use crate::store::record_db::VArchiveTop50Summary;

/// 기록이 있는 곡을 정확도가 낮은 순서로 먼저 놓는다.
pub(crate) fn sort_classic(candidates: &mut [RawCandidate<'_>]) {
    candidates.sort_by(|a, b| {
        let rate = |c: &RawCandidate<'_>| c.rate.unwrap_or(f64::INFINITY);
        rate(a).total_cmp(&rate(b))
    });
}

/// 한 버튼 모드에서 플레이어의 지금 상태. 목록과 권장 레벨에 함께 쓴다.
pub(crate) struct Player {
    top50: VArchiveTop50Summary,
    skill: SkillProfile,
    /// 최근 플레이. 새것이 먼저다.
    plays: Vec<SessionPlayInfo>,
    session: Option<SessionTrendState>,
    target_rate: f64,
    now_unix: i64,
}

impl Player {
    pub fn load(
        rdb: &RecordManager,
        find_floor: impl Fn(i32, Mode, Difficulty) -> f64,
        mode: Mode,
        target_rate: f64,
    ) -> Self {
        let now_unix = now_unix();
        let top50 = rdb.get_top50_summary(mode, &find_floor);
        let skill = derive_skill_profile(&top50, &find_floor, mode, target_rate);
        let plays: Vec<SessionPlayInfo> = rdb
            .get_recent_records(mode, 10)
            .iter()
            .map(|r| {
                let floor = find_floor(r.song_id, r.button_mode, r.difficulty);
                SessionPlayInfo {
                    rating: calculate_performance_rating(floor, r.rate),
                    floor,
                    rate: r.rate,
                    diff: r.difficulty,
                    is_max_combo: r.is_max_combo,
                    updated_at: r.updated_at,
                }
            })
            .collect();
        let session = SessionTrend::analyze_session(&plays, now_unix);
        Self {
            top50,
            skill,
            plays,
            session,
            target_rate,
            now_unix,
        }
    }

    pub fn recommended_level(&self, diff: Difficulty) -> Option<String> {
        derive_recommended_level(
            self.session.as_ref(),
            &self.plays,
            diff,
            &self.skill,
            self.target_rate,
        )
    }

    /// 점수가 높은 순서로 놓고 사유를 붙인다. 점수가 같으면 곡 목록의 순서이고, 새 곡끼리는 섞는다.
    /// 사유가 있는 곡이 밀려나면 새 곡을 줄인다.
    pub fn sort(&self, ctx: &RecommendContext, candidates: &mut Vec<RawCandidate<'_>>) {
        shuffle_new_songs(ctx, self.now_unix / 86_400, candidates);
        for c in candidates.iter_mut() {
            (c.score, c.reason) = self.score(c);
        }
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
        make_room(ctx.max_results, candidates);
    }

    fn score(&self, c: &RawCandidate<'_>) -> (f64, Option<RecommendReason>) {
        let trend = self.session.map(|s| s.trend);
        let Some(rate) = c.rate else {
            let score = unplayed_score(trend);
            let reason = (score >= REASON_THRESHOLD).then(|| RecommendReason {
                kind: RecommendReasonKind::Unplayed,
                detail: "미플레이 첫 클리어 도전 추천".to_string(),
                rank: None,
            });
            return (score, reason);
        };

        let key = (c.song_id, c.mode, c.diff);
        let rank = self.top50.rank_map.get(&key).copied();
        let retry = retry_priority(rate, c.updated_at, self.now_unix);
        let top50 = top50_boundary_score(
            self.top50.rating_map.get(&key).copied(),
            rank,
            self.top50.cutoff_rating,
            self.top50.total_recorded_count,
        );
        let flow = self.session.map_or(0.0, |session| {
            session_flow_score(c.skill_floor, rate, &session)
        });
        let skill = self.skill.for_diff(c.diff);
        let reason = derive_recommend_reason(retry, top50, flow, rank, trend, c.skill_floor, skill);
        (retry + top50 + flow, reason)
    }
}

/// 사유가 있는 곡에 자리를 내줄 때도 새 곡은 이만큼 남긴다.
const MIN_NEW_SONGS: usize = 3;

/// 새 곡의 점수는 다른 추천보다 높을 때가 많아 목록을 다 채운다. 보여 줄 `max_results`개 안에
/// 사유가 있는 곡이 들어가도록 넘치는 새 곡을 뒤로 보낸다. 사유가 없는 곡에는 내주지 않는다.
fn make_room(max_results: usize, candidates: &mut Vec<RawCandidate<'_>>) {
    let with_reason = candidates
        .iter()
        .filter(|c| c.is_played() && c.reason.is_some())
        .count();
    let keep = max_results.saturating_sub(with_reason).max(MIN_NEW_SONGS);
    let mut new_songs = 0;
    let (mut front, back): (Vec<_>, Vec<_>) = candidates.drain(..).partition(|c| {
        new_songs += usize::from(!c.is_played());
        c.is_played() || new_songs <= keep
    });
    front.extend(back);
    *candidates = front;
}

/// 새 곡끼리 자리를 바꾼다. 새 곡은 점수가 모두 같아서 그대로 두면 늘 곡 목록의 앞쪽만 나온다.
/// 순서는 고른 패턴과 날짜(UTC)로 정하므로, 같은 화면에서는 다시 계산해도 같다.
pub(crate) fn shuffle_new_songs(
    ctx: &RecommendContext,
    day: i64,
    candidates: &mut Vec<RawCandidate<'_>>,
) {
    let slots: Vec<bool> = candidates.iter().map(|c| c.is_played()).collect();
    let (played, mut new): (Vec<_>, Vec<_>) = candidates.drain(..).partition(|c| c.is_played());
    new.sort_by_cached_key(|c| {
        let mut hasher = DefaultHasher::new();
        (day, ctx.song_id, ctx.difficulty.as_str()).hash(&mut hasher);
        (c.song_id, c.diff.as_str()).hash(&mut hasher);
        hasher.finish()
    });
    let (mut played, mut new) = (played.into_iter(), new.into_iter());
    candidates.extend(slots.into_iter().filter_map(|is_played| {
        if is_played {
            played.next()
        } else {
            new.next()
        }
    }));
}

pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
