//! 밖으로 나가는 HTTP 요청이 함께 쓰는 클라이언트.

use crate::gateway::error::{GatewayError, GatewayResult};
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{CACHE_CONTROL, PRAGMA};
use std::sync::LazyLock;
use std::time::Duration;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
pub const FAST_TIMEOUT: Duration = Duration::from_secs(5);

/// 하나를 나눠 써야 연결이 재사용된다.
static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent(concat!("Overmax/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("HTTP 클라이언트를 만들지 못함")
});

/// GET을 보내고 성공한 응답만 돌려준다.
///
/// 쿼리 값은 `format!`으로 끼워 넣지 말고 `Url::query_pairs_mut`로 붙여 넘긴다.
pub fn get(url: impl reqwest::IntoUrl, timeout: Duration) -> GatewayResult<Response> {
    let response = CLIENT
        .get(url)
        .header(CACHE_CONTROL, "no-cache")
        .header(PRAGMA, "no-cache")
        .timeout(timeout)
        .send()?;
    if !response.status().is_success() {
        return Err(GatewayError::HttpStatus(response.status().as_u16()));
    }
    Ok(response)
}

pub fn post(url: &str, timeout: Duration) -> RequestBuilder {
    CLIENT.post(url).timeout(timeout)
}
