//! 파생 상태: 감지 상태와 기록에서 다시 계산되는 값 (추천 목록).
//!
//! 감지 결과뿐 아니라 업로드·V-Archive 조회·Steam 세션 전환 등 여러 경로에서
//! 다시 계산되므로 허브 관찰자가 아닌 호출자가 필요할 때 부른다.

use overmax_core::GameSessionState;
use overmax_data::gateway::recommend_provider;
use overmax_data::gateway::recommend_provider::ProviderManifest;
use overmax_data::{
    ProviderCacheReader, RecommendContext, RecommendProviderSettings, RecommendResult,
    RecommendStrategy, Recommender, Settings,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::varchive_jobs::Notify;

/// 외부 추천을 새로 받으면 `notify`를 부른다. 그때 다시 부르면 받은 것이 나온다.
pub fn recommend_for_state(
    recommender: &Recommender,
    settings: &Settings,
    root: &Path,
    v_id: Option<String>,
    state: &GameSessionState,
    notify: Notify,
) -> RecommendResult {
    let Some(ctx) = &state.context else {
        return RecommendResult::empty();
    };
    let rec_settings = &settings.recommend;
    let smart_recommend = rec_settings.smart_recommend;
    let target_rate = rec_settings.target_rate;
    let strategy = RecommendStrategy::from_smart_flag(smart_recommend);
    let rec_ctx = RecommendContext {
        song_id: ctx.song_id,
        button_mode: ctx.mode,
        difficulty: ctx.diff,
        floor_range: 0.0,
        max_results: 6,
        same_mode_only: true,
        v_id,
        strategy,
        target_rate,
    };

    if let Some(provider) = Provider::from_settings(&settings.recommend_provider, root) {
        let reader = provider.reader(&recommend_provider::cached_manifest(&provider.url));
        if !reader.is_fresh(&rec_ctx) {
            let ctx = rec_ctx.clone();
            std::thread::spawn(move || {
                if provider.refresh(&ctx) {
                    notify();
                }
            });
        }
        let composite = recommender.clone().with_provider(reader);
        return composite.recommend_panel(&rec_ctx).as_legacy_result();
    }
    recommender.recommend_panel(&rec_ctx).as_legacy_result()
}

/// 이보다 짧은 `ttl_sec`은 이 값으로 친다. 0이면 받자마자 낡은 것이 되어 보여 줄 수 없다.
const MIN_TTL_SEC: u64 = 10;

struct Provider {
    url: String,
    name: String,
    cache_dir: PathBuf,
}

impl Provider {
    fn from_settings(settings: &RecommendProviderSettings, root: &Path) -> Option<Self> {
        let url = settings.url.as_deref().unwrap_or_default().trim();
        if !settings.enabled || url.is_empty() {
            return None;
        }
        let name = settings.name.as_deref().filter(|name| !name.is_empty());
        // 주소마다 폴더를 나눈다. 서버를 바꿨을 때 앞 서버의 추천이 나오면 안 된다.
        let folder = url.replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        Some(Self {
            url: url.to_string(),
            name: name.unwrap_or("external_provider").to_string(),
            cache_dir: root.join("cache").join("recommend_provider").join(folder),
        })
    }

    fn reader(&self, manifest: &ProviderManifest) -> ProviderCacheReader {
        ProviderCacheReader::new(
            &self.name,
            &self.name,
            &self.cache_dir,
            manifest.vary.clone(),
            Duration::from_secs(manifest.ttl_sec.max(MIN_TTL_SEC)),
        )
    }

    /// 보여 줄 새 결과가 생겼으면 `true`.
    fn refresh(&self, ctx: &RecommendContext) -> bool {
        // 서버 정보를 받고 나면 어느 파일을 볼지가 달라질 수 있어 다시 정한다.
        let manifest = recommend_provider::fetch_manifest_blocking(&self.url);
        let reader = self.reader(&manifest);
        reader.is_fresh(ctx)
            || recommend_provider::fetch_recommend_blocking(
                &self.url,
                &manifest,
                ctx,
                &reader.cache_path(ctx),
            )
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use overmax_core::{Difficulty, Mode, PlayContext};
    use overmax_data::{RecordDB, RecordManager, VArchiveDB};
    use std::io::{Read, Write};
    use std::sync::{mpsc, Arc, Mutex};

    /// `vary`가 모드뿐이면 곡이 바뀌어도 다시 묻지 않고, 결과가 오면 알린다.
    #[test]
    fn provider_is_asked_again_only_when_its_manifest_says_so() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = if line.contains("/manifest") {
                    r#"{"protocol":"overmax-recommend/1","vary":["mode"],"ttl_sec":0}"#
                } else {
                    r#"{"protocol":"overmax-recommend/1","entries":[{"song_id":7,"mode":"4B","diff":"SC"}]}"#
                };
                log.lock()
                    .unwrap()
                    .push(line.split(' ').nth(1).unwrap_or("").to_string());
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let songs = dir.path().join("songs.json");
        std::fs::write(&songs, r#"[{"title":7,"name":"Seven","composer":"A"}]"#).unwrap();
        let mut db = VArchiveDB::new();
        db.load_from_file(&songs).unwrap();
        let records = RecordDB::new(dir.path().join("record.db"), None);
        let recommender = Recommender::new(
            Arc::new(db),
            Arc::new(RecordManager::new(Arc::new(records))),
        );
        let mut settings = Settings::default();
        settings.recommend_provider.enabled = true;
        settings.recommend_provider.url = Some(url);

        let (tx, rx) = mpsc::channel();
        let ask = |song_id| {
            let mut state = GameSessionState::detecting();
            state.context = Some(PlayContext {
                song_id,
                mode: Mode::B4,
                diff: Difficulty::SC,
                rate: 0.0,
                is_max_combo: false,
            });
            let tx = tx.clone();
            let notify: Notify = Arc::new(move || tx.send(()).unwrap());
            let result =
                recommend_for_state(&recommender, &settings, dir.path(), None, &state, notify);
            result.entries.iter().any(|e| e.song_id == 7)
        };

        assert!(!ask(1), "아직 받기 전");
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(ask(1), "알림 뒤에는 받은 추천이 나온다");
        assert!(ask(2), "모드가 같으면 같은 추천이다");
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert_eq!(asked.lock().unwrap().len(), 2, "{asked:?}");
    }
}
