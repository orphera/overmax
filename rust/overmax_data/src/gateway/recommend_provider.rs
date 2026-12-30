//! 외부 추천 서버(`overmax-recommend/1`). 규격은 `docs/guides/recommend-provider-protocol.md`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::gateway::error::{GatewayError, GatewayResult};
use crate::gateway::http_client::{get, FAST_TIMEOUT};
use crate::replace_file::replace_file;
use crate::service::recommend::{RecommendContext, VaryDim};
use overmax_core::lock_or_recover;
use serde::Deserialize;

pub const RECOMMEND_PROTOCOL_ID: &str = "overmax-recommend/1";
/// 서버 정보를 다시 묻는 간격.
const MANIFEST_AGE: Duration = Duration::from_secs(3600);
#[derive(Clone, Debug, Deserialize)]
pub struct ProviderManifest {
    pub protocol: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub vary: Vec<VaryDim>,
    #[serde(default = "default_ttl")]
    pub ttl_sec: u64,
    #[serde(default = "default_endpoint")]
    pub endpoint: String,
}

fn default_ttl() -> u64 {
    3600
}

fn default_endpoint() -> String {
    "/recommend".to_string()
}

impl Default for ProviderManifest {
    fn default() -> Self {
        Self {
            protocol: RECOMMEND_PROTOCOL_ID.to_string(),
            name: None,
            vary: vec![VaryDim::SongId, VaryDim::Mode, VaryDim::Diff],
            ttl_sec: default_ttl(),
            endpoint: default_endpoint(),
        }
    }
}

/// 주소별로 마지막에 받은 서버 정보.
static MANIFESTS: LazyLock<Mutex<HashMap<String, (ProviderManifest, Instant)>>> =
    LazyLock::new(Default::default);

fn clean_url(provider_url: &str) -> &str {
    provider_url.trim_end_matches('/')
}

/// 이미 받은 서버 정보. 없으면 규격의 기본값.
pub fn cached_manifest(provider_url: &str) -> ProviderManifest {
    lock_or_recover(&MANIFESTS)
        .get(clean_url(provider_url))
        .map(|(manifest, _)| manifest.clone())
        .unwrap_or_default()
}

/// 서버 정보를 필요하면 새로 받는다. 못 받으면 전에 받은 것을 그대로 쓴다.
pub fn fetch_manifest_blocking(provider_url: &str) -> ProviderManifest {
    let url = clean_url(provider_url);
    let fresh = lock_or_recover(&MANIFESTS)
        .get(url)
        .is_some_and(|(_, at)| at.elapsed() < MANIFEST_AGE);
    if !fresh {
        if let Ok(manifest) = request_manifest(url) {
            lock_or_recover(&MANIFESTS).insert(url.to_string(), (manifest, Instant::now()));
        }
    }
    cached_manifest(url)
}

fn request_manifest(url: &str) -> GatewayResult<ProviderManifest> {
    let manifest: ProviderManifest = get(format!("{url}/manifest"), FAST_TIMEOUT)?.json()?;
    check_protocol(&manifest.protocol)?;
    Ok(manifest)
}

/// 추천을 받아 `save_path`에 둔다. 규격에 맞는 응답일 때만 파일을 바꾼다.
pub fn fetch_recommend_blocking(
    provider_url: &str,
    manifest: &ProviderManifest,
    ctx: &RecommendContext,
    save_path: &Path,
) -> GatewayResult<()> {
    let url = recommend_url(clean_url(provider_url), &manifest.endpoint, ctx)?;
    let body = get(url, FAST_TIMEOUT)?.text()?;
    parse_recommendations(&body)?;
    Ok(replace_file(save_path, body.as_bytes())?)
}

#[derive(Deserialize)]
struct ProviderPayload {
    protocol: String,
    #[serde(default)]
    entries: Vec<ProviderEntry>,
}

#[derive(Deserialize)]
pub(crate) struct ProviderEntry {
    pub song_id: i32,
    pub mode: String,
    pub diff: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub score: Option<f64>,
}

/// 추천 응답을 읽는다. 받을 때와 캐시에서 읽을 때 같은 기준을 쓴다.
pub(crate) fn parse_recommendations(body: &str) -> GatewayResult<Vec<ProviderEntry>> {
    let payload: ProviderPayload =
        serde_json::from_str(body).map_err(|e| unsupported(e.to_string()))?;
    check_protocol(&payload.protocol)?;
    Ok(payload.entries)
}

fn check_protocol(protocol: &str) -> GatewayResult<()> {
    if protocol != RECOMMEND_PROTOCOL_ID {
        return Err(unsupported(protocol.to_string()));
    }
    Ok(())
}

fn unsupported(actual: String) -> GatewayError {
    GatewayError::InvalidProtocol {
        expected: RECOMMEND_PROTOCOL_ID,
        actual,
    }
}

