//! 화면 판독 도구를 검증하기 위한 정답 라벨.
//!
//! 라벨은 JSONL 한 줄에 샘플 하나이며, 이미지는 저장소에 두지 않고 SHA-256으로 연결한다.
//! 형식 명세는 Overmax 저장소의 `test/groundtruth/README.md`에 있다.
//!
//! # 핵심 규칙
//! - 판독값([`Reading`])은 `value`/`zero`/`absent`/`illegible` 상태를 명시한다.
//!   필드를 생략하면 "라벨 안 함"이다. "못 읽음"과 "0"을 섞지 않기 위한 형식이다.
//! - `value`의 글자는 해석한 숫자가 아니라 화면에 보이는 그대로 적는다.
//! - [`resolve`]는 라벨을 이미지 루트의 파일과 연결하고, 없거나 해시가 다른 샘플을 따로 센다.
//! - [`expected_observation`] / [`is_correct`]: 판독기 출력([`Observed`])과 라벨을 비교한다.
//!
//! 프레임 라벨의 `scene`/`mode`/`diff`는 게임마다 다르므로 문자열 그대로 둔다.
//! 게임별 enum으로의 변환은 호출하는 쪽에서 한다.
//!
//! ```
//! use overmax_groundtruth::{parse_line, LabelKind, Reading};
//!
//! let label = parse_line(
//!     r#"{"schema":1,"sha256":"ab","file":"a.png","roi":"rate","reading":{"state":"zero"}}"#,
//! )
//! .unwrap();
//! let LabelKind::Roi(roi) = label.kind else { unreachable!() };
//! assert_eq!(roi.reading, Reading::Zero);
//! ```

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;

