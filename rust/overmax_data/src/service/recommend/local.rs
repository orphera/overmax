use std::collections::HashSet;
use std::sync::Arc;

use overmax_core::{Difficulty, Mode};

use crate::community::client::{PatternInfo, VArchiveDB};
use crate::service::record_manager::RecordManager;

use super::scoring::pad_level_to_floor;
use super::types::{RawCandidate, RecommendContext};

/// 패턴의 난이도. 비공식 난이도(층)가 없으면 공식 레벨이다. 같은 것끼리만 추천한다.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Floor {
    Unofficial(f64),
    OfficialSc(u32),
    OfficialPad(u32),
}

impl Floor {
    fn value(self) -> f64 {
        match self {
            Self::Unofficial(floor) => floor,
            Self::OfficialSc(level) | Self::OfficialPad(level) => f64::from(level),
        }
    }

    fn on_skill_scale(self) -> f64 {
        match self {
            Self::OfficialPad(level) => pad_level_to_floor(level),
            _ => self.value(),
        }
    }
}

/// 같은 층의 패턴을 찾는다.
pub(crate) struct LocalFloorRecommender {
    pub(crate) vdb: Arc<VArchiveDB>,
    pub(crate) rdb: Arc<RecordManager>,
}

impl LocalFloorRecommender {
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

    fn floor(pattern: &PatternInfo, diff: Difficulty) -> Option<Floor> {
        if let Some(floor) = Self::parse_floor_value(pattern.floor_name.as_ref()) {
            return Some(Floor::Unofficial(floor));
        }
        Some(if diff.is_sc() {
            Floor::OfficialSc(pattern.level?)
        } else {
            Floor::OfficialPad(pattern.level?)
        })
    }
    /// 고른 패턴과 같은 모드, 같은 층의 패턴과 그 기록. 고른 패턴도 들어 있다.
    pub fn same_floor(&self, ctx: &RecommendContext) -> Vec<RawCandidate<'_>> {
        let mode = ctx.button_mode;
        let Some(floor) = self
            .vdb
            .search_by_id(ctx.song_id)
            .and_then(|song| Self::floor(song.get_pattern(mode, ctx.difficulty)?, ctx.difficulty))
        else {
            return Vec::new();
        };

        let mut candidates = Vec::new();
        for song in &self.vdb.songs {
            for diff in Difficulty::ALL {
                let Some(p) = song.get_pattern(mode, diff) else {
                    continue;
                };
                if Self::floor(p, diff) != Some(floor) {
                    continue;
                }
                candidates.push(RawCandidate {
                    song_id: song.song_id,
                    song,
                    mode,
                    diff,
                    level: p.level,
                    floor: floor.value(),
                    skill_floor: floor.on_skill_scale(),
                    floor_name: p.floor_name.clone(),
                    rate: None,
                    is_max_combo: false,
                    updated_at: None,
                    varchive_rating: None,
                    score: 0.0,
                    reason: None,
                });
            }
        }
        self.merge_record_rates(&mut candidates);
        candidates
    }

    /// 고른 패턴과, 가지고 있지 않은 DLC의 새 곡을 뺀다.
    pub fn retain_recommendable(
        &self,
        ctx: &RecommendContext,
        candidates: &mut Vec<RawCandidate<'_>>,
    ) {
        let owned_dlcs = self.get_owned_dlc_set();
        candidates.retain(|c| {
            (c.song_id, c.diff) != (ctx.song_id, ctx.difficulty)
                && (c.is_played() || owned_dlcs.contains(&dlc_key(&c.song.dlc_code)))
        });
    }

    /// 기본 5개 번들 팩 및 사용자의 플레이 이력에 존재하는 DLC 코드 집합을 추출한다.
    fn get_owned_dlc_set(&self) -> HashSet<String> {
        let mut owned: HashSet<String> = ["r", "rv", "p1", "p2", "gg"].map(String::from).into();
        let recorded_ids = self.rdb.get_all_recorded_song_ids();
        for song in &self.vdb.songs {
            if recorded_ids.contains(&song.song_id) && !song.dlc_code.is_empty() {
                owned.insert(dlc_key(&song.dlc_code));
            }
        }
        owned
    }

    /// 실력을 잴 때 쓰는 층. 비공식 난이도가 없으면 공식 레벨에서 짐작한다. 모르면 0이다.
    pub fn skill_floor(&self, song_id: i32, mode: Mode, diff: Difficulty) -> f64 {
        self.vdb
            .search_by_id(song_id)
            .and_then(|song| Self::floor(song.get_pattern(mode, diff)?, diff))
            .map_or(0.0, |floor| floor.on_skill_scale())
    }
    fn merge_record_rates(&self, candidates: &mut [RawCandidate<'_>]) {
        let song_ids: Vec<i32> = candidates.iter().map(|c| c.song_id).collect();
        let rate_map = self.rdb.get_rate_map(&song_ids);
        let updated_at_map = self.rdb.get_local_updated_at_map(&song_ids);
        let varchive_rating_map = self.rdb.get_varchive_rating_map(&song_ids);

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
}

fn dlc_key(dlc_code: &str) -> String {
    dlc_code.to_lowercase().replace(char::is_whitespace, "")
}
