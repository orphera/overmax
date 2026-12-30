use std::collections::HashSet;
use std::sync::Arc;

use overmax_core::{Difficulty, Mode};

use crate::community::client::VArchiveDB;
use crate::service::record_manager::RecordManager;

use super::types::{
    CandidateSearchParams, LocalRecommendFooter, RawCandidate, RecommendBundle, RecommendContext,
    RecommendationSource, SourceStatus, StrategyFooterParams, StrategySortParams,
};

pub struct LocalFloorRecommender {
    pub(crate) vdb: Arc<VArchiveDB>,
    pub(crate) rdb: Arc<RecordManager>,
}

impl LocalFloorRecommender {
    pub(crate) fn now_unix() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    pub fn new(vdb: Arc<VArchiveDB>, rdb: Arc<RecordManager>) -> Self {
        Self { vdb, rdb }
    }

    pub(crate) fn parse_floor_value(floor_name: Option<&Arc<str>>) -> Option<f64> {
        let s = floor_name?.trim();
        if s.is_empty() {
            return None;
        }

        // V-Archive 비공식 난이도 체계:
        // .2: 해당 층의 적정 기준 (offset 0.0) -> N.0
        // .1: 물렙 / 하위 난이도 (offset -0.3) -> N.0 - 0.3
        // .3: 불렙 / 상위 난이도 (offset +0.3) -> N.0 + 0.3
        if let Some((base_str, sub_str)) = s.split_once('.') {
            if let Ok(base_num) = base_str.parse::<f64>() {
                if sub_str == "1" {
                    return Some((base_num - 0.3).max(0.1));
                } else if sub_str == "2" {
                    return Some(base_num);
                } else if sub_str == "3" {
                    return Some(base_num + 0.3);
                }
            }
        }

        s.parse::<f64>().ok()
    }

    fn diff_group(diff: Difficulty) -> &'static str {
        if diff.is_sc() {
            "SC"
        } else {
            "NHM"
        }
    }

    pub fn floor_summary(&self, ctx: &RecommendContext) -> LocalRecommendFooter {
        let current_song = match self.vdb.search_by_id(ctx.song_id) {
            Some(s) => s,
            None => return LocalRecommendFooter::default(),
        };

        let current_pattern =
            current_song.patterns[ctx.button_mode as usize][ctx.difficulty as usize].as_ref();

        let p = match current_pattern {
            Some(p) => p,
            None => return LocalRecommendFooter::default(),
        };

        let ref_floor = Self::parse_floor_value(p.floor_name.as_ref());
        let mut candidates = self.get_candidates(CandidateSearchParams {
            target_mode: ctx.button_mode,
            ref_floor: ref_floor.unwrap_or(p.level.unwrap_or(0) as f64),
            use_official: ref_floor.is_none(),
            ref_diff_grp: Self::diff_group(ctx.difficulty),
            floor_range: ctx.floor_range,
            same_mode_only: ctx.same_mode_only,
        });
        self.merge_record_rates(&mut candidates);
        let rates: Vec<f64> = candidates
            .iter()
            .filter_map(|c| c.rate)
            .filter(|rate| *rate > 0.0)
            .collect();
        let avg_rate = match rates.len() {
            0 => -1.0,
            n => rates.iter().sum::<f64>() / n as f64,
        };

        let recommended_level = ctx.strategy.derive_footer_level(StrategyFooterParams {
            rdb: &self.rdb,
            find_floor: |sid, m, d| self.find_pattern_floor(sid, m, d, false),
            button_mode: ctx.button_mode,
            current_diff: ctx.difficulty,
            target_rate: ctx.target_rate,
            now_unix: Self::now_unix(),
        });

        LocalRecommendFooter {
            avg_rate,
            has_record_count: rates.len(),
            total_count: candidates.len(),
            recommended_level,
        }
    }

    /// 기본 5개 번들 팩 및 사용자의 플레이 이력에 존재하는 DLC 코드 집합을 추출한다.
    pub fn get_owned_dlc_set(&self) -> HashSet<String> {
        let mut owned: HashSet<String> = ["r", "rv", "p1", "p2", "gg"].map(String::from).into();

        if self.rdb.is_ready() {
            let recorded_ids = self.rdb.get_all_recorded_song_ids();
            for song in &self.vdb.songs {
                if recorded_ids.contains(&song.song_id) {
                    let dlc_norm = song
                        .dlc_code
                        .to_lowercase()
                        .replace(char::is_whitespace, "");
                    if !dlc_norm.is_empty() {
                        owned.insert(dlc_norm);
                    }
                }
            }
        }

        owned
    }

    fn get_candidates<'a>(&'a self, params: CandidateSearchParams) -> Vec<RawCandidate<'a>> {
        let modes_to_check: &[Mode] = if params.same_mode_only {
            std::slice::from_ref(&params.target_mode)
        } else {
            &Mode::ALL
        };

        let mut candidates = Vec::new();

        for song in &self.vdb.songs {
            let sid = song.song_id;

            for &mode in modes_to_check {
                for diff in Difficulty::ALL {
                    if let Some(p) = song.patterns[mode as usize][diff as usize].as_ref() {
                        let cand_floor_val = Self::parse_floor_value(p.floor_name.as_ref());

                        let final_cand_floor = if params.use_official {
                            if cand_floor_val.is_some()
                                || Self::diff_group(diff) != params.ref_diff_grp
                            {
                                None
                            } else {
                                p.level.map(f64::from)
                            }
                        } else {
                            cand_floor_val
                        };

                        let Some(final_cand_floor) = final_cand_floor else {
                            continue;
                        };

                        if (final_cand_floor - params.ref_floor).abs() > params.floor_range {
                            continue;
                        }

                        candidates.push(RawCandidate {
                            song_id: sid,
                            song,
                            mode,
                            diff,
                            level: p.level,
                            floor: final_cand_floor,
                            floor_name: p.floor_name.clone(),
                            rate: None,
                            is_max_combo: false,
                            updated_at: None,
                            varchive_rating: None,
                            reason: None,
                        });
                    }
                }
            }
        }
        candidates
    }

    fn find_pattern_floor(
        &self,
        song_id: i32,
        mode: Mode,
        diff: Difficulty,
        use_official: bool,
    ) -> f64 {
        let Some(p) = self
            .vdb
            .search_by_id(song_id)
            .and_then(|song| song.get_pattern(mode, diff))
        else {
            return 0.0;
        };
        let level = p.level.map(f64::from);
        let floor = Self::parse_floor_value(p.floor_name.as_ref());
        if use_official {
            level.or(floor).unwrap_or(0.0)
        } else {
            floor.or(level).unwrap_or(0.0)
        }
    }

    fn merge_record_rates(&self, candidates: &mut [RawCandidate<'_>]) {
        if !self.rdb.is_ready() {
            return;
        }

        let mut unique_ids = Vec::new();
        for c in candidates.iter() {
            if !unique_ids.contains(&c.song_id) {
                unique_ids.push(c.song_id);
            }
        }

        let rate_map = self.rdb.get_rate_map(&unique_ids);
        let updated_at_map = self.rdb.get_local_updated_at_map(&unique_ids);
        let varchive_rating_map = self.rdb.get_varchive_rating_map(&unique_ids);

        for entry in candidates.iter_mut() {
            let key = (entry.song_id, entry.mode, entry.diff);
            if let Some(&(rate, is_max_combo)) = rate_map.get(&key) {
                entry.rate = Some(rate as f64);
                entry.is_max_combo = is_max_combo;
            }
            entry.updated_at = updated_at_map.get(&key).copied();
            entry.varchive_rating = varchive_rating_map.get(&key).copied();
        }
    }

    pub fn recommend(&self, ctx: &RecommendContext) -> RecommendBundle {
        <Self as RecommendationSource>::recommend(self, ctx)
    }
}

