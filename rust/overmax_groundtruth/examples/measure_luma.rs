//! 회색조 변환 방식별로 "글자가 제대로 분리되는가"를 정답 라벨에 대해 측정한다.
//!
//! 사용법: `cargo run -p overmax-groundtruth --example measure_luma -- [--csv] <labels.jsonl> [이미지 루트 (기본: scratch)]`
//!
//! Overmax 판독기(템플릿, 임계값 규칙)는 쓰지 않는다. 각 방식으로 회색조를 만든 뒤
//! 같은 전역 대비 이진화와 열 투영 분할을 거쳐, 분할된 글자 수가 라벨 글자 수와
//! 같은지만 본다. 글자 수가 맞는다고 판독이 맞는 것은 아니지만, 글자 수가 틀리면
//! 어떤 템플릿으로도 읽을 수 없으므로 "배경과 글자가 분리되었는가"의 하한 지표가 된다.
//!
//! `--csv`를 주면 요약 대신 샘플별 결과(파일, ROI, 기대 글자 수, 방식별 일치 여부)를
//! CSV로 출력한다. 다른 도구로 특징값과 맞대어 볼 때 쓴다.
//!
//! 마지막에 "크롭마다 회색조를 고르는 규칙"의 근거도 측정한다. 이진화 전에 값싸게
//! 계산할 수 있는 특징(채도 높은 픽셀 비율)이 "채도 방식이 필요한 크롭"과 "채도 방식이
//! 깨뜨리는 크롭"을 가르는지, 두 집단의 분포와 그 사이 간격을 보인다.
//!
//! 라벨이 `value`/`zero`인 ROI 라벨만 측정한다. `zero`는 rate ROI면 `0.00%`(5자),
//! score ROI면 `0`(1자)로 본다.

use overmax_groundtruth::{parse_jsonl, resolve, LabelKind, Reading};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// 비교할 회색조 변환. 결과는 픽셀당 0..=255.
#[derive(Clone, Copy)]
enum Luma {
    Average,
    MaxRgb,
    /// max - min: 채도 높은 글자만 남는다. 무채색 글자는 사라진다.
    Chroma,
    /// max - min/2: 밝지만 채도 낮은 배경(흰/분홍 일러스트)을 깎는다.
    MaxMinusHalfMin,
}

const METHODS: [(&str, Luma); 4] = [
    ("average", Luma::Average),
    ("max_rgb (current)", Luma::MaxRgb),
    ("chroma", Luma::Chroma),
    ("max_minus_half_min", Luma::MaxMinusHalfMin),
];

fn luma(method: Luma, b: u8, g: u8, r: u8) -> u8 {
    let max = b.max(g).max(r);
    let min = b.min(g).min(r);
    match method {
        Luma::Average => ((u16::from(b) + u16::from(g) + u16::from(r)) / 3) as u8,
        Luma::MaxRgb => max,
        Luma::Chroma => max - min,
        Luma::MaxMinusHalfMin => max - min / 2,
    }
}

fn expected_chars(roi: &str, reading: &Reading) -> Option<usize> {
    match reading {
        Reading::Value { text } => Some(text.chars().count()),
        Reading::Zero if roi.ends_with("_rate") => Some("0.00%".len()),
        Reading::Zero => Some(1),
        Reading::Absent | Reading::Illegible => None,
    }
}

/// 회색조를 R=G=B인 BGRA로 만들어 기존 전역 대비 이진화에 그대로 넣는다.
fn segment_count(bgra: &[u8], w: usize, h: usize, method: Luma) -> usize {
    let gray: Vec<u8> = bgra
        .chunks_exact(4)
        .flat_map(|p| {
            let v = luma(method, p[0], p[1], p[2]);
            [v, v, v, 255]
        })
        .collect();
    let Ok((binary, _, _)) =
        overmax_cv::binarize_by_global_contrast(&gray, w, h, overmax_cv::LumaMethod::Average, 255)
    else {
        return 0;
    };
    overmax_cv::segment_characters(&binary, w, h)
        .map(|s| s.len())
        .unwrap_or(0)
}

