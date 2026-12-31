use overmax_core::SceneType;
use overmax_data::{ImageIndexDb, Settings};
use overmax_detect::{build_virtual_atlas_for_side, STABLE_READS};
use overmax_engine::DetectionPipeline;
use overmax_frame::CapturedFrame;
use overmax_tools::{image_files, load_frame};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::fs::File;
use std::io::Write;
use std::path::Path;

/// 화면 확인과 rate 판독의 최소 간격보다 길다.
const READ_INTERVAL_SEC: f64 = 0.5;

#[derive(PartialEq)]
struct Verdict {
    scene: SceneType,
    song_id: String,
    title: String,
    mode: String,
    diff: String,
    info: String,
}

impl Verdict {
    fn describe(&self) -> String {
        format!(
            "Scene={:?}, SongID={:<5} ({}) | Mode={}, Diff={}, Info={}",
            self.scene, self.song_id, self.title, self.mode, self.diff, self.info
        )
    }
}

fn run_detection(
    pipeline: &mut DetectionPipeline,
    mut next_frame: impl FnMut(&DetectionPipeline) -> CapturedFrame,
    mut now: f64,
    song_titles: &HashMap<i32, String>,
) -> Verdict {
    pipeline.reset();
    let mut read = |pipeline: &mut DetectionPipeline| {
        now += READ_INTERVAL_SEC;
        let frame = next_frame(pipeline);
        pipeline.detect(&frame, now)
    };
    // 화면을 알아보는 첫 번에 더해, 앱이 확정하는 데 필요한 만큼 읽는다.
    for _ in 0..STABLE_READS {
        read(pipeline);
    }
    let out = read(pipeline);
    let song_id = match out.current_song_id {
        Some(id) => id.to_string(),
        None => "None".to_string(),
    };
    let title = out
        .current_song_id
        .and_then(|id| song_titles.get(&id))
        .cloned()
        .unwrap_or("None".to_string());

    let mut mode = "None".to_string();
    let mut diff = "None".to_string();
    let mut info = "None".to_string();
    if let Some(ref ctx) = out.state.context {
        mode = ctx.mode.to_string();
        diff = ctx.diff.to_string();
        let max_combo = if ctx.is_max_combo { " (MAX COMBO)" } else { "" };
        let unconfirmed = if out.state.is_stable {
            ""
        } else {
            " (not confirmed)"
        };
        info = format!("{:.2}%{max_combo}{unconfirmed}", ctx.rate);
    }

    Verdict {
        scene: out.state.scene,
        song_id,
        title,
        mode,
        diff,
        info,
    }
}