impl RecommendationSource for LocalFloorRecommender {
    fn source_id(&self) -> &str {
        "local_floor"
    }

    fn source_label(&self) -> &str {
        "유사 구간"
    }

    fn recommend(&self, ctx: &RecommendContext) -> RecommendBundle {
        let current_song = match self.vdb.search_by_id(ctx.song_id) {
            Some(s) => s,
            None => {
                return RecommendBundle {
                    source_id: self.source_id().to_string(),
                    source_label: self.source_label().to_string(),
                    entries: Vec::new(),
                    status: SourceStatus::Ok,
                }
            }
        };

        let current_pattern =
            current_song.patterns[ctx.button_mode as usize][ctx.difficulty as usize].as_ref();

        let p = match current_pattern {
            Some(p) => p,
            None => {
                return RecommendBundle {
                    source_id: self.source_id().to_string(),
                    source_label: self.source_label().to_string(),
                    entries: Vec::new(),
                    status: SourceStatus::Ok,
                }
            }
        };

        let ref_floor = Self::parse_floor_value(p.floor_name.as_ref());
        let use_official = ref_floor.is_none();

        let (final_ref_floor, ref_diff_grp) = if let Some(floor) = ref_floor {
            (floor, "")
        } else {
            (
                p.level.unwrap_or(0) as f64,
                Self::diff_group(ctx.difficulty),
            )
        };

        let mut candidates = self.get_candidates(CandidateSearchParams {
            target_mode: ctx.button_mode,
            ref_floor: final_ref_floor,
            use_official,
            ref_diff_grp,
            floor_range: ctx.floor_range,
            same_mode_only: ctx.same_mode_only,
        });

        self.merge_record_rates(&mut candidates);

        // 보유 DLC 팩이 아닌 미플레이 곡은 추천 풀에서 제외 (기록이 있는 곡은 100% 보존)
        let owned_dlcs = self.get_owned_dlc_set();
        candidates.retain(|c| {
            if (c.song_id, c.mode, c.diff) == (ctx.song_id, ctx.button_mode, ctx.difficulty) {
                return false;
            }
            if c.is_played() {
                return true;
            }
            let dlc_norm = c
                .song
                .dlc_code
                .to_lowercase()
                .replace(char::is_whitespace, "");
            owned_dlcs.contains(&dlc_norm)
        });

        let now_unix = Self::now_unix();
        ctx.strategy.sort_and_annotate(StrategySortParams {
            candidates: &mut candidates,
            rdb: &self.rdb,
            find_floor: |sid, m, d| self.find_pattern_floor(sid, m, d, false),
            button_mode: ctx.button_mode,
            ref_floor: final_ref_floor,
            max_results: ctx.max_results,
            target_rate: ctx.target_rate,
            now_unix,
        });

        let final_entries = candidates.into_iter().map(|c| c.into_entry()).collect();

        RecommendBundle {
            source_id: self.source_id().to_string(),
            source_label: self.source_label().to_string(),
            entries: final_entries,
            status: SourceStatus::Ok,
        }
    }
}
