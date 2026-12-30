use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::community::client::{Difficulty, Mode};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoldMeta {
    #[default]
    #[serde(rename = "")]
    None,
    #[serde(rename = "핲랜")]
    HalfRandom,
    #[serde(rename = "맥랜")]
    MaxRandom,
    #[serde(rename = "랜덤")]
    Random,
}

impl GoldMeta {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "",
            Self::HalfRandom => "핲랜",
            Self::MaxRandom => "맥랜",
            Self::Random => "랜덤",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssistMeta {
    #[default]
    #[serde(rename = "")]
    None,
    #[serde(rename = "사용")]
    Used,
    #[serde(rename = "주의")]
    Caution,
    #[serde(rename = "미사용")]
    NotUsed,
}

impl AssistMeta {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "",
            Self::Used => "사용",
            Self::Caution => "주의",
            Self::NotUsed => "미사용",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternSheetMetaItem {
    #[serde(default, skip_serializing_if = "GoldMeta::is_none")]
    pub gold: GoldMeta,
    /// 한국어 커뮤니티 서열표의 비고란 텍스트 (예: "무리배치 주의", "개인차").
    /// 다국어 번역이 제공되지 않는 비정형 한국어 원문이므로, UI 표출 시 `Locale::Ko`에서만 표시됩니다.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "AssistMeta::is_none")]
    pub assist_key: AssistMeta,
    #[serde(default, skip_serializing_if = "is_false")]
    pub keypart: bool,
}

fn is_false(val: &bool) -> bool {
    !*val
}

/// JSON Array의 개별 요소. 파일 저장/로드에 사용됩니다.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PatternMetaEntry {
    pub song_id: String,
    pub mode: Mode,
    pub diff: Difficulty,
    #[serde(flatten)]
    pub meta: PatternSheetMetaItem,
}

type LookupKey = (i32, Mode, Difficulty);

#[derive(Clone, Debug, Default)]
pub struct PatternSheetMeta {
    items: HashMap<LookupKey, PatternSheetMetaItem>,
}

impl PatternSheetMeta {
    pub fn load_cache(path: impl AsRef<Path>) -> Self {
        let entries: Vec<PatternMetaEntry> = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let items = entries
            .into_iter()
            .filter_map(|e| {
                let id = e.song_id.parse::<i32>().ok()?;
                Some(((id, e.mode, e.diff), e.meta))
            })
            .collect();
        Self { items }
    }
    pub fn get(&self, song_id: &str, mode: Mode, diff: Difficulty) -> PatternSheetMetaItem {
        let Ok(id) = song_id.parse::<i32>() else {
            return PatternSheetMetaItem::default();
        };
        self.get_by_id(id, mode, diff)
    }

    pub fn get_by_id(&self, song_id: i32, mode: Mode, diff: Difficulty) -> PatternSheetMetaItem {
        self.items
            .get(&(song_id, mode, diff))
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 읽기만 했는데 빈 파일로 덮으면 하루 동안 다시 받지 않는다.
    #[test]
    fn reading_a_broken_file_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pattern_meta.json");
        std::fs::write(&path, r#"[{"song_id":"1","#).unwrap();
        assert!(PatternSheetMeta::load_cache(&path).items.is_empty());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"[{"song_id":"1","#
        );
    }

    #[test]
    fn lookup_uses_tuple_key() {
        let mut items = HashMap::new();
        items.insert(
            (123, Mode::B5, Difficulty::SC),
            PatternSheetMetaItem {
                gold: GoldMeta::Random,
                note: "개인차".into(),
                assist_key: AssistMeta::Used,
                keypart: false,
            },
        );
        let meta = PatternSheetMeta { items };

        assert_eq!(
            meta.get("123", Mode::B5, Difficulty::SC),
            PatternSheetMetaItem {
                gold: GoldMeta::Random,
                note: "개인차".into(),
                assist_key: AssistMeta::Used,
                keypart: false,
            }
        );
    }
}
