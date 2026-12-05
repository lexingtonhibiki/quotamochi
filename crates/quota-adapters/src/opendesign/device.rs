use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

use super::{is_control_key, BASE_URL};
use crate::{credentials::SecretString, http};

const PATH: &str = "api/v1/cli/device-authorizations";
const MAX_WAIT: Duration = Duration::from_secs(600);
const UNAVAILABLE: &str = "opendesign_approval_unavailable";
const EXPIRED: &str = "opendesign_approval_expired";
const DENIED: &str = "opendesign_approval_denied";

pub struct DeviceAuthorization {
    activation: Url,
    user_code: String,
    token_endpoint: Url,
    secret: SecretString,
    delay: Duration,
    deadline: tokio::time::Instant,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    device_id: String,
    device_secret: String,
    user_code: String,
    activation_url: String,
    expires_at: DateTime<Utc>,
    poll_interval_seconds: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenReply {
    status: String,
    control_key: Option<String>,
}

impl DeviceAuthorization {
    pub async fn start() -> Result<Self, &'static str> {
        Self::start_at(BASE_URL).await
    }

    async fn start_at(base: &str) -> Result<Self, &'static str> {
        let endpoint = http::endpoint(base, PATH).map_err(|_| UNAVAILABLE)?;
        let response = http::client()
            .map_err(|_| UNAVAILABLE)?
            .post(endpoint.clone())
            .json(&json!({
                "cliVersion": env!("CARGO_PKG_VERSION"),
                "profile": "prod",
                "host": "QuotaMochi",
            }))
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        if !response.status().is_success() {
            return Err(UNAVAILABLE);
        }
        let body = http::body(response).await.map_err(|_| UNAVAILABLE)?;
        let started: Started = serde_json::from_slice(&body).map_err(|_| UNAVAILABLE)?;
        Self::from_response(endpoint, started, Utc::now())
    }

    fn from_response(
        mut endpoint: Url,
        started: Started,
        now: DateTime<Utc>,
    ) -> Result<Self, &'static str> {
        let url = Url::parse(&started.activation_url).map_err(|_| UNAVAILABLE)?;
        if url.scheme() != "https"
            || url.host_str() != Some("open-design.ai")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/cloud/cli/activate"
            || url.fragment().is_some()
            || !(4..=16).contains(&started.user_code.len())
            || !started
                .user_code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !(1..=128).contains(&started.device_id.len())
            || !started
                .device_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || !(16..=1024).contains(&started.device_secret.len())
            || !(1..=60).contains(&started.poll_interval_seconds)
        {
            return Err(UNAVAILABLE);
        }
        let remaining = (started.expires_at - now).to_std().map_err(|_| EXPIRED)?;
        endpoint
            .path_segments_mut()
            .map_err(|_| UNAVAILABLE)?
            .extend([&started.device_id, "token"]);
        Ok(Self {
            activation: url,
            user_code: started.user_code,
            token_endpoint: endpoint,
            secret: SecretString::new(started.device_secret),
            delay: Duration::from_secs(started.poll_interval_seconds),
            deadline: tokio::time::Instant::now() + remaining.min(MAX_WAIT),
        })
    }

    pub fn approval_link(&self) -> &str {
        self.activation.as_str()
    }

    pub fn user_code(&self) -> &str {
        &self.user_code
    }

    pub async fn wait(mut self) -> Result<SecretString, &'static str> {
        tokio::time::timeout_at(self.deadline, self.poll())
            .await
            .unwrap_or(Err(EXPIRED))
    }

    async fn poll(&mut self) -> Result<SecretString, &'static str> {
        let client = http::client().map_err(|_| UNAVAILABLE)?;
        loop {
            tokio::time::sleep(self.delay).await;
            let Ok(response) = client
                .post(self.token_endpoint.clone())
                .json(&json!({ "deviceSecret": self.secret.expose() }))
                .send()
                .await
            else {
                continue;
            };
            match response.status() {
                StatusCode::TOO_MANY_REQUESTS => {
                    let retry = response
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|value| value.to_str().ok()?.parse().ok())
                        .map(Duration::from_secs);
                    self.delay = retry
                        .unwrap_or(self.delay + Duration::from_secs(5))
                        .max(self.delay);
                    continue;
                }
                StatusCode::NOT_FOUND | StatusCode::GONE | StatusCode::UNAUTHORIZED => {
                    return Err(EXPIRED);
                }
                StatusCode::FORBIDDEN => return Err(DENIED),
                status if status.is_server_error() => continue,
                status if !status.is_success() => return Err(UNAVAILABLE),
                _ => {}
            }
            let body = http::body(response).await.map_err(|_| UNAVAILABLE)?;
            let reply: TokenReply = serde_json::from_slice(&body).map_err(|_| UNAVAILABLE)?;
            match reply.status.as_str() {
                "pending" => {}
                "expired" => return Err(EXPIRED),
                "denied" | "rejected" | "canceled" | "cancelled" => return Err(DENIED),
                _ => {
                    return reply
                        .control_key
                        .filter(|key| is_control_key(key))
                        .map(SecretString::new)
                        .ok_or(UNAVAILABLE);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[tokio::test]
    async fn device_flow_polls_and_returns_only_the_control_key() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let replies = [
            json!({
                "deviceId":"test-device", "deviceSecret":"fixture-secret-for-device",
                "userCode":"N4X8CD", "activationUrl":"https://open-design.ai/cloud/cli/activate",
                "expiresAt":(Utc::now() + chrono::TimeDelta::minutes(1)).to_rfc3339(),
                "pollIntervalSeconds":1
            }),
            json!({ "status":"pending", "controlKey":null }),
            json!({ "status":"approved", "controlKey":"vela_ctrl_fixture", "runtimeKey":"model-key-unused" }),
        ];
        let task = tokio::spawn(async move {
            for (i, body) in replies.into_iter().enumerate() {
                let (mut connection, _) = server.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0_u8; 1024];
                loop {
                    let len = connection.read(&mut buf).await.unwrap();
                    assert_ne!(len, 0);
                    request.extend_from_slice(&buf[..len]);
                    let request = String::from_utf8_lossy(&request);
                    if request.contains(if i == 0 {
                        "\"host\":\"QuotaMochi\""
                    } else {
                        "\"deviceSecret\":\"fixture-secret-for-device\""
                    }) {
                        let path = if i == 0 {
                            format!("/{PATH}")
                        } else {
                            format!("/{PATH}/test-device/token")
                        };
                        assert!(request.starts_with(&format!("POST {path} ")));
                        break;
                    }
                }
                let body = body.to_string();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                connection.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let device = DeviceAuthorization::start_at(&base).await.unwrap();
        assert_eq!(device.user_code(), "N4X8CD");
        assert_eq!(device.wait().await.unwrap().expose(), "vela_ctrl_fixture");
        task.await.unwrap();
    }

    #[test]
    fn rejects_a_non_vendor_approval_link() {
        let started = Started {
            activation_url: "https://open-design.ai.example.net/cloud/cli/activate".into(),
            device_id: "fixture".into(),
            device_secret: "fixture-secret-for-device".into(),
            user_code: "N4X8CD".into(),
            expires_at: Utc::now() + chrono::TimeDelta::minutes(1),
            poll_interval_seconds: 2,
        };
        assert!(DeviceAuthorization::from_response(
            Url::parse(BASE_URL).unwrap(),
            started,
            Utc::now()
        )
        .is_err());
    }
}
