use std::fmt;

pub type GatewayResult<T> = Result<T, GatewayError>;

#[derive(Debug)]
pub enum GatewayError {
    Network(reqwest::Error),
    Io(std::io::Error),
    InvalidProtocol {
        expected: &'static str,
        actual: String,
    },
    HttpStatus(u16),
    AssetNotFound(String),
}

impl fmt::Display for GatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(e) => write!(f, "네트워크 오류: {e}"),
            Self::Io(e) => write!(f, "I/O 오류: {e}"),
            Self::InvalidProtocol { expected, actual } => {
                write!(
                    f,
                    "지원하지 않는 프로토콜 (기대: {expected}, 실제: {actual})"
                )
            }
            Self::HttpStatus(status) => write!(f, "HTTP 오류 ({status})"),
            Self::AssetNotFound(name) => write!(f, "애셋을 찾을 수 없음: {name}"),
        }
    }
}

impl std::error::Error for GatewayError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Network(e) => Some(e),
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for GatewayError {
    /// 주소에는 V-ID처럼 플레이어를 알 수 있는 값이 있으므로 뺀다. 이 오류는 로그에 남는다.
    fn from(e: reqwest::Error) -> Self {
        Self::Network(e.without_url())
    }
}

impl From<std::io::Error> for GatewayError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use crate::gateway::http_client::{get, FAST_TIMEOUT};

    #[test]
    fn a_failed_request_does_not_tell_the_address() {
        // 받자마자 끊는 서버
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/nickname", listener.local_addr().unwrap());
        std::thread::spawn(move || listener.incoming().for_each(drop));
        let error = get(url, FAST_TIMEOUT).unwrap_err().to_string();
        assert!(!error.contains("nickname"), "{error}");
    }
}