/// 판독값. 필드 자체를 생략하면 "라벨 안 함"이고, 이 값이 있으면 상태가 명시된 것이다.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Reading {
    /// 화면에 보이는 글자 그대로.
    Value {
        text: String,
    },
    Zero,
    Absent,
    Illegible,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Own,
    Contributed,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Source {
    pub origin: Origin,
    pub capture: Option<String>,
    pub hdr: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FrameLabel {
    pub source: Option<Source>,
    pub scene: String,
    pub song_id: Option<i32>,
    pub mode: Option<String>,
    pub diff: Option<String>,
    pub rate: Option<Reading>,
    pub score: Option<Reading>,
    pub max_combo: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RoiLabel {
    pub roi: String,
    pub reading: Reading,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LabelKind {
    Roi(RoiLabel),
    Frame(Box<FrameLabel>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub sha256: String,
    pub file: String,
    pub traps: Vec<String>,
    pub note: Option<String>,
    pub kind: LabelKind,
}

#[derive(Deserialize)]
struct Common {
    schema: u32,
    sha256: String,
    file: String,
    #[serde(default)]
    traps: Vec<String>,
    note: Option<String>,
}

/// JSONL 한 줄을 파싱한다. `roi` 필드가 있으면 ROI 라벨, 없으면 프레임 라벨이다.
pub fn parse_line(line: &str) -> Result<Label, String> {
    let value: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let common = Common::deserialize(&value).map_err(|e| e.to_string())?;
    if common.schema != SCHEMA_VERSION {
        return Err(format!("unsupported schema {}", common.schema));
    }
    let kind = if value.get("roi").is_some() {
        LabelKind::Roi(RoiLabel::deserialize(&value).map_err(|e| e.to_string())?)
    } else {
        LabelKind::Frame(Box::new(
            FrameLabel::deserialize(&value).map_err(|e| e.to_string())?,
        ))
    };
    Ok(Label {
        sha256: common.sha256.to_ascii_lowercase(),
        file: common.file,
        traps: common.traps,
        note: common.note,
        kind,
    })
}

/// JSONL 전체를 파싱한다. 빈 줄은 무시하고, 오류는 줄 번호(1부터)와 함께 반환한다.
pub fn parse_jsonl(text: &str) -> Result<Vec<Label>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| parse_line(line).map_err(|e| format!("line {}: {}", i + 1, e)))
        .collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub struct Resolved {
    pub label: Label,
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Resolution {
    pub found: Vec<Resolved>,
    pub missing: Vec<Label>,
    pub hash_mismatch: Vec<Label>,
}

/// 라벨을 이미지 루트의 파일과 연결한다. 해시가 맞는 파일만 `found`에 들어간다.
pub fn resolve(labels: Vec<Label>, image_root: &Path) -> Resolution {
    let mut out = Resolution::default();
    for label in labels {
        let path = image_root.join(&label.file);
        match std::fs::read(&path) {
            Err(_) => out.missing.push(label),
            Ok(bytes) if sha256_hex(&bytes) != label.sha256 => out.hash_mismatch.push(label),
            Ok(bytes) => out.found.push(Resolved { label, path, bytes }),
        }
    }
    out
}

/// 판독기 출력을 라벨과 비교하기 위한 공통 형태.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Observed {
    Number(f64),
    Zero,
    /// 판독기가 값을 내지 않음. 라벨이 `absent`/`illegible`이면 이것이 정답이다.
    Unreadable,
}

impl Observed {
    pub fn state_name(&self) -> &'static str {
        match self {
            Self::Number(_) => "value",
            Self::Zero => "zero",
            Self::Unreadable => "unreadable",
        }
    }
}

/// 라벨이 기대하는 판독기 출력. `value`의 글자는 `%`를 떼고 숫자로 해석한다.
pub fn expected_observation(reading: &Reading) -> Result<Observed, String> {
    match reading {
        Reading::Value { text } => text
            .trim()
            .trim_end_matches('%')
            .parse::<f64>()
            .map(Observed::Number)
            .map_err(|_| format!("label text {text:?} is not a number")),
        Reading::Zero => Ok(Observed::Zero),
        Reading::Absent | Reading::Illegible => Ok(Observed::Unreadable),
    }
}

/// 상태가 같고, 값이면 `tolerance` 안에서 같을 때 정답이다.
pub fn is_correct(expected: Observed, got: Observed, tolerance: f64) -> bool {
    match (expected, got) {
        (Observed::Number(e), Observed::Number(g)) => (e - g).abs() <= tolerance,
        (e, g) => e == g,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_observation_maps_states() {
        let value = Reading::Value {
            text: "99.95%".into(),
        };
        assert_eq!(expected_observation(&value), Ok(Observed::Number(99.95)));
        assert_eq!(expected_observation(&Reading::Zero), Ok(Observed::Zero));
        assert_eq!(
            expected_observation(&Reading::Absent),
            Ok(Observed::Unreadable)
        );
        assert_eq!(
            expected_observation(&Reading::Illegible),
            Ok(Observed::Unreadable)
        );
        let bad = Reading::Value {
            text: "9?.95".into(),
        };
        assert!(expected_observation(&bad).is_err());
    }

    #[test]
    fn is_correct_requires_same_state_and_close_value() {
        assert!(is_correct(
            Observed::Number(99.95),
            Observed::Number(99.951),
            0.005
        ));
        assert!(!is_correct(
            Observed::Number(99.95),
            Observed::Number(99.96),
            0.005
        ));
        assert!(is_correct(Observed::Zero, Observed::Zero, 0.0));
        assert!(!is_correct(Observed::Zero, Observed::Unreadable, 0.0));
        assert!(!is_correct(
            Observed::Unreadable,
            Observed::Number(0.0),
            1.0
        ));
    }

    #[test]
    fn parses_roi_label_with_reading_states() {
        let label = parse_line(
            r#"{"schema":1,"sha256":"AB","file":"a.png","roi":"freestyle_rate","reading":{"state":"value","text":"99.95%"},"traps":["A4"]}"#,
        )
        .unwrap();
        assert_eq!(label.sha256, "ab");
        assert_eq!(label.traps, vec!["A4"]);
        assert_eq!(
            label.kind,
            LabelKind::Roi(RoiLabel {
                roi: "freestyle_rate".into(),
                reading: Reading::Value {
                    text: "99.95%".into()
                },
            })
        );
        for (state, expected) in [
            ("zero", Reading::Zero),
            ("absent", Reading::Absent),
            ("illegible", Reading::Illegible),
        ] {
            let line = format!(
                r#"{{"schema":1,"sha256":"x","file":"a.png","roi":"r","reading":{{"state":"{state}"}}}}"#
            );
            match parse_line(&line).unwrap().kind {
                LabelKind::Roi(roi) => assert_eq!(roi.reading, expected),
                other => panic!("expected roi label, got {other:?}"),
            }
        }
    }

    #[test]
    fn parses_frame_label_and_keeps_omitted_fields_unlabeled() {
        let label = parse_line(
            r#"{"schema":1,"sha256":"x","file":"f.jpg","source":{"origin":"own","capture":"gdi","hdr":false},"scene":"ResultFreestyle","mode":"6B","diff":"SC","rate":{"state":"zero"}}"#,
        )
        .unwrap();
        let LabelKind::Frame(frame) = label.kind else {
            panic!("expected frame label");
        };
        assert_eq!(frame.scene, "ResultFreestyle");
        assert_eq!(frame.mode.as_deref(), Some("6B"));
        assert_eq!(frame.diff.as_deref(), Some("SC"));
        assert_eq!(frame.rate, Some(Reading::Zero));
        assert_eq!(frame.song_id, None);
        assert_eq!(frame.score, None);
        assert_eq!(frame.max_combo, None);
        assert_eq!(frame.source.unwrap().origin, Origin::Own);
    }

    #[test]
    fn rejects_unknown_schema_and_reports_line_number() {
        let text = "\n{\"schema\":1,\"sha256\":\"x\",\"file\":\"a\",\"roi\":\"r\",\"reading\":{\"state\":\"absent\"}}\n{\"schema\":2,\"sha256\":\"x\",\"file\":\"a\",\"roi\":\"r\",\"reading\":{\"state\":\"absent\"}}\n";
        let err = parse_jsonl(text).unwrap_err();
        assert!(err.starts_with("line 3:"), "{err}");
        assert!(err.contains("schema 2"), "{err}");
    }

    #[test]
    fn committed_label_sets_parse() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/groundtruth");
        let mut sets = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                let text = std::fs::read_to_string(&path).unwrap();
                parse_jsonl(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                sets += 1;
            }
        }
        assert!(sets > 0, "no label sets found in {}", dir.display());
    }

    #[test]
    fn resolve_separates_found_missing_and_mismatched() {
        let dir = std::env::temp_dir().join(format!("overmax_gt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok.png"), b"ok").unwrap();
        std::fs::write(dir.join("bad.png"), b"changed").unwrap();
        let line = |file: &str, sha: &str| {
            format!(
                r#"{{"schema":1,"sha256":"{sha}","file":"{file}","roi":"r","reading":{{"state":"absent"}}}}"#
            )
        };
        let ok_hash = sha256_hex(b"ok");
        let labels = parse_jsonl(
            &[
                line("ok.png", &ok_hash),
                line("bad.png", &ok_hash),
                line("gone.png", &ok_hash),
            ]
            .join("\n"),
        )
        .unwrap();

        let r = resolve(labels, &dir);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(r.found.len(), 1);
        assert_eq!(r.found[0].bytes, b"ok");
        assert_eq!(r.hash_mismatch[0].file, "bad.png");
        assert_eq!(r.missing[0].file, "gone.png");
    }
}
