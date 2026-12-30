use std::{
    net::{Ipv4Addr, Ipv6Addr},
    sync::OnceLock,
};

use chrono::{DateTime, TimeDelta, Utc};
use reqwest::{
    header::{HeaderMap, RETRY_AFTER},
    Client, Response, StatusCode, Url,
};

use crate::{Fault, FETCH_TIMEOUT, RESPONSE_LIMIT};

pub fn client() -> Result<&'static Client, Fault> {
    static CLIENT: OnceLock<Result<Client, Fault>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(FETCH_TIMEOUT)
                .build()
                .map_err(|_| Fault::Transient("network_error"))
        })
        .as_ref()
        .map_err(|fault| *fault)
}

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_unspecified() || ip.is_link_local() || ip.is_broadcast() || ip.is_multicast()
}

fn is_forbidden_ipv6(ip: Ipv6Addr) -> bool {
    let link_local = (ip.segments()[0] & 0xffc0) == 0xfe80;
    ip.is_unspecified()
        || link_local
        || ip.is_multicast()
        || ip.to_ipv4_mapped().is_some_and(is_forbidden_ipv4)
}

pub fn url(text: &str) -> Result<Url, Fault> {
    let url = Url::parse(text).map_err(|_| Fault::Adapter("invalid_url"))?;
    let host_str = url.host_str().ok_or(Fault::Adapter("invalid_url"))?;
    let (loopback, forbidden) = if let Some(v6_text) = host_str
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
    {
        let ip: Ipv6Addr = v6_text.parse().map_err(|_| Fault::Adapter("invalid_url"))?;
        (ip == Ipv6Addr::LOCALHOST, is_forbidden_ipv6(ip))
    } else if let Ok(ip) = host_str.parse::<Ipv4Addr>() {
        (ip == Ipv4Addr::LOCALHOST, is_forbidden_ipv4(ip))
    } else {
        (
            host_str.eq_ignore_ascii_case("localhost"),
            host_str.is_empty(),
        )
    };
    if forbidden
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(Fault::Adapter("invalid_url"));
    }
    Ok(url)
}

pub fn endpoint(base: &str, path: &str) -> Result<Url, Fault> {
    let mut url = url(base)?;
    if url.query().is_some() {
        return Err(Fault::Adapter("invalid_url"));
    }
    url.path_segments_mut()
        .map_err(|_| Fault::Adapter("invalid_url"))?
        .pop_if_empty()
        .extend(path.split('/'));
    Ok(url)
}

pub fn check_status(response: &Response, forbidden_code: &'static str) -> Result<(), Fault> {
    match response.status() {
        status if status.is_success() => Ok(()),
        StatusCode::UNAUTHORIZED => Err(Fault::Auth("auth_required")),
        StatusCode::PAYMENT_REQUIRED => Err(Fault::Adapter("balance_required")),
        StatusCode::FORBIDDEN => Err(Fault::Adapter(forbidden_code)),
        StatusCode::TOO_MANY_REQUESTS => Err(Fault::RateLimited(retry_after(
            response.headers(),
            Utc::now(),
        ))),
        status if status.is_server_error() => Err(Fault::Transient("http_error")),
        _ => Err(Fault::Adapter("http_error")),
    }
}

fn retry_after(headers: &HeaderMap, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        let latest = DateTime::parse_from_rfc3339("9999-12-31T23:59:59Z")
            .ok()?
            .to_utc();
        let retry = value
            .parse::<i64>()
            .ok()
            .and_then(TimeDelta::try_seconds)
            .and_then(|delay| now.checked_add_signed(delay))
            .unwrap_or(latest);
        return Some(retry.min(latest));
    }
    let date = httpdate::parse_http_date(value).ok()?;
    Some(DateTime::<Utc>::from(date).max(now))
}

pub fn transport_error(error: reqwest::Error) -> Fault {
    if error.is_timeout() {
        Fault::Transient("timeout")
    } else if error.is_builder() {
        Fault::Adapter("credential_unavailable")
    } else {
        Fault::Transient("network_error")
    }
}

pub async fn body(mut response: Response) -> Result<Vec<u8>, Fault> {
    if response
        .content_length()
        .is_some_and(|length| length > RESPONSE_LIMIT as u64)
    {
        return Err(Fault::Adapter("response_too_large"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if chunk.len() > RESPONSE_LIMIT - body.len() {
            return Err(Fault::Adapter("response_too_large"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_retry_after_date_seconds_and_invalid_values() {
        let now = DateTime::parse_from_rfc3339("2026-12-01T12:00:00Z")
            .unwrap()
            .to_utc();
        let mut headers = HeaderMap::new();
        for value in ["90", "Tue, 01 Dec 2026 12:01:30 GMT"] {
            headers.insert(RETRY_AFTER, value.parse().unwrap());
            assert_eq!(
                retry_after(&headers, now),
                Some(now + TimeDelta::seconds(90))
            );
        }
        headers.insert(RETRY_AFTER, "0".parse().unwrap());
        assert_eq!(retry_after(&headers, now), Some(now));
        headers.insert(RETRY_AFTER, "not-a-time".parse().unwrap());
        assert_eq!(retry_after(&headers, now), None);
    }

    #[test]
    fn url_allows_public_https_and_loopback_and_blocks_ssrf_targets() {
        for allowed in [
            "https://api.example.com/v1/quota",
            "https://[::1]:8443/quota",
            "http://127.0.0.1:8080/quota",
            "http://localhost:8080/quota",
            "http://[::1]:8080/quota",
        ] {
            assert!(url(allowed).is_ok(), "expected allowed url: {allowed}");
        }
        for blocked in [
            "http://example.test/quota",
            "http://169.254.169.254/latest/meta-data/",
            "https://169.254.169.254/latest/meta-data/",
            "https://2852039166/latest/meta-data/",
            "https://169.254.0.1/quota",
            "https://[fe80::1]/quota",
            "https://[febf:ffff::1]/quota",
            "http://[fe80::1]:8080/quota",
            "https://0.0.0.0/quota",
            "http://0.0.0.0:8080/quota",
            "https://[::]/quota",
            "http://[::]:8080/quota",
            "https://[::ffff:169.254.169.254]/latest/meta-data/",
            "https://[::ffff:0.0.0.0]/quota",
            "http://[::ffff:127.0.0.1]/quota",
            "https://user:pass@api.example.com/quota",
            "https://api.example.com/quota#frag",
        ] {
            assert!(url(blocked).is_err(), "expected blocked url: {blocked}");
        }
    }
}