/// 채도(max - min)가 이 값 이상인 픽셀을 "채도 높은 픽셀"로 센다.
const SATURATED_CHROMA: u8 = 80;

/// 이진화 전에 계산하는 특징: 채도 높은 픽셀의 비율.
fn saturated_fraction(bgra: &[u8]) -> f32 {
    let px = bgra.len() / 4;
    if px == 0 {
        return 0.0;
    }
    let n = bgra
        .chunks_exact(4)
        .filter(|p| luma(Luma::Chroma, p[0], p[1], p[2]) >= SATURATED_CHROMA)
        .count();
    n as f32 / px as f32
}

struct SelectorSample {
    feature: f32,
    max_rgb_ok: bool,
    chroma_ok: bool,
}

fn range(values: impl Iterator<Item = f32>) -> String {
    let v: Vec<f32> = values.collect();
    match (
        v.iter().copied().reduce(f32::min),
        v.iter().copied().reduce(f32::max),
    ) {
        (Some(lo), Some(hi)) => format!("n={} [{lo:.3}, {hi:.3}]", v.len()),
        _ => "n=0".to_string(),
    }
}

fn report_selector(samples: &[SelectorSample]) {
    println!(
        "selector feature: fraction of pixels with chroma >= {SATURATED_CHROMA} (computed before binarization)"
    );
    let need = samples.iter().filter(|s| s.chroma_ok && !s.max_rgb_ok);
    let breaks = samples.iter().filter(|s| s.max_rgb_ok && !s.chroma_ok);
    let both = samples.iter().filter(|s| s.max_rgb_ok && s.chroma_ok);
    println!(
        "  needs chroma (chroma ok, max_rgb fails): {}",
        range(need.map(|s| s.feature))
    );
    println!(
        "  chroma breaks (max_rgb ok, chroma fails): {}",
        range(breaks.map(|s| s.feature))
    );
    println!(
        "  both ok:                                  {}",
        range(both.map(|s| s.feature))
    );

    let base = samples.iter().filter(|s| s.max_rgb_ok).count();
    let oracle = samples
        .iter()
        .filter(|s| s.max_rgb_ok || s.chroma_ok)
        .count();
    let mut thresholds: Vec<f32> = samples.iter().map(|s| s.feature).collect();
    thresholds.sort_by(f32::total_cmp);
    thresholds.dedup();
    let scored: Vec<(usize, f32)> = thresholds
        .iter()
        .map(|&t| {
            let ok = samples
                .iter()
                .filter(|s| {
                    if s.feature > t {
                        s.chroma_ok
                    } else {
                        s.max_rgb_ok
                    }
                })
                .count();
            (ok, t)
        })
        .collect();
    println!("  max_rgb only: {base}, best possible per-crop choice: {oracle}");
    if let Some(best) = scored.iter().map(|&(ok, _)| ok).max() {
        let ts: Vec<f32> = scored
            .iter()
            .filter(|&&(ok, _)| ok == best)
            .map(|&(_, t)| t)
            .collect();
        println!(
            "  best rule \"chroma if feature > T\": {best}, for T in [{:.3}, {:.3}]",
            ts[0],
            ts[ts.len() - 1]
        );
    }
}

fn decode_bgra(bytes: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    let mut img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    for px in img.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some((img.into_raw(), w as usize, h as usize))
}

