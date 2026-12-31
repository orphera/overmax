//! 정답 라벨(`test/groundtruth/*.jsonl`)과 실제 판독기 출력을 비교한다.
//!
//! 사용법: `verify_groundtruth <labels.jsonl> [이미지 루트 (기본: scratch)]`
//!
//! 초안 생성: `verify_groundtruth --draft <이미지 폴더> [이미지 루트]`
//! 폴더의 `<숫자>_<roi>.png` 크롭에 판독기를 돌려, 그 출력을 라벨 초안(JSONL)으로
//! 표준 출력에 쓴다. 초안은 판독기 출력이므로 **사람이 검토하기 전에는 정답이 아니다.**
//!
//! 현재는 ROI 라벨 중 rate/score 영역만 검사한다. 프레임 라벨과 그 밖의 ROI는
//! 건너뛴 수로 보고한다. 이미지가 없거나 해시가 다른 샘플도 따로 센다.
//!
//! 검사하지 못한 샘플이 있거나 검사한 것이 하나도 없으면 1로 끝난다. 틀린 판독은 아직 고치지
//! 못한 것이 있어 종료 코드에 넣지 않는다.

use overmax_detect::templates::{detect_score, read_rate, RateReading};
use overmax_frame::ImageView;
use overmax_groundtruth::{
    expected_observation, is_correct, parse_jsonl, resolve, sha256_hex, LabelKind, Observed,
};
use overmax_tools::decode_frame;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// rate는 소수 둘째 자리까지 표시되므로 반올림 오차만 허용한다.
const RATE_TOLERANCE: f64 = 0.005;

enum Reader {
    Rate,
    Score,
}

fn reader_for(roi: &str) -> Option<Reader> {
    if roi.ends_with("_rate") {
        Some(Reader::Rate)
    } else if roi.ends_with("_score") {
        Some(Reader::Score)
    } else {
        None
    }
}

fn observe(reader: &Reader, view: &ImageView) -> Observed {
    match reader {
        Reader::Rate => match read_rate(view) {
            RateReading::Valid(v) => Observed::Number(f64::from(v)),
            RateReading::Zero => Observed::Zero,
            RateReading::Unreadable => Observed::Unreadable,
        },
        Reader::Score => match detect_score(view) {
            Some(v) => Observed::Number(f64::from(v)),
            None => Observed::Unreadable,
        },
    }
}

fn fmt_observed(o: Observed) -> String {
    match o {
        Observed::Number(v) => format!("{v}"),
        other => other.state_name().to_string(),
    }
}

#[derive(Default)]
struct Tally {
    total: usize,
    correct: usize,
    /// (기대 상태, 판독 상태) → 개수
    confusion: BTreeMap<(&'static str, &'static str), usize>,
}

/// `1783412848282_freestyle_rate.png` → `freestyle_rate`
fn roi_from_file_name(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".png")?;
    let (prefix, roi) = stem.split_once('_')?;
    prefix.chars().all(|c| c.is_ascii_digit()).then_some(roi)
}