fn main() {
    println!("=== OVERMAX PIPELINE VERIFICATION SUITE ===");

    // 1. songs.json 로드하여 곡명 매핑 사전 생성
    let mut song_titles = HashMap::new();
    if let Ok(content) = fs::read_to_string("cache/songs.json") {
        if let Ok(Value::Array(songs)) = serde_json::from_str(&content) {
            for song in songs {
                if let (Some(id_val), Some(name_val)) = (song.get("title"), song.get("name")) {
                    let song_id = match id_val {
                        Value::Number(n) => n.as_i64().unwrap_or(0) as i32,
                        _ => 0,
                    };
                    let name = name_val.as_str().unwrap_or("UNKNOWN").to_string();
                    song_titles.insert(song_id, name);
                }
            }
        }
    }
    println!("Loaded {} song titles from songs.json", song_titles.len());

    // 2. 이미지 DB 로드
    let db_path = "cache/image_index.db";
    let threshold = Settings::default().jacket_matcher.similarity_threshold;
    let mut image_db = ImageIndexDb::new(db_path, threshold as f32);

    if image_db.load().is_err() {
        eprintln!("Error: Failed to load image index DB.");
        return;
    }
    println!("Image DB loaded successfully.");

    // 3. DetectionPipeline 초기화
    let mut pipeline = DetectionPipeline::new(image_db);

    // 4. 대상 폴더/파일 구성
    let args: Vec<String> = std::env::args().collect();
    let default_dirs = [
        ("freestyle_songselect", "scratch/freestyle_songselect"),
        ("openmatch_songselect", "scratch/openmatch_songselect"),
        ("freestyle_results", "scratch/freestyle_results"),
        ("openmatch_results", "scratch/openmatch3_results"),
        ("other_screenshots", "scratch/other_screenshots"),
    ];

    let scan_list: Vec<(String, String)> = if args.len() > 1 {
        args[1..]
            .iter()
            .enumerate()
            .map(|(i, arg)| (format!("custom_target_{}", i + 1), arg.clone()))
            .collect()
    } else {
        default_dirs
            .iter()
            .map(|(l, d)| (l.to_string(), d.to_string()))
            .collect()
    };

    let mut txt_log = String::new();
    let mut md_summary = String::new();

    txt_log.push_str("=== OVERMAX PIPELINE DETAILED VERIFICATION LOG ===\n\n");

    md_summary.push_str("# 📊 DJMAX RESPECT V Pipeline Verification Summary\n\n");
    md_summary.push_str(
        "이 정리본은 `verify_pipeline` 도구를 기동하여 스캔한 실시간 분석 요약 보고서입니다.\n\n",
    );

    let mut global_file_idx = 0;
    let mut atlas_mismatches: Vec<String> = Vec::new();

    for (label, dir_path) in &scan_list {
        let path = Path::new(dir_path);
        if !path.exists() {
            println!("\nPath {} does not exist. Skipping.", dir_path);
            txt_log.push_str(&format!("\nPath {} does not exist. Skipping.\n", dir_path));
            continue;
        }

        println!("\n==================================================");
        println!("Scanning Category: {} ({})", label, dir_path);
        println!("==================================================");

        txt_log.push_str("\n==================================================\n");
        txt_log.push_str(&format!("Category: {} ({})\n", label, dir_path));
        txt_log.push_str("==================================================\n");

        md_summary.push_str(&format!("## 📂 Category: {}\n\n", label));
        md_summary.push_str("| 파일명 | 판독 씬 (Scene) | 곡 ID | 대조 곡명 (`songs.json`) | 모드 | 난이도 | 판독 정확도 / 특이사항 | 아틀라스 모드 |\n");
        md_summary.push_str("| :--- | :---: | :---: | :--- | :---: | :---: | :--- | :---: |\n");

        for f in image_files(path) {
            let fname = f.file_name().unwrap().to_string_lossy().to_string();
            let Some(frame) = load_frame(&f) else {
                println!("  File: {:<35} -> Error: Failed to load image", fname);
                txt_log.push_str(&format!(
                    "  File: {:<35} -> Error: Failed to load image\n",
                    fname
                ));
                continue;
            };

            global_file_idx += 1;
            let now = global_file_idx as f64 * 10.0;

            // 실 캡처는 GPU 아틀라스(512x512) 경로를 타므로, 같은 프레임을 가상 아틀라스로도 판독해 비교한다.
            let full = run_detection(&mut pipeline, |_| frame.clone(), now, &song_titles);
            // 실 캡처처럼 매 프레임 직전에 파이프라인이 요청한 결과창 패널 쪽으로 만든다.
            let atlas = run_detection(
                &mut pipeline,
                |p| build_virtual_atlas_for_side(&frame, p.atlas_panel_side()),
                now + 5.0,
                &song_titles,
            );
            let atlas_str = if atlas == full {
                "OK".to_string()
            } else {
                atlas_mismatches.push(format!("{} / {}", label, fname));
                format!("MISMATCH {}", atlas.describe())
            };

            println!(
                "  File: {:<35} -> Scene={:?}, SongID={:<5} ({}) | Atlas={}",
                fname, full.scene, full.song_id, full.title, atlas_str
            );
            txt_log.push_str(&format!(
                "  File: {:<35} -> {} | Atlas={}\n",
                fname,
                full.describe(),
                atlas_str
            ));

            md_summary.push_str(&format!(
                "| {} | {:?} | {} | {} | {} | {} | {} | {} |\n",
                fname,
                full.scene,
                full.song_id,
                full.title,
                full.mode,
                full.diff,
                full.info,
                atlas_str
            ));
        }
        md_summary.push('\n');
    }

    let atlas_summary = if atlas_mismatches.is_empty() {
        "Atlas mode: all files match full-frame results".to_string()
    } else {
        format!(
            "Atlas mode: {} file(s) differ from full-frame results\n{}",
            atlas_mismatches.len(),
            atlas_mismatches
                .iter()
                .map(|m| format!("  - {}", m))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    println!("\n{}", atlas_summary);
    txt_log.push_str(&format!("\n{}\n", atlas_summary));
    md_summary.push_str(&format!(
        "## 🧩 Atlas Mode\n\n```\n{}\n```\n",
        atlas_summary
    ));

    // 결과 파일 저장
    fs::create_dir_all("scratch").ok();

    let mut txt_file =
        File::create("scratch/verify_result.txt").expect("Failed to create verify_result.txt");
    txt_file
        .write_all(txt_log.as_bytes())
        .expect("Failed to write to verify_result.txt");
    println!("\n[Success] Detailed log saved to scratch/verify_result.txt");

    let mut md_file =
        File::create("scratch/verify_summary.md").expect("Failed to create verify_summary.md");
    md_file
        .write_all(md_summary.as_bytes())
        .expect("Failed to write to verify_summary.md");
    println!("[Success] Summary Markdown saved to scratch/verify_summary.md");
}