fn recommend_url(
    clean_url: &str,
    endpoint: &str,
    ctx: &RecommendContext,
) -> GatewayResult<reqwest::Url> {
    let endpoint = resolve_endpoint(clean_url, endpoint)?;
    let mut url = reqwest::Url::parse(&endpoint).map_err(|e| unsupported(e.to_string()))?;
    url.query_pairs_mut()
        .append_pair("song_id", &ctx.song_id.to_string())
        .append_pair("mode", ctx.button_mode.as_str())
        .append_pair("diff", ctx.difficulty.as_str())
        .append_pair("v_id", ctx.v_id.as_deref().unwrap_or(""));
    Ok(url)
}
/// manifest 의 `endpoint` 를 실제 요청 URL 로 해석한다.
///
/// 절대 URL 이면 provider URL 과 origin(scheme, host, port)이 같아야 한다.
/// host 만 비교하면 `https` provider 가 `http://같은호스트` 를 지정해 `v_id` 를
/// 평문으로 보내게 하거나, 같은 host 의 다른 포트로 요청을 돌릴 수 있다.
/// 어느 한쪽이라도 파싱되지 않으면 opaque origin 이 되어 거부된다.
fn resolve_endpoint(clean_url: &str, endpoint: &str) -> GatewayResult<String> {
    if endpoint.starts_with('/') {
        return Ok(format!("{}{}", clean_url, endpoint));
    }
    if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
        return Ok(format!("{}/{}", clean_url, endpoint));
    }

    let same_origin = match (
        reqwest::Url::parse(clean_url),
        reqwest::Url::parse(endpoint),
    ) {
        (Ok(provider), Ok(target)) => provider.origin() == target.origin(),
        _ => false,
    };
    if !same_origin {
        return Err(unsupported(endpoint.to_string()));
    }
    Ok(endpoint.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        cached_manifest, fetch_manifest_blocking, fetch_recommend_blocking, recommend_url,
        resolve_endpoint,
    };
    use crate::service::recommend::{RecommendContext, RecommendStrategy, VaryDim};
    use overmax_core::{Difficulty, Mode};

    fn ctx(v_id: &str) -> RecommendContext {
        RecommendContext {
            song_id: 1,
            button_mode: Mode::B4,
            difficulty: Difficulty::SC,
            floor_range: 0.0,
            max_results: 6,
            same_mode_only: true,
            v_id: Some(v_id.into()),
            strategy: RecommendStrategy::Smart,
            target_rate: 99.0,
        }
    }

    #[test]
    fn v_id_stays_one_query_value() {
        let url = recommend_url(PROVIDER, "/recommend", &ctx("me&mode=8B#x y")).unwrap();
        let pairs: Vec<_> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.len(), 4);
        assert_eq!(pairs[3], ("v_id".into(), "me&mode=8B#x y".into()));
        assert!(url.fragment().is_none());
    }

    /// 정해 둔 답을 차례로 주는 서버. 주소를 돌려준다.
    fn serve(answers: &'static [&'static str]) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for body in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    #[test]
    fn manifest_is_remembered_and_a_bad_answer_keeps_the_old_result() {
        let url = serve(&[
            r#"{"protocol":"overmax-recommend/1","vary":["mode"],"ttl_sec":60}"#,
            r#"{"protocol":"overmax-recommend/1","entries":[]}"#,
            "<html>maintenance</html>",
            r#"{"protocol":"other/1","entries":[]}"#,
        ]);
        assert_eq!(cached_manifest(&url).vary.len(), 3);
        fetch_manifest_blocking(&url);
        // 두 번째는 서버에 묻지 않는다. 물었다면 다음 답이 어긋난다.
        let manifest = fetch_manifest_blocking(&format!("{url}/"));
        assert_eq!(manifest.vary, [VaryDim::Mode]);
        assert_eq!(cached_manifest(&url).ttl_sec, 60);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b.json");
        fetch_recommend_blocking(&url, &manifest, &ctx("me"), &path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        for _ in 0..2 {
            assert!(fetch_recommend_blocking(&url, &manifest, &ctx("me"), &path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        }
    }

    const PROVIDER: &str = "https://provider.example";

    #[test]
    fn relative_endpoints_are_joined_to_provider_url() {
        assert_eq!(
            resolve_endpoint(PROVIDER, "/recommend").unwrap(),
            "https://provider.example/recommend"
        );
        assert_eq!(
            resolve_endpoint(PROVIDER, "recommend").unwrap(),
            "https://provider.example/recommend"
        );
    }

    #[test]
    fn same_origin_absolute_endpoint_is_accepted() {
        assert_eq!(
            resolve_endpoint(PROVIDER, "https://provider.example/v2/recommend").unwrap(),
            "https://provider.example/v2/recommend"
        );
        // 기본 포트를 명시해도 같은 origin 이다.
        assert!(resolve_endpoint(PROVIDER, "https://provider.example:443/recommend").is_ok());
    }

    #[test]
    fn different_host_is_rejected() {
        assert!(resolve_endpoint(PROVIDER, "https://attacker.example/collect").is_err());
    }

    /// host 만 비교하던 구현은 아래 두 경우를 통과시켰다.
    #[test]
    fn scheme_downgrade_on_same_host_is_rejected() {
        assert!(resolve_endpoint(PROVIDER, "http://provider.example/recommend").is_err());
    }

    #[test]
    fn different_port_on_same_host_is_rejected() {
        assert!(resolve_endpoint(PROVIDER, "https://provider.example:8443/recommend").is_err());
    }

    #[test]
    fn unparsable_provider_url_rejects_absolute_endpoint() {
        assert!(resolve_endpoint("not a url", "https://provider.example/recommend").is_err());
    }
}