fn draft(dir: &Path, image_root: &Path) {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| {
            eprintln!("cannot read {}: {e}", dir.display());
            std::process::exit(2);
        })
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        let Some(roi) = roi_from_file_name(&name) else {
            continue;
        };
        let Some(reader) = reader_for(roi) else {
            continue;
        };
        let path = dir.join(&name);
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(frame) = decode_frame(&bytes) else {
            eprintln!("{}: decode failed", path.display());
            continue;
        };
        let view = ImageView::from_frame(&frame);
        let (reading, note) = match (observe(&reader, &view), reader) {
            (Observed::Number(v), Reader::Rate) => (
                serde_json::json!({"state": "value", "text": format!("{v:.2}")}),
                "draft: reader output, unreviewed",
            ),
            (Observed::Number(v), Reader::Score) => (
                serde_json::json!({"state": "value", "text": format!("{v}")}),
                "draft: reader output, unreviewed",
            ),
            (Observed::Zero, _) => (
                serde_json::json!({"state": "zero"}),
                "draft: reader output, unreviewed",
            ),
            (Observed::Unreadable, _) => (
                serde_json::json!({"state": "illegible"}),
                "draft: reader unreadable; decide absent/illegible/value",
            ),
        };
        let file = path
            .strip_prefix(image_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let line = serde_json::json!({
            "schema": 1,
            "sha256": sha256_hex(&bytes),
            "file": file,
            "roi": roi,
            "reading": reading,
            "note": note,
        });
        println!("{line}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--draft") {
        let Some(dir) = args.get(2) else {
            eprintln!("usage: verify_groundtruth --draft <image_dir> [image_root]");
            std::process::exit(2);
        };
        let root = PathBuf::from(args.get(3).map(String::as_str).unwrap_or("scratch"));
        draft(Path::new(dir), &root);
        return ExitCode::SUCCESS;
    }
    let Some(labels_path) = args.get(1) else {
        eprintln!("usage: verify_groundtruth <labels.jsonl> [image_root]");
        std::process::exit(2);
    };
    let image_root = PathBuf::from(args.get(2).map(String::as_str).unwrap_or("scratch"));

    let text = std::fs::read_to_string(labels_path).unwrap_or_else(|e| {
        eprintln!("cannot read {labels_path}: {e}");
        std::process::exit(2);
    });
    let labels = parse_jsonl(&text).unwrap_or_else(|e| {
        eprintln!("{labels_path}: {e}");
        std::process::exit(2);
    });
    let resolution = resolve(labels, &image_root);

    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut skipped = 0usize;
    let mut failures = Vec::new();

    for sample in &resolution.found {
        let LabelKind::Roi(roi) = &sample.label.kind else {
            skipped += 1;
            continue;
        };
        let Some(reader) = reader_for(&roi.roi) else {
            skipped += 1;
            continue;
        };
        let expected = match expected_observation(&roi.reading) {
            // 점수 판독기는 0을 읽지 않는다. 기록이 없는 것은 rate의 0.00%로 정한다.
            Ok(Observed::Zero) if matches!(reader, Reader::Score) => Observed::Unreadable,
            Ok(e) => e,
            Err(e) => {
                eprintln!("{}: {e}", sample.label.file);
                skipped += 1;
                continue;
            }
        };
        let frame = match decode_frame(&sample.bytes) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: decode failed: {e}", sample.label.file);
                skipped += 1;
                continue;
            }
        };
        let view = ImageView::from_frame(&frame);
        let got = observe(&reader, &view);
        let ok = is_correct(expected, got, RATE_TOLERANCE);

        let tally = tallies.entry(roi.roi.clone()).or_default();
        tally.total += 1;
        tally.correct += usize::from(ok);
        *tally
            .confusion
            .entry((expected.state_name(), got.state_name()))
            .or_default() += 1;
        if !ok {
            failures.push(format!(
                "  {}  expected {}  got {}",
                sample.label.file,
                fmt_observed(expected),
                fmt_observed(got)
            ));
        }
    }

    println!("| ROI | correct | total |");
    println!("|---|---|---|");
    for (roi, t) in &tallies {
        println!("| {roi} | {} | {} |", t.correct, t.total);
    }
    println!();
    println!("confusion (expected -> got):");
    for (roi, t) in &tallies {
        for ((e, g), n) in &t.confusion {
            println!("  {roi}: {e} -> {g}: {n}");
        }
    }
    if !failures.is_empty() {
        println!();
        println!("wrong:");
        for f in &failures {
            println!("{f}");
        }
    }
    println!();
    println!(
        "missing image: {}, hash mismatch: {}, skipped (unsupported label): {}",
        resolution.missing.len(),
        resolution.hash_mismatch.len(),
        skipped
    );

    let all_checked = resolution.missing.is_empty() && resolution.hash_mismatch.is_empty();
    if all_checked && !tallies.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