fn main() {
    let all_args: Vec<String> = std::env::args().collect();
    let csv = all_args.iter().any(|a| a == "--csv");
    let args: Vec<&String> = all_args.iter().filter(|a| *a != "--csv").collect();
    let Some(labels_path) = args.get(1) else {
        eprintln!("usage: measure_luma [--csv] <labels.jsonl> [image_root]");
        std::process::exit(2);
    };
    let image_root = PathBuf::from(args.get(2).map(|s| s.as_str()).unwrap_or("scratch"));
    let text = std::fs::read_to_string(labels_path).unwrap_or_else(|e| {
        eprintln!("cannot read {labels_path}: {e}");
        std::process::exit(2);
    });
    let labels = parse_jsonl(&text).unwrap_or_else(|e| {
        eprintln!("{labels_path}: {e}");
        std::process::exit(2);
    });
    let resolution = resolve(labels, &image_root);

    // ROI → 방식별 맞은 수, 전체 수
    let mut per_roi: BTreeMap<String, ([usize; METHODS.len()], usize)> = BTreeMap::new();
    // 기준(현재 방식) 대비 바뀐 샘플
    let mut changes: Vec<String> = Vec::new();
    let baseline = 1;
    let mut csv_rows: Vec<String> = Vec::new();
    let mut selector: Vec<SelectorSample> = Vec::new();

    for sample in &resolution.found {
        let LabelKind::Roi(roi) = &sample.label.kind else {
            continue;
        };
        let Some(expected) = expected_chars(&roi.roi, &roi.reading) else {
            continue;
        };
        let Some((bgra, w, h)) = decode_bgra(&sample.bytes) else {
            continue;
        };
        let hits: Vec<bool> = METHODS
            .iter()
            .map(|&(_, m)| segment_count(&bgra, w, h, m) == expected)
            .collect();

        selector.push(SelectorSample {
            feature: saturated_fraction(&bgra),
            max_rgb_ok: hits[baseline],
            chroma_ok: hits[2],
        });
        let flags: Vec<&str> = hits.iter().map(|&h| if h { "1" } else { "0" }).collect();
        csv_rows.push(format!(
            "{},{},{},{}",
            sample.label.file,
            roi.roi,
            expected,
            flags.join(",")
        ));

        let entry = per_roi.entry(roi.roi.clone()).or_default();
        entry.1 += 1;
        for (i, hit) in hits.iter().enumerate() {
            entry.0[i] += usize::from(*hit);
        }
        for (i, &(name, _)) in METHODS.iter().enumerate() {
            if i != baseline && hits[i] != hits[baseline] {
                let verb = if hits[i] { "fixes" } else { "breaks" };
                changes.push(format!("{name} {verb} {}", sample.label.file));
            }
        }
    }

    let header: Vec<&str> = METHODS.iter().map(|(n, _)| *n).collect();
    if csv {
        println!("file,roi,expected_chars,{}", header.join(","));
        for row in &csv_rows {
            println!("{row}");
        }
        return;
    }
    println!("segment count matches label (per ROI):");
    println!("| ROI | total | {} |", header.join(" | "));
    println!("|---|---|{}", "---|".repeat(METHODS.len()));
    let mut totals = [0usize; METHODS.len()];
    let mut all = 0;
    for (roi, (hits, total)) in &per_roi {
        let cells: Vec<String> = hits.iter().map(usize::to_string).collect();
        println!("| {roi} | {total} | {} |", cells.join(" | "));
        for (t, h) in totals.iter_mut().zip(hits) {
            *t += h;
        }
        all += total;
    }
    let cells: Vec<String> = totals.iter().map(usize::to_string).collect();
    println!("| **all** | {all} | {} |", cells.join(" | "));

    println!();
    // 방식·방향별로 묶어, 많으면 개수만 보인다.
    const LIST_LIMIT: usize = 10;
    changes.sort();
    let mut groups: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for c in &changes {
        let (key, file) = c.trim().rsplit_once(' ').unwrap_or((c, ""));
        groups.entry(key.to_string()).or_default().push(file);
    }
    println!("differences from {}:", METHODS[baseline].0);
    for (key, files) in &groups {
        println!("  {key}: {}", files.len());
        if files.len() <= LIST_LIMIT {
            for f in files {
                println!("    {f}");
            }
        }
    }
    println!();
    report_selector(&selector);
    println!();
    println!(
        "missing image: {}, hash mismatch: {}",
        resolution.missing.len(),
        resolution.hash_mismatch.len()
    );
}
