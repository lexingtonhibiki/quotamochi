use reqwest::{header, StatusCode};

use crate::http;

const GITHUB: &str = "https://github.com/";

#[derive(Debug)]
pub struct Release {
    pub tag: String,
    pub url: String,
    pub update_available: bool,
}

pub fn repository(input: &str) -> Option<String> {
    let input = input.trim().trim_end_matches('/');
    let path = input.strip_prefix(GITHUB).unwrap_or(input);
    let mut parts = path.split('/');
    let owner = parts.next()?;
    let name = parts.next()?.trim_end_matches(".git");
    let valid = |value: &str| {
        !value.is_empty()
            && value.len() <= 100
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid(owner) || !valid(name) || owner.contains(['.', '_']) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) | (Some("releases"), None | Some("latest"), None) => {
            Some(format!("{owner}/{name}"))
        }
        _ => None,
    }
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut pieces = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut version = [0; 3];
    for part in &mut version {
        let text = pieces.next()?;
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *part = text.parse().ok()?;
    }
    pieces.next().is_none().then_some(version)
}

fn release_tag<'a>(repo: &str, location: &'a str) -> Option<&'a str> {
    let path = location
        .strip_prefix(GITHUB)
        .or_else(|| location.strip_prefix('/'))?;
    let (target, tag) = path.split_once("/releases/tag/")?;
    target.eq_ignore_ascii_case(repo).then_some(tag)
}

pub async fn latest(repo: &str, current: &str) -> Result<Release, &'static str> {
    let repo = repository(repo).ok_or("请输入有效的 GitHub 仓库。")?;
    let url = format!("{GITHUB}{repo}/releases/latest");
    let client = http::client().map_err(|_| "无法初始化更新检查。")?;
    let response = client
        .get(url)
        .header(header::USER_AGENT, "QuotaMochi")
        .send()
        .await
        .map_err(|_| "无法连接 GitHub，请重试。")?;
    match response.status() {
        status if status.is_redirection() => {}
        StatusCode::NOT_FOUND => return Err("这个仓库没有公开的正式版本。"),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            return Err("GitHub 暂时限制了查询次数，请稍后再试。");
        }
        _ => return Err("GitHub 暂时无法提供版本信息。"),
    }
    let tag = response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|location| release_tag(&repo, location))
        .ok_or("未找到这个仓库的公开正式发行版。")?;
    let remote = version(tag).ok_or("发行版标签应使用 vX.Y.Z 格式。")?;
    let local = version(current).ok_or("无法识别当前应用版本。")?;
    Ok(Release {
        url: format!("{GITHUB}{repo}/releases/tag/{tag}"),
        tag: tag.to_owned(),
        update_available: remote > local,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_source_and_version_are_strict_and_comparable() {
        assert_eq!(
            repository(" https://github.com/owner/aqd/releases/latest/ ").as_deref(),
            Some("owner/aqd")
        );
        for invalid in [
            "https://github.com.evil.test/a/b",
            "owner/../releases",
            "owner/repo?token=key",
            "owner/repo/other",
        ] {
            assert!(repository(invalid).is_none());
        }
        assert!(version("v0.10.0") > version("0.9.9"));
        assert_eq!(version("v0.1.0-rc.1"), None);
        assert_eq!(
            release_tag(
                "owner/aqd",
                "https://github.com/Owner/aqd/releases/tag/v0.2.0"
            ),
            Some("v0.2.0")
        );
        assert_eq!(
            release_tag("owner/aqd", "/owner/aqd/releases/tag/v0.2.0"),
            Some("v0.2.0")
        );
        for invalid in [
            "https://example.test/owner/aqd/releases/tag/v0.2.0",
            "/owner/unrelated/releases/tag/v0.2.0",
            "/owner/aqd/releases",
        ] {
            assert!(release_tag("owner/aqd", invalid).is_none());
        }
    }
}
