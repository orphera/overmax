//! External Recommendation Provider Gateway.
//!
//! Implements `overmax-recommend/1` protocol client using `GatewayHttpClient`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use crate::gateway::error::{GatewayError, GatewayResult};
use crate::gateway::http_client::{GatewayHttpClient, FAST_TIMEOUT};
use crate::replace_file::replace_file;
use crate::service::recommend::{RecommendContext, VaryDim};
use serde::{Deserialize, Serialize};

pub const RECOMMEND_PROTOCOL_ID: &str = "overmax-recommend/1";

#[derive(Clone, Debug, Serialize, Deserialize)]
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

/// Gateway for interacting with external recommendation provider servers.
#[derive(Debug)]
pub struct RecommendProviderGateway {
    client: GatewayHttpClient,
    manifest_cache: Mutex<HashMap<String, (ProviderManifest, Instant)>>,
}

impl RecommendProviderGateway {
    pub fn new(client: GatewayHttpClient) -> Self {
        Self {
            client,
            manifest_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn client(&self) -> &GatewayHttpClient {
        &self.client
    }

    /// Tests the connection to the provider and verifies the manifest protocol version.
    pub fn test_connection(&self, provider_url: &str) -> GatewayResult<ProviderManifest> {
        let clean_url = provider_url.trim_end_matches('/');
        let manifest_url = format!("{}/manifest", clean_url);

        let response = self.client.get(&manifest_url, Some(FAST_TIMEOUT)).send()?;

        if !response.status().is_success() {
            return Err(GatewayError::HttpError {
                status: response.status().as_u16(),
                message: format!("서버 응답 오류 (HTTP {})", response.status()),
            });
        }

        let manifest: ProviderManifest = response.json()?;

        if manifest.protocol != RECOMMEND_PROTOCOL_ID {
            return Err(GatewayError::InvalidProtocol {
                expected: RECOMMEND_PROTOCOL_ID,
                actual: manifest.protocol,
            });
        }

        Ok(manifest)
    }

    /// Fetches the manifest from the provider, caching it in memory.
    pub fn fetch_manifest(&self, provider_url: &str) -> ProviderManifest {
        let clean_url = provider_url.trim_end_matches('/').to_string();

        {
            let guard = overmax_core::lock_or_recover(&self.manifest_cache);
            if let Some((manifest, fetched_at)) = guard.get(&clean_url) {
                if fetched_at.elapsed().as_secs() < 3600 {
                    return manifest.clone();
                }
            }
        }

        let manifest = self.test_connection(&clean_url).unwrap_or_default();

        {
            let mut guard = overmax_core::lock_or_recover(&self.manifest_cache);
            guard.insert(clean_url, (manifest.clone(), Instant::now()));
        }

        manifest
    }

    /// Returns the cached manifest if available, or default.
    pub fn get_cached_manifest(&self, provider_url: &str) -> ProviderManifest {
        let clean_url = provider_url.trim_end_matches('/').to_string();
        let guard = overmax_core::lock_or_recover(&self.manifest_cache);
        if let Some((manifest, _)) = guard.get(&clean_url) {
            manifest.clone()
        } else {
            ProviderManifest::default()
        }
    }

    /// Fetches recommendation results from the provider for the given context and saves to file.
    pub fn fetch_recommendations(
        &self,
        provider_url: &str,
        manifest: &ProviderManifest,
        ctx: &RecommendContext,
        save_path: &Path,
    ) -> GatewayResult<()> {
        let clean_url = provider_url.trim_end_matches('/');
        let endpoint = resolve_endpoint(clean_url, &manifest.endpoint)?;

        let mode_str = ctx.button_mode.as_str();
        let diff_str = ctx.difficulty.as_str();
        let v_id_str = ctx.v_id.as_deref().unwrap_or("");

        let full_url = format!(
            "{}?song_id={}&mode={}&diff={}&v_id={}",
            endpoint, ctx.song_id, mode_str, diff_str, v_id_str
        );

        let response = self.client.get(&full_url, Some(FAST_TIMEOUT)).send()?;

        if !response.status().is_success() {
            return Err(GatewayError::HttpError {
                status: response.status().as_u16(),
                message: format!("서버 응답 오류 (HTTP {})", response.status()),
            });
        }

        let body = response.text()?;

        replace_file(save_path, body.as_bytes())?;

        Ok(())
    }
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
        return Err(GatewayError::InvalidProtocol {
            expected: RECOMMEND_PROTOCOL_ID,
            actual: endpoint.to_string(),
        });
    }
    Ok(endpoint.to_string())
}

impl Default for RecommendProviderGateway {
    fn default() -> Self {
        Self::new(GatewayHttpClient::default())
    }
}

// ── Backward-compatible top-level helper functions ───────────────────────────

pub fn test_provider_connection_blocking(provider_url: &str) -> Result<ProviderManifest, String> {
    RecommendProviderGateway::default()
        .test_connection(provider_url)
        .map_err(|e| e.to_string())
}

pub fn fetch_manifest_blocking(provider_url: &str) -> ProviderManifest {
    RecommendProviderGateway::default().fetch_manifest(provider_url)
}

pub fn get_cached_manifest(provider_url: &str) -> ProviderManifest {
    RecommendProviderGateway::default().get_cached_manifest(provider_url)
}

pub fn fetch_recommend_blocking(
    provider_url: &str,
    manifest: &ProviderManifest,
    ctx: &RecommendContext,
    save_path: &Path,
) -> Result<(), String> {
    RecommendProviderGateway::default()
        .fetch_recommendations(provider_url, manifest, ctx, save_path)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::resolve_endpoint;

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
