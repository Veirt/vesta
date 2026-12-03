use std::fmt::Write as _;
use std::time::Duration;

use axum::http::StatusCode;
use reqwest::{Client, RequestBuilder};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::{VestaError, VestaResult};

pub const MAX_WIDGET_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub fn create_default_client() -> VestaResult<Client> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .pool_idle_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(10)
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| VestaError::Config(format!("Failed to create HTTP client: {e}")))
}

pub fn join_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

pub fn encode_path_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

pub fn get_with_api_key(client: &Client, base_url: &str, path: &str, key: &str) -> RequestBuilder {
    client
        .get(join_url(base_url, path))
        .header("X-Api-Key", key)
}

pub fn get_with_jellyfin_token(
    client: &Client,
    base_url: &str,
    path: &str,
    key: &str,
) -> RequestBuilder {
    client
        .get(join_url(base_url, path))
        .header("X-Emby-Token", key)
}

pub async fn read_bounded_body(
    mut response: reqwest::Response,
    widget_name: &str,
    endpoint: &str,
) -> VestaResult<Vec<u8>> {
    if let Some(len) = response.content_length()
        && len > MAX_WIDGET_RESPONSE_BYTES as u64
    {
        return Err(VestaError::ApiError {
            status: StatusCode::BAD_GATEWAY,
            message: format!(
                "{widget_name} response from {endpoint} exceeded the {MAX_WIDGET_RESPONSE_BYTES}-byte limit"
            ),
        });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        tracing::warn!(widget = widget_name, endpoint, %error, "{widget_name} response read failed");
        VestaError::ApiError {
            status: StatusCode::BAD_GATEWAY,
            message: format!("{widget_name} response from {endpoint} could not be read"),
        }
    })? {
        if body.len().saturating_add(chunk.len()) > MAX_WIDGET_RESPONSE_BYTES {
            return Err(VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: format!(
                    "{widget_name} response from {endpoint} exceeded the {MAX_WIDGET_RESPONSE_BYTES}-byte limit"
                ),
            });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn send_checked_logged<T: DeserializeOwned>(
    request: RequestBuilder,
    widget_name: &str,
    endpoint: &str,
) -> VestaResult<T> {
    let response = send_checked_with(
        request,
        |error| {
            tracing::warn!(widget = widget_name, endpoint, %error, "{widget_name} request failed");
            VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: format!("{widget_name} request to {endpoint} failed: could not reach server"),
            }
        },
        |status| {
            tracing::warn!(widget = widget_name, endpoint, %status, "{widget_name} returned error status");
            VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: format!("{widget_name} request to {endpoint} failed: HTTP {status}"),
            }
        },
    )
    .await?;

    let bytes = read_bounded_body(response, widget_name, endpoint).await?;
    serde_json::from_slice(&bytes).map_err(|error| {
        let payload: String = String::from_utf8_lossy(&bytes).chars().take(512).collect();
        tracing::warn!(
            widget = widget_name,
            endpoint,
            %error,
            payload,
            "{widget_name} payload did not match the expected shape"
        );
        VestaError::ApiError {
            status: StatusCode::BAD_GATEWAY,
            message: format!(
                "{widget_name} {endpoint} payload did not match the expected shape: {error}"
            ),
        }
    })
}

pub async fn send_checked_with<E, F>(
    request: RequestBuilder,
    on_transport: E,
    on_status: F,
) -> VestaResult<reqwest::Response>
where
    E: FnOnce(reqwest::Error) -> VestaError + Send,
    F: FnOnce(StatusCode) -> VestaError + Send,
{
    let response = request.send().await.map_err(on_transport)?;
    let status = response.status();
    if !status.is_success() {
        return Err(on_status(status));
    }
    Ok(response)
}

pub async fn send_checked_json<T, F>(request: RequestBuilder, error_message: F) -> VestaResult<T>
where
    T: DeserializeOwned,
    F: FnOnce(StatusCode) -> String + Send,
{
    let response = send_checked_with(request, VestaError::from, |status| VestaError::ApiError {
        status,
        message: error_message(status),
    })
    .await?;
    Ok(response.json::<T>().await?)
}

pub fn parse_logged<T: DeserializeOwned>(
    widget_name: &str,
    endpoint: &str,
    value: &Value,
) -> VestaResult<T> {
    serde_json::from_value(value.clone()).map_err(|error| {
        let payload: String = value.to_string().chars().take(512).collect();
        tracing::warn!(
            widget = widget_name,
            endpoint,
            %error,
            payload,
            "{widget_name} payload did not match the expected shape"
        );
        VestaError::ApiError {
            status: StatusCode::BAD_GATEWAY,
            message: format!(
                "{widget_name} {endpoint} payload did not match the expected shape: {error}"
            ),
        }
    })
}

#[cfg(test)]
mod tests {
    use axum::{Router, routing::get};
    use reqwest::Client;

    use crate::error::VestaError;

    use super::{encode_path_segment, send_checked_json, send_checked_logged};

    async fn unavailable() -> axum::http::StatusCode {
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    }

    async fn unauthorized() -> axum::http::StatusCode {
        axum::http::StatusCode::UNAUTHORIZED
    }

    async fn malformed_json() -> &'static str {
        "{not-json"
    }

    #[test]
    fn encode_path_segment_escapes_reserved_characters() {
        assert_eq!(encode_path_segment("abc-123_4.5~"), "abc-123_4.5~");
        assert_eq!(
            encode_path_segment("../foo bar?x=1#y"),
            "..%2Ffoo%20bar%3Fx%3D1%23y"
        );
    }

    #[tokio::test]
    async fn send_checked_logged_maps_upstream_status_to_bad_gateway_without_leaking_host() {
        let router = Router::new()
            .route("/auth", get(unauthorized))
            .route("/bad", get(malformed_json));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let auth_err = send_checked_logged::<serde_json::Value>(
            Client::new().get(format!("http://{address}/auth")),
            "Seerr",
            "/api/v1/request/count",
        )
        .await
        .unwrap_err();
        let VestaError::ApiError { status, message } = auth_err else {
            panic!("expected ApiError");
        };
        assert_eq!(status, axum::http::StatusCode::BAD_GATEWAY);
        assert!(message.contains("HTTP 401"), "{message}");
        assert!(!message.contains(&address.to_string()), "{message}");

        let parse_err = send_checked_logged::<serde_json::Value>(
            Client::new().get(format!("http://{address}/bad")),
            "Seerr",
            "/api/v1/request/count",
        )
        .await
        .unwrap_err();
        server.abort();
        let VestaError::ApiError { status, message } = parse_err else {
            panic!("expected ApiError");
        };
        assert_eq!(status, axum::http::StatusCode::BAD_GATEWAY);
        assert!(
            message.contains("did not match the expected shape"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn checked_json_preserves_the_callers_non_success_message() {
        let router = Router::new().route("/", get(unavailable));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let error = send_checked_json::<serde_json::Value, _>(
            Client::new().get(format!("http://{address}/")),
            |status| {
                format!("AdGuard Home request to http://adguard/control/stats failed: {status}")
            },
        )
        .await
        .unwrap_err();
        server.abort();

        let VestaError::ApiError { status, message } = error else {
            panic!("expected an upstream status error");
        };
        assert_eq!(status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            message,
            "AdGuard Home request to http://adguard/control/stats failed: 503 Service Unavailable"
        );
    }
}
