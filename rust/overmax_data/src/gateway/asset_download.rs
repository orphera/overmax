//! 캐시 파일과 GitHub 릴리스 파일 내려받기.

use crate::gateway::error::{GatewayError, GatewayResult};
use crate::gateway::http_client::{get, DEFAULT_TIMEOUT};
use serde_json::Value;
use std::time::Duration;

pub fn download_asset_bytes(url: &str, timeout: Duration) -> GatewayResult<Vec<u8>> {
    Ok(get(url, timeout)?.bytes()?.to_vec())
}

/// UTF-8 글자로 읽고 앞의 BOM은 뗀다.
pub fn download_asset_text(url: &str, timeout: Duration) -> GatewayResult<String> {
    let bytes = download_asset_bytes(url, timeout)?;
    Ok(String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .to_string())
}

/// 최신 릴리스의 태그와 `asset_name`의 주소.
pub fn fetch_github_release_asset_url(
    owner: &str,
    repo: &str,
    asset_name: &str,
) -> GatewayResult<(String, String)> {
    let api_url = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let data: Value = get(&api_url, DEFAULT_TIMEOUT)?.json()?;
    let missing = |what: &str| GatewayError::AssetNotFound(what.into());

    let tag = data["tag_name"]
        .as_str()
        .ok_or_else(|| missing("tag_name"))?;
    let url = data["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|asset| asset["name"].as_str() == Some(asset_name))
        .find_map(|asset| asset["browser_download_url"].as_str())
        .ok_or_else(|| missing(asset_name))?;
    Ok((tag.to_string(), url.to_string()))
}
